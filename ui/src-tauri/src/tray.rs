//! The icon next to the clock: shows the level, and changes it without opening anything.

use crate::icon::{self, Look};
use crate::view::{change, nudge, pause, reset, toggle_mute, View};
use crate::{panes, updates, wheel};
use std::sync::Mutex;
use tauri::image::Image;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, Wry};

const ID: &str = "level";

const MODES: [(&str, &str); 5] = [
    ("clean", "Everything"),
    ("laptop", "Small speakers"),
    ("movie", "Film"),
    ("voice", "Speech"),
    ("pure", "Untouched"),
];

struct Tray {
    menu: Menu<Wry>,
    /// Only in the menu while there is one.
    update: MenuItem<Wry>,
    modes: Vec<CheckMenuItem<Wry>>,
    mute: CheckMenuItem<Wry>,
    night: CheckMenuItem<Wry>,
    pause: CheckMenuItem<Wry>,
    shown: Mutex<Option<(Look, View)>>,
}

pub fn build(app: &AppHandle) -> tauri::Result<()> {
    let check = |id: &str, text: &str| {
        CheckMenuItem::with_id(app, id, text, true, false, None::<&str>)
    };
    let item = |id: &str, text: &str| MenuItem::with_id(app, id, text, true, None::<&str>);
    let line = || PredefinedMenuItem::separator(app);

    let tone = Submenu::new(app, "Tone", true)?;
    let mut modes = Vec::new();
    for (id, name) in MODES {
        let mode = check(id, name)?;
        tone.append(&mode)?;
        modes.push(mode);
    }
    let (mute, night) = (check("mute", "Mute")?, check("night", "Night mode")?);
    let (pausing, update) = (check("pause", "Pause")?, item("update", "Update")?);
    let menu = Menu::with_items(
        app,
        &[
            &item("open", "Open")?,
            &line()?,
            &item("reset", "Back to 100%")?,
            &mute,
            &night,
            &tone,
            &pausing,
            &line()?,
            &item("quit", "Quit")?,
        ],
    )?;
    let shown = Mutex::new(None);
    app.manage(Tray { menu: menu.clone(), update, modes, mute, night, pause: pausing, shown });

    TrayIconBuilder::with_id(ID)
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "open" => panes::open_main(app),
            "update" => updates::install_in_sight(app),
            "reset" => reset(app),
            "mute" => toggle_mute(app),
            "night" => change(app, |s| s.night = !s.night),
            "pause" => pause(app, None),
            "quit" => app.exit(0),
            id => {
                if let Ok(mode) = serde_json::from_value(id.into()) {
                    change(app, |s| s.sound = mode);
                }
            }
        })
        .on_tray_icon_event(|tray, event| {
            let app = tray.app_handle();
            match event {
                TrayIconEvent::Enter { rect, .. } => {
                    panes::icon_is_at(app, rect);
                    panes::prepare_popup(app);
                    wheel::listen(true);
                }
                TrayIconEvent::Leave { .. } => wheel::listen(false),
                TrayIconEvent::Click { button, button_state: MouseButtonState::Up, rect, .. } => {
                    panes::icon_is_at(app, rect);
                    match button {
                        MouseButton::Left => panes::toggle_popup(app),
                        MouseButton::Middle => toggle_mute(app),
                        MouseButton::Right => {}
                    }
                }
                _ => {}
            }
        })
        .build(app)?;

    let handle = app.clone();
    wheel::set_up(move |notches, small| {
        nudge(&handle, notches as f32 * if small { 1.0 } else { 5.0 });
    });
    Ok(())
}

/// Brings icon, tooltip and menu up to date. Does nothing when nothing changed.
pub fn show(app: &AppHandle, view: &View) {
    let (Some(tray), Some(state)) = (app.tray_by_id(ID), app.try_state::<Tray>()) else {
        return;
    };
    let look = Look {
        level: view.level,
        // In a pause everything is heard, muted or not.
        muted: view.muted && !view.paused,
        paused: view.paused,
        light_taskbar: icon::taskbar_is_light(),
        size: icon::size(),
    };
    let now = (look, view.clone());
    let before = {
        let mut shown = state.shown.lock().unwrap_or_else(|e| e.into_inner());
        if shown.as_ref() == Some(&now) {
            return;
        }
        shown.replace(now)
    };
    let offered = before.as_ref().and_then(|(_, old)| old.update.version.as_ref());
    if offered != view.update.version.as_ref() {
        let _ = state.menu.remove(&state.update);
        if let Some(version) = &view.update.version {
            let _ = state.update.set_text(format!("Update to {version}"));
            let _ = state.menu.insert(&state.update, 1);
        }
    }
    if before.is_none_or(|(old, _)| icon::draw(old) != icon::draw(look)) {
        let _ = tray.set_icon(Some(Image::new_owned(icon::draw(look), look.size, look.size)));
    }

    let reading = match view {
        View { paused: true, .. } => "Paused".to_string(),
        View { muted: true, .. } => "Muted".to_string(),
        _ => format!("{}%", view.level),
    };
    let update = match &view.update.version {
        Some(version) => format!(" · {version} is here"),
        None => String::new(),
    };
    // Windows cuts tooltips off after 127 characters.
    let tooltip = format!("Yelloud · {reading} · {}", view.device);
    let room = 120 - update.chars().count().min(60);
    let tooltip: String = tooltip.chars().take(room).chain(update.chars()).collect();
    let _ = tray.set_tooltip(Some(tooltip));

    let _ = state.mute.set_checked(view.muted);
    let _ = state.night.set_checked(view.night);
    let _ = state.pause.set_checked(view.paused);
    let current = serde_json::to_value(view.mode).unwrap_or_default();
    for (item, (id, _)) in state.modes.iter().zip(MODES) {
        let _ = item.set_checked(current == id);
    }
}
