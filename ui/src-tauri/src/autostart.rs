//! Starting with Windows, for the current user only.

use std::io;
use winreg::enums::HKEY_CURRENT_USER;
use winreg::RegKey;

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const NAME: &str = "Yelloud";
/// Up to version 0.6. The installer moves the entry over.
const OLD_NAME: &str = "Open Sound Booster";
/// Tells the app to stay in the tray.
pub const IN_BACKGROUND: &str = "--background";

pub fn is_on() -> bool {
    RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(RUN)
        .is_ok_and(|key| key.get_raw_value(NAME).is_ok())
}

pub fn set(on: bool) -> io::Result<()> {
    let (key, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(RUN)?;
    let _ = key.delete_value(OLD_NAME);
    if on {
        let exe = std::env::current_exe()?;
        key.set_value(NAME, &format!("\"{}\" {IN_BACKGROUND}", exe.display()))
    } else {
        match key.delete_value(NAME) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }
}
