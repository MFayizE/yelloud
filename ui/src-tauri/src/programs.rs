//! Names of running programs, as people know them.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{LazyLock, Mutex};
use windows_sys::Win32::Foundation::CloseHandle;
use windows_sys::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows_sys::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
};

#[derive(Debug, Clone, PartialEq)]
pub struct Program {
    /// File name in lower case. Stays the same across updates, unlike the path.
    pub id: String,
    pub name: String,
}

pub fn system_sounds() -> Option<Program> {
    Some(Program { id: "system sounds".into(), name: "Windows sounds".into() })
}

/// `None` for our own helper, which plays something inaudible now and then.
pub fn of(process_id: u32) -> Option<Program> {
    /// By path. Reading a name from a file takes a while.
    static NAMES: LazyLock<Mutex<HashMap<String, String>>> = LazyLock::new(Mutex::default);

    let path = path_of(process_id)?;
    let file = Path::new(&path);
    let id = file.file_name()?.to_string_lossy().to_lowercase();
    if id == "yelloud-helper.exe" {
        return None;
    }
    let mut names = NAMES.lock().unwrap_or_else(|e| e.into_inner());
    let name = names.entry(path.clone()).or_insert_with(|| {
        let stem = file.file_stem().map(|s| s.to_string_lossy().into_owned());
        description(&path).or(stem).unwrap_or_default()
    });
    Some(Program { id, name: name.clone() })
}

fn path_of(process_id: u32) -> Option<String> {
    if process_id == 0 {
        return None;
    }
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, process_id);
        if process.is_null() {
            return None;
        }
        let mut text = [0_u16; 1024];
        let mut length = text.len() as u32;
        let found = QueryFullProcessImageNameW(process, 0, text.as_mut_ptr(), &mut length);
        CloseHandle(process);
        (found != 0).then(|| String::from_utf16_lossy(&text[..length as usize]))
    }
}

/// What the maker of a program calls it, like "Google Chrome" for chrome.exe.
fn description(path: &str) -> Option<String> {
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let path = wide(path);
    unsafe {
        let size = GetFileVersionInfoSizeW(path.as_ptr(), std::ptr::null_mut());
        // As 32-bit words, because the block has to be aligned.
        let mut info = vec![0_u32; size as usize / 4 + 1];
        if size == 0 || GetFileVersionInfoW(path.as_ptr(), 0, size, info.as_mut_ptr().cast()) == 0 {
            return None;
        }
        let query_bytes = |what: &str| -> Option<&[u8]> {
            let (mut at, mut length) = (std::ptr::null_mut(), 0);
            let what = wide(what);
            let ok = VerQueryValueW(info.as_ptr().cast(), what.as_ptr(), &mut at, &mut length);
            (ok != 0 && length > 0 && !at.is_null())
                .then(|| std::slice::from_raw_parts(at as *const u8, length as usize))
        };
        // Language and character set: VerQueryValueW returns byte length for Translation.
        let trans = query_bytes(r"\VarFileInfo\Translation")?;
        if trans.len() < 4 {
            return None;
        }
        let language = u16::from_ne_bytes([trans[0], trans[1]]);
        let charset = u16::from_ne_bytes([trans[2], trans[3]]);

        let query_utf16 = |what: &str| -> Option<Vec<u16>> {
            let (mut at, mut length) = (std::ptr::null_mut(), 0);
            let what = wide(what);
            let ok = VerQueryValueW(info.as_ptr().cast(), what.as_ptr(), &mut at, &mut length);
            if ok == 0 || length == 0 || at.is_null() {
                return None;
            }
            let ptr = at as *const u16;
            Some((0..length as usize).map(|i| ptr.add(i).read_unaligned()).collect())
        };
        let text = query_utf16(&format!(r"\StringFileInfo\{language:04x}{charset:04x}\FileDescription"))?;
        let text = String::from_utf16_lossy(&text);
        let text = text.trim_matches(|c: char| c == '\0' || c.is_whitespace());
        (!text.is_empty()).then(|| text.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs_are_called_what_their_maker_calls_them() {
        let explorer = format!(r"{}\explorer.exe", std::env::var("SystemRoot").unwrap());
        assert!(description(&explorer).unwrap().contains("Explorer"));
        assert_eq!(description(r"C:\no such file.exe"), None);
    }

    #[test]
    fn a_running_program_is_found() {
        let me = of(std::process::id()).unwrap();
        assert!(me.id.ends_with(".exe") && !me.name.is_empty());
        assert_eq!(of(0), None);
    }
}
