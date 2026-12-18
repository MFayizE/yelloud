//! Operating-system integration boundary.
//!
//! Keeps Win32 FFI, registry access, shell execution, and unmanaged window helpers out of
//! platform-independent application modules (`view`, `icon`, `panes`, `autostart`, `booster`).

#[cfg(windows)]
mod windows;

#[cfg(windows)]
pub use windows::{
    autostart_is_on, hide_window, open_url, run_elevated, set_autostart, show_window_no_activate,
    taskbar_is_light, tray_icon_size,
};
