//! The two windows: the app itself, and the small volume control next to the tray icon. A window
//! takes far more memory than the rest of the app, so neither exists without need. The small one
//! is prepared as soon as the pointer gets near the icon, and kept for a while after its last use.

use crate::settings::Appearance;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::window::Color;
use tauri::{
    AppHandle, LogicalSize, Manager, PhysicalPosition, PhysicalSize, Rect, Theme, WebviewUrl,
    WebviewWindow, WebviewWindowBuilder, WindowEvent,
};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_HIDE, SW_SHOWNOACTIVATE};

pub const MAIN: &str = "main";
pub const POPUP: &str = "popup";

const POPUP_WIDTH: f64 = 306.0;
/// Between the popup and the taskbar or the edge of the screen.
const GAP: i32 = 10;
/// How long the popup stays when it only shows what a shortcut or the wheel did.
const GLANCE: Duration = Duration::from_millis(1500);
/// A click on the tray icon takes the focus from an open popup, which closes it, before the click
/// itself arrives. Such a click is meant to close it, not to open it again.
const SAME_CLICK: Duration = Duration::from_millis(300);

/// How long an unused popup is kept.
const KEEP: Duration = Duration::from_secs(300);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Opening {
    ForUse,
    Glance,
}

#[derive(Default)]
struct PopupState {
    icon: Option<Rect>,
    exists: bool,
    /// Its content is there, so it can be shown.
    drawn: bool,
    /// What to do as soon as it is drawn.
    waiting: Option<Opening>,
    used_at: Option<Instant>,
    /// When it closed because something else was clicked.
    left_at: Option<Instant>,
    /// Set while the popup is only shown for a moment.
    glance_until: Option<Instant>,
}

#[derive(Default)]
pub struct Popup(Mutex<PopupState>);

/// Only for short looks. Windows answer on the main thread, which may be waiting for this lock.
fn popup<T>(app: &AppHandle, with: impl FnOnce(&mut PopupState) -> T) -> T {
    with(&mut app.state::<Popup>().0.lock().unwrap_or_else(|e| e.into_inner()))
}

/// Light, dark, or whatever Windows uses. Applies to open windows and to those that come later.
pub fn use_theme(app: &AppHandle, theme: Appearance) {
    app.set_theme(match theme {
        Appearance::System => None,
        Appearance::Light => Some(Theme::Light),
        Appearance::Dark => Some(Theme::Dark),
    });
}

/// What shows for a moment where the content has not been drawn yet, such as the new part of a
/// window that is made larger. The same colors as in `app.css`.
fn paint_ground(window: &WebviewWindow, theme: Theme) {
    let ground = match theme {
        Theme::Dark => Color(0x0B, 0x12, 0x20, 255),
        _ => Color(0xF3, 0xF6, 0xFA, 255),
    };
    let _ = window.set_background_color(Some(ground));
}

fn paint_ground_now(window: &WebviewWindow) {
    if let Ok(theme) = window.theme() {
        paint_ground(window, theme);
    }
}

/// Opens the app, or brings it to the front.
pub fn open_main(app: &AppHandle) {
    let app = app.clone();
    // A new window needs the main thread, so it cannot be created on it from an event.
    std::thread::spawn(move || create_or_focus_main(&app));
}

fn create_or_focus_main(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(MAIN) {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
        return;
    }
    // Invisible until its content is drawn. See `show_when_drawn`.
    let built = WebviewWindowBuilder::new(app, MAIN, WebviewUrl::App("index.html".into()))
        .title("Yelloud")
        .inner_size(368.0, 608.0)
        .min_inner_size(320.0, 480.0)
        .decorations(false)
        .center()
        .visible(false)
        .build();
    let Ok(window) = built else { return };
    paint_ground_now(&window);
    let painted = window.clone();
    window.on_window_event(move |event| {
        if let WindowEvent::ThemeChanged(theme) = event {
            paint_ground(&painted, *theme);
        }
    });
}

/// Sent by a window once there is something to see in it.
pub fn show_when_drawn(window: &WebviewWindow) {
    if window.label() == MAIN {
        let _ = window.show();
        let _ = window.set_focus();
        return;
    }
    let app = window.app_handle();
    let waiting = popup(app, |p| {
        p.drawn = true;
        p.waiting.take()
    });
    match waiting {
        Some(Opening::ForUse) => open_for_use(app),
        Some(Opening::Glance) => glance(app),
        None => {}
    }
}

/// Gets the popup ready if it is not. It will most likely be wanted in a moment.
pub fn prepare_popup(app: &AppHandle) {
    let missing = popup(app, |p| {
        p.used_at = Some(Instant::now());
        !std::mem::replace(&mut p.exists, true)
    });
    if !missing {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        let built = WebviewWindowBuilder::new(&app, POPUP, WebviewUrl::App("popup.html".into()))
            .title("Yelloud Volume")
            .inner_size(POPUP_WIDTH, 240.0)
            .decorations(false)
            .resizable(false)
            .skip_taskbar(true)
            .always_on_top(true)
            .visible(false)
            .focused(false)
            .build();
        match built {
            Ok(window) => {
                paint_ground_now(&window);
                let (app, painted) = (app.clone(), window.clone());
                window.on_window_event(move |event| match event {
                    WindowEvent::ThemeChanged(theme) => paint_ground(&painted, *theme),
                    WindowEvent::Focused(false) => {
                        hide_popup(&app);
                        popup(&app, |p| p.left_at = Some(Instant::now()));
                    }
                    WindowEvent::Destroyed => popup(&app, |p| {
                        *p = PopupState { icon: p.icon, ..Default::default() };
                    }),
                    _ => {}
                });
            }
            Err(_) => popup(&app, |p| p.exists = false),
        }
    });
}

/// Whether anyone can see what is going on.
pub fn is_anything_open(app: &AppHandle) -> bool {
    app.get_webview_window(MAIN).is_some() || popup(app, |p| p.exists)
}

/// To be called now and then. Gives the memory of an unused popup back.
pub fn tidy_up(app: &AppHandle) {
    let unused = popup(app, |p| p.exists && p.used_at.is_some_and(|t| t.elapsed() > KEEP));
    if !unused {
        return;
    }
    if let Some(window) = app.get_webview_window(POPUP) {
        if !window.is_visible().unwrap_or(true) {
            let _ = window.destroy();
        }
    }
}

pub fn hide_popup(app: &AppHandle) {
    let Some(window) = app.get_webview_window(POPUP) else { return };
    if window.is_visible().unwrap_or(false) {
        let _ = window.hide();
        // The framework does not know about a popup that was shown by `glance`, so its own way of
        // hiding does nothing then.
        if let Ok(handle) = window.hwnd() {
            unsafe { ShowWindow(handle.0 as HWND, SW_HIDE) };
        }
        popup(app, |p| (p.used_at, p.glance_until) = (Some(Instant::now()), None));
    }
}

pub fn fit_popup(app: &AppHandle, height: f64) {
    if let Some(window) = app.get_webview_window(POPUP) {
        let _ = window.set_size(LogicalSize::new(POPUP_WIDTH, height));
        move_to_icon(app, &window);
    }
}

pub fn icon_is_at(app: &AppHandle, rect: Rect) {
    popup(app, |p| p.icon = Some(rect));
}

/// The popup, or nothing if it has to be made first. It opens by itself then.
fn ready_popup(app: &AppHandle, opening: Opening) -> Option<WebviewWindow> {
    prepare_popup(app);
    let drawn = popup(app, |p| {
        if !p.drawn {
            p.waiting = Some(opening);
        }
        p.drawn
    });
    drawn.then(|| app.get_webview_window(POPUP)).flatten()
}

/// What a click on the icon does: opens the popup for use, or closes it.
pub fn toggle_popup(app: &AppHandle) {
    let (glancing, just_closed) = popup(app, |p| {
        (p.glance_until.is_some(), p.left_at.is_some_and(|t| t.elapsed() < SAME_CLICK))
    });
    let window = app.get_webview_window(POPUP);
    let visible = window.is_some_and(|w| w.is_visible().unwrap_or(false));
    if visible && !glancing {
        // Opened with the keyboard, where no focus change closes it.
        hide_popup(app);
    } else if glancing || !just_closed {
        open_for_use(app);
    }
}

fn open_for_use(app: &AppHandle) {
    if let Some(window) = ready_popup(app, Opening::ForUse) {
        popup(app, |p| p.glance_until = None);
        move_to_icon(app, &window);
        let _ = window.show();
        let _ = window.set_focus();
    }
}

/// Shows the level for a moment without taking the keyboard away from anyone.
pub fn glance(app: &AppHandle) {
    // Whoever looks at the level already needs no second one.
    let main_in_use =
        app.get_webview_window(MAIN).is_some_and(|w| w.is_focused().unwrap_or(false));
    if main_in_use {
        return;
    }
    let Some(window) = ready_popup(app, Opening::Glance) else { return };
    let visible = window.is_visible().unwrap_or(false);
    if visible && window.is_focused().unwrap_or(false) {
        return;
    }
    let until = Instant::now() + GLANCE;
    let already_shown = popup(app, |p| p.glance_until.replace(until).is_some());
    if !visible {
        move_to_icon(app, &window);
        if let Ok(handle) = window.hwnd() {
            unsafe { ShowWindow(handle.0 as HWND, SW_SHOWNOACTIVATE) };
        }
    }
    if !already_shown {
        let app = app.clone();
        std::thread::spawn(move || end_glance(&app));
    }
}

fn end_glance(app: &AppHandle) {
    // Ends early if the popup was opened for use in the meantime.
    while let Some(until) = popup(app, |p| p.glance_until) {
        if let Some(rest) = until.checked_duration_since(Instant::now()) {
            std::thread::sleep(rest);
        } else if pointer_is_on(app) {
            std::thread::sleep(Duration::from_millis(300));
        } else {
            return hide_popup(app);
        }
    }
}

fn pointer_is_on(app: &AppHandle) -> bool {
    let inside = || -> Option<bool> {
        let window = app.get_webview_window(POPUP)?;
        let (at, size) = (window.outer_position().ok()?, window.outer_size().ok()?);
        let p = app.cursor_position().ok()?;
        let (x, y) = (p.x as i32 - at.x, p.y as i32 - at.y);
        Some((0..size.width as i32).contains(&x) && (0..size.height as i32).contains(&y))
    };
    inside().unwrap_or(false)
}

fn move_to_icon(app: &AppHandle, window: &WebviewWindow) {
    let icon = popup(app, |p| p.icon);
    let icon = icon.map(|r| {
        (r.position.to_physical::<i32>(1.0), r.size.to_physical::<u32>(1.0))
    });
    let monitor = icon
        .and_then(|(at, _)| app.monitor_from_point(at.x as f64, at.y as f64).ok().flatten())
        .or_else(|| app.primary_monitor().ok().flatten());
    let (Some(monitor), Ok(size)) = (monitor, window.outer_size()) else {
        return;
    };
    let work = monitor.work_area();
    let center = icon.map(|(at, s)| (at.x + s.width as i32 / 2, at.y + s.height as i32 / 2));
    let gap = (GAP as f64 * monitor.scale_factor()) as i32;
    let (x, y) = beside((work.position, work.size), size, center, gap);
    let _ = window.set_position(PhysicalPosition::new(x, y));
}

/// Where a popup goes: as close to the icon as possible, but inside the part of the screen the
/// taskbar leaves free. That works for a taskbar on any side. Without an icon, the corner where
/// it usually is.
fn beside(
    (at, area): (PhysicalPosition<i32>, PhysicalSize<u32>),
    size: PhysicalSize<u32>,
    icon: Option<(i32, i32)>,
    gap: i32,
) -> (i32, i32) {
    let fit = |from: i32, room: u32, length: u32, wanted: Option<i32>| {
        let last = (from + room as i32 - length as i32 - gap).max(from);
        let first = (from + gap).min(last);
        wanted.map_or(last, |center| (center - length as i32 / 2).clamp(first, last))
    };
    // An icon in the overflow menu is inside that area. Above it there is room in any case.
    let inside = icon.is_some_and(|(_, y)| (at.y..at.y + area.height as i32).contains(&y));
    let x = fit(at.x, area.width, size.width, icon.map(|i| i.0));
    let y = fit(at.y, area.height, size.height, icon.map(|i| i.1));
    let at_side = icon.is_some_and(|(x, _)| !(at.x..at.x + area.width as i32).contains(&x));
    if inside && !at_side {
        let above = icon.map_or(y, |i| i.1 - size.height as i32 - 3 * gap);
        return (x, above.max(at.y + gap));
    }
    (x, y)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: PhysicalSize<u32> = PhysicalSize { width: 306, height: 240 };

    /// A 1920 x 1080 screen with a 48 pixel taskbar.
    fn place(area: (i32, i32, u32, u32), icon: Option<(i32, i32)>) -> (i32, i32) {
        let (x, y, w, h) = area;
        beside((PhysicalPosition::new(x, y), PhysicalSize::new(w, h)), SIZE, icon, 10)
    }

    #[test]
    fn it_sits_next_to_the_taskbar_on_every_side() {
        let bottom = place((0, 0, 1920, 1032), Some((1700, 1056)));
        assert_eq!(bottom, (1547, 782));
        let top = place((0, 48, 1920, 1032), Some((1700, 24)));
        assert_eq!(top, (1547, 58));
        let left = place((48, 0, 1872, 1080), Some((24, 900)));
        assert_eq!(left, (58, 780));
        let right = place((0, 0, 1872, 1080), Some((1896, 900)));
        assert_eq!(right, (1556, 780));
    }

    #[test]
    fn it_never_leaves_the_screen() {
        assert_eq!(place((0, 0, 1920, 1032), Some((1915, 1056))).0, 1920 - 306 - 10);
        assert_eq!(place((-1920, 0, 1920, 1032), Some((-1910, 1056))).0, -1910);
    }

    #[test]
    fn it_does_not_cover_an_icon_in_the_overflow_menu() {
        let (_, y) = place((0, 0, 1920, 1032), Some((1600, 960)));
        assert!(y + 240 < 950);
    }

    #[test]
    fn without_an_icon_it_goes_to_the_corner() {
        assert_eq!(place((0, 0, 1920, 1032), None), (1604, 782));
    }
}
