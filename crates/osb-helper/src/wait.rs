//! Waiting for several things at once, without using any processor time.

use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::{null, null_mut};
use std::time::Duration;
use windows_sys::Win32::Foundation::{HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegNotifyChangeKeyValue, RegOpenKeyExW, HKEY, HKEY_LOCAL_MACHINE, KEY_NOTIFY,
    REG_NOTIFY_CHANGE_LAST_SET, REG_NOTIFY_CHANGE_NAME, REG_NOTIFY_THREAD_AGNOSTIC,
};
use windows_sys::Win32::System::Threading::{
    CreateEventW, ResetEvent, SetEvent, WaitForMultipleObjects, INFINITE,
};

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// A Windows event. Stays set until [`Event::reset`].
pub struct Event(OwnedHandle);

impl Event {
    pub fn new() -> io::Result<Self> {
        let handle = unsafe { CreateEventW(null(), 1, 0, null()) };
        if handle.is_null() {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(unsafe { OwnedHandle::from_raw_handle(handle) }))
    }

    pub fn raw(&self) -> HANDLE {
        self.0.as_raw_handle()
    }

    pub fn set(&self) {
        unsafe { SetEvent(self.raw()) };
    }

    pub fn reset(&self) {
        unsafe { ResetEvent(self.raw()) };
    }
}

/// Index of the first event that is set, or `None` when the time is up first.
pub fn wait_any(events: &[&Event], timeout: Option<Duration>) -> io::Result<Option<usize>> {
    let handles: Vec<HANDLE> = events.iter().map(|e| e.raw()).collect();
    let ms = timeout.map_or(INFINITE, |t| t.as_millis() as u32);
    let count = handles.len() as u32;
    match unsafe { WaitForMultipleObjects(count, handles.as_ptr(), 0, ms) } {
        WAIT_TIMEOUT => Ok(None),
        n if n - WAIT_OBJECT_0 < count => Ok(Some((n - WAIT_OBJECT_0) as usize)),
        _ => Err(io::Error::last_os_error()),
    }
}

/// Notices changes to a key below `HKEY_LOCAL_MACHINE`.
pub struct RegistryWatch {
    path: Vec<u16>,
    with_subkeys: bool,
    key: HKEY,
    pub changed: Event,
}

impl RegistryWatch {
    pub fn new(path: &str, with_subkeys: bool) -> io::Result<Self> {
        let mut watch = Self {
            path: wide(path),
            with_subkeys,
            key: null_mut(),
            changed: Event::new()?,
        };
        watch.arm();
        Ok(watch)
    }

    /// Windows reports one change and then forgets the request, so this is needed after each one.
    /// Nothing is watched while the key does not exist.
    pub fn arm(&mut self) {
        self.close();
        self.changed.reset();
        unsafe {
            let path = self.path.as_ptr();
            if RegOpenKeyExW(HKEY_LOCAL_MACHINE, path, 0, KEY_NOTIFY, &mut self.key) != 0 {
                self.key = null_mut();
                return;
            }
            let what = REG_NOTIFY_CHANGE_NAME | REG_NOTIFY_CHANGE_LAST_SET | REG_NOTIFY_THREAD_AGNOSTIC;
            let below = self.with_subkeys as i32;
            if RegNotifyChangeKeyValue(self.key, below, what, self.changed.raw(), 1) != 0 {
                self.close();
            }
        }
    }

    pub fn is_armed(&self) -> bool {
        !self.key.is_null()
    }

    pub fn has_changed(&self) -> bool {
        matches!(wait_any(&[&self.changed], Some(Duration::ZERO)), Ok(Some(_)))
    }

    fn close(&mut self) {
        if self.is_armed() {
            unsafe { RegCloseKey(self.key) };
            self.key = null_mut();
        }
    }
}

impl Drop for RegistryWatch {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_set_event_wins() {
        let (a, b) = (Event::new().unwrap(), Event::new().unwrap());
        let now = Some(Duration::ZERO);
        assert_eq!(wait_any(&[&a, &b], now).unwrap(), None);
        b.set();
        assert_eq!(wait_any(&[&a, &b], now).unwrap(), Some(1));
        a.set();
        assert_eq!(wait_any(&[&a, &b], now).unwrap(), Some(0));
        a.reset();
        assert_eq!(wait_any(&[&a, &b], None).unwrap(), Some(1));
    }

    #[test]
    fn a_missing_key_is_not_watched_and_not_an_error() {
        let mut watch = RegistryWatch::new(r"SOFTWARE\OpenSoundBooster\No such key", true).unwrap();
        assert!(!watch.is_armed() && !watch.has_changed());
        watch.arm();
        assert!(!watch.has_changed());
    }

    #[test]
    fn watching_an_existing_key_starts_unchanged() {
        let mut watch = RegistryWatch::new(osb_endpoints::RENDER_ROOT, true).unwrap();
        assert!(watch.is_armed());
        watch.arm();
        assert!(watch.is_armed());
    }
}
