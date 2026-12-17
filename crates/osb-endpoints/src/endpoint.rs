//! What a playback device looks like in the registry, and where an effect can be attached to it.

use crate::backup::Snapshot;
use crate::registry::{Registry, Value};
use serde::{Deserialize, Serialize};

/// CLSID of the Open Sound Booster APO.
pub const APO_CLSID: &str = "{7E5A9B2C-4F18-4D9A-9C3E-8B7F2A1D6E40}";

pub const RENDER_ROOT: &str =
    r"SOFTWARE\Microsoft\Windows\CurrentVersion\MMDevices\Audio\Render";

const NULL_GUID: &str = "{00000000-0000-0000-0000-000000000000}";

/// Set on endpoints that merge a Bluetooth headset's music and call profiles. Windows does not
/// run endpoint effects on them.
const COMBINED_DEVICE: &str = "{b3f8fa53-0004-438e-9003-51a46e139bfc},41";
const ENDPOINT_NAME: &str = "{a45c254e-df1c-4efd-8020-67d146a850e0},2";
const DEVICE_NAME: &str = "{b3f8fa53-0004-438e-9003-51a46e139bfc},6";
const FORM_FACTOR: &str = "{1da5d803-d492-4edd-8c23-e0c0ffee7f0e},0";
/// Headphones and headsets.
const ON_THE_HEAD: [u32; 2] = [3, 5];

pub(crate) const DISABLE_ENHANCEMENTS: &str = "{1da5d803-d492-4edd-8c23-e0c0ffee7f0e},5";

const LEGACY_EFFECTS: [&str; 2] = [
    "{d04e05a6-594b-4fb6-a80d-01af5eed7d1d},1",
    "{d04e05a6-594b-4fb6-a80d-01af5eed7d1d},2",
];
const MODERN_EFFECTS: [&str; 6] = [
    "{d04e05a6-594b-4fb6-a80d-01af5eed7d1d},5",
    "{d04e05a6-594b-4fb6-a80d-01af5eed7d1d},6",
    "{d04e05a6-594b-4fb6-a80d-01af5eed7d1d},7",
    "{d04e05a6-594b-4fb6-a80d-01af5eed7d1d},13",
    "{d04e05a6-594b-4fb6-a80d-01af5eed7d1d},14",
    "{d04e05a6-594b-4fb6-a80d-01af5eed7d1d},15",
];

/// Position in the audio graph. All three run once on the mixed sound, so exactly one of them may
/// be used: two would apply the boost twice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Slot {
    /// After everything else. Where a limiter belongs, and the first choice.
    Endpoint,
    /// After the mix of one processing mode. For devices without endpoint effects.
    Mode,
    /// Windows 7 style global effect, for drivers that only know those.
    LegacyGlobal,
}

impl Slot {
    pub const ALL: [Slot; 3] = [Slot::Endpoint, Slot::Mode, Slot::LegacyGlobal];

    pub(crate) fn single(self) -> &'static str {
        match self {
            Slot::Endpoint => "{d04e05a6-594b-4fb6-a80d-01af5eed7d1d},7",
            Slot::Mode => "{d04e05a6-594b-4fb6-a80d-01af5eed7d1d},6",
            Slot::LegacyGlobal => "{d04e05a6-594b-4fb6-a80d-01af5eed7d1d},2",
        }
    }

    /// Value holding a chain of effects, where Windows supports one.
    pub(crate) fn chain(self) -> Option<&'static str> {
        match self {
            Slot::Endpoint => Some("{d04e05a6-594b-4fb6-a80d-01af5eed7d1d},15"),
            Slot::Mode => Some("{d04e05a6-594b-4fb6-a80d-01af5eed7d1d},14"),
            Slot::LegacyGlobal => None,
        }
    }

    pub(crate) fn modes(self) -> Option<&'static str> {
        match self {
            Slot::Endpoint => Some("{d3993a3f-99c2-4402-b5ec-a92a0367664b},7"),
            Slot::Mode => Some("{d3993a3f-99c2-4402-b5ec-a92a0367664b},6"),
            Slot::LegacyGlobal => None,
        }
    }
}

/// One way of attaching the APO.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attempt {
    pub slot: Slot,
    /// Take the slot over from the manufacturer's effect instead of running after it.
    pub replace_vendor: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoint {
    /// Registry key name, which is also the GUID at the end of the Core Audio device ID.
    pub id: String,
    pub name: String,
    pub device: String,
    /// Connected and usable right now.
    pub active: bool,
    pub combined_bluetooth: bool,
    /// Worn on the head, as far as Windows knows. A headphone jack often counts as speakers.
    pub headphones: bool,
    pub legacy_only: bool,
    /// Every slot the APO currently sits in. More than one is a fault.
    pub attached: Vec<Slot>,
    vendor: Vec<Slot>,
}

pub(crate) fn key_of(id: &str) -> String {
    format!("{RENDER_ROOT}\\{id}")
}

pub(crate) fn fx_key_of(id: &str) -> String {
    format!("{RENDER_ROOT}\\{id}\\FxProperties")
}

pub(crate) fn is_ours(clsid: &str) -> bool {
    clsid.eq_ignore_ascii_case(APO_CLSID)
}

pub(crate) fn is_vendor_clsid(clsid: &str) -> bool {
    !clsid.is_empty() && clsid != NULL_GUID && !is_ours(clsid)
}

pub(crate) fn clsids(value: Option<&Value>) -> Vec<&str> {
    match value {
        Some(Value::Str(s)) => vec![s.as_str()],
        Some(Value::List(l)) => l.iter().map(String::as_str).collect(),
        _ => Vec::new(),
    }
}

impl std::fmt::Display for Endpoint {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} ({})", self.name, self.device)
    }
}

impl Endpoint {
    /// `original` holds effect settings as they were before we changed them. The device is judged
    /// by those, so that it is treated the same way every time.
    pub(crate) fn read(reg: &impl Registry, id: &str, original: Option<&Snapshot>) -> Self {
        let key = key_of(id);
        let fx = fx_key_of(id);
        let props = format!("{key}\\Properties");

        let ours = |name: &str| clsids(reg.get(&fx, name).as_ref()).into_iter().any(is_ours);
        let vendor = |name: &str| {
            let value = match original.and_then(|o| o.get(name)) {
                Some(recorded) => recorded.clone(),
                None => reg.get(&fx, name),
            };
            clsids(value.as_ref()).into_iter().any(is_vendor_clsid)
        };
        let slots_with = |found: &dyn Fn(&str) -> bool| -> Vec<Slot> {
            Slot::ALL
                .into_iter()
                .filter(|s| found(s.single()) || s.chain().is_some_and(found))
                .collect()
        };

        Self {
            id: id.to_string(),
            name: reg.get_str(&props, ENDPOINT_NAME).unwrap_or_default(),
            device: reg.get_str(&props, DEVICE_NAME).unwrap_or_default(),
            active: reg.get_dword(&key, "DeviceState") == Some(1),
            combined_bluetooth: reg.get(&props, COMBINED_DEVICE).is_some(),
            headphones: reg
                .get_dword(&props, FORM_FACTOR)
                .is_some_and(|form| ON_THE_HEAD.contains(&form)),
            legacy_only: LEGACY_EFFECTS.into_iter().any(vendor)
                && !MODERN_EFFECTS.into_iter().any(vendor),
            attached: slots_with(&ours),
            vendor: slots_with(&vendor),
        }
    }

    /// Ways to attach, best first. Keeping the manufacturer's own effect always beats replacing it.
    pub fn attempts(&self) -> Vec<Attempt> {
        let slots = if self.legacy_only {
            [Slot::LegacyGlobal, Slot::Endpoint]
        } else if self.combined_bluetooth {
            [Slot::Mode, Slot::Endpoint]
        } else {
            [Slot::Endpoint, Slot::Mode]
        };
        let chained = slots.into_iter().map(|slot| Attempt {
            slot,
            replace_vendor: false,
        });
        let replacing = slots
            .into_iter()
            .filter(|slot| self.vendor.contains(slot) && slot.chain().is_some())
            .map(|slot| Attempt {
                slot,
                replace_vendor: true,
            });
        chained.chain(replacing).collect()
    }
}
