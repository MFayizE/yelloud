//! What the windows and the tray show, and everything that can be changed from them.

use crate::booster::{Booster, HearingView};
use crate::headphones::{self, Headphone};
use crate::mixer::{self, App};
use crate::scale::step;
use crate::settings::{Appearance, Band, DeviceSettings, Equalizer, Sound};
use crate::status::StatusLine;
use crate::updates::{self, UpdateView};
use crate::{autostart, panes, shortcuts, tray};
use yelloud_endpoints::helper::{self, Command};
use serde::Serialize;
use std::sync::{Mutex, MutexGuard};
use tauri::{AppHandle, Emitter, Manager, WebviewWindow};
use windows_sys::core::{w, PCWSTR};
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
    pub apps: Vec<App>,
    pub tuning: Option<Measured>,
    /// What the headphone in use probably is.
    pub guess: Option<Headphone>,
    pub equalizer: Equalizer,
    pub curves: Vec<Curve>,
    pub hearing: HearingView,
    pub theme: Appearance,
    pub find_updates: bool,
    pub update: UpdateView,
    pub version: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Measured {
    pub name: String,
    pub by: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Curve {
    pub name: String,
    pub bands: Vec<Band>,
}

pub struct State {
    pub booster: Mutex<Booster>,
    /// Filled by the mixer.
    pub apps: Mutex<Vec<App>>,
    sent: Mutex<Option<View>>,
}

impl State {
    pub fn new(booster: Booster) -> Self {
        Self { booster: Mutex::new(booster), apps: Mutex::default(), sent: Mutex::new(None) }
    }
}

/// Never held while a window or the tray is asked for something: those answer on the main thread,
/// which may be waiting for this. A panic elsewhere must not take the volume control down.
pub fn booster(app: &AppHandle) -> MutexGuard<'_, Booster> {
    app.state::<State>().inner().booster.lock().unwrap_or_else(|e| e.into_inner())
}

fn look(app: &AppHandle) -> View {
    let update = updates::shown(app);
    let autostart = autostart::is_on();
    let apps = app.state::<State>().apps.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let mut booster = booster(app);
    let settings = booster.settings();
    let preferences = booster.preferences().clone();
    View {
        device: booster.device_name().to_string(),
        guess: headphones::guess_once(booster.device_name()),
        level: settings.volume.round(),
        muted: settings.muted,
        mode: settings.sound,
        night: settings.night,
        paused: booster.is_paused(),
        status: booster.status(),
        autostart,
        shortcuts: preferences.shortcuts,
        show_hint: !preferences.hint_seen,
        apps,
        tuning: settings.tuning.map(|t| Measured { name: t.headphone, by: t.by }),
        equalizer: settings.equalizer,
        curves: booster
            .curves()
            .iter()
            .map(|(name, bands)| Curve { name: name.clone(), bands: bands.clone() })
            .collect(),
        hearing: booster.hearing(),
        theme: preferences.theme,
        find_updates: preferences.find_updates,
        update,
        version: app.package_info().version.to_string(),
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
    mixer::look(app);
    show(app);
}

/// Whoever changes a level or mutes wants to hear it, so that ends a pause.
fn resume(app: &AppHandle) {
    let mut booster = booster(app);
    if booster.is_paused() {
        booster.pause(false);
    }
}

/// Back to how it was recorded.
pub fn reset(app: &AppHandle) {
    resume(app);
    change(app, |s| (s.volume, s.muted) = (100.0, false));
}

/// For wheel and shortcuts, where the hand is not in a window that shows the result.
pub fn nudge(app: &AppHandle, by: f32) {
    resume(app);
    change(app, |s| {
        s.volume = step(s.volume.round(), by);
        s.muted = false;
    });
    panes::glance(app);
}

pub fn toggle_mute(app: &AppHandle) {
    resume(app);
    change(app, |s| s.muted = !s.muted);
    panes::glance(app);
}

pub fn pause(app: &AppHandle, paused: Option<bool>) {
    let mut booster = booster(app);
    let paused = paused.unwrap_or(!booster.is_paused());
    booster.pause(paused);
    drop(booster);
    mixer::look(app);
    show(app);
}

#[tauri::command(async)]
pub fn get_view(app: AppHandle) -> View {
    // The programs are only kept up to date while someone is looking.
    mixer::look(&app);
    look(&app)
}

#[tauri::command(async)]
pub fn drawn(window: WebviewWindow) {
    panes::show_when_drawn(&window);
}

#[tauri::command(async)]
pub fn set_level(app: AppHandle, level: f32) {
    resume(&app);
    change(&app, |s| {
        s.volume = level;
        s.muted = false;
    });
}

#[tauri::command(async)]
pub fn set_muted(app: AppHandle, muted: bool) {
    resume(&app);
    change(&app, |s| s.muted = muted);
}

#[tauri::command(async)]
pub fn set_paused(app: AppHandle, paused: bool) {
    pause(&app, Some(paused));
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
pub fn set_app_level(app: AppHandle, id: String, level: Option<f32>) {
    resume(&app);
    booster(&app).set_program(&id, level);
    mixer::look(&app);
}

#[tauri::command(async)]
pub fn find_headphones(query: String) -> Vec<Headphone> {
    headphones::find(&query, 40)
}

#[tauri::command(async)]
pub fn set_tuning(app: AppHandle, id: Option<usize>) {
    let tuning = id.and_then(headphones::tuning);
    change(&app, |s| s.tuning = tuning);
}

#[tauri::command(async)]
pub fn set_equalizer(app: AppHandle, equalizer: Equalizer) {
    change(&app, |s| s.equalizer = equalizer);
}

/// Saves the present curve under a name.
#[tauri::command(async)]
pub fn keep_curve(app: AppHandle, name: String) {
    let name: String = name.trim().chars().take(40).collect();
    if !name.is_empty() {
        let mut booster = booster(&app);
        let bands = booster.settings().equalizer.bands;
        booster.set_curve(&name, Some(bands));
    }
    show(&app);
}

#[tauri::command(async)]
pub fn drop_curve(app: AppHandle, name: String) {
    booster(&app).set_curve(&name, None);
    show(&app);
}

/// Leaves equalizer and tuning out while a button is held.
#[tauri::command(async)]
pub fn compare(app: AppHandle, flat: bool) {
    booster(&app).compare(flat);
}

#[tauri::command(async)]
pub fn set_protect(app: AppHandle, on: bool) {
    booster(&app).change_preferences(|p| p.protect_hearing = on);
    show(&app);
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
pub fn set_theme(app: AppHandle, theme: Appearance) {
    booster(&app).change_preferences(|p| p.theme = theme);
    panes::use_theme(&app, theme);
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
    run(w!("runas"), &exe.with_file_name("yelloud-helper.exe").to_string_lossy(), w!("install"));
}

/// Opens a page in the browser.
pub fn open(address: &str, end: &str) {
    run(w!("open"), &format!("{address}{end}"), std::ptr::null());
}

fn run(how: PCWSTR, what: &str, with: PCWSTR) {
    let what: Vec<u16> = what.encode_utf16().chain([0]).collect();
    let none = std::ptr::null();
    unsafe { ShellExecuteW(std::ptr::null_mut(), how, what.as_ptr(), with, none, SW_SHOWNORMAL) };
}
