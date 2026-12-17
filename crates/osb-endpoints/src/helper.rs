//! How the app and the background helper talk to each other.
//!
//! The helper runs with system rights, so it takes no input beyond two numbered service controls,
//! which Windows lets every signed-in user send. It answers by writing its state to `HKLM`, where
//! ordinary programs can read it but not fake it.

use crate::backup::PRODUCT_KEY;
use crate::registry::{Registry, Value};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io;
use windows_service::service::{ServiceAccess, ServiceState, UserEventCode};
use windows_service::service_manager::{ServiceManager, ServiceManagerAccess};

pub const SERVICE_NAME: &str = "OpenSoundBoosterHelper";
const STATUS_VALUE: &str = "Helper";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum Command {
    /// Something seems wrong. Look, but do not interrupt sound.
    Check = 128,
    /// The user asked for it: fix everything now, even if sound stops for a moment.
    Repair = 129,
}

impl Command {
    pub fn code(self) -> UserEventCode {
        UserEventCode::from_raw(self as u32).expect("user controls are 128 to 255")
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Activity {
    #[default]
    Idle,
    Fixing,
    /// Needs to restart audio, and holds back until nothing is playing.
    WaitingForQuiet,
}

/// Why the helper took the booster out of Windows audio altogether.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Stopped {
    /// The Windows audio engine kept crashing.
    Crashes,
    /// Windows or an antivirus program refuses to load our DLL.
    Blocked,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DeviceState {
    Works,
    /// Set up, but not connected, so nobody has seen it work yet.
    Prepared,
    /// Set up, and starts working once audio restarts.
    NeedsRestart,
    /// Set up, but nothing could be played to check it.
    Untested,
    /// Effects are turned off for this device in the Windows sound settings.
    SwitchedOff,
    Unsupported,
    /// Another program keeps taking us out.
    Contested,
    /// Windows refused the change.
    Failed,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct HelperStatus {
    pub activity: Activity,
    pub stopped: Option<Stopped>,
    /// When audio was last changed or restarted, in seconds since 1970.
    pub last_change: u64,
    /// By registry key name of the device.
    pub devices: BTreeMap<String, DeviceState>,
}

impl HelperStatus {
    pub fn load(reg: &impl Registry) -> Self {
        reg.get_str(PRODUCT_KEY, STATUS_VALUE)
            .and_then(|json| serde_json::from_str(&json).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, reg: &impl Registry) -> io::Result<()> {
        reg.create_key(PRODUCT_KEY)?;
        reg.set(PRODUCT_KEY, STATUS_VALUE, &Value::Str(serde_json::to_string(self)?))
    }
}

fn open(name: &str, access: ServiceAccess) -> windows_service::Result<windows_service::service::Service> {
    ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)?
        .open_service(name, access)
}

/// `None` when there is no such service.
pub fn service_state(name: &str) -> Option<ServiceState> {
    let service = open(name, ServiceAccess::QUERY_STATUS).ok()?;
    Some(service.query_status().ok()?.current_state)
}

pub fn is_running() -> bool {
    service_state(SERVICE_NAME) == Some(ServiceState::Running)
}

pub fn send(command: Command) -> io::Result<()> {
    open(SERVICE_NAME, ServiceAccess::USER_DEFINED_CONTROL)
        .and_then(|s| s.notify(command.code()))
        .map(drop)
        .map_err(io::Error::other)
}
