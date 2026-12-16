use super::*;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

const FX: &str = "{d04e05a6-594b-4fb6-a80d-01af5eed7d1d}";
const VENDOR: &str = "{BABAE75F-A7AA-4A13-B1F7-BB2716FD003E}";
const VENDOR_2: &str = "{13AB3EBD-137E-4903-9D89-60BE8277FD17}";
const DEVICE: &str = "{11111111-1111-1111-1111-111111111111}";
const WINDOWS: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";

type Keys = BTreeMap<String, BTreeMap<String, Value>>;

/// Registry in memory. Clones share the same contents.
#[derive(Clone, Default)]
struct Fake {
    keys: Rc<RefCell<Keys>>,
    /// Writes to this value are silently dropped, like a driver that guards its settings.
    guarded: Rc<RefCell<Option<String>>>,
}

impl Registry for Fake {
    fn subkeys(&self, key: &str) -> Vec<String> {
        let prefix = format!("{}\\", key.to_lowercase());
        let mut names: Vec<String> = self
            .keys
            .borrow()
            .keys()
            .filter_map(|k| k.strip_prefix(&prefix))
            .map(|rest| rest.split('\\').next().unwrap().to_string())
            .collect();
        names.dedup();
        names
    }
    fn exists(&self, key: &str) -> bool {
        self.keys.borrow().contains_key(&key.to_lowercase())
    }
    fn get(&self, key: &str, name: &str) -> Option<Value> {
        let keys = self.keys.borrow();
        keys.get(&key.to_lowercase())?.get(&name.to_lowercase()).cloned()
    }
    fn set(&self, key: &str, name: &str, value: &Value) -> io::Result<()> {
        if self.guarded.borrow().as_deref() == Some(name) {
            return Ok(());
        }
        self.keys
            .borrow_mut()
            .get_mut(&key.to_lowercase())
            .ok_or(io::ErrorKind::NotFound)?
            .insert(name.to_lowercase(), value.clone());
        Ok(())
    }
    fn delete_value(&self, key: &str, name: &str) -> io::Result<()> {
        if let Some(k) = self.keys.borrow_mut().get_mut(&key.to_lowercase()) {
            k.remove(&name.to_lowercase());
        }
        Ok(())
    }
    fn create_key(&self, key: &str) -> io::Result<()> {
        let key = key.to_lowercase();
        let ends = key.match_indices('\\').map(|(i, _)| i).chain([key.len()]);
        for end in ends {
            self.keys.borrow_mut().entry(key[..end].into()).or_default();
        }
        Ok(())
    }
    fn delete_key(&self, key: &str) -> io::Result<()> {
        let key = key.to_lowercase();
        let below = format!("{key}\\");
        self.keys
            .borrow_mut()
            .retain(|k, _| *k != key && !k.starts_with(&below));
        Ok(())
    }
}

fn text(s: &str) -> Value {
    Value::Str(s.into())
}

fn list(items: &[&str]) -> Value {
    Value::List(items.iter().map(|s| s.to_string()).collect())
}

fn fx(n: u32) -> String {
    format!("{FX},{n}")
}

/// A PC with one connected device. `effects: None` means no effect settings at all.
fn pc(build: &str, combined: bool, effects: Option<&[(u32, Value)]>) -> Fake {
    let reg = Fake::default();
    let device = format!("{RENDER_ROOT}\\{DEVICE}");
    for key in [WINDOWS, &device, &format!("{device}\\Properties")] {
        reg.create_key(key).unwrap();
    }
    reg.set(WINDOWS, "CurrentBuildNumber", &text(build)).unwrap();
    reg.set(&device, "DeviceState", &Value::Dword(1)).unwrap();
    if combined {
        let name = "{b3f8fa53-0004-438e-9003-51a46e139bfc},41";
        reg.set(&format!("{device}\\Properties"), name, &Value::Dword(1)).unwrap();
    }
    if let Some(effects) = effects {
        let key = fx_key_of(DEVICE);
        reg.create_key(&key).unwrap();
        for (n, v) in effects {
            reg.set(&key, &fx(*n), v).unwrap();
        }
    }
    reg
}

fn devices(reg: &Fake) -> Keys {
    reg.keys
        .borrow()
        .iter()
        .filter(|(k, _)| k.starts_with(&RENDER_ROOT.to_lowercase()))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect()
}

fn device(reg: &Fake) -> Endpoint {
    Attacher::new(reg.clone()).endpoint(DEVICE)
}

/// Attaches with every way the device offers, checks the slot rule, and that detaching leaves the
/// registry exactly as it was.
fn round_trips(reg: &Fake) {
    let before = devices(reg);
    for attempt in device(reg).attempts() {
        let mut attacher = Attacher::new(reg.clone());
        assert_eq!(attacher.attach(DEVICE, attempt).unwrap(), Change::Attached);
        assert_eq!(device(reg).attached, vec![attempt.slot], "{attempt:?}");
        assert_eq!(
            Attacher::new(reg.clone()).attach(DEVICE, attempt).unwrap(),
            Change::None,
            "attaching again must not write: {attempt:?}"
        );
        Attacher::new(reg.clone()).detach(DEVICE).unwrap();
        assert_eq!(devices(reg), before, "{attempt:?}");
    }
}

#[test]
fn normal_device_uses_the_endpoint_slot() {
    let reg = pc("26100", false, Some(&[(5, text(VENDOR)), (6, text(VENDOR_2))]));
    assert_eq!(device(&reg).attempts()[0].slot, Slot::Endpoint);
    round_trips(&reg);
}

#[test]
fn combined_bluetooth_uses_the_mode_slot_and_keeps_the_vendor_effect() {
    let reg = pc("26100", true, Some(&[(5, text(VENDOR)), (6, text(VENDOR_2))]));
    let first = device(&reg).attempts()[0];
    assert_eq!(first.slot, Slot::Mode);
    Attacher::new(reg.clone()).attach(DEVICE, first).unwrap();
    let key = fx_key_of(DEVICE);
    assert_eq!(reg.get(&key, &fx(14)), Some(list(&[VENDOR_2, APO_CLSID])));
    assert_eq!(reg.get(&key, &fx(6)), None);
    Attacher::new(reg.clone()).detach(DEVICE).unwrap();
    round_trips(&reg);
}

#[test]
fn existing_chain_is_extended() {
    let reg = pc("26100", false, Some(&[(14, list(&[VENDOR_2])), (15, list(&[VENDOR]))]));
    let first = device(&reg).attempts()[0];
    Attacher::new(reg.clone()).attach(DEVICE, first).unwrap();
    assert_eq!(
        reg.get(&fx_key_of(DEVICE), &fx(15)),
        Some(list(&[VENDOR, APO_CLSID]))
    );
    Attacher::new(reg.clone()).detach(DEVICE).unwrap();
    round_trips(&reg);
}

#[test]
fn legacy_driver_uses_the_global_slot() {
    let reg = pc("19045", false, Some(&[(1, text(VENDOR)), (2, text(VENDOR_2))]));
    assert!(device(&reg).legacy_only);
    let attempts = device(&reg).attempts();
    assert_eq!(attempts[0].slot, Slot::LegacyGlobal);
    Attacher::new(reg.clone()).attach(DEVICE, attempts[0]).unwrap();
    assert_eq!(device(&reg).attempts(), attempts, "our own change must not alter the verdict");
    Attacher::new(reg.clone()).detach(DEVICE).unwrap();
    round_trips(&reg);
}

#[test]
fn device_without_effect_settings_gets_them_and_loses_them_again() {
    round_trips(&pc("26100", false, None));
}

#[test]
fn windows_before_1803_never_gets_a_chain() {
    let reg = pc("16299", false, Some(&[(7, text(VENDOR))]));
    let first = device(&reg).attempts()[0];
    Attacher::new(reg.clone()).attach(DEVICE, first).unwrap();
    let key = fx_key_of(DEVICE);
    assert_eq!(reg.get(&key, &fx(7)), Some(text(APO_CLSID)));
    assert_eq!(reg.get(&key, &fx(15)), None);
}

#[test]
fn switching_slots_never_leaves_two() {
    let reg = pc("26100", false, Some(&[(6, text(VENDOR_2)), (7, text(VENDOR))]));
    let before = devices(&reg);
    for attempt in device(&reg).attempts() {
        Attacher::new(reg.clone()).attach(DEVICE, attempt).unwrap();
        assert_eq!(device(&reg).attached, vec![attempt.slot]);
    }
    Attacher::new(reg.clone()).detach(DEVICE).unwrap();
    assert_eq!(devices(&reg), before);
}

#[test]
fn the_way_that_worked_is_tried_first_next_time() {
    let reg = pc("26100", false, Some(&[(7, text(VENDOR))]));
    let attempts = device(&reg).attempts();
    let last = *attempts.last().unwrap();
    let mut attacher = Attacher::new(reg.clone());
    attacher.attach(DEVICE, last).unwrap();
    attacher.remember_working(DEVICE, last).unwrap();

    let attacher = Attacher::new(reg.clone());
    let next_time = attacher.attempts(&device(&reg));
    assert_eq!(next_time[0], last);
    assert_eq!(next_time.len(), attempts.len());
}

#[test]
fn driver_reinstall_refreshes_the_backup() {
    let reg = pc("26100", false, Some(&[(7, text(VENDOR))]));
    let first = device(&reg).attempts()[0];
    Attacher::new(reg.clone()).attach(DEVICE, first).unwrap();

    let key = fx_key_of(DEVICE);
    reg.delete_key(&key).unwrap();
    reg.create_key(&key).unwrap();
    reg.set(&key, &fx(7), &text(VENDOR_2)).unwrap();
    let reinstalled = devices(&reg);

    assert_eq!(
        Attacher::new(reg.clone()).attach(DEVICE, first).unwrap(),
        Change::Attached
    );
    Attacher::new(reg.clone()).detach(DEVICE).unwrap();
    assert_eq!(devices(&reg), reinstalled, "must restore the new driver's effect");
}

#[test]
fn detaching_respects_later_changes_by_others() {
    let reg = pc("26100", false, Some(&[(7, text(VENDOR))]));
    let first = device(&reg).attempts()[0];
    Attacher::new(reg.clone()).attach(DEVICE, first).unwrap();
    let key = fx_key_of(DEVICE);
    reg.set(&key, &fx(15), &list(&[VENDOR_2, APO_CLSID])).unwrap();
    Attacher::new(reg.clone()).detach(DEVICE).unwrap();
    assert_eq!(reg.get(&key, &fx(15)), Some(list(&[VENDOR_2])));
}

#[test]
fn disabled_enhancements_are_enabled_and_put_back() {
    let reg = pc("26100", false, Some(&[]));
    let key = fx_key_of(DEVICE);
    reg.set(&key, DISABLE_ENHANCEMENTS, &Value::Dword(1)).unwrap();
    let first = device(&reg).attempts()[0];
    Attacher::new(reg.clone()).attach(DEVICE, first).unwrap();
    assert_eq!(reg.get(&key, DISABLE_ENHANCEMENTS), Some(Value::Dword(0)));
    Attacher::new(reg.clone()).detach(DEVICE).unwrap();
    assert_eq!(reg.get(&key, DISABLE_ENHANCEMENTS), Some(Value::Dword(1)));
}

#[test]
fn a_write_that_does_not_stick_is_reported() {
    let reg = pc("26100", false, Some(&[]));
    *reg.guarded.borrow_mut() = Some(fx(7));
    let first = device(&reg).attempts()[0];
    let result = Attacher::new(reg.clone()).attach(DEVICE, first);
    assert!(matches!(result, Err(Error::NotKept { .. })));
}

#[test]
fn upgrade_from_version_0_1_restores_the_real_original() {
    let reg = pc("26100", false, Some(&[(15, list(&[VENDOR]))]));
    let before = devices(&reg);
    let key = fx_key_of(DEVICE);
    reg.set(&key, &fx(15), &list(&[VENDOR, APO_CLSID])).unwrap();
    reg.set(&key, "{d3993a3f-99c2-4402-b5ec-a92a0367664b},7", &list(&[DEFAULT_MODE]))
        .unwrap();
    reg.set(&key, DISABLE_ENHANCEMENTS, &Value::Dword(0)).unwrap();

    let json = format!(
        r#"{{"prev_disable_protected_dg":1,"endpoints":{{"{DEVICE}":{{"efx_single":null,"efx_list":["{VENDOR}"],"efx_modes":null,"disable_sysfx":null}}}}}}"#
    );
    let mut attacher = Attacher::new(reg.clone());
    attacher.import_v1_backup(&json).unwrap();
    let first = device(&reg).attempts()[0];
    attacher.attach(DEVICE, first).unwrap();
    attacher.detach(DEVICE).unwrap();
    assert_eq!(devices(&reg), before);
}

#[test]
fn protected_audio_setting_goes_back_to_what_windows_had() {
    for (before, installed_before, other_tool, after) in [
        (None, false, false, None),
        (Some(1), false, false, Some(1)),
        (Some(1), true, false, None),
        (Some(1), true, true, Some(1)),
    ] {
        let reg = pc("26100", false, None);
        reg.create_key(AUDIO_KEY).unwrap();
        if let Some(v) = before {
            reg.set(AUDIO_KEY, PROTECTED_AUDIO, &Value::Dword(v)).unwrap();
        }
        if other_tool {
            reg.create_key(r"SOFTWARE\EqualizerAPO").unwrap();
        }
        Attacher::new(reg.clone()).allow_uncertified_effects(installed_before).unwrap();
        // A reinstall must not record our own change as the original.
        Attacher::new(reg.clone()).allow_uncertified_effects(true).unwrap();
        assert_eq!(reg.get_dword(AUDIO_KEY, PROTECTED_AUDIO), Some(1));
        Attacher::new(reg.clone()).restore_protected_audio().unwrap();
        assert_eq!(reg.get_dword(AUDIO_KEY, PROTECTED_AUDIO), after);
    }
}

#[test]
fn full_uninstall_leaves_nothing_behind() {
    let reg = pc("26100", false, Some(&[(7, text(VENDOR))]));
    let before = reg.keys.borrow().clone();
    let mut attacher = Attacher::new(reg.clone());
    attacher.allow_uncertified_effects(false).unwrap();
    attacher.register(r"C:\x\osb_win_apo.dll").unwrap();
    let first = device(&reg).attempts()[0];
    attacher.attach(DEVICE, first).unwrap();

    let mut attacher = Attacher::new(reg.clone());
    assert!(attacher.detach_all().is_empty());
    attacher.restore_protected_audio().unwrap();
    attacher.unregister().unwrap();
    attacher.forget().unwrap();
    // Creating a key to write into is the one harmless thing that may remain.
    let mut after = reg.keys.borrow().clone();
    after.retain(|k, v| !v.is_empty() || before.contains_key(k));
    assert_eq!(after, before);
}
