//! Restarts the Windows audio service, which is when it picks up changed effect settings.

use std::io;
use std::path::PathBuf;
use std::process::Command;
use std::thread::sleep;
use std::time::{Duration, Instant};
use windows::core::w;
use windows::Win32::System::Services::{
    CloseServiceHandle, OpenSCManagerW, OpenServiceW, QueryServiceStatus, SC_MANAGER_CONNECT,
    SERVICE_QUERY_STATUS, SERVICE_RUNNING, SERVICE_STATUS,
};

fn is_running() -> io::Result<bool> {
    unsafe {
        let manager = OpenSCManagerW(None, None, SC_MANAGER_CONNECT)?;
        let result = OpenServiceW(manager, w!("Audiosrv"), SERVICE_QUERY_STATUS).and_then(|s| {
            let mut status = SERVICE_STATUS::default();
            let queried = QueryServiceStatus(s, &mut status);
            let _ = CloseServiceHandle(s);
            queried.map(|()| status.dwCurrentState == SERVICE_RUNNING)
        });
        let _ = CloseServiceHandle(manager);
        Ok(result?)
    }
}

fn net(verb: &str, extra: &[&str]) -> io::Result<()> {
    // `net` rather than the service API, because it also stops whatever depends on the service.
    // The full path keeps an elevated process from picking up some other net.exe.
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    let exe = PathBuf::from(root).join(r"System32\net.exe");
    Command::new(exe).arg(verb).arg("Audiosrv").args(extra).output()?;
    Ok(())
}

/// Interrupts all sound for a few seconds. Needs administrator rights.
pub fn restart_audio_service() -> io::Result<()> {
    net("stop", &["/y"])?;
    let give_up = Instant::now() + Duration::from_secs(20);
    loop {
        net("start", &[])?;
        if is_running()? {
            return Ok(());
        }
        if Instant::now() > give_up {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "the Windows audio service did not start again",
            ));
        }
        sleep(Duration::from_millis(500));
    }
}
