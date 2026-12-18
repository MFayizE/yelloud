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
