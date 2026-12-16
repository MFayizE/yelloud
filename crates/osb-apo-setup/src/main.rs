//! Installs, checks and removes the system-wide effect.
//!
//! - `install`: registers the APO, attaches it to every playback device, restarts audio and then
//!   proves on each connected device that Windows really runs it, trying other ways if not.
//! - `uninstall`: puts every device back the way it was.
//! - `test`: silently checks the connected devices. Changes nothing and needs no rights.
//! - `status`: prints the current state as JSON.

use clap::{Parser, Subcommand};
use osb_endpoints::{restart_audio_service, Attacher, Attempt, Endpoint, WindowsRegistry};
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
/// Time devices get to reappear after the audio service restarted.
const PATIENCE: Duration = Duration::from_secs(8);

type Result<T> = std::result::Result<T, Box<dyn Error>>;

#[derive(Parser)]
#[command(name = "osb-apo-setup", about = "Open Sound Booster system effect installer")]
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
}

fn main() -> ExitCode {
    let result = match Cli::parse().cmd {
        Cmd::Install { dll_path } => install(dll_path),
        Cmd::Uninstall => uninstall(),
        Cmd::Test => test(),
        Cmd::Status => status().map(|()| true),
    };
    match result {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(2),
        Err(e) => {
            eprintln!("osb-apo-setup: {e}");
            ExitCode::FAILURE
        }
    }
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
    std::fs::create_dir_all(SHM_DIR)?;
    // LOCAL SERVICE, Users, all app packages
    let dir = Path::new(SHM_DIR);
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

/// A connected device on its way to a verdict.
struct Candidate {
    endpoint: Endpoint,
    attempts: Vec<Attempt>,
    current: usize,
    verdict: Option<Verdict>,
}

enum Verdict {
    Works,
    Untested(String),
    Unsupported,
}

fn load_stage() -> u32 {
    ShmView::open(false)
        .filter(|v| v.state().is_valid())
        .map_or(0, |v| v.state().apo_stage.load(Ordering::Relaxed))
}

fn restart_audio() -> Result<()> {
    if let Some(view) = ShmView::open(false) {
        view.state().apo_stage.store(0, Ordering::Relaxed);
    }
    Ok(restart_audio_service()?)
}

/// Returns whether the effect works on at least one connected device, or none is connected.
fn install(dll: Option<PathBuf>) -> Result<bool> {
    let dll = find_dll(dll)?;
    let mut attacher = Attacher::new(WindowsRegistry);
    let installed_before = attacher.is_registered() || Path::new(SHM_DIR).exists();

    prepare_shared_state(&dll)?;
    import_v1_backup(&mut attacher)?;
    attacher.allow_uncertified_effects(installed_before)?;
    attacher.register(&dll.to_string_lossy())?;

    let mut candidates = Vec::new();
    for endpoint in attacher.endpoints() {
        let attempts = attacher.attempts(&endpoint);
        match attacher.attach(&endpoint.id, attempts[0]) {
            Err(e) => println!("{endpoint}: could not be set up: {e}"),
            Ok(_) if endpoint.active => candidates.push(Candidate {
                endpoint,
                attempts,
                current: 0,
                verdict: None,
            }),
            Ok(_) => {}
        }
    }

    loop {
        restart_audio()?;
        let mut changed = false;
        for c in candidates.iter_mut().filter(|c| c.verdict.is_none()) {
            match probe(&render_device_id(&c.endpoint.id), PATIENCE) {
                Probe::Running => {
                    attacher.remember_working(&c.endpoint.id, c.attempts[c.current])?;
                    c.verdict = Some(Verdict::Works);
                }
                Probe::CouldNotPlay(why) => c.verdict = Some(Verdict::Untested(why)),
                Probe::NotRunning => {
                    c.current += 1;
                    changed = true;
                    match c.attempts.get(c.current) {
                        Some(next) => {
                            attacher.attach(&c.endpoint.id, *next)?;
                        }
                        None => {
                            attacher.detach(&c.endpoint.id)?;
                            c.verdict = Some(Verdict::Unsupported);
                        }
                    }
                }
            }
        }
        // Not one device got as far as loading the DLL. Other slots will not change that, and
        // leaving entries Windows cannot load could also take down the manufacturer's effects.
        if changed && load_stage() == 0 {
            remove(attacher)?;
            return Err("Windows refused to load the booster. Smart App Control or an antivirus \
                        program may be blocking it."
                .into());
        }
        if !changed {
            break;
        }
    }

    for c in &candidates {
        match &c.verdict {
            Some(Verdict::Works) => println!("{}: working", c.endpoint),
            Some(Verdict::Untested(why)) => println!("{}: set up, not tested: {why}", c.endpoint),
            _ => println!("{}: cannot be boosted, left unchanged", c.endpoint),
        }
    }
    let usable = |c: &Candidate| !matches!(c.verdict, Some(Verdict::Unsupported));
    Ok(candidates.is_empty() || candidates.iter().any(usable))
}

fn uninstall() -> Result<bool> {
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
    };
    println!("{}", serde_json::to_string_pretty(&status)?);
    Ok(())
}
