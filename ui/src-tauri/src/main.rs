#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod status;

use osb_dsp::presets::Preset;
use osb_endpoints::helper::{self, Command, DeviceState, HelperStatus};
use osb_endpoints::WindowsRegistry;
use osb_shm::{OutputId, ShmView};
use osb_win_engine::levels::is_playing;
use osb_win_engine::{
    default_render_id, list_render_devices, AudioDeviceInfo, EngineTelemetry, PreviewPlayer,
    PreviewSource, SharedEngineState,
};
use serde::Serialize;
use status::{describe, Facts, StatusLine, MISSED_AFTER};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{Emitter, Manager, State, WindowEvent};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

/// Tells whether audio is flowing through the APO right now. `state.shm` outlives reboots and
/// reinstalls, so its contents alone (including a non-zero heartbeat) prove nothing: only a
/// heartbeat that is still moving does.
#[derive(Default)]
struct HeartbeatWatch {
    last: Option<(OutputId, u64)>,
    moved_at: Option<Instant>,
}

impl HeartbeatWatch {
    fn observe(&mut self, output: OutputId, heartbeat: u64) -> bool {
        match self.last {
            Some((id, last)) if id == output && last != heartbeat => {
                self.moved_at = Some(Instant::now());
            }
            Some((id, _)) if id != output => self.moved_at = None,
            _ => {}
        }
        self.last = Some((output, heartbeat));
        self.moved_at
            .is_some_and(|t| t.elapsed() < Duration::from_millis(1500))
    }
}

/// How often the helper is asked about the same fault.
const ASK_EVERY: Duration = Duration::from_secs(300);

/// The slow part of the status. The window asks for meters many times a second, but this is read
/// only once a second.
#[derive(Default)]
struct SystemView {
    read_at: Option<Instant>,
    helper: HelperStatus,
    helper_running: bool,
    default_output: Option<OutputId>,
    /// Since when sound has been playing without going through the booster.
    missed_since: Option<Instant>,
    asked_at: Option<Instant>,
}

impl SystemView {
    fn refresh(&mut self, live: bool) {
        if self.read_at.is_some_and(|t| t.elapsed() < Duration::from_secs(1)) {
            return;
        }
        self.read_at = Some(Instant::now());
        self.helper = HelperStatus::load(&WindowsRegistry);
        self.helper_running = helper::is_running();

        let id = default_render_id().ok();
        let output = id.as_deref().and_then(OutputId::parse);
        if live || output != self.default_output || !id.is_some_and(|id| is_playing(&id).unwrap_or(false)) {
            self.missed_since = None;
        } else {
            self.missed_since.get_or_insert_with(Instant::now);
        }
        self.default_output = output;

        let expected = matches!(self.device(), None | Some(DeviceState::Works | DeviceState::Prepared));
        let asked_lately = self.asked_at.is_some_and(|t| t.elapsed() < ASK_EVERY);
        if self.missed() > MISSED_AFTER && expected && !asked_lately && helper::send(Command::Check).is_ok() {
            self.asked_at = Some(Instant::now());
        }
    }

    fn missed(&self) -> Duration {
        self.missed_since.map_or(Duration::ZERO, |t| t.elapsed())
    }

    fn device(&self) -> Option<DeviceState> {
        let output = self.default_output?;
        let mut devices = self.helper.devices.iter();
        devices.find(|(id, _)| OutputId::parse(id) == Some(output)).map(|(_, s)| *s)
    }
}

struct AppState {
    engine: Arc<SharedEngineState>,
    shm: Mutex<Option<ShmView>>,
    system: Mutex<SystemView>,
    heartbeat: Mutex<HeartbeatWatch>,
    active_audio: Mutex<ActiveAudio>,
}

enum ActiveAudio {
    None,
    Preview(#[allow(dead_code)] PreviewPlayer),
}

impl ActiveAudio {
    fn stop(&mut self) {
        *self = ActiveAudio::None;
    }

    fn mode_name(&self) -> &'static str {
        match self {
            ActiveAudio::None => "idle",
            ActiveAudio::Preview(_) => "preview",
        }
    }
}

#[derive(Serialize)]
struct UiSettingsSnapshot {
    volume_percent: f32,
    preset_id: u32,
    bypass: bool,
    ceiling_dbtp: f32,
    active_mode: String,
    status: StatusLine,
    sample_rate: u32,
    live: bool,
    telemetry: EngineTelemetry,
}

fn preset_from_id(id: u32) -> Preset {
    match id {
        1 => Preset::LaptopSpeakers,
        2 => Preset::MovieNight,
        3 => Preset::VoiceMeetings,
        4 => Preset::PureUnity,
        _ => Preset::CleanBoost,
    }
}

/// Whether sound is going through the booster on this device right now.
fn is_live(shm: &Option<ShmView>, output: Option<OutputId>, watch: &mut HeartbeatWatch) -> bool {
    let state = shm.as_ref().map(ShmView::state).filter(|s| s.is_valid());
    let (Some(state), Some(id)) = (state, output) else {
        return false;
    };
    let beats = state.output(id).map_or(0, |o| o.heartbeat.load(Ordering::Relaxed));
    watch.observe(id, beats)
}

fn sync_params_to_shm(state: &AppState) {
    if let Ok(mut guard) = state.shm.lock() {
        if guard.is_none() {
            *guard = ShmView::open(false);
        }
        if let Some(view) = guard.as_ref() {
            let s = view.state();
            if s.is_valid() {
                let p = state.engine.read_params();
                s.set_volume_percent(p.volume_percent);
                s.set_preset_id(p.preset as u32);
                s.set_bypass(p.bypass);
                s.set_ceiling_dbtp(p.ceiling_dbtp);
            }
        }
    }
}

#[tauri::command]
fn get_snapshot(state: State<'_, AppState>) -> UiSettingsSnapshot {
    let mut active_mode = state
        .active_audio
        .lock()
        .map(|a| a.mode_name().to_string())
        .unwrap_or_else(|_| "idle".to_string());
    let params = state.engine.read_params();
    let mut telemetry = state.engine.telemetry();

    let mut shm_guard = state.shm.lock().unwrap_or_else(|e| e.into_inner());
    if shm_guard.is_none() {
        *shm_guard = ShmView::open(false);
    }
    let mut watch = state.heartbeat.lock().unwrap_or_else(|e| e.into_inner());
    let mut system = state.system.lock().unwrap_or_else(|e| e.into_inner());
    let live = is_live(&shm_guard, system.default_output, &mut watch);
    system.refresh(live);

    let status = describe(&Facts {
        bypass: params.bypass,
        live,
        missed: system.missed(),
        helper_running: system.helper_running,
        helper: &system.helper,
        device: system.device(),
        any_output: system.default_output.is_some(),
    });
    let boosted = live || system.device() == Some(DeviceState::Works);
    state.engine.set_system_apo_active(boosted);
    let mut sample_rate = 0;

    if boosted {
        if active_mode == "idle" {
            active_mode = "system-apo".to_string();
        }
        if !live {
            // Whatever is in shared memory is left over from earlier playback.
            telemetry.input_momentary_lufs = -70.0;
            telemetry.output_momentary_lufs = -70.0;
            telemetry.output_short_term_lufs = -70.0;
            telemetry.output_true_peak_dbtp = -120.0;
            telemetry.agc_gain_db = 0.0;
            telemetry.limiter_gr_db = 0.0;
            telemetry.is_running = false;
            telemetry.is_idle_silence = true;
        } else if let Some(s) = shm_guard
            .as_ref()
            .and_then(|v| v.state().output(system.default_output?))
        {
            telemetry.input_momentary_lufs =
                f32::from_bits(s.input_lufs_bits.load(Ordering::Relaxed));
            telemetry.output_momentary_lufs =
                f32::from_bits(s.output_lufs_bits.load(Ordering::Relaxed));
            telemetry.output_short_term_lufs =
                f32::from_bits(s.short_term_lufs_bits.load(Ordering::Relaxed));
            telemetry.output_true_peak_dbtp =
                f32::from_bits(s.true_peak_dbtp_bits.load(Ordering::Relaxed));
            telemetry.agc_gain_db = f32::from_bits(s.agc_gain_db_bits.load(Ordering::Relaxed));
            telemetry.limiter_gr_db =
                f32::from_bits(s.limiter_gr_db_bits.load(Ordering::Relaxed));
            sample_rate = s.sample_rate.load(Ordering::Relaxed);
            telemetry.is_running = true;
            telemetry.is_idle_silence = false;
        }
    }

    UiSettingsSnapshot {
        volume_percent: params.volume_percent,
        preset_id: params.preset as u32,
        bypass: params.bypass,
        ceiling_dbtp: params.ceiling_dbtp,
        active_mode,
        status,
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
fn set_volume(percent: f32, state: State<'_, AppState>) -> f32 {
    let clamped = percent.clamp(0.0, 500.0);
    state.engine.set_volume_percent(clamped);
    sync_params_to_shm(&state);
    clamped
}

#[tauri::command]
fn set_preset(preset_id: u32, state: State<'_, AppState>) {
    state.engine.set_preset(preset_from_id(preset_id));
    sync_params_to_shm(&state);
}

#[tauri::command]
fn set_bypass(bypass: bool, state: State<'_, AppState>) {
    state.engine.set_bypass(bypass);
    sync_params_to_shm(&state);
}

#[tauri::command]
fn set_ceiling(ceiling_dbtp: f32, state: State<'_, AppState>) {
    state.engine.set_ceiling_dbtp(ceiling_dbtp);
    sync_params_to_shm(&state);
}

/// Repairs everything now. The helper does it without asking anyone for permission. Only if it is
/// gone does setup have to run again, which needs an administrator.
#[tauri::command]
fn fix_now() -> Result<(), String> {
    if helper::is_running() {
        return helper::send(Command::Repair).map_err(|e| e.to_string());
    }
    let setup_exe = std::env::current_exe()
        .map_err(|e| e.to_string())?
        .with_file_name("osb-helper.exe");
    if !setup_exe.exists() {
        return Err("Part of Open Sound Booster is missing. Please install it again.".into());
    }
    let args = "install";

    let exe_wide: Vec<u16> = setup_exe
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let args_wide: Vec<u16> = args.encode_utf16().chain(std::iter::once(0)).collect();

    let h = unsafe {
        ShellExecuteW(
            HWND::default(),
            w!("runas"),
            PCWSTR(exe_wide.as_ptr()),
            PCWSTR(args_wide.as_ptr()),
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
    let mut guard = state.active_audio.lock().map_err(|e| e.to_string())?;
    guard.stop();

    let player = PreviewPlayer::start(
        target_device_id,
        PreviewSource::ReferenceChord,
        Arc::clone(&state.engine),
    )
    .map_err(|e| e.to_string())?;
    *guard = ActiveAudio::Preview(player);
    Ok(())
}

#[tauri::command]
fn stop_audio(state: State<'_, AppState>) -> Result<(), String> {
    let mut guard = state.active_audio.lock().map_err(|e| e.to_string())?;
    guard.stop();
    Ok(())
}

fn show_main_window(app: &tauri::AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

fn main() {
    let shared_engine = Arc::new(SharedEngineState::default());
    let shm_view = ShmView::open(false);
    if let Some(ref view) = shm_view {
        let s = view.state();
        if s.is_valid() {
            shared_engine.set_volume_percent(s.volume_percent());
            shared_engine.set_preset(preset_from_id(s.preset_id()));
            shared_engine.set_bypass(s.bypass());
            shared_engine.set_ceiling_dbtp(s.ceiling_dbtp());
        }
    }

    tauri::Builder::default()
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .manage(AppState {
            engine: Arc::clone(&shared_engine),
            shm: Mutex::new(shm_view),
            system: Mutex::default(),
            heartbeat: Mutex::new(HeartbeatWatch::default()),
            active_audio: Mutex::new(ActiveAudio::None),
        })
        .invoke_handler(tauri::generate_handler![
            get_snapshot,
            get_devices,
            set_volume,
            set_preset,
            set_bypass,
            set_ceiling,
            fix_now,
            start_preview,
            stop_audio,
        ])
        .setup(|app| {
            let show_i = MenuItem::with_id(app, "show", "Open Sound Booster", true, None::<&str>)?;
            let boost_up = MenuItem::with_id(app, "boost_up", "Boost +25%", true, None::<&str>)?;
            let boost_down =
                MenuItem::with_id(app, "boost_down", "Decrease -25%", true, None::<&str>)?;
            let reset_100 =
                MenuItem::with_id(app, "reset_100", "Reset to 100% (Unity)", true, None::<&str>)?;
            let toggle_bypass =
                MenuItem::with_id(app, "toggle_bypass", "Toggle Bypass", true, None::<&str>)?;
            let quit_i = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;

            let menu = Menu::with_items(
                app,
                &[
                    &show_i,
                    &boost_up,
                    &boost_down,
                    &reset_100,
                    &toggle_bypass,
                    &quit_i,
                ],
            )?;

            let icon = app
                .default_window_icon()
                .cloned()
                .expect("default window icon must exist");

            TrayIconBuilder::with_id("main-tray")
                .icon(icon)
                .tooltip("Open Sound Booster")
                .menu(&menu)
                .on_menu_event(|app, event| {
                    let state = app.state::<AppState>();
                    match event.id.as_ref() {
                        "show" => show_main_window(app),
                        "boost_up" => {
                            let next = (state.engine.volume_percent() + 25.0).clamp(0.0, 500.0);
                            state.engine.set_volume_percent(next);
                            sync_params_to_shm(&state);
                            let _ = app.emit("osb-state-changed", ());
                        }
                        "boost_down" => {
                            let next = (state.engine.volume_percent() - 25.0).clamp(0.0, 500.0);
                            state.engine.set_volume_percent(next);
                            sync_params_to_shm(&state);
                            let _ = app.emit("osb-state-changed", ());
                        }
                        "reset_100" => {
                            state.engine.set_volume_percent(100.0);
                            sync_params_to_shm(&state);
                            let _ = app.emit("osb-state-changed", ());
                        }
                        "toggle_bypass" => {
                            let next = !state.engine.bypass();
                            state.engine.set_bypass(next);
                            sync_params_to_shm(&state);
                            let _ = app.emit("osb-state-changed", ());
                        }
                        "quit" => {
                            if let Ok(mut guard) = state.active_audio.lock() {
                                guard.stop();
                            }
                            app.exit(0);
                        }
                        _ => {}
                    }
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
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                let _ = window.hide();
                api.prevent_close();
            }
        })
        .run(tauri::generate_context!())
        .expect("error while running Open Sound Booster");
}
