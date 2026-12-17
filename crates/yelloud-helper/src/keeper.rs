//! Keeps the booster attached and working: finds what is wrong, fixes it, and proves the result.

use yelloud_endpoints::helper::DeviceState;
use yelloud_endpoints::{Attacher, Attempt, Change, Condition, Endpoint, Registry, Result};
use yelloud_engine::selftest::Probe;
use std::collections::HashMap;
use std::io;
use std::time::{Duration, Instant};

/// How long devices get to come back after audio was restarted.
const AFTER_RESTART: Duration = Duration::from_secs(8);
/// How long a device that is already there gets to accept a stream.
const CONNECTED: Duration = Duration::from_secs(3);
/// A result of playing something is not questioned for this long. Playing makes Windows write to
/// the registry, which would start the next test right away.
const RECHECK: Duration = Duration::from_secs(60);
/// Reattaching more often than this means that another program wants the same place.
const MAX_REPAIRS_PER_HOUR: usize = 3;

/// What the keeper needs from the sound system.
pub trait Audio {
    /// Plays something inaudible on a device and reports whether it went through the booster.
    fn probe(&self, endpoint: &str, patience: Duration) -> Probe;
    fn restart(&self) -> io::Result<()>;
    /// Whether Windows loaded our DLL at all since the last restart.
    fn loaded(&self) -> bool;
}

/// How far a check may go. Each step includes the ones before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Mode {
    /// Something in the configuration changed. Fix it, and test only what was never seen working.
    Changed,
    /// Test every connected device.
    Verify,
    /// Nothing is playing, so audio may be restarted.
    Quiet,
    /// The user is waiting. Restart audio right away, and retry devices that were given up on.
    Now,
}

#[derive(Debug, Default)]
pub struct Report {
    pub devices: Vec<(Endpoint, DeviceState)>,
    /// What was done, for the log.
    pub notes: Vec<String>,
    /// Audio settings were changed or audio was restarted.
    pub changed: bool,
    /// Windows did not load the booster on any device. Everything is back the way it was.
    pub blocked: bool,
}

impl Report {
    pub fn needs_restart(&self) -> bool {
        self.devices.iter().any(|(_, s)| *s == DeviceState::NeedsRestart)
    }
}

/// A connected device whose state has to be found out by playing something.
struct Candidate {
    endpoint: Endpoint,
    attempts: Vec<Attempt>,
    current: usize,
}

enum Step {
    Known(DeviceState),
    Test(Candidate),
}

pub struct Keeper<R, A> {
    reg: R,
    audio: A,
    dll: String,
    repairs: HashMap<String, Vec<Instant>>,
    /// Results that are not settled by the configuration alone, and when they were found.
    findings: HashMap<String, (Instant, DeviceState)>,
}

impl<R: Registry + Clone, A: Audio> Keeper<R, A> {
    pub fn new(reg: R, audio: A, dll: String) -> Self {
        Self {
            reg,
            audio,
            dll,
            repairs: HashMap::new(),
            findings: HashMap::new(),
        }
    }

    pub fn check(&mut self, mut mode: Mode) -> Result<Report> {
        let mut attacher = Attacher::new(self.reg.clone());
        let mut report = Report::default();

        if !attacher.is_ready(&self.dll) && (mode == Mode::Now || self.may_repair("registration")) {
            attacher.allow_uncertified_effects()?;
            attacher.register(&self.dll)?;
            report.notes.push("registered the booster again".into());
            report.changed = true;
            mode = mode.max(Mode::Verify);
        }
        if mode == Mode::Now {
            attacher.forget_failures()?;
            self.repairs.clear();
            self.findings.clear();
        }

        let mut open = Vec::new();
        for endpoint in attacher.endpoints() {
            match self.prepare(&mut attacher, &endpoint, mode, &mut report) {
                Step::Known(state) => report.devices.push((endpoint, state)),
                Step::Test(candidate) => open.push(candidate),
            }
        }

        if mode != Mode::Now {
            // Often the change is picked up without a restart, so ask before interrupting anyone.
            let candidates = std::mem::take(&mut open);
            for c in candidates {
                match self.audio.probe(&c.endpoint.id, CONNECTED) {
                    Probe::NotRunning if mode == Mode::Quiet => open.push(c),
                    Probe::NotRunning => {
                        let state = self.note(&c.endpoint.id, DeviceState::NeedsRestart);
                        report.devices.push((c.endpoint, state));
                    }
                    other => self.settle(&mut attacher, c, other, &mut report)?,
                }
            }
        }
        if mode == Mode::Now || !open.is_empty() {
            self.restart_and_test(&mut attacher, open, &mut report)?;
        }
        Ok(report)
    }

    /// Makes sure the configuration of one device is right.
    fn prepare(
        &mut self,
        attacher: &mut Attacher<R>,
        endpoint: &Endpoint,
        mode: Mode,
        report: &mut Report,
    ) -> Step {
        let id = &endpoint.id;
        if !endpoint.active {
            self.findings.remove(id);
        }
        let attempts = attacher.attempts(endpoint);
        let mut current = 0;
        let mut was_proven = false;
        let condition = attacher.condition(endpoint);
        match condition {
            Condition::Unsupported => return Step::Known(DeviceState::Unsupported),
            Condition::SwitchedOff if mode != Mode::Now => {
                return Step::Known(DeviceState::SwitchedOff);
            }
            Condition::Attached { attempt, proven } if mode != Mode::Now => {
                current = attempts.iter().position(|a| *a == attempt).unwrap_or(0);
                was_proven = proven;
            }
            _ => {
                if mode != Mode::Now {
                    let settled = self.recent(id).filter(|s| {
                        mode == Mode::Changed
                            && matches!(s, DeviceState::Works | DeviceState::Contested)
                    });
                    if let Some(state) = settled {
                        return Step::Known(state);
                    }
                    // Attaching next to a manager that already runs us would boost twice. Without
                    // one, sound going through us means nothing: Windows keeps using the settings
                    // it read when audio started, long after they are gone.
                    if condition == (Condition::Missing { taken_over: true })
                        && endpoint.active
                        && self.audio.probe(id, CONNECTED) == Probe::Running
                    {
                        return Step::Known(self.note(id, DeviceState::Works));
                    }
                    if !self.may_repair(id) {
                        return Step::Known(self.note(id, DeviceState::Contested));
                    }
                }
                self.findings.remove(id);
                match attacher.attach(id, attempts[0]) {
                    Err(e) => {
                        report.notes.push(format!("{endpoint}: {e}"));
                        return Step::Known(DeviceState::Failed);
                    }
                    Ok(Change::Attached) => {
                        report.notes.push(format!("{endpoint}: attached"));
                        report.changed = true;
                    }
                    Ok(Change::None) => {}
                }
            }
        }

        if !endpoint.active {
            return Step::Known(if was_proven { DeviceState::Works } else { DeviceState::Prepared });
        }
        if mode == Mode::Changed {
            if let Some(state) = self.recent(id) {
                return Step::Known(state);
            }
            if was_proven && !self.findings.contains_key(id) {
                return Step::Known(DeviceState::Works);
            }
        }
        Step::Test(Candidate {
            endpoint: endpoint.clone(),
            attempts,
            current,
        })
    }

    /// Restarts audio until every candidate either works or has run out of ways to attach.
    fn restart_and_test(
        &mut self,
        attacher: &mut Attacher<R>,
        mut open: Vec<Candidate>,
        report: &mut Report,
    ) -> Result<()> {
        loop {
            report.changed = true;
            report.notes.push("restarted audio".into());
            self.audio.restart()?;

            let mut again = Vec::new();
            let mut gave_up = false;
            for mut c in open {
                let result = self.audio.probe(&c.endpoint.id, AFTER_RESTART);
                if result != Probe::NotRunning {
                    self.settle(attacher, c, result, report)?;
                    continue;
                }
                c.current += 1;
                match c.attempts.get(c.current) {
                    Some(next) => {
                        report.notes.push(format!("{}: trying {next:?}", c.endpoint));
                        attacher.attach(&c.endpoint.id, *next)?;
                        again.push(c);
                    }
                    None => {
                        report.notes.push(format!("{}: nothing works, put back", c.endpoint));
                        attacher.give_up(&c.endpoint.id)?;
                        report.devices.push((c.endpoint, DeviceState::Unsupported));
                        gave_up = true;
                    }
                }
            }
            // Not one device got as far as loading the DLL. Other slots will not change that, and
            // leaving entries Windows cannot load could also take down the maker's own effects.
            if (gave_up || !again.is_empty()) && !self.audio.loaded() {
                report.notes.push("Windows does not load the booster".into());
                report.blocked = true;
                return self.stand_down();
            }
            if !gave_up && again.is_empty() {
                return Ok(());
            }
            open = again;
        }
    }

    /// Records a test that says something definite about the device, or that could not be done.
    fn settle(
        &mut self,
        attacher: &mut Attacher<R>,
        c: Candidate,
        result: Probe,
        report: &mut Report,
    ) -> Result<()> {
        if let Probe::CouldNotPlay(why) = result {
            report.notes.push(format!("{}: could not be tested: {why}", c.endpoint));
            let state = self.note(&c.endpoint.id, DeviceState::Untested);
            report.devices.push((c.endpoint, state));
            return Ok(());
        }
        self.findings.remove(&c.endpoint.id);
        attacher.remember_working(&c.endpoint.id, c.attempts[c.current])?;
        report.devices.push((c.endpoint, DeviceState::Works));
        Ok(())
    }

    fn note(&mut self, id: &str, state: DeviceState) -> DeviceState {
        self.findings.insert(id.to_string(), (Instant::now(), state));
        state
    }

    fn recent(&self, id: &str) -> Option<DeviceState> {
        let (when, state) = self.findings.get(id)?;
        (when.elapsed() < RECHECK).then_some(*state)
    }

    fn may_repair(&mut self, id: &str) -> bool {
        let recent = self.repairs.entry(id.to_string()).or_default();
        recent.retain(|t| t.elapsed() < Duration::from_secs(3600));
        let allowed = recent.len() < MAX_REPAIRS_PER_HOUR;
        if allowed {
            recent.push(Instant::now());
        }
        allowed
    }

    /// Takes the booster out of every device.
    pub fn stand_down(&mut self) -> Result<()> {
        let failed = Attacher::new(self.reg.clone()).detach_all();
        self.audio.restart()?;
        failed.into_iter().next().map_or(Ok(()), |(_, error)| Err(error))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use yelloud_endpoints::fake::Fake;
    use yelloud_endpoints::{Slot, Value, APO_CLSID};
    use std::cell::{Cell, RefCell};
    use std::collections::HashSet;
    use std::rc::Rc;

    const A: &str = "{11111111-1111-1111-1111-111111111111}";
    const B: &str = "{22222222-2222-2222-2222-222222222222}";
    const VENDOR: &str = "{BABAE75F-A7AA-4A13-B1F7-BB2716FD003E}";
    const DLL: &str = r"C:\App\yelloud_apo.dll";

    /// Windows audio that reads effect settings only when it restarts, like the real one may.
    #[derive(Clone)]
    struct FakeAudio {
        reg: Fake,
        /// Slot Windows runs effects from, for each device.
        honours: Rc<RefCell<HashMap<String, Slot>>>,
        running: Rc<RefCell<HashSet<String>>>,
        restarts: Rc<Cell<u32>>,
        probes: Rc<Cell<u32>>,
        blocked: Rc<Cell<bool>>,
        busy: Rc<RefCell<HashSet<String>>>,
    }

    impl FakeAudio {
        fn new(reg: &Fake) -> Self {
            Self {
                reg: reg.clone(),
                honours: Rc::default(),
                running: Rc::default(),
                restarts: Rc::default(),
                probes: Rc::default(),
                blocked: Rc::default(),
                busy: Rc::default(),
            }
        }
        fn load(&self) {
            let honours = self.honours.borrow();
            *self.running.borrow_mut() = Attacher::new(self.reg.clone())
                .endpoints()
                .into_iter()
                .filter(|e| !self.blocked.get() && e.attached == honours.get(&e.id).copied().into_iter().collect::<Vec<_>>())
                .filter(|e| !e.attached.is_empty())
                .map(|e| e.id)
                .collect();
        }
    }

    impl Audio for FakeAudio {
        fn probe(&self, endpoint: &str, _: Duration) -> Probe {
            self.probes.set(self.probes.get() + 1);
            if self.busy.borrow().contains(endpoint) {
                Probe::CouldNotPlay("in use".into())
            } else if self.running.borrow().contains(endpoint) {
                Probe::Running
            } else {
                Probe::NotRunning
            }
        }
        fn restart(&self) -> io::Result<()> {
            self.restarts.set(self.restarts.get() + 1);
            self.load();
            Ok(())
        }
        fn loaded(&self) -> bool {
            !self.blocked.get()
        }
    }

    struct Pc {
        reg: Fake,
        audio: FakeAudio,
        keeper: Keeper<Fake, FakeAudio>,
    }

    fn vendor() -> [(u32, Value); 1] {
        [(7, Value::Str(VENDOR.into()))]
    }

    /// Settings left behind by another effect manager.
    fn manager() -> [(u32, Value); 1] {
        [(7, Value::Str("{EC1CC9CE-FAED-4822-828A-82A81A6F018F}".into()))]
    }

    /// A PC with two connected devices and the booster installed and working.
    fn installed() -> Pc {
        let reg = Fake::pc("26100");
        reg.add_device(A, false, Some(&vendor()));
        reg.add_device(B, false, None);
        let audio = FakeAudio::new(&reg);
        for id in [A, B] {
            audio.honours.borrow_mut().insert(id.into(), Slot::Endpoint);
        }
        let mut keeper = Keeper::new(reg.clone(), audio.clone(), DLL.into());
        let report = keeper.check(Mode::Now).unwrap();
        assert_eq!(states(&report), [DeviceState::Works; 2]);
        audio.restarts.set(0);
        audio.probes.set(0);
        Pc { reg, audio, keeper }
    }

    fn states(report: &Report) -> Vec<DeviceState> {
        let mut all: Vec<_> = report.devices.iter().map(|(e, s)| (e.id.clone(), *s)).collect();
        all.sort_by(|a, b| a.0.cmp(&b.0));
        all.into_iter().map(|(_, s)| s).collect()
    }

    fn slots(reg: &Fake, id: &str) -> Vec<Slot> {
        let all = Attacher::new(reg.clone()).endpoints();
        all.into_iter().find(|e| e.id == id).unwrap().attached
    }

    #[test]
    fn nothing_to_do_means_nothing_done() {
        let mut pc = installed();
        let report = pc.keeper.check(Mode::Changed).unwrap();
        assert_eq!(states(&report), [DeviceState::Works; 2]);
        assert!(!report.changed && report.notes.is_empty());
        assert_eq!((pc.audio.restarts.get(), pc.audio.probes.get()), (0, 0));
    }

    #[test]
    fn a_driver_update_is_repaired_once_nothing_plays() {
        let mut pc = installed();
        pc.reg.add_device(A, false, Some(&vendor()));
        pc.audio.load();

        let report = pc.keeper.check(Mode::Changed).unwrap();
        assert_eq!(slots(&pc.reg, A), [Slot::Endpoint]);
        assert_eq!(states(&report), [DeviceState::NeedsRestart, DeviceState::Works]);
        assert!(report.needs_restart());
        assert_eq!(pc.audio.restarts.get(), 0, "sound must not be interrupted");

        let report = pc.keeper.check(Mode::Quiet).unwrap();
        assert_eq!(states(&report), [DeviceState::Works; 2]);
        assert_eq!(pc.audio.restarts.get(), 1);
    }

    /// Seen on Windows 11: streams opened after the settings are gone still run us, because
    /// Windows remembers them until audio restarts.
    #[test]
    fn a_wiped_device_is_repaired_even_while_sound_still_goes_through() {
        let mut pc = installed();
        for effects in [Some(vendor()), None] {
            pc.reg.add_device(A, false, effects.as_ref().map(|e| &e[..]));
            let report = pc.keeper.check(Mode::Changed).unwrap();
            assert_eq!(slots(&pc.reg, A), [Slot::Endpoint]);
            assert_eq!(states(&report), [DeviceState::Works; 2]);
        }
        assert_eq!(pc.audio.restarts.get(), 0, "nothing was broken yet, so nothing to interrupt");
    }

    #[test]
    fn a_change_windows_picks_up_by_itself_needs_no_restart() {
        let mut pc = installed();
        pc.reg.add_device(A, false, Some(&vendor()));
        pc.audio.load();
        pc.keeper.check(Mode::Changed).unwrap();
        pc.audio.load();
        let report = pc.keeper.check(Mode::Quiet).unwrap();
        assert_eq!(states(&report), [DeviceState::Works; 2]);
        assert_eq!(pc.audio.restarts.get(), 0);
    }

    #[test]
    fn a_failed_check_is_not_repeated_by_its_own_side_effects() {
        let mut pc = installed();
        pc.reg.add_device(A, false, Some(&vendor()));
        pc.audio.load();
        pc.keeper.check(Mode::Changed).unwrap();
        let probes = pc.audio.probes.get();
        let report = pc.keeper.check(Mode::Changed).unwrap();
        assert_eq!(pc.audio.probes.get(), probes);
        assert!(report.needs_restart(), "still has to be finished");
    }

    #[test]
    fn a_device_that_stopped_working_is_not_forgotten() {
        let mut pc = installed();
        pc.audio.running.borrow_mut().remove(A);
        assert!(pc.keeper.check(Mode::Verify).unwrap().needs_restart());
        assert!(pc.keeper.check(Mode::Changed).unwrap().needs_restart());
    }

    #[test]
    fn a_double_attachment_is_reduced_to_one() {
        let mut pc = installed();
        let key = format!(r"{}\{B}\FxProperties", yelloud_endpoints::RENDER_ROOT);
        let mode_slot = "{d04e05a6-594b-4fb6-a80d-01af5eed7d1d},6";
        pc.reg.set(&key, mode_slot, &Value::Str(APO_CLSID.into())).unwrap();
        assert_eq!(slots(&pc.reg, B).len(), 2);
        pc.keeper.check(Mode::Changed).unwrap();
        assert_eq!(slots(&pc.reg, B), [Slot::Endpoint]);
    }

    #[test]
    fn settled_results_do_not_start_the_next_test() {
        for running in [true, false] {
            let mut pc = installed();
            for _ in 0..MAX_REPAIRS_PER_HOUR {
                assert!(pc.keeper.may_repair(A));
            }
            pc.reg.add_device(A, false, Some(&manager()));
            if !running {
                pc.audio.load();
            }
            let first = states(&pc.keeper.check(Mode::Changed).unwrap());
            let probes = pc.audio.probes.get();
            assert_eq!(states(&pc.keeper.check(Mode::Changed).unwrap()), first);
            assert_eq!(pc.audio.probes.get(), probes, "running: {running}");
        }
    }

    #[test]
    fn a_new_device_is_attached_before_it_is_played_to() {
        let mut pc = installed();
        let new = "{33333333-3333-3333-3333-333333333333}";
        pc.reg.add_device(new, false, None);
        pc.audio.honours.borrow_mut().insert(new.into(), Slot::Endpoint);
        let report = pc.keeper.check(Mode::Changed).unwrap();
        assert_eq!(slots(&pc.reg, new), [Slot::Endpoint]);
        assert_eq!(pc.audio.probes.get(), 1, "one check, after attaching");
        assert_eq!(states(&report)[2], DeviceState::NeedsRestart);
    }

    #[test]
    fn a_device_prepared_while_away_is_tested_when_it_connects() {
        let mut pc = installed();
        let headset = "{33333333-3333-3333-3333-333333333333}";
        pc.reg.add_device(headset, true, None);
        pc.reg.connect(headset, false);
        pc.audio.honours.borrow_mut().insert(headset.into(), Slot::Mode);
        let report = pc.keeper.check(Mode::Changed).unwrap();
        assert_eq!(states(&report)[2], DeviceState::Prepared);
        assert_eq!(pc.audio.probes.get(), 0);

        pc.reg.connect(headset, true);
        pc.audio.load();
        let report = pc.keeper.check(Mode::Changed).unwrap();
        assert_eq!(states(&report)[2], DeviceState::Works);
        assert_eq!(slots(&pc.reg, headset), [Slot::Mode]);
        assert_eq!(pc.audio.restarts.get(), 0);
    }

    #[test]
    fn the_next_slot_is_tried_when_one_does_not_work() {
        let mut pc = installed();
        pc.audio.honours.borrow_mut().insert(B.into(), Slot::Mode);
        pc.audio.load();
        let report = pc.keeper.check(Mode::Quiet).unwrap();
        assert_eq!(states(&report), [DeviceState::Works; 2]);
        assert_eq!(slots(&pc.reg, B), [Slot::Mode]);
    }

    #[test]
    fn a_hopeless_device_is_put_back_and_left_alone() {
        let mut pc = installed();
        pc.audio.honours.borrow_mut().remove(A);
        pc.audio.load();
        let report = pc.keeper.check(Mode::Quiet).unwrap();
        assert_eq!(states(&report), [DeviceState::Unsupported, DeviceState::Works]);
        assert!(slots(&pc.reg, A).is_empty());

        let restarts = pc.audio.restarts.get();
        for mode in [Mode::Changed, Mode::Verify, Mode::Quiet] {
            let report = pc.keeper.check(mode).unwrap();
            assert_eq!(states(&report)[0], DeviceState::Unsupported);
        }
        assert_eq!(pc.audio.restarts.get(), restarts);

        // A driver update brings other effect settings, so it deserves another try.
        pc.audio.honours.borrow_mut().insert(A.into(), Slot::Endpoint);
        pc.reg.add_device(A, false, None);
        pc.keeper.check(Mode::Changed).unwrap();
        let report = pc.keeper.check(Mode::Quiet).unwrap();
        assert_eq!(states(&report), [DeviceState::Works; 2]);
    }

    #[test]
    fn effects_turned_off_by_the_user_stay_off_until_asked() {
        let mut pc = installed();
        pc.reg.switch_effects_off(A);
        for mode in [Mode::Changed, Mode::Verify, Mode::Quiet] {
            let report = pc.keeper.check(mode).unwrap();
            assert_eq!(states(&report), [DeviceState::SwitchedOff, DeviceState::Works]);
            assert!(!report.changed);
        }
        let report = pc.keeper.check(Mode::Now).unwrap();
        assert_eq!(states(&report), [DeviceState::Works; 2]);
    }

    #[test]
    fn another_program_is_not_fought_forever() {
        let mut pc = installed();
        for round in 0..6 {
            pc.reg.add_device(A, false, Some(&vendor()));
            pc.audio.load();
            let report = pc.keeper.check(Mode::Changed).unwrap();
            let expected = if round < MAX_REPAIRS_PER_HOUR {
                DeviceState::NeedsRestart
            } else {
                DeviceState::Contested
            };
            assert_eq!(states(&report)[0], expected, "round {round}");
        }
        let report = pc.keeper.check(Mode::Now).unwrap();
        assert_eq!(states(&report), [DeviceState::Works; 2], "asking resets the count");
    }

    #[test]
    fn running_inside_another_effect_manager_is_not_doubled() {
        let mut pc = installed();
        // It put itself in our place, and runs us from there: the probe still finds us.
        pc.reg.add_device(A, false, Some(&manager()));
        let report = pc.keeper.check(Mode::Changed).unwrap();
        assert_eq!(states(&report), [DeviceState::Works; 2]);
        assert!(slots(&pc.reg, A).is_empty());
    }

    #[test]
    fn missing_registration_is_restored() {
        let mut pc = installed();
        Attacher::new(pc.reg.clone()).unregister().unwrap();
        pc.audio.running.borrow_mut().clear();
        let report = pc.keeper.check(Mode::Changed).unwrap();
        assert!(Attacher::new(pc.reg.clone()).is_ready(DLL));
        assert!(report.needs_restart());
        assert_eq!(states(&pc.keeper.check(Mode::Quiet).unwrap()), [DeviceState::Works; 2]);
    }

    #[test]
    fn a_blocked_dll_leaves_no_trace_on_devices() {
        let mut pc = installed();
        pc.audio.blocked.set(true);
        pc.audio.load();
        let report = pc.keeper.check(Mode::Quiet).unwrap();
        assert!(report.blocked);
        assert!(slots(&pc.reg, A).is_empty() && slots(&pc.reg, B).is_empty());
        let key = format!(r"{}\{A}\FxProperties", yelloud_endpoints::RENDER_ROOT);
        let restored = pc.reg.get_str(&key, "{d04e05a6-594b-4fb6-a80d-01af5eed7d1d},7");
        assert_eq!(restored.as_deref(), Some(VENDOR));
        assert_ne!(restored.as_deref(), Some(APO_CLSID));
    }

    #[test]
    fn a_busy_device_is_left_set_up() {
        let mut pc = installed();
        pc.reg.add_device(A, false, Some(&vendor()));
        pc.audio.load();
        pc.audio.busy.borrow_mut().insert(A.into());
        let report = pc.keeper.check(Mode::Quiet).unwrap();
        assert_eq!(states(&report), [DeviceState::Untested, DeviceState::Works]);
        assert_eq!(pc.audio.restarts.get(), 0);
        assert_eq!(slots(&pc.reg, A), [Slot::Endpoint]);
    }
}
