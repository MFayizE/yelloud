//! Installs the system-wide effect, keeps it working, and removes it.
//!
//! - `install`: registers the APO, attaches it to every playback device, restarts audio and then
//!   proves on each connected device that Windows really runs it, trying other ways if not. Then
//!   starts the background service.
//! - `service`: that background service. Only Windows can start it.
//! - `uninstall`: removes the service and puts every device back the way it was.
//! - `test`: silently checks the connected devices. Changes nothing and needs no rights.
//! - `status`: prints the current state as JSON.

mod audio;
mod crashes;
mod keeper;
mod log;
mod service;
mod wait;

use audio::{load_stage, WindowsAudio};
use clap::{Parser, Subcommand};
use keeper::{Keeper, Mode};
use osb_endpoints::helper::{self, DeviceState, HelperStatus};
use osb_endpoints::{restart_audio_service, Attacher, WindowsRegistry};
use osb_shm::{OutputId, ShmView, SHM_DIR};
use osb_win_engine::selftest::{probe, render_device_id, Probe};
use serde::Serialize;
use std::error::Error;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::sync::atomic::Ordering;
use std::time::Duration;

const V1_BACKUP: &str = r"C:\ProgramData\OpenSoundBooster\fx_backup.json";
const DLL_NAME: &str = "osb_win_apo.dll";

type Result<T> = std::result::Result<T, Box<dyn Error>>;

#[derive(Parser)]
#[command(name = "osb-helper", about = "Sets up Open Sound Booster in Windows audio")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    Install {
        #[arg(long)]
        dll_path: Option<PathBuf>,
    },
    Uninstall,
    Test,
    Status,
    #[command(hide = true)]
    Service,
}

fn main() -> ExitCode {
    let result = match Cli::parse().cmd {
        Cmd::Install { dll_path } => install(dll_path),
        Cmd::Uninstall => uninstall(),
        Cmd::Test => test(),
        Cmd::Status => status().map(|()| true),
        Cmd::Service => service::run().map(|()| true).map_err(Into::into),
    };
    match result {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(2),
        Err(e) => {
            eprintln!("osb-helper: {}", explain(&*e));
            ExitCode::FAILURE
        }
    }
}

/// The message together with its causes. Some errors only say in the cause what went wrong.
fn explain(error: &dyn Error) -> String {
    let mut text = error.to_string();
    let mut cause = error.source();
    while let Some(e) = cause {
        text.push_str(&format!(": {e}"));
        cause = e.source();
    }
    text
}

fn find_dll(given: Option<PathBuf>) -> Result<PathBuf> {
    let beside_us = std::env::current_exe()?.with_file_name(DLL_NAME);
    let dll = given.unwrap_or(beside_us);
    if !dll.is_file() {
        return Err(format!("{} is missing", dll.display()).into());
    }
    Ok(std::path::absolute(dll)?)
}

fn grant(path: &Path, rights: &[&str]) -> Result<()> {
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    let done = Command::new(PathBuf::from(root).join(r"System32\icacls.exe"))
        .arg(path)
        .arg("/grant")
        .args(rights)
        .arg("/Q")
        .output()?;
    if !done.status.success() {
        let why = String::from_utf8_lossy(&done.stderr).trim().to_string();
        return Err(format!("could not set permissions on {}: {why}", path.display()).into());
    }
    Ok(())
}

/// The audio engine runs as LOCAL SERVICE and shares a small state file with the app.
fn prepare_shared_state(dll: &Path) -> Result<()> {
    let dir = Path::new(SHM_DIR);
    std::fs::create_dir_all(dir)?;
    // Anyone may create folders in ProgramData. A link there would open up whatever it points to.
    if dir.symlink_metadata()?.file_type().is_symlink() {
        return Err(format!("{SHM_DIR} is a link to another folder. Remove it and try again.").into());
    }
    // LOCAL SERVICE, Users, all app packages
    grant(dir, &["*S-1-5-19:(OI)(CI)M", "*S-1-5-32-545:(OI)(CI)M", "*S-1-15-2-1:(OI)(CI)M"])?;
    grant(dll, &["*S-1-5-19:RX", "*S-1-5-32-545:RX", "*S-1-15-2-1:RX"])?;
    ShmView::open(true).ok_or("could not create the shared state file")?;
    Ok(())
}

fn import_v1_backup(attacher: &mut Attacher<WindowsRegistry>) -> Result<()> {
    if let Ok(json) = std::fs::read_to_string(V1_BACKUP) {
        attacher.import_v1_backup(&json)?;
        std::fs::remove_file(V1_BACKUP)?;
    }
    Ok(())
}

/// Returns whether the effect works on at least one connected device, or none is connected.
fn install(dll: Option<PathBuf>) -> Result<bool> {
    let dll = find_dll(dll)?;
    service::stop()?;

    let mut attacher = Attacher::new(WindowsRegistry);
    let installed_before = attacher.is_registered() || Path::new(SHM_DIR).exists();
    prepare_shared_state(&dll)?;
    import_v1_backup(&mut attacher)?;
    attacher.allow_uncertified_effects(installed_before)?;
    let dll = dll.to_string_lossy().into_owned();
    attacher.register(&dll)?;

    let started = service::unix_now();
    let report = Keeper::new(WindowsRegistry, WindowsAudio, dll).check(Mode::Now)?;
    for note in &report.notes {
        println!("{note}");
    }
    if report.blocked {
        remove(Attacher::new(WindowsRegistry))?;
        return Err("Windows refused to load the booster. Smart App Control or an antivirus \
                    program may be blocking it."
            .into());
    }
    let connected = || report.devices.iter().filter(|(endpoint, _)| endpoint.active);
    for (endpoint, state) in connected() {
        println!("{endpoint}: {state:?}");
    }

    service::status_after(&report, &HelperStatus::default(), started).save(&WindowsRegistry)?;
    if let Err(e) = service::install() {
        // Boosting works without it. Only the automatic repair does not.
        println!("The background helper could not be started: {}", explain(&*e));
    }
    let usable = |state: &DeviceState| {
        !matches!(state, DeviceState::Unsupported | DeviceState::Failed)
    };
    Ok(connected().next().is_none() || connected().any(|(_, s)| usable(s)))
}

fn uninstall() -> Result<bool> {
    if let Err(e) = service::remove() {
        // Devices must be put back all the same: the files they point to are about to go.
        println!("{}", explain(&*e));
    }
    if let Some(log) = log::path() {
        let _ = std::fs::remove_file(log);
    }
    let mut attacher = Attacher::new(WindowsRegistry);
    import_v1_backup(&mut attacher)?;
    let clean = remove(attacher)?;
    if clean {
        println!("Every playback device is back the way it was.");
    }
    Ok(clean)
}

/// Undoes everything. Returns false if a device could not be restored.
fn remove(mut attacher: Attacher<WindowsRegistry>) -> Result<bool> {
    let failed = attacher.detach_all();
    for (endpoint, error) in &failed {
        println!("{endpoint}: could not be restored: {error}");
    }
    attacher.restore_protected_audio()?;
    attacher.unregister()?;
    if failed.is_empty() {
        attacher.forget()?;
    }
    restart_audio_service()?;
    Ok(failed.is_empty())
}

fn test() -> Result<bool> {
    let mut all_work = true;
    for endpoint in Attacher::new(WindowsRegistry).endpoints() {
        if !endpoint.active {
            continue;
        }
        let result = probe(&render_device_id(&endpoint.id), Duration::ZERO);
        println!("{endpoint}: {result:?}");
        all_work &= result == Probe::Running;
    }
    Ok(all_work)
}

#[derive(Serialize)]
struct Device {
    id: String,
    name: String,
    connected: bool,
    combined_bluetooth: bool,
    legacy_driver: bool,
    attached: Vec<String>,
    first_choice: String,
    stage: u32,
    heartbeat: u64,
}

#[derive(Serialize)]
struct Status {
    dll: Option<String>,
    effects_allowed: bool,
    load_stage: u32,
    helper_running: bool,
    helper: HelperStatus,
    devices: Vec<Device>,
}

fn status() -> Result<()> {
    let attacher = Attacher::new(WindowsRegistry);
    let shm = ShmView::open(false);
    let devices = attacher.endpoints().into_iter().map(|e| {
        let output = shm
            .as_ref()
            .map(ShmView::state)
            .filter(|s| s.is_valid())
            .and_then(|s| s.output(OutputId::parse(&e.id)?));
        Device {
            name: e.to_string(),
            connected: e.active,
            combined_bluetooth: e.combined_bluetooth,
            legacy_driver: e.legacy_only,
            attached: e.attached.iter().map(|s| format!("{s:?}")).collect(),
            first_choice: format!("{:?}", attacher.attempts(&e)[0].slot),
            stage: output.map_or(0, |o| o.stage.load(Ordering::Relaxed)),
            heartbeat: output.map_or(0, |o| o.heartbeat.load(Ordering::Relaxed)),
            id: e.id,
        }
    });
    let status = Status {
        devices: devices.collect(),
        dll: attacher.dll_path(),
        effects_allowed: attacher.effects_allowed(),
        load_stage: load_stage(),
        helper_running: helper::is_running(),
        helper: HelperStatus::load(&WindowsRegistry),
    };
    println!("{}", serde_json::to_string_pretty(&status)?);
    Ok(())
}
