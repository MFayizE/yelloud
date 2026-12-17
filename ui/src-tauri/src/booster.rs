//! The booster as the app sees it: the settings of every device, and how the one in use is doing.

use crate::settings::{DeviceSettings, Sound, Store};
use crate::status::{describe, Facts, StatusLine, MISSED_AFTER};
use osb_dsp::BoosterParams;
use osb_endpoints::helper::{self, Command, DeviceState, HelperStatus};
use osb_endpoints::{Attacher, WindowsRegistry};
use osb_shm::{OsbShmState, OutputId, OutputState, ShmView};
use osb_win_engine::default_render_id;
use osb_win_engine::levels::is_playing;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// How often the helper is asked about the same fault.
const ASK_EVERY: Duration = Duration::from_secs(300);

/// A playback device.
#[derive(Debug, Clone)]
struct Output {
    id: OutputId,
    /// GUID in curly brackets, the key of its settings.
    key: String,
    name: String,
}

/// Every device Windows remembers, connected or not.
fn known_outputs() -> Vec<Output> {
    let endpoints = Attacher::new(WindowsRegistry).endpoints().into_iter();
    endpoints
        .filter_map(|e| {
            Some(Output {
                id: OutputId::parse(&e.id)?,
                name: e.to_string(),
                key: e.id,
            })
        })
        .collect()
}

/// Tells whether audio is flowing through the APO right now. The shared state outlives reboots
/// and reinstalls, so only a heartbeat that is still moving proves anything.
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

/// What Windows and the helper say. Takes a few milliseconds to find out, so it is done without
/// holding on to the [`Booster`].
pub struct Observation {
    helper: HelperStatus,
    helper_running: bool,
    device_id: Option<String>,
    playing: bool,
}

impl Observation {
    pub fn make() -> Self {
        let device_id = default_render_id().ok();
        Self {
            helper: HelperStatus::load(&WindowsRegistry),
            helper_running: helper::is_running(),
            playing: device_id.as_deref().is_some_and(|id| is_playing(id).unwrap_or(false)),
            device_id,
        }
    }
}

pub struct Booster {
    store: Store,
    shm: Option<ShmView>,
    bypass: bool,
    /// The device Windows plays to.
    output: Option<Output>,
    helper: HelperStatus,
    helper_running: bool,
    heartbeat: HeartbeatWatch,
    /// Since when sound has been playing without going through the booster.
    missed_since: Option<Instant>,
    asked_at: Option<Instant>,
}

impl Booster {
    pub fn open(settings_file: PathBuf) -> Self {
        Self {
            store: Store::open(settings_file),
            shm: None,
            bypass: false,
            output: None,
            helper: HelperStatus::default(),
            helper_running: false,
            heartbeat: HeartbeatWatch::default(),
            missed_since: None,
            asked_at: None,
        }
    }

    fn shared(&self) -> Option<&OsbShmState> {
        self.shm.as_ref().map(ShmView::state).filter(|s| s.is_valid())
    }

    /// Hands the settings of every known device to the audio engine.
    fn connect(&mut self) {
        self.shm = ShmView::open(false).filter(|v| v.state().is_valid());
        let Some(shared) = self.shared() else {
            return;
        };
        let outputs = known_outputs();
        let old = shared.old_settings();
        if self.store.is_new && old != BoosterParams::default() {
            // The version before this one had one setting for all devices. Nothing may change
            // just because of the update.
            for output in &outputs {
                let settings = DeviceSettings {
                    name: output.name.clone(),
                    volume: old.volume_percent,
                    sound: Sound::from_id(old.preset as u32),
                    ..Default::default()
                };
                self.store.set(&output.key, settings);
            }
        }
        self.store.is_new = false;
        outputs.iter().for_each(|output| self.hand_over(output));
    }

    fn hand_over(&self, output: &Output) {
        let block = self.shared().and_then(|s| s.claim_output(output.id));
        if let Some(block) = block {
            block.settings.store(&self.store.get(&output.key, &output.name).to_params());
        }
    }

    /// To be called every second. Returns whether another device is in use now.
    pub fn tick(&mut self, seen: Observation) -> bool {
        if self.shared().is_none() {
            self.connect();
        }
        if let Some(shared) = self.shared() {
            shared.app_is_here(!self.bypass);
        }

        self.helper = seen.helper;
        self.helper_running = seen.helper_running;
        let id = seen.device_id.as_deref().and_then(OutputId::parse);
        let switched = id != self.output.as_ref().map(|o| o.id);
        if switched {
            self.output = id.and_then(|id| known_outputs().into_iter().find(|o| o.id == id));
            if let Some(output) = &self.output {
                self.hand_over(output);
            }
        }

        if switched || !seen.playing || self.is_live() {
            self.missed_since = None;
        } else {
            self.missed_since.get_or_insert_with(Instant::now);
        }
        let expected =
            matches!(self.device(), None | Some(DeviceState::Works | DeviceState::Prepared));
        let asked_lately = self.asked_at.is_some_and(|t| t.elapsed() < ASK_EVERY);
        if self.missed() > MISSED_AFTER
            && expected
            && !asked_lately
            && helper::send(Command::Check).is_ok()
        {
            self.asked_at = Some(Instant::now());
        }

        // A full or write-protected disk is no reason to bother anyone. The next second tries
        // again, and until then the settings are in use anyway.
        let _ = self.store.save();
        switched
    }

    /// Gives sound back the way it is, and keeps what was set.
    pub fn quit(&mut self) {
        if let Some(shared) = self.shared() {
            shared.app_is_here(false);
        }
        let _ = self.store.save();
    }

    pub fn device_name(&self) -> &str {
        self.output.as_ref().map_or("", |o| &o.name)
    }

    /// Settings of the device in use.
    pub fn settings(&self) -> DeviceSettings {
        let output = self.output.as_ref();
        output.map_or_else(DeviceSettings::default, |o| self.store.get(&o.key, &o.name))
    }

    /// Changes the settings of the device in use. Takes effect at once.
    pub fn change(&mut self, how: impl FnOnce(&mut DeviceSettings)) {
        let Some(output) = self.output.clone() else {
            return;
        };
        let mut settings = self.store.get(&output.key, &output.name);
        how(&mut settings);
        settings.volume = settings.volume.clamp(0.0, 500.0);
        settings.ceiling_db = settings.ceiling_db.clamp(-6.0, -0.05);
        settings.changed = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |t| t.as_secs());
        self.store.set(&output.key, settings);
        self.hand_over(&output);
    }

    pub fn bypass(&self) -> bool {
        self.bypass
    }

    pub fn set_bypass(&mut self, bypass: bool) {
        self.bypass = bypass;
        if let Some(shared) = self.shared() {
            shared.app_is_here(!bypass);
        }
    }

    fn missed(&self) -> Duration {
        self.missed_since.map_or(Duration::ZERO, |t| t.elapsed())
    }

    fn device(&self) -> Option<DeviceState> {
        let output = self.output.as_ref()?;
        self.helper.devices.get(&output.key).copied()
    }

    /// Whether the effect is in place on the device in use.
    pub fn is_set_up(&mut self) -> bool {
        self.is_live() || self.device() == Some(DeviceState::Works)
    }

    /// Meters of the device in use.
    pub fn meters(&self) -> Option<&OutputState> {
        self.shared()?.output(self.output.as_ref()?.id)
    }

    /// Whether sound is going through the booster right now.
    pub fn is_live(&mut self) -> bool {
        let Some(id) = self.output.as_ref().map(|o| o.id) else {
            return false;
        };
        let beats = self.meters().map_or(0, |o| o.heartbeat.load(Ordering::Relaxed));
        self.heartbeat.observe(id, beats)
    }

    pub fn status(&mut self) -> StatusLine {
        describe(&Facts {
            bypass: self.bypass,
            live: self.is_live(),
            missed: self.missed(),
            helper_running: self.helper_running,
            helper: &self.helper,
            device: self.device(),
            any_output: self.output.is_some(),
        })
    }
}
