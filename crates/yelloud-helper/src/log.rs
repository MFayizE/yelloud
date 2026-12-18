//! A short log next to the program. That folder is writable for administrators only, so nobody can
//! trick a service with system rights into writing somewhere else.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::os::windows::fs::OpenOptionsExt;
use std::path::PathBuf;
use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;
use windows_sys::Win32::System::SystemInformation::GetLocalTime;

const MAX_BYTES: u64 = 256 * 1024;

pub fn path() -> Option<PathBuf> {
    Some(std::env::current_exe().ok()?.with_file_name("helper.log"))
}

pub struct Log(Option<File>);

impl Log {
    pub fn open() -> Self {
        let file = path().and_then(|path| {
            if path.symlink_metadata().ok().is_some_and(|m| m.file_type().is_symlink()) {
                return None;
            }
            let full = path.metadata().is_ok_and(|m| m.len() > MAX_BYTES);
            let mut how = OpenOptions::new();
            how.create(true).custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
            if full { how.write(true).truncate(true) } else { how.append(true) };
            how.open(path).ok()
        });
        Self(file)
    }

    pub fn line(&mut self, text: impl std::fmt::Display) {
        let Some(file) = &mut self.0 else { return };
        let mut t = unsafe { std::mem::zeroed() };
        unsafe { GetLocalTime(&mut t) };
        let _ = writeln!(
            file,
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02}  {text}",
            t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
        );
    }
}
