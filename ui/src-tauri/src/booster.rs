//! The booster as the app sees it: the settings of every device, and how the one in use is doing.

use crate::hearing::{self, Hearing};
use crate::scale::shifted;
use crate::settings::{Band, DeviceSettings, Preferences, Store};
use crate::status::{describe, Facts, StatusLine, MISSED_AFTER};
use yelloud_endpoints::helper::{self, Command, DeviceState, HelperStatus};
use yelloud_endpoints::{Attacher, WindowsRegistry};
use yelloud_shm::{ShmState, OutputId, ShmView};
use yelloud_engine::default_render_id;
use yelloud_engine::levels::{is_playing, volume_db};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// How often the helper is asked about the same fault.
const ASK_EVERY: Duration = Duration::from_secs(300);

/// A playback device.
#[derive(Debug, Clone)]
pub(crate) struct Output {
    id: OutputId,
    /// GUID in curly brackets, the key of its settings.
    key: String,
    name: String,
    headphones: bool,
}

/// Platform audio environment boundary injected into [`Booster`] for testability.
pub(crate) trait AudioEnv: Send {
    fn known_outputs(&self) -> Vec<Output>;
    fn open_shm(&self) -> Option<ShmView>;
    fn check_helper(&self) -> bool;
}

pub struct WindowsAudioEnv;

impl AudioEnv for WindowsAudioEnv {
    fn known_outputs(&self) -> Vec<Output> {
        known_outputs()
    }

    fn open_shm(&self) -> Option<ShmView> {
        #[cfg(feature = "e2e-harness")]
        let create = e2e_device().is_some();
        #[cfg(not(feature = "e2e-harness"))]
        let create = false;
        ShmView::open(create).filter(|v| v.state().is_valid())
    }

    fn check_helper(&self) -> bool {
        helper::send(Command::Check).is_ok()
    }
}

#[cfg(feature = "e2e-harness")]
fn e2e_device() -> Option<Output> {
    let key = std::env::var("YELLOUD_E2E_DEVICE").ok()?;
    let id = OutputId::parse(&key)?;
    Some(Output {
        id,
        key,
        name: "Headphones (E2E Virtual Audio)".into(),
        headphones: true,
    })
}

/// Every device Windows remembers, connected or not.
fn known_outputs() -> Vec<Output> {
    #[cfg(feature = "e2e-harness")]
    if let Some(dev) = e2e_device() {
        return vec![dev];
    }
    let endpoints = Attacher::new(WindowsRegistry).endpoints().into_iter();
    endpoints
        .filter_map(|e| {
            Some(Output {
                id: OutputId::parse(&e.id)?,
                name: e.to_string(),
                headphones: e.headphones,
                key: e.id,
            })
        })
        .collect()
}

/// Counted in days since 1970.
fn today() -> u32 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.map_or(0, |t| (t.as_secs() / 86_400) as u32)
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
    /// What the Windows volume of the device does to sound. Nothing when it is muted.
    volume_db: Option<f32>,
}

impl Observation {
    pub fn make() -> Self {
        #[cfg(feature = "e2e-harness")]
        if let Some(dev) = e2e_device() {
            return Self {
                helper: HelperStatus::default(),
                helper_running: true,
                device_id: Some(format!("{{0.0.0.00000000}}.{}", dev.key)),
                playing: false,
                volume_db: None,
            };
        }
        let device_id = default_render_id().ok();
        Self {
            helper: HelperStatus::load(&WindowsRegistry),
            helper_running: helper::is_running(),
            playing: device_id.as_deref().is_some_and(|id| is_playing(id).unwrap_or(false)),
            volume_db: device_id.as_deref().and_then(|id| volume_db(id).ok().flatten()),
            device_id,
        }
    }
}

/// What the mixer has to bring about.
pub struct Wishes {
    /// The device in use, as Windows calls it.
    pub device_id: Option<String>,
    /// Level of all programs without one of their own.
    pub everything: f32,
    pub own: BTreeMap<String, f32>,
    pub paused: bool,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct HearingView {
    /// The device in use is worn on the head.
    pub headphones: bool,
    /// Share of what is safe, over the last seven days.
    pub week: f32,
    pub hours: f32,
    pub protect: bool,
    /// How much the sound is turned down for it, in whole dB.
    pub eased_db: f32,
}

pub struct Booster<E = WindowsAudioEnv> {
    env: E,
    store: Store,
    hearing: Hearing,
    ease_db: f32,
    device_id: Option<String>,
    /// Highest level any program has for itself. The effect has to reach it.
    loudest: Option<f32>,
    /// Equalizer and tuning are left out for a moment, to compare.
    flat: bool,
    shm: Option<ShmView>,
    paused: bool,
    /// The device Windows plays to.
    output: Option<Output>,
    helper: HelperStatus,
    helper_running: bool,
    heartbeat: HeartbeatWatch,
    /// Since when sound has been playing without going through the booster.
    missed_since: Option<Instant>,
    asked_at: Option<Instant>,
}

impl Booster<WindowsAudioEnv> {
    pub fn open(folder: PathBuf) -> Self {
        Self::with_env(folder, WindowsAudioEnv)
    }
}

impl<E: AudioEnv> Booster<E> {
    pub(crate) fn with_env(folder: PathBuf, env: E) -> Self {
        Self {
            env,
            store: Store::open(folder.join("settings.json")),
            hearing: Hearing::open(folder.join("listening.json")),
            ease_db: 0.0,
            device_id: None,
            loudest: None,
            flat: false,
            shm: None,
            paused: false,
            output: None,
            helper: HelperStatus::default(),
            helper_running: false,
            heartbeat: HeartbeatWatch::default(),
            missed_since: None,
            asked_at: None,
        }
    }

    fn shared(&self) -> Option<&ShmState> {
        self.shm.as_ref().map(ShmView::state).filter(|s| s.is_valid())
    }

    /// Hands the settings of every known device to the audio engine.
    fn connect(&mut self) {
        self.shm = self.env.open_shm();
        if self.shared().is_some() {
            self.env.known_outputs().iter().for_each(|output| self.hand_over(output));
        }
    }

    fn hand_over(&self, output: &Output) {
        let Some(block) = self.shared().and_then(|s| s.claim_output(output.id)) else {
            return;
        };
        let mut settings = self.store.get(&output.key, &output.name);
        if self.output.as_ref().is_some_and(|o| o.id == output.id) {
            settings.volume = settings.volume.max(self.loudest.unwrap_or(0.0));
            settings.volume = shifted(settings.volume, self.ease_db);
            if self.flat {
                settings.tuning = None;
                settings.equalizer.on = false;
            }
        }
        block.settings.store(&settings.to_params());
    }

    fn hand_over_current(&self) {
        if let Some(output) = &self.output {
            self.hand_over(output);
        }
    }

    /// To be called every second. Returns whether another device is in use now.
    pub fn tick(&mut self, seen: Observation) -> bool {
        if self.shared().is_none() {
            self.connect();
        }
        if let Some(shared) = self.shared() {
            shared.app_is_here(!self.paused);
        }

        self.helper = seen.helper;
        self.helper_running = seen.helper_running;
        let id = seen.device_id.as_deref().and_then(OutputId::parse);
        let switched = id != self.output.as_ref().map(|o| o.id);
        self.device_id = seen.device_id;
        if switched {
            let before = self.output.take();
            self.output = id.and_then(|id| self.env.known_outputs().into_iter().find(|o| o.id == id));
            self.loudest = None;
            before.iter().chain(&self.output).for_each(|output| self.hand_over(output));
        }
        self.look_after_hearing(seen.volume_db);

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
            && self.env.check_helper()
        {
            self.asked_at = Some(Instant::now());
        }

        // A full or write-protected disk is no reason to bother anyone. The next second tries
        // again, and until then the settings are in use anyway.
        let _ = self.store.save();
        switched
    }

    /// Adds what was just heard, and eases the level if that is wanted and needed.
    fn look_after_hearing(&mut self, volume_db: Option<f32>) {
        let on_head = self.output.as_ref().is_some_and(|o| o.headphones);
        let level = volume_db.filter(|_| on_head && self.is_live()).and_then(|volume| {
            let block = self.shared()?.output(self.output.as_ref()?.id)?;
            let loudness = f32::from_bits(block.output_lufs_bits.load(Ordering::Relaxed));
            (loudness > -60.0).then(|| hearing::estimate_db(loudness, volume))
        });
        let today = today();
        if let Some(level) = level {
            self.hearing.listen(today, level);
        }
        let wanted = on_head && self.store.preferences().protect_hearing;
        let ease = self.hearing.ease(today, wanted, level);
        // Hardly anyone hears a tenth of a dB, so nothing smaller is worth a change.
        if (ease - self.ease_db).abs() >= 0.1 || (ease == 0.0 && self.ease_db != 0.0) {
            self.ease_db = ease;
            self.hand_over_current();
        }
    }

    pub fn hearing(&self) -> HearingView {
        let (week, hours) = self.hearing.week(today());
        HearingView {
            headphones: self.output.as_ref().is_some_and(|o| o.headphones),
            week: (week * 100.0).round() / 100.0,
            hours: (hours * 10.0).round() / 10.0,
            protect: self.store.preferences().protect_hearing,
            eased_db: self.ease_db.round(),
        }
    }

    pub fn wishes(&self) -> Wishes {
        Wishes {
            device_id: self.device_id.clone(),
            everything: self.settings().volume,
            own: self.store.programs().clone(),
            paused: self.paused,
        }
    }

    /// Told by the mixer, once everyone else is turned down for it.
    pub fn set_loudest(&mut self, loudest: Option<f32>) {
        if self.loudest != loudest {
            self.loudest = loudest;
            self.hand_over_current();
        }
    }

    pub fn set_program(&mut self, id: &str, level: Option<f32>) {
        self.store.set_program(id, level);
    }

    pub fn compare(&mut self, flat: bool) {
        self.flat = flat;
        self.hand_over_current();
    }

    pub fn curves(&self) -> &BTreeMap<String, Vec<Band>> {
        self.store.curves()
    }

    pub fn set_curve(&mut self, name: &str, bands: Option<Vec<Band>>) {
        self.store.set_curve(name, bands);
    }

    /// Gives sound back the way it is, and keeps what was set.
    pub fn quit(&mut self) {
        if let Some(shared) = self.shared() {
            shared.app_is_here(false);
        }
        self.hearing.save(today());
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

    pub fn preferences(&self) -> &Preferences {
        self.store.preferences()
    }

    pub fn change_preferences(&mut self, how: impl FnOnce(&mut Preferences)) {
        self.store.change_preferences(how);
    }

    pub fn is_paused(&self) -> bool {
        self.paused
    }

    /// Paused means that sound passes through as if the app was not there.
    pub fn pause(&mut self, paused: bool) {
        self.paused = paused;
        if let Some(shared) = self.shared() {
            shared.app_is_here(!paused);
        }
    }

    fn missed(&self) -> Duration {
        self.missed_since.map_or(Duration::ZERO, |t| t.elapsed())
    }

    fn device(&self) -> Option<DeviceState> {
        let output = self.output.as_ref()?;
        self.helper.devices.get(&output.key).copied()
    }

    /// Whether sound is going through the booster right now.
    fn is_live(&mut self) -> bool {
        let Some(id) = self.output.as_ref().map(|o| o.id) else {
            return false;
        };
        let block = self.shared().and_then(|s| s.output(id));
        let beats = block.map_or(0, |o| o.heartbeat.load(Ordering::Relaxed));
        self.heartbeat.observe(id, beats)
    }

    pub fn status(&mut self) -> StatusLine {
        describe(&Facts {
            paused: self.paused,
            live: self.is_live(),
            missed: self.missed(),
            helper_running: self.helper_running,
            helper: &self.helper,
            device: self.device(),
            any_output: self.output.is_some(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{Appearance, Shape, Sound};
    use std::sync::atomic::AtomicU64;
    use std::sync::{Mutex, MutexGuard, Once};

    static NEXT_DIR: AtomicU64 = AtomicU64::new(1);
    static SHM_LOCK: Mutex<()> = Mutex::new(());

    struct TestBooster {
        booster: Booster,
        dir: PathBuf,
        _lock: MutexGuard<'static, ()>,
    }

    impl std::ops::Deref for TestBooster {
        type Target = Booster;
        fn deref(&self) -> &Self::Target {
            &self.booster
        }
    }

    impl std::ops::DerefMut for TestBooster {
        fn deref_mut(&mut self) -> &mut Self::Target {
            &mut self.booster
        }
    }

    impl Drop for TestBooster {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn temp_dir() -> PathBuf {
        let n = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("yelloud-booster-test-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn init_test_shm() -> ShmView {
        static INIT: Once = Once::new();
        INIT.call_once(|| {
            let path = std::env::temp_dir().join(format!("yelloud-booster-{}.shm", std::process::id()));
            std::env::set_var("YELLOUD_STATE_FILE", path);
        });
        ShmView::open(true).expect("test shm")
    }

    fn make_output(guid: &str, name: &str, headphones: bool) -> Output {
        Output {
            id: OutputId::parse(guid).unwrap(),
            key: guid.to_string(),
            name: name.to_string(),
            headphones,
        }
    }

    fn make_booster(output: Option<Output>) -> TestBooster {
        let lock = SHM_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = temp_dir();
        let mut booster = Booster::open(dir.clone());
        let shm = init_test_shm();
        shm.state().app_is_here(true);
        booster.shm = Some(shm);
        booster.device_id = output.as_ref().map(|o| format!("{{0.0.0.00000000}}.{}", o.key));
        booster.output = output;
        TestBooster { booster, dir, _lock: lock }
    }

    #[test]
    fn heartbeat_watch_requires_advancing_beats_and_resets_on_device_switch() {
        let mut watch = HeartbeatWatch::default();
        let a = OutputId::parse("{10000000-0000-0000-0000-000000000001}").unwrap();
        let b = OutputId::parse("{10000000-0000-0000-0000-000000000002}").unwrap();

        assert!(!watch.observe(a, 10), "first reading never proves live audio");
        assert!(!watch.observe(a, 10), "unchanged heartbeat stays not live");
        assert!(watch.observe(a, 11), "advancing heartbeat proves live audio");
        assert!(watch.observe(a, 11), "stays live briefly after last beat");
        assert!(!watch.observe(b, 50), "switching device clears liveness");
        assert!(watch.observe(b, 51), "new device becomes live once its beat moves");
    }

    #[test]
    fn change_clamps_volume_and_ceiling_and_hands_over_to_shm() {
        let out = make_output("{20000000-0000-0000-0000-000000000001}", "Speakers", false);
        let mut booster = make_booster(Some(out.clone()));

        booster.change(|s| {
            s.volume = 999.0;
            s.ceiling_db = 2.0;
            s.sound = Sound::Movie;
            s.night = true;
        });
        let saved = booster.settings();
        assert_eq!(saved.volume, 500.0);
        assert_eq!(saved.ceiling_db, -0.05);
        assert_eq!(saved.sound, Sound::Movie);
        assert!(saved.night);

        let shm_params = booster
            .shared()
            .unwrap()
            .output(out.id)
            .unwrap()
            .settings
            .load()
            .unwrap();
        assert_eq!(shm_params.volume_percent, 500.0);
        assert!(shm_params.night);

        booster.change(|s| {
            s.volume = -40.0;
            s.ceiling_db = -20.0;
        });
        let saved = booster.settings();
        assert_eq!(saved.volume, 0.0);
        assert_eq!(saved.ceiling_db, -6.0);
    }

    #[test]
    fn change_without_active_output_is_a_safe_noop() {
        let mut booster = make_booster(None);
        assert_eq!(booster.device_name(), "");
        booster.change(|s| s.volume = 300.0);
        assert_eq!(booster.settings().volume, DeviceSettings::default().volume);
    }

    #[test]
    fn set_loudest_and_compare_only_override_live_shm_not_stored_settings() {
        let out = make_output("{20000000-0000-0000-0000-000000000002}", "Headphones", true);
        let mut booster = make_booster(Some(out.clone()));

        booster.change(|s| {
            s.volume = 150.0;
            s.equalizer.on = true;
            s.equalizer.bands = vec![Band { shape: Shape::Bell, hz: 1000.0, db: 6.0, q: 1.2 }];
        });

        // A per-app slider louder than master raises SHM volume without mutating stored master.
        booster.set_loudest(Some(320.0));
        assert_eq!(booster.settings().volume, 150.0);
        let live = booster.shared().unwrap().output(out.id).unwrap().settings.load().unwrap();
        assert_eq!(live.volume_percent, 320.0);
        assert!(live.bands.iter().any(|b| (b.gain_db - 6.0).abs() < 0.01));

        // Compare(true) strips equalizer bands in SHM while keeping them saved in settings.
        booster.compare(true);
        let flat = booster.shared().unwrap().output(out.id).unwrap().settings.load().unwrap();
        assert!(flat.bands.iter().all(|b| b.gain_db == 0.0));
        assert!(booster.settings().equalizer.on);

        booster.compare(false);
        booster.set_loudest(None);
        let restored = booster.shared().unwrap().output(out.id).unwrap().settings.load().unwrap();
        assert_eq!(restored.volume_percent, 150.0);
        assert!(restored.bands.iter().any(|b| (b.gain_db - 6.0).abs() < 0.01));
    }

    #[test]
    fn pause_and_quit_control_boosting_and_persist_settings() {
        let out = make_output("{20000000-0000-0000-0000-000000000003}", "Speakers", false);
        let mut booster = make_booster(Some(out));

        booster.pause(true);
        assert!(booster.is_paused());
        assert!(!booster.shared().unwrap().is_boosting());
        assert!(!booster.status().ok);

        booster.pause(false);
        assert!(!booster.is_paused());
        assert!(booster.shared().unwrap().is_boosting());

        booster.change_preferences(|p| {
            p.theme = Appearance::Dark;
            p.protect_hearing = true;
            p.shortcuts = false;
        });
        assert_eq!(booster.preferences().theme, Appearance::Dark);
        assert!(booster.preferences().protect_hearing);
        assert!(!booster.preferences().shortcuts);

        booster.quit();
        assert!(!booster.shared().unwrap().is_boosting());
        assert!(booster.dir.join("settings.json").is_file());
    }

    #[test]
    fn curves_programs_wishes_and_hearing_view_reflect_state() {
        let out = make_output("{20000000-0000-0000-0000-000000000004}", "Headphones (XM5)", true);
        let mut booster = make_booster(Some(out.clone()));

        booster.change(|s| s.volume = 220.0);
        booster.set_program("chrome.exe", Some(300.0));
        booster.set_curve("Warm", Some(vec![Band { shape: Shape::Bell, hz: 125.0, db: 4.0, q: 1.0 }]));
        assert!(booster.curves().contains_key("Warm"));

        let wishes = booster.wishes();
        assert_eq!(wishes.everything, 220.0);
        assert_eq!(wishes.own.get("chrome.exe"), Some(&300.0));
        assert!(!wishes.paused);

        booster.set_curve("Warm", None);
        assert!(!booster.curves().contains_key("Warm"));

        booster.change_preferences(|p| p.protect_hearing = true);
        let hearing = booster.hearing();
        assert!(hearing.headphones);
        assert!(hearing.protect);
        assert_eq!(hearing.eased_db, 0.0);

        // Live heartbeat updates status to active/ok.
        booster.shared().unwrap().claim_output(out.id).unwrap().heartbeat.store(1, Ordering::Relaxed);
        assert!(!booster.is_live());
        booster.shared().unwrap().claim_output(out.id).unwrap().heartbeat.store(2, Ordering::Relaxed);
        assert!(booster.is_live());
        assert!(booster.status().ok);
    }

    struct FakeEnv {
        outputs: Vec<Output>,
        checks: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    }

    impl AudioEnv for FakeEnv {
        fn known_outputs(&self) -> Vec<Output> {
            self.outputs.clone()
        }

        fn open_shm(&self) -> Option<ShmView> {
            Some(init_test_shm())
        }

        fn check_helper(&self) -> bool {
            self.checks.fetch_add(1, Ordering::SeqCst);
            true
        }
    }

    fn observation(device_guid: Option<&str>, playing: bool) -> Observation {
        Observation {
            helper: HelperStatus::default(),
            helper_running: true,
            device_id: device_guid.map(|g| format!("{{0.0.0.00000000}}.{g}")),
            playing,
            volume_db: Some(0.0),
        }
    }

    #[test]
    fn tick_switches_devices_clears_loudest_and_rate_limits_helper_checks() {
        let _lock = SHM_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = temp_dir();
        let a = make_output("{30000000-0000-0000-0000-000000000001}", "Speakers", false);
        let b = make_output("{30000000-0000-0000-0000-000000000002}", "Headphones", true);
        let checks = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let env = FakeEnv { outputs: vec![a.clone(), b.clone()], checks: checks.clone() };
        let mut booster = Booster::with_env(dir.clone(), env);

        assert!(booster.tick(observation(Some(&a.key), false)));
        assert_eq!(booster.device_name(), "Speakers");
        booster.change(|s| s.volume = 180.0);
        booster.set_loudest(Some(300.0));

        // Unchanged device returns false and keeps loudest.
        assert!(!booster.tick(observation(Some(&a.key), false)));
        assert_eq!(booster.loudest, Some(300.0));

        // Switching to device B clears loudest and hands over both outputs.
        assert!(booster.tick(observation(Some(&b.key), false)));
        assert_eq!(booster.device_name(), "Headphones");
        assert_eq!(booster.loudest, None);

        // Simulated prolonged missed audio triggers exactly one helper check (rate-limited).
        booster.missed_since = Some(Instant::now() - MISSED_AFTER - Duration::from_secs(2));
        assert!(!booster.tick(observation(Some(&b.key), true)));
        assert_eq!(checks.load(Ordering::SeqCst), 1);
        assert!(!booster.tick(observation(Some(&b.key), true)));
        assert_eq!(checks.load(Ordering::SeqCst), 1, "must not spam helper within ASK_EVERY");

        let _ = std::fs::remove_dir_all(dir);
    }
}
