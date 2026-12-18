#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod autostart;
mod booster;
mod headphones;
mod hearing;
mod icon;
mod mixer;
mod panes;
mod platform;
mod programs;
mod scale;
mod settings;
mod shortcuts;
mod status;
mod tray;
mod updates;
mod view;
mod wheel;

use booster::{Booster, Observation};
use std::time::Duration;
use tauri::{AppHandle, Manager, RunEvent};

/// Tells the audio engine every second that the app is here, and keeps an eye on the device in
/// use. Runs whether or not a window is open.
fn keep_in_touch(app: AppHandle) {
    loop {
        let seen = Observation::make();
        view::booster(&app).tick(seen);
        view::show(&app);
        panes::tidy_up(&app);
        updates::tick(&app);
        std::thread::sleep(Duration::from_secs(1));
    }
}

fn main() {
    let app = tauri::Builder::default()
        // Has to come first. A second copy would fight this one over the volume.
        .plugin(tauri_plugin_single_instance::init(|app, _, _| panes::open_main(app)))
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .invoke_handler(tauri::generate_handler![
            view::get_view,
            view::drawn,
            view::set_level,
            view::set_muted,
            view::set_paused,
            view::set_mode,
            view::set_night,
            view::set_app_level,
            view::find_headphones,
            view::set_tuning,
            view::set_equalizer,
            view::keep_curve,
            view::drop_curve,
            view::compare,
            view::set_protect,
            view::set_autostart,
            view::set_shortcuts,
            view::set_theme,
            view::hint_seen,
            view::open_window,
            view::fit_popup,
            view::solve,
            updates::find_update,
            updates::install_update,
            updates::update_later,
            updates::set_find_updates,
            updates::show_news,
        ])
        .setup(|app| {
            // Allow local drive-letter overrides (used by E2E tests), rejecting UNC/relative paths
            // so an inherited env var can never redirect config I/O to a remote SMB share.
            let is_local_drive_path = |p: &std::path::Path| {
                let s = p.to_string_lossy();
                let bytes = s.as_bytes();
                bytes.len() >= 3
                    && bytes[0].is_ascii_alphabetic()
                    && bytes[1] == b':'
                    && (bytes[2] == b'\\' || bytes[2] == b'/')
            };
            let folder = std::env::var_os("YELLOUD_DATA_DIR")
                .filter(|v| !v.is_empty())
                .map(std::path::PathBuf::from)
                .filter(|p| is_local_drive_path(p))
                .unwrap_or(app.path().data_dir()?.join("Yelloud"));
            std::fs::create_dir_all(&folder)?;
            let mut booster = Booster::open(folder.clone());
            booster.tick(Observation::make());
            let preferences = booster.preferences().clone();
            let version = app.package_info().version.to_string();
            let was_updated = !preferences.version.is_empty() && preferences.version != version;
            booster.change_preferences(|p| p.version = version);
            app.manage(view::State::new(booster));

            let app = app.handle();
            app.manage(panes::Popup::default());
            app.manage(updates::Updates::default());
            updates::start(app, was_updated);
            panes::use_theme(app, preferences.theme);
            tray::build(app)?;
            shortcuts::set(app, preferences.shortcuts);
            mixer::start(app, folder.join("mixer.json"));
            view::show(app);
            // After an update the window comes back even then, to say that it is done.
            if was_updated || !std::env::args().any(|a| a == autostart::IN_BACKGROUND) {
                panes::open_main(app);
            }
            let app = app.clone();
            std::thread::spawn(move || keep_in_touch(app));
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while starting Yelloud");

    app.run(|app, event| match event {
        // The last window is gone. The app lives next to the clock and goes on, or the boost would
        // end with the window. Only "Quit" in the tray menu ends it, which comes with a code.
        RunEvent::ExitRequested { code: None, api, .. } => api.prevent_exit(),
        RunEvent::Exit => {
            // The effect stops first. The other way round, programs that were turned down would be
            // too loud for a moment.
            view::booster(app).quit();
            mixer::stop(app);
        }
        _ => {}
    });
}
