//! Starting with the operating system, for the current user only.

use crate::platform;
use std::io;

/// Tells the app to stay in the tray.
pub const IN_BACKGROUND: &str = "--background";

pub fn is_on() -> bool {
    platform::autostart_is_on()
}

pub fn set(on: bool) -> io::Result<()> {
    platform::set_autostart(on, IN_BACKGROUND)
}
