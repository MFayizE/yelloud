//! Windows implementation of the `platform` boundary.

use std::io;
use tauri::WebviewWindow;
use windows_sys::core::{w, PCWSTR};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::HiDpi::{GetDpiForSystem, GetSystemMetricsForDpi};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    ShowWindow, SM_CXSMICON, SW_HIDE, SW_SHOWNOACTIVATE, SW_SHOWNORMAL,
};
use winreg::enums::HKEY_CURRENT_USER;
use winreg::RegKey;

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const APP_NAME: &str = "Yelloud";

fn shell_execute(verb: PCWSTR, target: &str, args: PCWSTR) {
    let what: Vec<u16> = target.encode_utf16().chain([0]).collect();
    let none = std::ptr::null();
    unsafe {
        ShellExecuteW(std::ptr::null_mut(), verb, what.as_ptr(), args, none, SW_SHOWNORMAL);
    }
}

fn is_safe_https_url(url: &str) -> bool {
    url.starts_with("https://") && !url.chars().any(char::is_control)
}

/// Opens an HTTPS URL in the user's default browser. Non-HTTPS schemes are rejected.
pub fn open_url(url: &str) {
    if !is_safe_https_url(url) {
        return;
    }
    shell_execute(w!("open"), url, std::ptr::null());
}

/// Launches an executable with UAC elevation (`runas`).
pub fn run_elevated(exe: &str, args: &str) {
    let wide_args: Vec<u16> = args.encode_utf16().chain([0]).collect();
    shell_execute(w!("runas"), exe, wide_args.as_ptr());
}

/// Hides a window via Win32 `ShowWindow` (needed when it was shown without activating).
pub fn hide_window(window: &WebviewWindow) {
    if let Ok(handle) = window.hwnd() {
        unsafe { ShowWindow(handle.0 as HWND, SW_HIDE) };
    }
}

/// Shows a window without stealing keyboard focus from the active application.
pub fn show_window_no_activate(window: &WebviewWindow) {
    if let Ok(handle) = window.hwnd() {
        unsafe { ShowWindow(handle.0 as HWND, SW_SHOWNOACTIVATE) };
    }
}

/// Tray icon pixel dimension for the current system DPI.
pub fn tray_icon_size() -> u32 {
    let size = unsafe { GetSystemMetricsForDpi(SM_CXSMICON, GetDpiForSystem()) };
    size.clamp(16, 64) as u32
}

/// Whether the Windows taskbar currently uses the light theme.
pub fn taskbar_is_light() -> bool {
    let read = || -> io::Result<u32> {
        RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize")?
            .get_value("SystemUsesLightTheme")
    };
    read().unwrap_or(0) != 0
}

pub fn autostart_is_on() -> bool {
    RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(RUN_KEY)
        .is_ok_and(|key| key.get_raw_value(APP_NAME).is_ok())
}

pub fn set_autostart(on: bool, flag: &str) -> io::Result<()> {
    let (key, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(RUN_KEY)?;
    if on {
        let exe = std::env::current_exe()?;
        key.set_value(APP_NAME, &format!("\"{}\" {flag}", exe.display()))
    } else {
        match key.delete_value(APP_NAME) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::is_safe_https_url;

    #[test]
    fn open_url_only_allows_https_without_control_chars() {
        assert!(is_safe_https_url("https://github.com/MFayizE/yelloud/releases/tag/v1.0.3"));
        assert!(!is_safe_https_url("http://example.com"));
        assert!(!is_safe_https_url("file:///C:/Windows/System32/calc.exe"));
        assert!(!is_safe_https_url("javascript:alert(1)"));
        assert!(!is_safe_https_url("https://example.com/\r\ncalc.exe"));
    }
}
