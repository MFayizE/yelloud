#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use osb_dsp::presets::Preset;
use osb_shm::ShmView;
use osb_win_engine::{
    list_render_devices, AudioBridge, AudioDeviceInfo, BridgeConfig, EngineTelemetry,
    PreviewPlayer, PreviewSource, SharedEngineState,
};
use serde::Serialize;
use std::path::PathBuf;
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
use winreg::enums::{HKEY_LOCAL_MACHINE, KEY_READ};
use winreg::RegKey;

const APO_CLSID: &str = "{7E5A9B2C-4F18-4D9A-9C3E-8B7F2A1D6E40}";
const KEY_EFX_SINGLE: &str = "{d04e05a6-594b-4fb6-a80d-01af5eed7d1d},7";
const KEY_EFX_LIST: &str = "{d04e05a6-594b-4fb6-a80d-01af5eed7d1d},15";

/// `apo_stage` value once the APO is processing audio.
const APO_STAGE_PROCESSING: u32 = 7;

/// Tells whether audio is flowing through the APO right now. `state.shm` outlives reboots and
/// reinstalls, so its contents alone (including a non-zero heartbeat) prove nothing: only a
/// heartbeat that is still moving does.
#[derive(Default)]
struct HeartbeatWatch {
    last: Option<u64>,
    moved_at: Option<Instant>,
}

impl HeartbeatWatch {
    fn observe(&mut self, heartbeat: u64) -> bool {
        if self.last.is_some_and(|last| last != heartbeat) {
            self.moved_at = Some(Instant::now());
        }
        self.last = Some(heartbeat);
        self.moved_at
            .is_some_and(|t| t.elapsed() < Duration::from_millis(1500))
    }
}

struct AppState {
    engine: Arc<SharedEngineState>,
    shm: Mutex<Option<ShmView>>,
    heartbeat: Mutex<HeartbeatWatch>,
    active_audio: Mutex<ActiveAudio>,
}

#[allow(dead_code)]
enum ActiveAudio {
    None,
    Bridge(AudioBridge),
    Preview(PreviewPlayer),
}

impl ActiveAudio {
    fn stop(&mut self) {
        *self = ActiveAudio::None;
    }

    fn mode_name(&self) -> &'static str {
        match self {
            ActiveAudio::None => "idle",
            ActiveAudio::Bridge(_) => "bridge",
            ActiveAudio::Preview(_) => "preview",
        }
    }
}

#[derive(Serialize)]
struct ApoStatus {
    com_registered: bool,
    protected_dg_disabled: bool,
    shm_ready: bool,
    hooked_endpoints: usize,
    apo_stage: u32,
    apo_sample_rate: u32,
    apo_channels: u32,
    apo_heartbeat: u64,
    live: bool,
}

#[derive(Serialize)]
struct UiSettingsSnapshot {
    volume_percent: f32,
    preset_id: u32,
    bypass: bool,
    ceiling_dbtp: f32,
    exclusive_mode: bool,
    active_mode: String,
    apo_status: ApoStatus,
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

fn read_apo_status(shm_guard: &mut Option<ShmView>, watch: &mut HeartbeatWatch) -> ApoStatus {
    if shm_guard.is_none() {
        *shm_guard = ShmView::open(false);
    }

    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    let com_registered = hklm
        .open_subkey_with_flags(format!(r"SOFTWARE\Classes\CLSID\{APO_CLSID}"), KEY_READ)
        .is_ok();
    let protected_dg_disabled = hklm
        .open_subkey_with_flags(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Audio", KEY_READ)
        .and_then(|k| k.get_value::<u32, _>("DisableProtectedAudioDG"))
        .unwrap_or(0)
        == 1;

    let mut hooked_endpoints = 0_usize;
    if let Ok(render_root) = hklm.open_subkey_with_flags(
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\MMDevices\Audio\Render",
        KEY_READ,
    ) {
        for ep in render_root.enum_keys().flatten() {
            let ok_state = render_root
                .open_subkey_with_flags(&ep, KEY_READ)
                .and_then(|k| k.get_value::<u32, _>("DeviceState"))
                .unwrap_or(0)
                == 1;
            if !ok_state {
                continue;
            }
            if let Ok(fx) = render_root.open_subkey_with_flags(format!(r"{ep}\FxProperties"), KEY_READ)
            {
                let hit_single = fx
                    .get_value::<String, _>(KEY_EFX_SINGLE)
                    .map(|s| s.eq_ignore_ascii_case(APO_CLSID))
                    .unwrap_or(false);
                let hit_list = fx
                    .get_raw_value(KEY_EFX_LIST)
                    .map(|raw| {
                        let s = String::from_utf16_lossy(
                            &raw.bytes
                                .chunks_exact(2)
                                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                                .collect::<Vec<_>>(),
                        );
                        s.to_ascii_uppercase().contains(&APO_CLSID.to_ascii_uppercase())
                    })
                    .unwrap_or(false);
                if hit_single || hit_list {
                    hooked_endpoints += 1;
                }
            }
        }
    }

    let (shm_ready, apo_stage, apo_sample_rate, apo_channels, apo_heartbeat) = match shm_guard.as_ref() {
        Some(v) if v.state().is_valid() => {
            let s = v.state();
            (
                true,
                s.apo_stage.load(Ordering::Relaxed),
                s.apo_sample_rate.load(Ordering::Relaxed),
                s.apo_channels.load(Ordering::Relaxed),
                s.heartbeat_counter.load(Ordering::Relaxed),
            )
        }
        _ => (false, 0, 0, 0, 0),
    };

    ApoStatus {
        com_registered,
        protected_dg_disabled,
        shm_ready,
        hooked_endpoints,
        apo_stage,
        apo_sample_rate,
        apo_channels,
        apo_heartbeat,
        live: watch.observe(apo_heartbeat),
    }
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
    let mut watch = state.heartbeat.lock().unwrap_or_else(|e| e.into_inner());
    let apo_status = read_apo_status(&mut shm_guard, &mut watch);

    let installed = apo_status.com_registered
        && apo_status.hooked_endpoints > 0
        && apo_status.shm_ready;
    let apo_active = installed && apo_status.apo_stage == APO_STAGE_PROCESSING;
    state.engine.set_system_apo_active(apo_active);

    if installed && (active_mode == "idle" || (active_mode == "preview" && apo_active)) {
        if active_mode == "idle" {
            active_mode = "system-apo".to_string();
        }
        if !apo_status.live {
            // Whatever is in shared memory is left over from earlier playback.
            telemetry.input_momentary_lufs = -70.0;
            telemetry.output_momentary_lufs = -70.0;
            telemetry.output_short_term_lufs = -70.0;
            telemetry.output_true_peak_dbtp = -120.0;
            telemetry.agc_gain_db = 0.0;
            telemetry.limiter_gr_db = 0.0;
            telemetry.is_running = false;
            telemetry.is_idle_silence = true;
        } else if let Some(view) = shm_guard.as_ref() {
            let s = view.state();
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
            telemetry.is_running = true;
            telemetry.is_idle_silence = false;
        }
    }

    UiSettingsSnapshot {
        volume_percent: params.volume_percent,
        preset_id: params.preset as u32,
        bypass: params.bypass,
        ceiling_dbtp: params.ceiling_dbtp,
        exclusive_mode: state.engine.exclusive_mode(),
        active_mode,
        apo_status,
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

#[tauri::command]
fn set_exclusive_mode(exclusive: bool, state: State<'_, AppState>) {
    state.engine.set_exclusive_mode(exclusive);
}

#[tauri::command]
fn repair_system_apo() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let exe_dir = exe.parent().ok_or("Missing executable directory")?;
    let candidates: [PathBuf; 2] = [
        exe_dir.join("osb-apo-setup.exe"),
        exe_dir
            .parent()
            .and_then(|p| p.parent())
            .map(|p| p.join("release").join("osb-apo-setup.exe"))
            .unwrap_or_else(|| exe_dir.join("osb-apo-setup.exe")),
    ];
    let setup_exe = candidates
        .into_iter()
        .find(|p| p.exists())
        .ok_or_else(|| "osb-apo-setup.exe not found next to application".to_string())?;

    let dll_candidate = setup_exe
        .parent()
        .unwrap_or(exe_dir)
        .join("osb_win_apo.dll");
    let args = if dll_candidate.exists() {
        format!("install --dll-path \"{}\"", dll_candidate.display())
    } else {
        "install".to_string()
    };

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
        return Err("UAC elevation was cancelled or failed.".into());
    }
    Ok(())
}

#[tauri::command]
fn start_bridge(
    source_device_id: String,
    target_device_id: String,
    latency_ms: f32,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let mut guard = state.active_audio.lock().map_err(|e| e.to_string())?;
    guard.stop();

    let cfg = BridgeConfig {
        source_device_id,
        target_device_id,
        latency_ms,
        exclusive_mode: state.engine.exclusive_mode(),
    };
    let bridge = AudioBridge::start(cfg, Arc::clone(&state.engine)).map_err(|e| e.to_string())?;
    *guard = ActiveAudio::Bridge(bridge);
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
            set_exclusive_mode,
            repair_system_apo,
            start_bridge,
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
