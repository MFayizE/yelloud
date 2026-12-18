//! A volume for every program.
//!
//! Windows can only turn a program down. So the effect runs at the level of the loudest one, and
//! all others are turned down to their place with the volume Windows keeps for each of them.
//! What was set there before is written down first, and put back when it is no longer needed.

use crate::scale::strength;
use crate::view::{self, State};
use crate::{panes, programs};
use yelloud_engine::device::ComGuard;
use yelloud_engine::sessions::Sessions;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Manager};

/// Windows rounds volumes a little. Anything beyond this was done by somebody else.
const SAME: f32 = 0.004;

/// A program that uses the device, as shown to the user.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct App {
    pub id: String,
    pub name: String,
    /// Its own level if it has one, otherwise that of everything.
    pub level: f32,
    pub own: bool,
    pub playing: bool,
}

/// Position for the volume Windows keeps for a program, so that it comes out at `level` while the
/// effect runs at `engine`. Windows multiplies the sound with exactly that position.
fn turned_down(level: f32, engine: f32) -> f32 {
    let (wanted, given) = (strength(level), strength(engine));
    if wanted >= given { 1.0 } else { wanted / given }
}

/// What Windows had for each program before we changed it, by session key. Kept in a file, because
/// Windows remembers our changes even if this app crashes.
#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
struct Originals(BTreeMap<String, f32>);

struct Ledger {
    path: PathBuf,
    originals: Originals,
}

impl Ledger {
    fn open(path: PathBuf) -> Self {
        let text = crate::settings::read_limited(&path).unwrap_or_default();
        Self { path, originals: serde_json::from_str(&text).unwrap_or_default() }
    }

    fn get(&self, key: &str) -> Option<f32> {
        self.originals.0.get(key).copied()
    }

    /// Written to the disk before this returns, so that nothing is changed without a record.
    fn set(&mut self, key: &str, original: Option<f32>) -> std::io::Result<()> {
        if self.get(key) == original {
            return Ok(());
        }
        match original {
            Some(v) => self.originals.0.insert(key.into(), v),
            None => self.originals.0.remove(key),
        };
        crate::settings::write_atomic(&self.path, &serde_json::to_string_pretty(&self.originals)?)
    }
}

/// What to do with the volume of one program.
#[derive(Debug, PartialEq)]
struct Step {
    set: Option<f32>,
    original: Option<f32>,
}

/// `now`: what Windows has. `last`: what we set last, if anything. `original`: what was there
/// before us. `factor`: how far the program has to be turned down.
fn next_step(now: f32, last: Option<f32>, original: Option<f32>, factor: f32) -> Step {
    let original = match (last, original) {
        // Somebody moved it since: the user in the Windows mixer, or the program itself. That is
        // where they want it at the present level.
        (Some(last), Some(_)) if (now - last).abs() > SAME => {
            let factor_then = if factor > 0.0 { factor } else { 1.0 };
            (now / factor_then).min(1.0)
        }
        (_, Some(original)) => original,
        (_, None) => now,
    };
    let wanted = original * factor;
    Step {
        set: ((wanted - now).abs() > SAME).then_some(wanted),
        original: (factor < 1.0).then_some(original),
    }
}

pub struct Mixer {
    wake: Sender<()>,
    ledger: PathBuf,
    /// Held while volumes are changed. True once the app is ending, after which everything stays as
    /// it was given back.
    ended: Arc<Mutex<bool>>,
}

/// A program appeared, or a level changed.
pub fn look(app: &AppHandle) {
    if let Some(mixer) = app.try_state::<Mixer>() {
        let _ = mixer.wake.send(());
    }
}

pub fn start(app: &AppHandle, ledger: PathBuf) {
    let (wake, woken) = std::sync::mpsc::channel();
    let ended = Arc::new(Mutex::new(false));
    app.manage(Mixer { wake: wake.clone(), ledger: ledger.clone(), ended: Arc::clone(&ended) });
    let app = app.clone();
    std::thread::spawn(move || {
        let _com = ComGuard::init_mta();
        let ledger = Ledger::open(ledger);
        Desk { app, ledger, last: HashMap::new(), open: None, engine: 0.0, wake, ended }
            .run(&woken);
    });
}

/// Puts back what Windows had, before the app ends.
pub fn stop(app: &AppHandle) {
    let Some(mixer) = app.try_state::<Mixer>() else { return };
    let device = view::booster(app).wishes().device_id;
    let path = mixer.ledger.clone();
    *mixer.ended.lock().unwrap_or_else(|e| e.into_inner()) = true;
    let give_back = move || {
        let _com = ComGuard::init_mta();
        let sessions = Sessions::open(&device?, || {}).ok()?;
        give_back(&sessions, &mut Ledger::open(path));
        Some(())
    };
    let _ = std::thread::spawn(give_back).join();
}

fn give_back(sessions: &Sessions, ledger: &mut Ledger) {
    for session in sessions.list().unwrap_or_default() {
        if let Some(original) = ledger.get(&session.key) {
            if session.set_volume(original).is_ok() {
                let _ = ledger.set(&session.key, None);
            }
        }
    }
}

struct Desk {
    app: AppHandle,
    ledger: Ledger,
    /// What we set last, by session key.
    last: HashMap<String, f32>,
    /// The device being watched.
    open: Option<(String, Sessions)>,
    /// Level the effect runs at.
    engine: f32,
    wake: Sender<()>,
    ended: Arc<Mutex<bool>>,
}

impl Desk {
    fn run(mut self, woken: &Receiver<()>) {
        loop {
            match woken.recv_timeout(Duration::from_secs(1)) {
                // A drag wakes many times. Only the latest state counts.
                Ok(()) => woken.try_iter().for_each(drop),
                // Volumes may have been changed elsewhere. Without levels of their own, the
                // programs only matter to someone who is looking.
                Err(RecvTimeoutError::Timeout) => {
                    let needed = !view::booster(&self.app).wishes().own.is_empty();
                    if !needed && !panes::is_anything_open(&self.app) {
                        continue;
                    }
                }
                Err(RecvTimeoutError::Disconnected) => return,
            }
            let apps = {
                let ended_lock = Arc::clone(&self.ended);
                let ended = ended_lock.lock().unwrap_or_else(|e| e.into_inner());
                if *ended {
                    return;
                }
                self.look()
            };
            if let Some(apps) = apps {
                self.publish(apps);
            }
        }
    }

    /// Watches the device in use now. What was changed on another one is given back.
    fn follow(&mut self, device_id: Option<String>) {
        if self.open.as_ref().map(|(id, _)| id) == device_id.as_ref() {
            return;
        }
        if let Some((_, sessions)) = self.open.take() {
            give_back(&sessions, &mut self.ledger);
            self.last.clear();
        }
        let wake = self.wake.clone();
        self.open = device_id.and_then(|id| {
            let on_new = move || {
                let _ = wake.send(());
            };
            let sessions = Sessions::open(&id, on_new).ok()?;
            Some((id, sessions))
        });
    }

    /// Brings everything in order. Returns the programs, or nothing if it has to be tried again.
    fn look(&mut self) -> Option<Vec<App>> {
        let wishes = view::booster(&self.app).wishes();
        self.follow(wishes.device_id);
        let Some((_, sessions)) = &self.open else {
            return Some(Vec::new());
        };
        let Ok(sessions) = sessions.list() else {
            // The device is gone or audio was restarted. It is opened again next time.
            self.open = None;
            self.last.clear();
            return None;
        };

        let programs: Vec<_> = sessions
            .iter()
            .map(|s| if s.is_system_sounds { programs::system_sounds() } else { programs::of(s.process_id) })
            .collect();
        let own = |id: &str| wishes.own.get(id).copied();
        // Nothing has to be turned down while the effect does nothing.
        let loudest = programs.iter().flatten().filter_map(|p| own(&p.id)).reduce(f32::max);
        let loudest = loudest.filter(|_| !wishes.paused);
        let engine = wishes.everything.max(loudest.unwrap_or(0.0));

        // Whoever gets quieter goes first. The other way round, everyone else would be too loud
        // for a moment.
        let louder = engine > self.engine;
        self.engine = engine;
        if !louder {
            view::booster(&self.app).set_loudest(loudest);
        }
        let mut apps: Vec<App> = Vec::new();
        for (session, program) in sessions.iter().zip(&programs) {
            let Some(program) = program else { continue };
            let own = own(&program.id);
            let level = own.unwrap_or(wishes.everything);
            self.adjust(session, if loudest.is_some() { turned_down(level, engine) } else { 1.0 });
            match apps.iter_mut().find(|a| a.id == program.id) {
                Some(app) => app.playing |= session.is_playing,
                None => apps.push(App {
                    id: program.id.clone(),
                    name: program.name.clone(),
                    level,
                    own: own.is_some(),
                    playing: session.is_playing,
                }),
            }
        }
        if louder {
            view::booster(&self.app).set_loudest(loudest);
        }
        apps.sort_by_cached_key(|a| a.name.to_lowercase());
        Some(apps)
    }

    fn adjust(&mut self, session: &yelloud_engine::sessions::Session, factor: f32) {
        let Ok(now) = session.volume() else { return };
        let last = self.last.get(&session.key).copied();
        let step = next_step(now, last, self.ledger.get(&session.key), factor);
        if step.original.is_some() && self.ledger.set(&session.key, step.original).is_err() {
            return; // Without a record it could not be undone.
        }
        if let Some(volume) = step.set {
            if session.set_volume(volume).is_err() {
                return;
            }
        }
        if step.original.is_none() {
            let _ = self.ledger.set(&session.key, None);
            self.last.remove(&session.key);
        } else {
            self.last.insert(session.key.clone(), step.set.unwrap_or(now));
        }
    }

    fn publish(&self, apps: Vec<App>) {
        *self.app.state::<State>().apps.lock().unwrap_or_else(|e| e.into_inner()) = apps;
        view::show(&self.app);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a program comes out at, as the strength of a level.
    fn result(level: f32, engine: f32) -> f32 {
        strength(engine) * turned_down(level, engine)
    }

    #[test]
    fn every_program_comes_out_at_its_own_level() {
        for everything in [0.0, 30.0, 100.0, 150.0, 500.0] {
            for own in [10.0, 100.0, 300.0] {
                let engine = f32::max(everything, own);
                assert!((result(own, engine) - strength(own)).abs() < 1e-3);
                assert!((result(everything, engine) - strength(everything)).abs() < 1e-3);
            }
        }
    }

    #[test]
    fn nobody_is_turned_down_without_need() {
        assert_eq!(turned_down(150.0, 150.0), 1.0);
        assert_eq!(turned_down(0.0, 0.0), 1.0);
    }

    #[test]
    fn a_program_is_turned_down_and_given_back() {
        // The user had it at 80% in the Windows mixer.
        let down = next_step(0.8, None, None, 0.5);
        assert_eq!(down, Step { set: Some(0.4), original: Some(0.8) });
        assert_eq!(next_step(0.4, Some(0.4), Some(0.8), 0.5).set, None, "nothing left to do");
        let back = next_step(0.4, Some(0.4), Some(0.8), 1.0);
        assert_eq!(back, Step { set: Some(0.8), original: None });
    }

    #[test]
    fn programs_are_left_alone_while_no_level_is_set() {
        assert_eq!(next_step(0.3, None, None, 1.0), Step { set: None, original: None });
    }

    #[test]
    fn a_change_in_the_windows_mixer_is_respected() {
        // We had it at 0.4, the user moved it to 0.2.
        let step = next_step(0.2, Some(0.4), Some(0.8), 0.5);
        assert_eq!(step, Step { set: None, original: Some(0.4) });
    }

    #[test]
    fn after_a_crash_the_record_counts_not_what_is_found() {
        assert_eq!(next_step(0.4, None, Some(0.8), 1.0), Step { set: Some(0.8), original: None });
        assert_eq!(next_step(0.4, None, Some(0.8), 0.25).set, Some(0.2));
    }

    #[test]
    fn the_record_survives_a_restart() {
        let path = std::env::temp_dir().join(format!("yelloud-ledger-{}.json", std::process::id()));
        let mut ledger = Ledger::open(path.clone());
        ledger.set("chrome", Some(0.7)).unwrap();
        assert_eq!(Ledger::open(path.clone()).get("chrome"), Some(0.7));
        ledger.set("chrome", None).unwrap();
        assert_eq!(Ledger::open(path.clone()).get("chrome"), None);
        let _ = std::fs::remove_file(path);
    }
}
