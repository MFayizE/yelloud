//! What the windows and the tray show, and everything that can be changed from them.

use crate::booster::Booster;
use crate::settings::{DeviceSettings, Sound};
use crate::status::StatusLine;
use crate::{autostart, panes, shortcuts, tray};
use osb_endpoints::helper::{self, Command};
use serde::Serialize;
use std::sync::{Mutex, MutexGuard};
use tauri::{AppHandle, Emitter, Manager, WebviewWindow};
use windows_sys::core::w;
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct View {
    pub device: String,
    pub level: f32,
    pub muted: bool,
    pub mode: Sound,
    pub night: bool,
    pub paused: bool,
    pub status: StatusLine,
    pub autostart: bool,
    pub shortcuts: bool,
    pub show_hint: bool,
    pub version: &'static str,
}

pub struct State {
    pub booster: Mutex<Booster>,
    sent: Mutex<Option<View>>,
}

impl State {
    pub fn new(booster: Booster) -> Self {
        Self { booster: Mutex::new(booster), sent: Mutex::new(None) }
    }
}

/// Never held while a window or the tray is asked for something: those answer on the main thread,
/// which may be waiting for this. A panic elsewhere must not take the volume control down.
pub fn booster(app: &AppHandle) -> MutexGuard<'_, Booster> {
    app.state::<State>().inner().booster.lock().unwrap_or_else(|e| e.into_inner())
}

fn look(app: &AppHandle) -> View {
    let autostart = autostart::is_on();
    let mut booster = booster(app);
    let settings = booster.settings();
    let preferences = booster.preferences().clone();
    View {
        device: booster.device_name().to_string(),
        level: settings.volume.round(),
        muted: settings.muted,
        mode: settings.sound,
        night: settings.night,
        paused: booster.is_paused(),
        status: booster.status(),
        autostart,
        shortcuts: preferences.shortcuts,
        show_hint: !preferences.hint_seen,
        version: env!("CARGO_PKG_VERSION"),
    }
}

/// Tells the windows and the tray, if there is anything new.
pub fn show(app: &AppHandle) {
    let view = look(app);
    let state = app.state::<State>();
    let before = state.sent.lock().unwrap().replace(view.clone());
    if before.as_ref() != Some(&view) {
        let _ = app.emit("view", &view);
    }
    tray::show(app, &view);
}

/// Changes the settings of the device in use.
pub fn change(app: &AppHandle, how: impl FnOnce(&mut DeviceSettings)) {
    booster(app).change(how);
    show(app);
}

/// One step louder or quieter. Stops at 100% on the way, so nobody passes it by accident.
fn step(level: f32, by: f32) -> f32 {
    let next = level + by;
    if (level < 100.0 && next > 100.0) || (level > 100.0 && next < 100.0) {
        100.0
    } else {
        next.clamp(0.0, 500.0)
    }
}

/// For wheel and shortcuts, where the hand is not in a window that shows the result.
pub fn nudge(app: &AppHandle, by: f32) {
    change(app, |s| {
        s.volume = step(s.volume.round(), by);
        s.muted = false;
    });
    panes::glance(app);
}

pub fn toggle_mute(app: &AppHandle) {
    change(app, |s| s.muted = !s.muted);
    panes::glance(app);
}

pub fn pause(app: &AppHandle, paused: Option<bool>) {
    let mut booster = booster(app);
    let paused = paused.unwrap_or(!booster.is_paused());
    booster.pause(paused);
    drop(booster);
    show(app);
}

#[tauri::command(async)]
pub fn get_view(app: AppHandle) -> View {
    look(&app)
}

#[tauri::command(async)]
pub fn drawn(window: WebviewWindow) {
    panes::show_when_drawn(&window);
}

#[tauri::command(async)]
pub fn set_level(app: AppHandle, level: f32) {
    change(&app, |s| {
        s.volume = level;
        s.muted = false;
    });
}

#[tauri::command(async)]
pub fn set_muted(app: AppHandle, muted: bool) {
    change(&app, |s| s.muted = muted);
}

#[tauri::command(async)]
pub fn set_mode(app: AppHandle, mode: Sound) {
    change(&app, |s| s.sound = mode);
}

#[tauri::command(async)]
pub fn set_night(app: AppHandle, night: bool) {
    change(&app, |s| s.night = night);
}

#[tauri::command(async)]
pub fn set_autostart(app: AppHandle, on: bool) {
    // What is shown afterwards is what Windows really has, in case it refused.
    let _ = autostart::set(on);
    show(&app);
}

#[tauri::command(async)]
pub fn set_shortcuts(app: AppHandle, on: bool) {
    booster(&app).change_preferences(|p| p.shortcuts = on);
    shortcuts::set(&app, on);
    show(&app);
}

#[tauri::command(async)]
pub fn hint_seen(app: AppHandle) {
    booster(&app).change_preferences(|p| p.hint_seen = true);
    show(&app);
}

#[tauri::command(async)]
pub fn open_window(app: AppHandle) {
    panes::hide_popup(&app);
    panes::open_main(&app);
}

#[tauri::command(async)]
pub fn fit_popup(app: AppHandle, height: f64) {
    panes::fit_popup(&app, height);
}

/// Does what the button next to a problem promises. The helper repairs without asking anyone for
/// permission. Only if it is gone does setup have to run again, which needs an administrator.
#[tauri::command(async)]
pub fn solve(app: AppHandle) {
    if booster(&app).is_paused() {
        return pause(&app, Some(false));
    }
    if helper::is_running() {
        let _ = helper::send(Command::Repair);
        return;
    }
    let Ok(exe) = std::env::current_exe() else { return };
    let setup = exe.with_file_name("osb-helper.exe");
    let setup: Vec<u16> = setup.to_string_lossy().encode_utf16().chain([0]).collect();
    let none = std::ptr::null();
    unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            w!("runas"),
            setup.as_ptr(),
            w!("install"),
            none,
            SW_SHOWNORMAL,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::step;

    #[test]
    fn steps_stop_at_100_in_both_directions() {
        assert_eq!(step(98.0, 5.0), 100.0);
        assert_eq!(step(103.0, -5.0), 100.0);
        assert_eq!(step(100.0, 5.0), 105.0);
        assert_eq!(step(100.0, -5.0), 95.0);
        assert_eq!((step(498.0, 5.0), step(2.0, -5.0)), (500.0, 0.0));
    }
}
