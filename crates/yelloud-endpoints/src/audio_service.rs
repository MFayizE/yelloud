//! Restarts the Windows audio service, which is when it picks up changed effect settings.

use crate::helper::service_state;
use std::io;
use std::path::PathBuf;
use std::process::Command;
use std::thread::sleep;
use std::time::{Duration, Instant};
use windows_service::service::ServiceState;

const AUDIO_SERVICE: &str = "Audiosrv";

/// Full path to a Windows System32 executable so an elevated process never picks up a shadowed binary.
pub fn system32_exe(name: &str) -> PathBuf {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use windows::Win32::System::SystemInformation::GetSystemDirectoryW;

    let mut buf = [0u16; 260];
    let len = unsafe { GetSystemDirectoryW(Some(&mut buf)) } as usize;
    let dir = if len > 0 && len < buf.len() {
        PathBuf::from(OsString::from_wide(&buf[..len]))
    } else {
        PathBuf::from(r"C:\Windows\System32")
    };
    dir.join(name)
}

fn net(verb: &str, extra: &[&str]) -> io::Result<()> {
    // `net` rather than the service API, because it also stops whatever depends on the service.
    Command::new(system32_exe("net.exe")).arg(verb).arg(AUDIO_SERVICE).args(extra).output()?;
    Ok(())
}

pub fn audio_service_runs() -> bool {
    service_state(AUDIO_SERVICE) == Some(ServiceState::Running)
}

/// Interrupts all sound for a few seconds. Needs administrator rights.
pub fn restart_audio_service() -> io::Result<()> {
    net("stop", &["/y"])?;
    let give_up = Instant::now() + Duration::from_secs(20);
    loop {
        net("start", &[])?;
        if audio_service_runs() {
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
