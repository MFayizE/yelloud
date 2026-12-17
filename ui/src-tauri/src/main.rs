#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod autostart;
mod booster;
mod settings;
mod status;

use booster::{Booster, Observation};
use osb_dsp::BoosterParams;
use osb_endpoints::helper::{self, Command};
use osb_win_engine::{
    list_render_devices, AudioDeviceInfo, EngineTelemetry, PreviewPlayer, PreviewSource,
    SharedEngineState,
};
use serde::Serialize;
use settings::{DeviceSettings, Sound};
use status::StatusLine;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, RunEvent, State, WindowEvent, Wry};
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

struct AppState {
    booster: Mutex<Booster>,
    engine: Arc<SharedEngineState>,
    preview: Mutex<Option<PreviewPlayer>>,
}

/// A panic elsewhere must not take the volume control down with it.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// Menu entries that show a state.
struct Checks {
    night: CheckMenuItem<Wry>,
    autostart: CheckMenuItem<Wry>,
}

#[derive(Serialize)]
struct UiSettingsSnapshot {
    device: String,
    volume_percent: f32,
    preset_id: u32,
    night: bool,
    bypass: bool,
    ceiling_dbtp: f32,
    active_mode: &'static str,
    status: StatusLine,
    sample_rate: u32,
    live: bool,
    telemetry: EngineTelemetry,
}

/// Changes the settings of the device in use, from wherever: window, tray or shortcut.
fn change(app: &AppHandle, how: impl FnOnce(&mut DeviceSettings)) -> DeviceSettings {
    let state = app.state::<AppState>();
    let mut booster = lock(&state.booster);
    booster.change(how);
    set_up_test_tone(&state.engine, &booster);
    booster.settings()
}

/// The test tone is processed here only as long as the effect is not in place.
fn set_up_test_tone(engine: &SharedEngineState, booster: &Booster) {
    let bypass = booster.bypass();
    engine.set_params(BoosterParams { bypass, ..booster.settings().to_params() });
}

/// For changes made outside the window, which then has to catch up.
fn change_and_tell(app: &AppHandle, how: impl FnOnce(&mut DeviceSettings)) {
    change(app, how);
    show_state(app);
}

fn toggle_bypass(app: &AppHandle) {
    let state = app.state::<AppState>();
    let mut booster = lock(&state.booster);
    let bypass = !booster.bypass();
    booster.set_bypass(bypass);
    set_up_test_tone(&state.engine, &booster);
    drop(booster);
    show_state(app);
}

fn show_state(app: &AppHandle) {
    let night = lock(&app.state::<AppState>().booster).settings().night;
    if let Some(checks) = app.try_state::<Checks>() {
        let _ = checks.night.set_checked(night);
    }
    let _ = app.emit("osb-state-changed", ());
}

#[tauri::command]
fn get_snapshot(state: State<'_, AppState>) -> UiSettingsSnapshot {
    let previewing = lock(&state.preview).is_some();
    let mut booster = lock(&state.booster);
    let settings = booster.settings();
    let live = booster.is_live();
    let set_up = booster.is_set_up();
    state.engine.set_system_apo_active(set_up);

    let mut telemetry = EngineTelemetry::default();
    let mut sample_rate = 0;
    if let Some(meters) = booster.meters().filter(|_| live) {
        // Anything else in shared memory is left over from earlier playback.
        let read = |bits: &AtomicU32| f32::from_bits(bits.load(Ordering::Relaxed));
        telemetry = EngineTelemetry {
            input_momentary_lufs: read(&meters.input_lufs_bits),
            output_momentary_lufs: read(&meters.output_lufs_bits),
            output_short_term_lufs: read(&meters.short_term_lufs_bits),
            output_true_peak_dbtp: read(&meters.true_peak_dbtp_bits),
            agc_gain_db: read(&meters.agc_gain_db_bits),
            limiter_gr_db: read(&meters.limiter_gr_db_bits),
            is_running: true,
        };
        sample_rate = meters.sample_rate.load(Ordering::Relaxed);
    } else if previewing {
        telemetry = state.engine.telemetry();
    }

    UiSettingsSnapshot {
        device: booster.device_name().to_string(),
        volume_percent: settings.volume,
        preset_id: settings.sound as u32,
        night: settings.night,
        bypass: booster.bypass(),
        ceiling_dbtp: settings.ceiling_db,
        active_mode: match (previewing, set_up) {
            (true, _) => "preview",
            (false, true) => "system-apo",
            (false, false) => "idle",
        },
        status: booster.status(),
        sample_rate,
        live,
        telemetry,
    }
}

#[tauri::command]
fn get_devices() -> Result<Vec<AudioDeviceInfo>, String> {
    list_render_devices().map_err(|e| e.to_string())
}

#[tauri::command]
fn set_volume(percent: f32, app: AppHandle) -> f32 {
    change(&app, |s| s.volume = percent).volume
}

#[tauri::command]
fn set_preset(preset_id: u32, app: AppHandle) {
    change(&app, |s| s.sound = Sound::from_id(preset_id));
}

#[tauri::command]
fn set_night(night: bool, app: AppHandle) {
    change_and_tell(&app, |s| s.night = night);
}

#[tauri::command]
fn set_ceiling(ceiling_dbtp: f32, app: AppHandle) {
    change(&app, |s| s.ceiling_db = ceiling_dbtp);
}

#[tauri::command]
fn set_bypass(bypass: bool, state: State<'_, AppState>) {
    let mut booster = lock(&state.booster);
    booster.set_bypass(bypass);
    set_up_test_tone(&state.engine, &booster);
}

/// Repairs everything now. The helper does it without asking anyone for permission. Only if it is
/// gone does setup have to run again, which needs an administrator.
#[tauri::command]
fn fix_now() -> Result<(), String> {
    if helper::is_running() {
        return helper::send(Command::Repair).map_err(|e| e.to_string());
    }
    let setup = std::env::current_exe()
        .map_err(|e| e.to_string())?
        .with_file_name("osb-helper.exe");
    if !setup.exists() {
        return Err("Part of Open Sound Booster is missing. Please install it again.".into());
    }
    let setup: Vec<u16> = setup.to_string_lossy().encode_utf16().chain([0]).collect();
    let h = unsafe {
        ShellExecuteW(
            HWND::default(),
            w!("runas"),
            PCWSTR(setup.as_ptr()),
            w!("install"),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    if (h.0 as isize) <= 32 {
        return Err("This needs an administrator's permission.".into());
    }
    Ok(())
}

#[tauri::command]
fn start_preview(target_device_id: String, state: State<'_, AppState>) -> Result<(), String> {
    set_up_test_tone(&state.engine, &lock(&state.booster));
    let mut preview = lock(&state.preview);
    *preview = None;
    let engine = Arc::clone(&state.engine);
    let player = PreviewPlayer::start(target_device_id, PreviewSource::ReferenceChord, engine);
    *preview = Some(player.map_err(|e| e.to_string())?);
    Ok(())
}

#[tauri::command]
fn stop_audio(state: State<'_, AppState>) {
    *lock(&state.preview) = None;
}

fn show_main_window(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

/// Tells the audio engine every second that the app is here, and keeps an eye on the device in
/// use. Runs whether or not the window is open.
fn keep_in_touch(app: AppHandle) {
    loop {
        let seen = Observation::make();
        let switched = lock(&app.state::<AppState>().booster).tick(seen);
        if switched {
            show_state(&app);
        }
        std::thread::sleep(Duration::from_secs(1));
    }
}

/// Work without the window. Another program may own a combination already, which is no problem.
fn register_shortcuts(app: &AppHandle) {
    let keys = Modifiers::CONTROL | Modifiers::ALT;
    let on = |code: Code, action: fn(&AppHandle)| {
        let _ = app.global_shortcut().on_shortcut(
            Shortcut::new(Some(keys), code),
            move |app, _, event| {
                if event.state() == ShortcutState::Pressed {
                    action(app);
                }
            },
        );
    };
    on(Code::ArrowUp, |app| change_and_tell(app, |s| s.volume += 10.0));
    on(Code::ArrowDown, |app| change_and_tell(app, |s| s.volume -= 10.0));
    on(Code::KeyB, toggle_bypass);
}

fn build_tray(app: &AppHandle) -> tauri::Result<()> {
    let item = |id: &str, text: &str| MenuItem::with_id(app, id, text, true, None::<&str>);
    let check = |id: &str, text: &str, on: bool| {
        CheckMenuItem::with_id(app, id, text, true, on, None::<&str>)
    };
    let checks = Checks {
        night: check("night", "Night mode", false)?,
        autostart: check("autostart", "Start with Windows", autostart::is_on())?,
    };
    let menu = Menu::with_items(
        app,
        &[
            &item("show", "Open Sound Booster")?,
            &PredefinedMenuItem::separator(app)?,
            &item("up", "Boost +25%")?,
            &item("down", "Decrease -25%")?,
            &item("reset", "Reset to 100% (Unity)")?,
            &checks.night,
            &item("bypass", "Toggle Bypass")?,
            &PredefinedMenuItem::separator(app)?,
            &checks.autostart,
            &item("quit", "Quit (turns the boost off)")?,
        ],
    )?;
    app.manage(checks);

    let icon = app.default_window_icon().cloned().expect("default window icon must exist");
    TrayIconBuilder::with_id("main-tray")
        .icon(icon)
        .tooltip("Open Sound Booster")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "show" => show_main_window(app),
            "up" => change_and_tell(app, |s| s.volume += 25.0),
            "down" => change_and_tell(app, |s| s.volume -= 25.0),
            "reset" => change_and_tell(app, |s| s.volume = 100.0),
            "night" => change_and_tell(app, |s| s.night = !s.night),
            "bypass" => toggle_bypass(app),
            "autostart" => {
                let _ = autostart::set(!autostart::is_on());
                // Show what is really the case, in case Windows refused.
                let _ = app.state::<Checks>().autostart.set_checked(autostart::is_on());
            }
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_main_window(tray.app_handle());
            }
        })
        .build(app)?;
    Ok(())
}

fn main() {
    let app = tauri::Builder::default()
        // Has to come first. A second copy would fight this one over the volume.
        .plugin(tauri_plugin_single_instance::init(|app, _, _| show_main_window(app)))
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .invoke_handler(tauri::generate_handler![
            get_snapshot,
            get_devices,
            set_volume,
            set_preset,
            set_night,
            set_bypass,
            set_ceiling,
            fix_now,
            start_preview,
            stop_audio,
        ])
        .setup(|app| {
            let folder = app.path().data_dir()?.join("OpenSoundBooster");
            let mut booster = Booster::open(folder.join("settings.json"));
            booster.tick(Observation::make());
            app.manage(AppState {
                booster: Mutex::new(booster),
                engine: Arc::default(),
                preview: Mutex::new(None),
            });

            let handle = app.handle();
            build_tray(handle)?;
            register_shortcuts(handle);
            show_state(handle);
            if !std::env::args().any(|a| a == autostart::IN_BACKGROUND) {
                show_main_window(handle);
            }
            let handle = handle.clone();
            std::thread::spawn(move || keep_in_touch(handle));
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                let _ = window.hide();
                api.prevent_close();
            }
        })
        .build(tauri::generate_context!())
        .expect("error while starting Open Sound Booster");

    app.run(|app, event| {
        if let RunEvent::Exit = event {
            lock(&app.state::<AppState>().booster).quit();
        }
    });
}
