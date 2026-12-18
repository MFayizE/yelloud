//! The background service that keeps the booster working. It sleeps until something changes.

use crate::audio::{is_quiet, WindowsAudio};
use crate::crashes::{self, CrashWatch};
use crate::keeper::{Keeper, Mode, Report};
use crate::log::Log;
use crate::wait::{wait_any, Event, RegistryWatch};
use yelloud_endpoints::helper::{Activity, Command, HelperStatus, Stopped, SERVICE_NAME};
use yelloud_endpoints::{audio_service_runs, watched_keys, WindowsRegistry};
use std::ffi::OsString;
use std::io;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows_service::service::{
    Service, ServiceAccess, ServiceAction, ServiceActionType, ServiceControl, ServiceControlAccept,
    ServiceErrorControl, ServiceExitCode, ServiceFailureActions, ServiceFailureResetPeriod,
    ServiceInfo, ServiceStartType, ServiceState, ServiceStatus, ServiceType,
};
use windows_service::service_control_handler::{self, ServiceControlHandlerResult};
use windows_service::service_manager::{ServiceManager, ServiceManagerAccess};
use windows_service::{define_windows_service, service_dispatcher};
use windows_sys::Win32::Foundation::CloseHandle;
use windows_sys::Win32::System::Threading::{OpenProcess, TerminateProcess, PROCESS_TERMINATE};

/// Changes come in bursts. A device that just appeared is not complete until they stop.
const BURST_GAP: Duration = Duration::from_millis(500);
const LONGEST_BURST: Duration = Duration::from_secs(3);
/// Audio is restarted after this many seconds without any sound.
const QUIET_SECONDS: u32 = 10;
/// A fix that needs more restarts than this does not work, and should not keep cutting off sound.
const MAX_RESTARTS_PER_HOUR: usize = 3;

pub fn unix_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |t| t.as_secs())
}

/// What the app gets to see after a check that began at `started`.
pub fn status_after(report: &Report, before: &HelperStatus, started: u64) -> HelperStatus {
    HelperStatus {
        activity: if report.needs_restart() { Activity::WaitingForQuiet } else { Activity::Idle },
        stopped: report.blocked.then_some(Stopped::Blocked),
        // The start, so that a crash during the check counts as one that came after the change.
        last_change: if report.changed { started } else { before.last_change },
        devices: report.devices.iter().map(|(e, s)| (e.id.clone(), *s)).collect(),
    }
}

struct Signals {
    stop: Event,
    repair: Event,
    check: Event,
}

const REPAIR_COOLDOWN: Duration = Duration::from_secs(60);

struct Helper {
    keeper: Keeper<WindowsRegistry, WindowsAudio>,
    status: HelperStatus,
    saved: HelperStatus,
    log: Log,
    restarts: Vec<Instant>,
    last_repair: Option<Instant>,
}

impl Helper {
    fn new(dll: String, log: Log) -> Self {
        let status = HelperStatus::load(&WindowsRegistry);
        Self {
            keeper: Keeper::new(WindowsRegistry, WindowsAudio, dll),
            saved: status.clone(),
            status,
            log,
            restarts: Vec::new(),
            last_repair: None,
        }
    }

    fn save(&mut self) {
        if self.status != self.saved {
            if let Err(e) = self.status.save(&WindowsRegistry) {
                self.log.line(format!("could not save the status: {e}"));
            }
            self.saved = self.status.clone();
        }
    }

    fn perform(&mut self, mode: Mode) {
        if self.status.stopped.is_some() && mode != Mode::Now {
            return;
        }
        let started = unix_now();
        if mode >= Mode::Quiet {
            self.status.activity = Activity::Fixing;
            self.status.stopped = None;
            self.save();
        }
        match self.keeper.check(mode) {
            Ok(report) => {
                for note in &report.notes {
                    self.log.line(note);
                }
                self.status = status_after(&report, &self.status, started);
            }
            Err(e) => {
                self.log.line(format!("{mode:?} failed: {e}"));
                self.status.activity = Activity::Idle;
                self.status.last_change = started;
            }
        }
        self.save();
    }

    /// The safety brake: sound without a booster beats no sound.
    fn look_at_crashes(&mut self) {
        let since_change = Duration::from_secs(unix_now().saturating_sub(self.status.last_change));
        if self.status.stopped.is_some() || !crashes::too_often(since_change, crashes::count) {
            return;
        }
        self.log.line("the Windows audio engine keeps crashing, taking the booster out");
        if let Err(e) = self.keeper.stand_down() {
            self.log.line(format!("could not take it out everywhere: {e}"));
        }
        self.status = HelperStatus {
            stopped: Some(Stopped::Crashes),
            last_change: unix_now(),
            ..Default::default()
        };
        self.save();
    }

    fn may_restart(&mut self) -> bool {
        self.restarts.retain(|t| t.elapsed() < Duration::from_secs(3600));
        self.restarts.len() < MAX_RESTARTS_PER_HOUR
    }

    /// Returns when the service is asked to stop.
    fn run(&mut self, signals: &Signals) -> io::Result<()> {
        let mut watches = watched_keys()
            .iter()
            .map(|(path, below)| RegistryWatch::new(path, *below))
            .collect::<io::Result<Vec<_>>>()?;
        let crash_watch = CrashWatch::new()?;

        let give_up = Instant::now() + Duration::from_secs(120);
        while !audio_service_runs() && Instant::now() < give_up {
            if wait_any(&[&signals.stop], Some(Duration::from_secs(1)))?.is_some() {
                return Ok(());
            }
        }
        self.look_at_crashes();

        let mut next = Some(Mode::Verify);
        let mut quiet_seconds = 0;
        loop {
            if let Some(mode) = next.take() {
                self.perform(mode);
                // A key that was missing exists again now.
                watches.iter_mut().filter(|w| !w.is_armed()).for_each(RegistryWatch::arm);
            }

            let waiting = self.status.activity == Activity::WaitingForQuiet && self.may_restart();
            let mut events = vec![&signals.stop, &signals.repair, &signals.check, &crash_watch.happened];
            let first_watch = events.len();
            events.extend(watches.iter().map(|w| &w.changed));
            match wait_any(&events, waiting.then_some(Duration::from_secs(1)))? {
                Some(0) => return Ok(()),
                Some(1) => {
                    signals.repair.reset();
                    let cooled_down =
                        self.last_repair.is_none_or(|t| t.elapsed() >= REPAIR_COOLDOWN);
                    if cooled_down && self.may_restart() {
                        self.last_repair = Some(Instant::now());
                        self.restarts.push(Instant::now());
                        next = Some(Mode::Now);
                    } else {
                        self.log.line("ignoring rapid repair request (rate limited)");
                    }
                }
                Some(2) => {
                    signals.check.reset();
                    next = Some(Mode::Verify);
                }
                Some(3) => {
                    crash_watch.acknowledge();
                    self.look_at_crashes();
                }
                Some(n) => {
                    debug_assert!(n >= first_watch);
                    if wait_out_burst(signals, &mut watches)? {
                        return Ok(());
                    }
                    next = Some(Mode::Changed);
                }
                None => {
                    quiet_seconds = if is_quiet() { quiet_seconds + 1 } else { 0 };
                    if quiet_seconds >= QUIET_SECONDS {
                        quiet_seconds = 0;
                        self.restarts.push(Instant::now());
                        next = Some(Mode::Quiet);
                    }
                }
            }
        }
    }
}

/// Waits until a burst of changes is over, with every watch ready for the next one. Returns true
/// when the service is asked to stop.
fn wait_out_burst(signals: &Signals, watches: &mut [RegistryWatch]) -> io::Result<bool> {
    let end = Instant::now() + LONGEST_BURST;
    loop {
        watches.iter_mut().filter(|w| w.has_changed()).for_each(RegistryWatch::arm);
        let mut events = vec![&signals.stop];
        events.extend(watches.iter().map(|w| &w.changed));
        match wait_any(&events, Some(BURST_GAP))? {
            Some(0) => return Ok(true),
            Some(_) if Instant::now() < end => {}
            _ => return Ok(false),
        }
    }
}

define_windows_service!(ffi_service_main, service_main);

/// Hands the process over to Windows. Fails when it was not started as a service.
pub fn run() -> windows_service::Result<()> {
    service_dispatcher::start(SERVICE_NAME, ffi_service_main)
}

fn service_main(_: Vec<OsString>) {
    if let Err(e) = serve() {
        Log::open().line(format!("the helper stopped: {}", crate::explain(&*e)));
    }
}

fn serve() -> Result<(), Box<dyn std::error::Error>> {
    let signals = Arc::new(Signals {
        stop: Event::new()?,
        repair: Event::new()?,
        check: Event::new()?,
    });
    let remote = Arc::clone(&signals);
    let windows = service_control_handler::register(SERVICE_NAME, move |control| {
        match control {
            ServiceControl::Stop | ServiceControl::Shutdown => remote.stop.set(),
            ServiceControl::UserEvent(c) if c == Command::Repair.code() => remote.repair.set(),
            ServiceControl::UserEvent(c) if c == Command::Check.code() => remote.check.set(),
            ServiceControl::Interrogate => {}
            _ => return ServiceControlHandlerResult::NotImplemented,
        }
        ServiceControlHandlerResult::NoError
    })?;
    let report = |state, exit_code| {
        windows.set_service_status(ServiceStatus {
            service_type: ServiceType::OWN_PROCESS,
            current_state: state,
            controls_accepted: ServiceControlAccept::STOP | ServiceControlAccept::SHUTDOWN,
            exit_code,
            checkpoint: 0,
            wait_hint: Duration::ZERO,
            process_id: None,
        })
    };

    report(ServiceState::Running, ServiceExitCode::Win32(0))?;
    let result = crate::find_dll(None).and_then(|dll| {
        let mut helper = Helper::new(dll.to_string_lossy().into_owned(), Log::open());
        Ok(helper.run(&signals)?)
    });
    // Windows starts the helper again after any service-specific code, even 0. So use one only if
    // it stopped by mistake, not because it was told to.
    let code = match &result {
        Ok(()) => ServiceExitCode::Win32(0),
        Err(_) => ServiceExitCode::ServiceSpecific(1),
    };
    report(ServiceState::Stopped, code)?;
    result
}

/// Registers the service, or updates it, and starts it.
pub fn install() -> Result<(), Box<dyn std::error::Error>> {
    let info = ServiceInfo {
        name: SERVICE_NAME.into(),
        display_name: "Yelloud Helper".into(),
        service_type: ServiceType::OWN_PROCESS,
        start_type: ServiceStartType::AutoStart,
        error_control: ServiceErrorControl::Normal,
        executable_path: std::env::current_exe()?,
        launch_arguments: vec!["service".into()],
        dependencies: vec![],
        account_name: None,
        account_password: None,
    };
    let manager = ServiceManager::local_computer(
        None::<&str>,
        ServiceManagerAccess::CONNECT | ServiceManagerAccess::CREATE_SERVICE,
    )?;
    let access = ServiceAccess::CHANGE_CONFIG | ServiceAccess::START;
    let service = match manager.open_service(SERVICE_NAME, access) {
        Ok(service) => {
            service.change_config(&info)?;
            service
        }
        Err(_) => manager.create_service(&info, access)?,
    };
    service.set_description(
        "Keeps Yelloud working after driver and Windows updates, and sets up new \
         playback devices.",
    )?;
    let restart_after = |seconds| ServiceAction {
        action_type: ServiceActionType::Restart,
        delay: Duration::from_secs(seconds),
    };
    service.update_failure_actions(ServiceFailureActions {
        reset_period: ServiceFailureResetPeriod::After(Duration::from_secs(24 * 3600)),
        reboot_msg: None,
        command: None,
        actions: Some(vec![restart_after(5), restart_after(60), restart_after(600)]),
    })?;
    service.set_failure_actions_on_non_crash_failures(true)?;
    service.start::<&str>(&[])?;
    Ok(())
}

/// How long the helper gets to finish what it is doing.
const TIME_TO_STOP: Duration = Duration::from_secs(40);

fn end_process(id: u32) {
    unsafe {
        let process = OpenProcess(PROCESS_TERMINATE, 0, id);
        if !process.is_null() {
            TerminateProcess(process, 1);
            CloseHandle(process);
        }
    }
}

/// Stops the service and waits for it, so that nobody else changes audio settings. A helper that
/// hangs is ended: it records every change before making it, so nothing is lost.
fn stop_and_wait(service: &Service) -> Result<(), Box<dyn std::error::Error>> {
    // Fails when it is not running, which is just as good.
    let _ = service.stop();
    let begin = Instant::now();
    let mut ended = false;
    loop {
        let status = service.query_status()?;
        if status.current_state == ServiceState::Stopped {
            return Ok(());
        }
        if begin.elapsed() > TIME_TO_STOP && !ended {
            status.process_id.into_iter().for_each(end_process);
            ended = true;
        }
        if begin.elapsed() > TIME_TO_STOP + Duration::from_secs(10) {
            return Err("the background helper does not stop".into());
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// Does nothing if there is no such service.
pub fn stop() -> Result<(), Box<dyn std::error::Error>> {
    let manager = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)?;
    let access = ServiceAccess::STOP | ServiceAccess::QUERY_STATUS;
    match manager.open_service(SERVICE_NAME, access) {
        Ok(service) => stop_and_wait(&service),
        Err(_) => Ok(()),
    }
}

/// Does nothing if there is no such service.
pub fn remove() -> Result<(), Box<dyn std::error::Error>> {
    let manager = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)?;
    let access = ServiceAccess::STOP | ServiceAccess::QUERY_STATUS | ServiceAccess::DELETE;
    match manager.open_service(SERVICE_NAME, access) {
        Ok(service) => {
            // Deleted first, so that Windows does not start it again if it has to be ended.
            service.delete()?;
            stop_and_wait(&service)
        }
        Err(_) => Ok(()),
    }
}
