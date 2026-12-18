//! Looks at GitHub for a new version once a day, and installs it when the user asks for that.
//! Every version is signed. One that was not signed by us is never started.

use crate::{panes, view};
use serde::Serialize;
use std::io;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};
use tauri_plugin_updater::{Error, Update, UpdaterExt};

/// The first look waits until Windows has started everything else.
const FIRST_LOOK_AFTER: Duration = Duration::from_secs(30);
const LOOK_EVERY: Duration = Duration::from_secs(24 * 3600);
/// After a failed look, for example without a connection.
const RETRY_AFTER: Duration = Duration::from_secs(3600);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    /// Waits for the user to say yes.
    #[default]
    Ready,
    Loading,
    /// The installer is there. Windows asks for permission to run it.
    Starting,
    /// It did not arrive, or is not what it claims to be.
    Lost,
    /// The user did not give permission.
    Refused,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Look {
    #[default]
    Never,
    Busy,
    Done,
    Failed,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct UpdateView {
    /// The new version, if there is one.
    pub version: Option<String>,
    pub step: Step,
    /// How much of it has arrived.
    pub percent: u8,
    /// The user does not want to be reminded for now.
    pub later: bool,
    pub look: Look,
    /// This version runs for the first time, after an update.
    pub is_new: bool,
}

#[derive(Default)]
struct Inner {
    found: Option<Update>,
    shown: UpdateView,
    look_at: Option<Instant>,
}

impl Inner {
    fn is_working(&self) -> bool {
        matches!(self.shown.step, Step::Loading | Step::Starting)
    }
}

#[derive(Default)]
pub struct Updates(Mutex<Inner>);

fn updates<T>(app: &AppHandle, with: impl FnOnce(&mut Inner) -> T) -> T {
    with(&mut app.state::<Updates>().0.lock().unwrap_or_else(|e| e.into_inner()))
}

/// Changes what is shown, and shows it.
fn tell(app: &AppHandle, how: impl FnOnce(&mut UpdateView)) {
    updates(app, |u| how(&mut u.shown));
    view::show(app);
}

pub fn shown(app: &AppHandle) -> UpdateView {
    updates(app, |u| u.shown.clone())
}

/// `was_updated`: another version ran here the last time.
pub fn start(app: &AppHandle, was_updated: bool) {
    updates(app, |u| {
        u.shown.is_new = was_updated;
        u.look_at = Some(Instant::now() + FIRST_LOOK_AFTER);
    });
}

/// To be called every now and then.
pub fn tick(app: &AppHandle) {
    let due = updates(app, |u| u.look_at.is_some_and(|t| t <= Instant::now()) && !u.is_working());
    if !due {
        return;
    }
    clear_away();
    if view::booster(app).preferences().find_updates {
        look(app);
    } else {
        updates(app, |u| u.look_at = Some(Instant::now() + LOOK_EVERY));
    }
}

/// Deletes the installers of earlier updates. They cannot do that themselves while they run.
fn clear_away() {
    let Ok(all) = std::fs::read_dir(std::env::temp_dir()) else { return };
    for folder in all.flatten() {
        let name = folder.file_name();
        let name = name.to_string_lossy();
        if name.starts_with("Yelloud-") && name.contains("-updater-") {
            let _ = std::fs::remove_dir_all(folder.path());
        }
    }
}

/// Looks whether there is a new version.
pub fn look(app: &AppHandle) {
    let free = updates(app, |u| {
        let busy = u.shown.look == Look::Busy || u.is_working();
        if !busy {
            u.shown.look = Look::Busy;
            u.look_at = Some(Instant::now() + RETRY_AFTER);
        }
        !busy
    });
    if !free {
        return;
    }
    view::show(app);
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let handle = app.clone();
        let updater = app.updater_builder().timeout(Duration::from_secs(30)).on_before_exit(move || {
            // Saves everything, and lets sound pass as it is while the effect is replaced. If
            // nothing comes of it, the next second turns the boost on again.
            view::booster(&handle).quit();
        });
        let found = match updater.build() {
            Ok(updater) => updater.check().await,
            Err(e) => Err(e),
        };
        updates(&app, |u| match found {
            Ok(found) => {
                let version = found.as_ref().map(|f| f.version.clone());
                u.shown = UpdateView { version, look: Look::Done, is_new: u.shown.is_new, ..Default::default() };
                u.found = found;
                u.look_at = Some(Instant::now() + LOOK_EVERY);
            }
            Err(_) => u.shown.look = Look::Failed,
        });
        view::show(&app);
    });
}

/// Fetches the new version and starts its installer, which ends this app and starts it again.
pub fn install(app: &AppHandle) {
    let found = updates(app, |u| {
        u.found.clone().filter(|_| !u.is_working())
    });
    let Some(update) = found else { return };
    tell(app, |v| (v.step, v.percent, v.later) = (Step::Loading, 0, false));
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let mut arrived: u64 = 0;
        let progress = |bytes: usize, all: Option<u64>| {
            arrived = arrived.saturating_add(bytes as u64);
            let percent = (arrived.saturating_mul(100) / all.unwrap_or(u64::MAX).max(1)).min(100) as u8;
            if shown(&app).percent != percent {
                tell(&app, |v| v.percent = percent);
            }
        };
        let Ok(installer) = update.download(progress, || {}).await else {
            return tell(&app, |v| v.step = Step::Lost);
        };
        tell(&app, |v| v.step = Step::Starting);
        // Only comes back if it did not work, as late as Windows has its answer.
        let outcome = tauri::async_runtime::spawn_blocking(move || update.install(installer)).await;
        let refused = matches!(&outcome, Ok(Err(Error::Io(e))) if e.kind() == io::ErrorKind::PermissionDenied);
        tell(&app, |v| v.step = if refused { Step::Refused } else { Step::Lost });
    });
}

/// From the tray menu, where nothing would show what is going on.
pub fn install_in_sight(app: &AppHandle) {
    panes::open_main(app);
    install(app);
}

#[tauri::command(async)]
pub fn find_update(app: AppHandle) {
    look(&app);
}

#[tauri::command(async)]
pub fn install_update(app: AppHandle) {
    install(&app);
}

/// Hides the news about this or the next version.
#[tauri::command(async)]
pub fn update_later(app: AppHandle) {
    tell(&app, |v| if v.is_new { v.is_new = false } else { v.later = true });
}

#[tauri::command(async)]
pub fn set_find_updates(app: AppHandle, on: bool) {
    view::booster(&app).change_preferences(|p| p.find_updates = on);
    view::show(&app);
}

/// Opens the page that says what changed.
#[tauri::command(async)]
pub fn show_news(app: AppHandle) {
    let shown = shown(&app);
    let found = shown.version.filter(|_| !shown.is_new);
    let version = found.unwrap_or_else(|| app.package_info().version.to_string());
    // The text came from outside, and becomes part of an address.
    let version: String =
        version.chars().filter(|c| c.is_ascii_alphanumeric() || ".-".contains(*c)).collect();
    view::open(concat!(env!("CARGO_PKG_REPOSITORY"), "/releases/tag/v"), &version);
}
