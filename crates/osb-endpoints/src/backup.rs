//! Record of what every device looked like before the APO was attached.
//!
//! It lives in `HKLM`, writable by administrators only: uninstalling copies it back into the audio
//! configuration with elevated rights, so ordinary programs must not be able to edit it.

use crate::endpoint::{fx_key_of, is_ours, Attempt, Slot, DISABLE_ENHANCEMENTS};
use crate::registry::{Registry, Value};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub(crate) const PRODUCT_KEY: &str = r"SOFTWARE\OpenSoundBooster";
const BACKUP_VALUE: &str = "Backup";

/// Name shown for the effect when a device had no effect settings at all.
pub(crate) const FX_TITLE: &str = "{b725f130-47ef-101a-a5f1-02608c9eebac},10";

/// Every value attaching can change. `None` means the value does not exist.
pub(crate) type Snapshot = BTreeMap<String, Option<Value>>;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct EndpointBackup {
    pub had_fx_key: bool,
    pub original: Snapshot,
    /// What we left behind, to tell our own state from a later change by a driver update.
    pub applied: Snapshot,
    /// The way of attaching that was seen working.
    #[serde(default)]
    pub proven: Option<Attempt>,
}

/// A setting as we found it. A struct rather than a nested `Option`, because JSON cannot tell
/// "recorded as missing" from "not recorded".
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Original {
    pub value: Option<u32>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Backup {
    /// `DisableProtectedAudioDG` before we set it.
    pub protected_audio: Option<Original>,
    pub endpoints: BTreeMap<String, EndpointBackup>,
    /// Devices on which every way of attaching failed, with the effect settings they had then. A
    /// driver update that changes those makes them worth another try.
    #[serde(default)]
    pub unsupported: BTreeMap<String, Snapshot>,
}

impl Backup {
    pub fn load(reg: &impl Registry) -> Self {
        reg.get_str(PRODUCT_KEY, BACKUP_VALUE)
            .and_then(|json| serde_json::from_str(&json).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, reg: &impl Registry) -> std::io::Result<()> {
        reg.create_key(PRODUCT_KEY)?;
        let json = serde_json::to_string(self)?;
        reg.set(PRODUCT_KEY, BACKUP_VALUE, &Value::Str(json))
    }

    pub fn erase(reg: &impl Registry) -> std::io::Result<()> {
        reg.delete_key(PRODUCT_KEY)
    }
}

pub(crate) fn touched_names() -> impl Iterator<Item = &'static str> {
    Slot::ALL
        .into_iter()
        .flat_map(|s| [Some(s.single()), s.chain(), s.modes()])
        .flatten()
        .chain([DISABLE_ENHANCEMENTS, FX_TITLE])
}

pub(crate) fn snapshot(reg: &impl Registry, id: &str) -> Snapshot {
    let fx = fx_key_of(id);
    touched_names()
        .map(|n| (n.to_string(), reg.get(&fx, n)))
        .collect()
}

/// The value with our CLSID taken out.
pub(crate) fn without_ours(value: Option<Value>) -> Option<Value> {
    match value {
        Some(Value::Str(s)) if is_ours(&s) => None,
        Some(Value::List(l)) if l.iter().any(|c| is_ours(c)) => {
            let rest: Vec<String> = l.into_iter().filter(|c| !is_ours(c)).collect();
            (!rest.is_empty()).then_some(Value::List(rest))
        }
        other => other,
    }
}

/// `fx_backup.json` as written by version 0.1, which only knew the endpoint slot.
#[derive(Debug, Deserialize)]
pub(crate) struct LegacyBackup {
    pub endpoints: BTreeMap<String, LegacyEndpoint>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct LegacyEndpoint {
    efx_single: Option<String>,
    efx_list: Option<Vec<String>>,
    efx_modes: Option<Vec<String>>,
    disable_sysfx: Option<u32>,
}

impl LegacyEndpoint {
    pub fn into_originals(self) -> Snapshot {
        let slot = Slot::Endpoint;
        BTreeMap::from([
            (slot.single().into(), self.efx_single.map(Value::Str)),
            (slot.chain().unwrap().into(), self.efx_list.map(Value::List)),
            (slot.modes().unwrap().into(), self.efx_modes.map(Value::List)),
            (DISABLE_ENHANCEMENTS.into(), self.disable_sysfx.map(Value::Dword)),
        ])
        .into_iter()
        .map(|(name, value)| (name, without_ours(value)))
        .collect()
    }
}
