//! A registry in memory, so attaching and repairing can be tested without touching a real machine.

use crate::endpoint::{fx_key_of, key_of};
use crate::registry::{Registry, Value};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io;
use std::rc::Rc;

const WINDOWS: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";

pub(crate) type Keys = BTreeMap<String, BTreeMap<String, Value>>;

/// Registry in memory. Clones share the same contents.
#[derive(Clone, Default)]
pub struct Fake {
    pub(crate) keys: Rc<RefCell<Keys>>,
    /// Writes to this value are silently dropped, like a driver that guards its settings.
    pub guarded: Rc<RefCell<Option<String>>>,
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

impl Fake {
    pub fn pc(build: &str) -> Self {
        let reg = Self::default();
        reg.create_key(WINDOWS).unwrap();
        reg.set(WINDOWS, "CurrentBuildNumber", &Value::Str(build.into())).unwrap();
        reg
    }

    /// Adds a connected device, or does to a known one what reinstalling its driver does: its
    /// effect settings are replaced. `effects` lists values of the effect property set by number.
    pub fn add_device(&self, id: &str, combined: bool, effects: Option<&[(u32, Value)]>) {
        let key = key_of(id);
        self.create_key(&format!("{key}\\Properties")).unwrap();
        self.connect(id, true);
        if combined {
            let name = "{b3f8fa53-0004-438e-9003-51a46e139bfc},41";
            self.set(&format!("{key}\\Properties"), name, &Value::Dword(1)).unwrap();
        }
        let fx = fx_key_of(id);
        self.delete_key(&fx).unwrap();
        if let Some(effects) = effects {
            self.create_key(&fx).unwrap();
            for (n, v) in effects {
                let name = format!("{{d04e05a6-594b-4fb6-a80d-01af5eed7d1d}},{n}");
                self.set(&fx, &name, v).unwrap();
            }
        }
    }

    pub fn connect(&self, id: &str, connected: bool) {
        let state = Value::Dword(if connected { 1 } else { 8 });
        self.set(&key_of(id), "DeviceState", &state).unwrap();
    }

    /// Turns audio enhancements off for a device, as the Windows sound settings do.
    pub fn switch_effects_off(&self, id: &str) {
        self.set(&fx_key_of(id), crate::endpoint::DISABLE_ENHANCEMENTS, &Value::Dword(1)).unwrap();
    }
}
