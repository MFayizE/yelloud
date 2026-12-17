//! Attaches the Open Sound Booster APO to Windows playback devices, and cleanly detaches it.
//!
//! This crate only edits configuration. Whether Windows actually runs the APO afterwards has to be
//! checked by playing something; see `osb_win_engine::selftest`.

mod audio_service;
mod backup;
mod endpoint;
#[cfg(any(test, feature = "fake"))]
pub mod fake;
pub mod helper;
mod registry;
#[cfg(test)]
mod tests;
mod windows_registry;

pub use audio_service::{audio_service_runs, restart_audio_service};
pub use endpoint::{Attempt, Endpoint, Slot, APO_CLSID, RENDER_ROOT};
pub use registry::{Registry, Value};
pub use windows_registry::WindowsRegistry;

use backup::{snapshot, without_ours, Backup, EndpointBackup, LegacyBackup, Original, FX_TITLE};
use endpoint::{clsids, fx_key_of, is_ours, DISABLE_ENHANCEMENTS};
use std::io;
use thiserror::Error;

const DEFAULT_MODE: &str = "{C18E2F7E-933D-4965-B7D1-1EEF228D2AF3}";
const AUDIO_KEY: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Audio";
const PROTECTED_AUDIO: &str = "DisableProtectedAudioDG";
const APO_INTERFACE: &str = "{FD7F2B29-24D0-4B5C-B177-592C39F9CA10}";
/// Windows 10 1803, the first version with effect chains.
const FIRST_BUILD_WITH_CHAINS: u32 = 17134;

#[derive(Debug, Error)]
pub enum Error {
    #[error("{0}")]
    Io(#[from] io::Error),
    #[error("Windows did not keep the change to {name} on device {endpoint}")]
    NotKept { endpoint: String, name: String },
}

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    /// Already attached exactly like this; nothing was written.
    None,
    Attached,
}

/// How a device is doing compared to how we want it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Condition {
    /// In exactly one slot. `proven`: this way was seen working before.
    Attached { attempt: Attempt, proven: bool },
    /// Attached, but someone turned effects off for this device in the Windows sound settings.
    SwitchedOff,
    /// `taken_over`: we were attached here before, and now there is an effect that was not there
    /// then. It may be a manager that runs us from inside its own effect.
    Missing { taken_over: bool },
    /// Every way was tried and failed, and the device's effect settings are still the same.
    Unsupported,
}

pub struct Attacher<R: Registry> {
    reg: R,
    backup: Backup,
    chains: bool,
}

impl<R: Registry> Attacher<R> {
    pub fn new(reg: R) -> Self {
        let build = reg
            .get_str(
                r"SOFTWARE\Microsoft\Windows NT\CurrentVersion",
                "CurrentBuildNumber",
            )
            .and_then(|b| b.parse::<u32>().ok())
            .unwrap_or(0);
        Self {
            backup: Backup::load(&reg),
            chains: build >= FIRST_BUILD_WITH_CHAINS,
            reg,
        }
    }

    pub fn endpoints(&self) -> Vec<Endpoint> {
        let ids = self.reg.subkeys(RENDER_ROOT);
        ids.iter().map(|id| self.endpoint(id)).collect()
    }

    fn endpoint(&self, id: &str) -> Endpoint {
        let record = self.backup.endpoints.get(id);
        Endpoint::read(&self.reg, id, record.map(|r| &r.original))
    }

    /// Ways to attach to a device, starting with the one already seen working.
    pub fn attempts(&self, endpoint: &Endpoint) -> Vec<Attempt> {
        let mut attempts = endpoint.attempts();
        let record = self.backup.endpoints.get(&endpoint.id);
        if let Some(proven) = record.and_then(|r| r.proven) {
            attempts.sort_by_key(|a| *a != proven);
        }
        attempts
    }

    pub fn condition(&self, endpoint: &Endpoint) -> Condition {
        let live = snapshot(&self.reg, &endpoint.id);
        if self.backup.unsupported.get(&endpoint.id) == Some(&live) {
            return Condition::Unsupported;
        }
        let Some(record) = self.backup.endpoints.get(&endpoint.id) else {
            return Condition::Missing { taken_over: false };
        };
        let ways = self.attempts(endpoint);
        let mut here = ways.into_iter().filter(|a| endpoint.attached == [a.slot]);
        let first = here.clone().next();
        // Without effect chains the manufacturer's effect is always replaced, so no way may match
        // exactly. The slot alone decides then.
        let exact = here.find(|a| is_attached_as(&live, *a, &record.original));
        let Some(attempt) = exact.or(first) else {
            return Condition::Missing {
                taken_over: endpoint.attached.is_empty()
                    && has_newcomer(&live, &record.original),
            };
        };
        if effects_switched_off(&live) {
            return Condition::SwitchedOff;
        }
        Condition::Attached {
            attempt,
            proven: record.proven == Some(attempt),
        }
    }

    pub fn remember_working(&mut self, id: &str, attempt: Attempt) -> Result<()> {
        if let Some(record) = self.backup.endpoints.get_mut(id) {
            if record.proven != Some(attempt) {
                record.proven = Some(attempt);
                self.backup.save(&self.reg)?;
            }
        }
        Ok(())
    }

    /// Takes over the originals recorded by version 0.1, for devices it is still attached to. Its
    /// record of the protected audio setting is ignored: it could have captured our own change.
    pub fn import_v1_backup(&mut self, json: &str) -> Result<()> {
        let old: LegacyBackup = serde_json::from_str(json).map_err(io::Error::from)?;
        for (id, endpoint) in old.endpoints {
            if self.backup.endpoints.contains_key(&id) || self.endpoint(&id).attached.is_empty() {
                continue;
            }
            let applied = snapshot(&self.reg, &id);
            let mut original = applied.clone();
            original.extend(endpoint.into_originals());
            self.backup.endpoints.insert(
                id,
                EndpointBackup {
                    had_fx_key: true,
                    original,
                    applied,
                    proven: None,
                },
            );
        }
        self.backup.save(&self.reg)?;
        Ok(())
    }

    /// Attaches to one device. Afterwards the APO sits in `attempt.slot` and nowhere else.
    pub fn attach(&mut self, id: &str, attempt: Attempt) -> Result<Change> {
        let fx = fx_key_of(id);
        let live = snapshot(&self.reg, id);
        let untouched = !live.values().any(|v| clsids(v.as_ref()).iter().any(|c| is_ours(c)));

        match self.backup.endpoints.get(id) {
            Some(b) if b.applied == live && is_attached_as(&live, attempt, &b.original) => {
                return Ok(Change::None);
            }
            // A backup is only stale once every trace of us is gone, which is what a driver
            // reinstall leaves behind.
            Some(_) if !untouched => {}
            _ => {
                self.backup.endpoints.insert(
                    id.to_string(),
                    EndpointBackup {
                        had_fx_key: self.reg.exists(&fx),
                        original: live
                            .iter()
                            .map(|(n, v)| (n.clone(), without_ours(v.clone())))
                            .collect(),
                        applied: live,
                        proven: None,
                    },
                );
            }
        }

        let record = &self.backup.endpoints[id];
        let mut wanted = record.original.clone();
        let had_fx_key = record.had_fx_key;
        let slot = attempt.slot;
        let get = |map: &backup::Snapshot, name: &str| map.get(name).cloned().flatten();

        let vendor: Vec<String> = slot
            .chain()
            .and_then(|c| get(&wanted, c))
            .or_else(|| get(&wanted, slot.single()))
            .iter()
            .flat_map(|v| clsids(Some(v)))
            .filter(|c| endpoint::is_vendor_clsid(c))
            .map(str::to_string)
            .collect();
        let had_chain = slot.chain().is_some_and(|c| get(&wanted, c).is_some());

        match slot.chain() {
            Some(chain) if self.chains && (had_chain || (!vendor.is_empty() && !attempt.replace_vendor)) => {
                let mut list = if attempt.replace_vendor { Vec::new() } else { vendor };
                list.push(APO_CLSID.to_string());
                wanted.insert(chain.into(), Some(Value::List(list)));
                wanted.insert(slot.single().into(), None);
            }
            _ => {
                wanted.insert(slot.single().into(), Some(Value::Str(APO_CLSID.into())));
            }
        }
        if let Some(modes) = slot.modes() {
            let mut list: Vec<String> = clsids(get(&wanted, modes).as_ref())
                .into_iter()
                .map(str::to_string)
                .collect();
            if !list.iter().any(|m| m.eq_ignore_ascii_case(DEFAULT_MODE)) {
                list.push(DEFAULT_MODE.into());
            }
            wanted.insert(modes.into(), Some(Value::List(list)));
        }
        if effects_switched_off(&wanted) {
            wanted.insert(DISABLE_ENHANCEMENTS.into(), Some(Value::Dword(0)));
        }
        if !had_fx_key {
            wanted.insert(FX_TITLE.into(), Some(Value::Str("Open Sound Booster".into())));
        }

        // Saved before anything is written, so an interrupted run can still be undone.
        self.backup.endpoints.get_mut(id).unwrap().applied = wanted.clone();
        self.backup.unsupported.remove(id);
        self.backup.save(&self.reg)?;
        self.reg.create_key(&fx)?;
        self.write(id, &wanted)?;
        Ok(Change::Attached)
    }

    /// Puts one device back the way it was. Values someone else changed in the meantime are left
    /// alone apart from removing our own entry.
    pub fn detach(&mut self, id: &str) -> Result<()> {
        let fx = fx_key_of(id);
        let live = snapshot(&self.reg, id);
        let record = self.backup.endpoints.get(id).cloned().unwrap_or_default();

        if self.reg.exists(&fx) {
            if !record.had_fx_key && !record.applied.is_empty() && live == record.applied {
                self.reg.delete_key(&fx)?;
            } else {
                let wanted = live
                    .into_iter()
                    .map(|(name, value)| {
                        let restored = match record.applied.get(&name) {
                            Some(applied) if *applied == value => {
                                record.original.get(&name).cloned().flatten()
                            }
                            _ => without_ours(value),
                        };
                        (name, restored)
                    })
                    .collect();
                self.write(id, &wanted)?;
            }
        }
        self.backup.endpoints.remove(id);
        self.backup.save(&self.reg)?;
        Ok(())
    }

    /// Puts a device back the way it was and stops trying until its effect settings change.
    pub fn give_up(&mut self, id: &str) -> Result<()> {
        self.detach(id)?;
        let left = snapshot(&self.reg, id);
        self.backup.unsupported.insert(id.to_string(), left);
        self.backup.save(&self.reg)?;
        Ok(())
    }

    /// Makes devices that were given up on worth another try.
    pub fn forget_failures(&mut self) -> Result<()> {
        if !self.backup.unsupported.is_empty() {
            self.backup.unsupported.clear();
            self.backup.save(&self.reg)?;
        }
        Ok(())
    }

    /// Detaches from every device and returns the ones that could not be restored.
    pub fn detach_all(&mut self) -> Vec<(Endpoint, Error)> {
        let mut failed = Vec::new();
        for endpoint in self.endpoints() {
            let known = self.backup.endpoints.contains_key(&endpoint.id);
            if known || !endpoint.attached.is_empty() {
                if let Err(error) = self.detach(&endpoint.id) {
                    failed.push((endpoint, error));
                }
            }
        }
        failed
    }

    fn write(&self, id: &str, wanted: &backup::Snapshot) -> Result<()> {
        let fx = fx_key_of(id);
        for (name, value) in wanted {
            if self.reg.get(&fx, name) == *value {
                continue;
            }
            match value {
                Some(v) => self.reg.set(&fx, name, v)?,
                None => self.reg.delete_value(&fx, name)?,
            }
            if self.reg.get(&fx, name) != *value {
                return Err(Error::NotKept {
                    endpoint: id.into(),
                    name: name.clone(),
                });
            }
        }
        Ok(())
    }

    /// Lets the audio engine load effects that Microsoft has not certified.
    ///
    /// `installed_before`: this PC shows traces of an earlier version of us. Without a record of
    /// our own, the setting then most likely comes from that version, unless another tool that
    /// needs it is installed.
    pub fn allow_uncertified_effects(&mut self, installed_before: bool) -> Result<()> {
        if self.backup.protected_audio.is_none() {
            let mut value = self.reg.get_dword(AUDIO_KEY, PROTECTED_AUDIO);
            if installed_before && !self.reg.exists(r"SOFTWARE\EqualizerAPO") {
                value = None;
            }
            self.backup.protected_audio = Some(Original { value });
            self.backup.save(&self.reg)?;
        }
        self.reg.create_key(AUDIO_KEY)?;
        self.reg.set(AUDIO_KEY, PROTECTED_AUDIO, &Value::Dword(1))?;
        Ok(())
    }

    pub fn restore_protected_audio(&mut self) -> Result<()> {
        match self.backup.protected_audio.take().map(|o| o.value) {
            Some(Some(v)) => self.reg.set(AUDIO_KEY, PROTECTED_AUDIO, &Value::Dword(v))?,
            Some(None) => self.reg.delete_value(AUDIO_KEY, PROTECTED_AUDIO)?,
            None => {}
        }
        Ok(())
    }

    pub fn is_registered(&self) -> bool {
        self.dll_path().is_some()
    }

    pub fn dll_path(&self) -> Option<String> {
        self.reg.get_str(
            &format!(r"SOFTWARE\Classes\CLSID\{APO_CLSID}\InprocServer32"),
            "",
        )
    }

    pub fn effects_allowed(&self) -> bool {
        self.reg.get_dword(AUDIO_KEY, PROTECTED_AUDIO) == Some(1)
    }

    /// Whether Windows can find this DLL and is allowed to load it.
    pub fn is_ready(&self, dll: &str) -> bool {
        self.effects_allowed()
            && self.dll_path().is_some_and(|p| p.eq_ignore_ascii_case(dll))
            && self.reg.exists(&apo_key())
    }

    pub fn register(&self, dll: &str) -> Result<()> {
        let text = |s: &str| Value::Str(s.into());
        let class = format!(r"SOFTWARE\Classes\CLSID\{APO_CLSID}");
        let server = format!(r"{class}\InprocServer32");
        self.reg.create_key(&server)?;
        self.reg.set(&class, "", &text("Open Sound Booster System APO"))?;
        self.reg.set(&server, "", &text(dll))?;
        self.reg.set(&server, "ThreadingModel", &text("Both"))?;

        let apo = apo_key();
        self.reg.create_key(&apo)?;
        self.reg.set(&apo, "FriendlyName", &text("Open Sound Booster System APO"))?;
        self.reg.set(&apo, "Copyright", &text("Open Sound Booster Contributors"))?;
        self.reg.set(&apo, "APOInterface0", &text(APO_INTERFACE))?;
        for (name, value) in [
            ("MajorVersion", 1),
            ("MinorVersion", 0),
            // INPLACE | FRAMESPERSECOND_MUST_MATCH | BITSPERSAMPLE_MUST_MATCH
            ("Flags", 13),
            ("MinInputConnections", 1),
            ("MaxInputConnections", 1),
            ("MinOutputConnections", 1),
            ("MaxOutputConnections", 1),
            ("MaxInstances", u32::MAX),
            ("NumAPOInterfaces", 1),
        ] {
            self.reg.set(&apo, name, &Value::Dword(value))?;
        }
        Ok(())
    }

    pub fn unregister(&self) -> Result<()> {
        self.reg
            .delete_key(&format!(r"SOFTWARE\Classes\CLSID\{APO_CLSID}"))?;
        self.reg.delete_key(&apo_key())?;
        Ok(())
    }

    /// Drops all records. Only for the end of a complete uninstall.
    pub fn forget(self) -> Result<()> {
        Backup::erase(&self.reg)?;
        Ok(())
    }
}

/// Everything that has to stay the way we set it, as paths below `HKEY_LOCAL_MACHINE` and whether
/// their subkeys matter too. New and reconnected devices show up in the first one.
pub fn watched_keys() -> [(String, bool); 4] {
    [
        (RENDER_ROOT.to_string(), true),
        (AUDIO_KEY.to_string(), false),
        (format!(r"SOFTWARE\Classes\CLSID\{APO_CLSID}"), true),
        (apo_key(), true),
    ]
}

fn apo_key() -> String {
    format!(r"SOFTWARE\Classes\AudioEngine\AudioProcessingObjects\{APO_CLSID}")
}

fn effects_switched_off(settings: &backup::Snapshot) -> bool {
    matches!(settings.get(DISABLE_ENHANCEMENTS), Some(Some(Value::Dword(d))) if *d != 0)
}

/// Whether an effect sits in one of our slots that was not in any of them originally.
fn has_newcomer(live: &backup::Snapshot, original: &backup::Snapshot) -> bool {
    let effects = |map: &backup::Snapshot| -> Vec<String> {
        let names = Slot::ALL.into_iter().flat_map(|s| [Some(s.single()), s.chain()]).flatten();
        names
            .flat_map(|n| clsids(map.get(n).and_then(Option::as_ref)))
            .filter(|c| endpoint::is_vendor_clsid(c))
            .map(str::to_uppercase)
            .collect()
    };
    let before = effects(original);
    effects(live).iter().any(|c| !before.contains(c))
}

/// Whether `live` already has the APO in the requested slot only, and the vendor effect kept or
/// replaced as requested.
fn is_attached_as(live: &backup::Snapshot, attempt: Attempt, original: &backup::Snapshot) -> bool {
    let list = |map: &backup::Snapshot, name: &str| -> Vec<String> {
        clsids(map.get(name).and_then(Option::as_ref))
            .into_iter()
            .map(str::to_string)
            .collect()
    };
    let in_slot = |map: &backup::Snapshot, s: Slot| {
        let mut all = list(map, s.single());
        all.extend(s.chain().map(|c| list(map, c)).unwrap_or_default());
        all
    };
    let only_here = Slot::ALL
        .into_iter()
        .all(|s| in_slot(live, s).iter().any(|c| is_ours(c)) == (s == attempt.slot));
    let has_vendor = |map| in_slot(map, attempt.slot).iter().any(|c| endpoint::is_vendor_clsid(c));
    only_here
        && (!has_vendor(original)
            || attempt.slot.chain().is_none()
            || has_vendor(live) != attempt.replace_vendor)
}
