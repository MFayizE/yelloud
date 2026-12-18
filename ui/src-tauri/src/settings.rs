//! What the user chose for each playback device, kept in a file they can read and copy.

use yelloud_dsp::equalizer::{EqBand, EqKind, EQ_BANDS};
use yelloud_dsp::presets::Preset;
use yelloud_dsp::BoosterParams;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io;
use std::path::PathBuf;

/// The first half of the engine's bands tunes the headphone, the second half is the user's own.
const BANDS_EACH: usize = EQ_BANDS / 2;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sound {
    #[default]
    Clean,
    Laptop,
    Movie,
    Voice,
    Pure,
}

impl Sound {
    pub fn preset(self) -> Preset {
        Preset::from_id(self as u32)
    }
}

impl From<Preset> for Sound {
    fn from(preset: Preset) -> Self {
        match preset {
            Preset::CleanBoost => Self::Clean,
            Preset::LaptopSpeakers => Self::Laptop,
            Preset::MovieNight => Self::Movie,
            Preset::VoiceMeetings => Self::Voice,
            Preset::PureUnity => Self::Pure,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shape {
    Bell,
    LowShelf,
    HighShelf,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Band {
    pub shape: Shape,
    pub hz: f32,
    pub db: f32,
    pub q: f32,
}

const MAX_JSON_BYTES: u64 = 2 * 1024 * 1024;
const MAX_EQ_BANDS: usize = 10;
const MAX_STORED_CURVES: usize = 64;
const MAX_STORED_PROGRAMS: usize = 256;

/// Reads a UTF-8 file up to `MAX_JSON_BYTES` so corrupted/oversized files cannot trigger OOM.
pub fn read_limited(path: &std::path::Path) -> io::Result<String> {
    use std::io::Read;
    let file = std::fs::File::open(path)?;
    let mut text = String::new();
    file.take(MAX_JSON_BYTES + 1).read_to_string(&mut text)?;
    if text.len() as u64 > MAX_JSON_BYTES {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "file exceeds size limit"));
    }
    Ok(text)
}

/// Writes `content` to a sibling temp file and atomically renames it into place.
pub fn write_atomic(path: &std::path::Path, content: &str) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let draft = path.with_extension("new.json");
    let mut file = std::fs::File::create(&draft)?;
    std::io::Write::write_all(&mut file, content.as_bytes())?;
    let _ = file.sync_all();
    drop(file);
    std::fs::rename(&draft, path)
}

impl Band {
    pub fn sanitized(self) -> Self {
        Self {
            shape: self.shape,
            hz: if self.hz.is_finite() { self.hz.clamp(20.0, 20_000.0) } else { 1000.0 },
            db: if self.db.is_finite() { self.db.clamp(-30.0, 30.0) } else { 0.0 },
            q: if self.q.is_finite() { self.q.clamp(0.1, 20.0) } else { 1.0 },
        }
    }

    fn to_engine(self) -> EqBand {
        EqBand {
            kind: match self.shape {
                Shape::Bell => EqKind::Bell,
                Shape::LowShelf => EqKind::LowShelf,
                Shape::HighShelf => EqKind::HighShelf,
            },
            freq_hz: self.hz,
            gain_db: self.db,
            q: self.q,
        }
    }
}

/// A measured correction for one headphone model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Tuning {
    pub headphone: String,
    /// Who measured it.
    #[serde(default)]
    pub by: String,
    pub preamp_db: f32,
    pub bands: Vec<Band>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Equalizer {
    pub on: bool,
    pub bands: Vec<Band>,
}

impl Equalizer {
    pub fn sanitized(self) -> Self {
        Self {
            on: self.on,
            bands: self.bands.into_iter().take(MAX_EQ_BANDS).map(Band::sanitized).collect(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DeviceSettings {
    /// So the settings can be found again when Windows gives the device a new identity, as it
    /// does after a driver update or on another port.
    pub name: String,
    /// When the settings were last changed, in seconds since 1970.
    pub changed: u64,
    pub volume: f32,
    /// Keeps the volume for when the sound comes back.
    pub muted: bool,
    pub sound: Sound,
    pub night: bool,
    pub ceiling_db: f32,
    pub tuning: Option<Tuning>,
    pub equalizer: Equalizer,
}

impl Default for DeviceSettings {
    fn default() -> Self {
        Self {
            name: String::new(),
            changed: 0,
            volume: 100.0,
            muted: false,
            sound: Sound::default(),
            night: false,
            ceiling_db: -0.5,
            tuning: None,
            equalizer: Equalizer::default(),
        }
    }
}

impl DeviceSettings {
    pub fn to_params(&self) -> BoosterParams {
        let mut bands = [EqBand::default(); EQ_BANDS];
        let (tuning, own) = bands.split_at_mut(BANDS_EACH);
        let fill = |to: &mut [EqBand], from: &[Band]| {
            to.iter_mut().zip(from).for_each(|(to, from)| *to = from.to_engine());
        };
        if let Some(t) = &self.tuning {
            fill(tuning, &t.bands);
        }
        if self.equalizer.on {
            fill(own, &self.equalizer.bands);
        }
        BoosterParams {
            volume_percent: if self.muted { 0.0 } else { self.volume },
            preset: self.sound.preset(),
            bypass: false,
            ceiling_dbtp: self.ceiling_db,
            night: self.night,
            preamp_db: self.tuning.as_ref().map_or(0.0, |t| t.preamp_db),
            bands,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Appearance {
    /// Whatever Windows uses for apps.
    #[default]
    System,
    Light,
    Dark,
}

/// Choices that have nothing to do with a device.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub shortcuts: bool,
    /// The user knows that the app lives next to the clock.
    pub hint_seen: bool,
    /// Turn down headphones after a week's worth of loud sound.
    pub protect_hearing: bool,
    pub theme: Appearance,
    pub find_updates: bool,
    /// The version that ran here the last time.
    pub version: String,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            shortcuts: true,
            hint_seen: false,
            protect_hearing: false,
            theme: Appearance::default(),
            find_updates: true,
            version: String::new(),
        }
    }
}

#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Contents {
    version: u32,
    app: Preferences,
    /// Programs with a level of their own, by file name.
    programs: BTreeMap<String, f32>,
    /// Curves the user drew and named.
    curves: BTreeMap<String, Vec<Band>>,
    /// By the GUID of the device.
    devices: BTreeMap<String, DeviceSettings>,
}

pub struct Store {
    path: PathBuf,
    contents: Contents,
    unsaved: bool,
}

impl Store {
    pub fn open(path: PathBuf) -> Self {
        let text = read_limited(&path);
        let is_new = matches!(&text, Err(e) if e.kind() == io::ErrorKind::NotFound);
        let contents = text.ok().and_then(|t| serde_json::from_str(&t).ok());
        if contents.is_none() && !is_new {
            // Keep what cannot be read, since the next save would overwrite it.
            let _ = std::fs::rename(&path, path.with_extension("damaged.json"));
        }
        Self {
            path,
            contents: contents.unwrap_or_default(),
            unsaved: false,
        }
    }

    /// Settings of this device, or of the one with the same name that was changed last.
    pub fn get(&self, id: &str, name: &str) -> DeviceSettings {
        let devices = &self.contents.devices;
        let same_name = || {
            let others = devices.values().filter(|d| !name.is_empty() && d.name == name);
            others.max_by_key(|d| d.changed)
        };
        let found = devices.get(id).or_else(same_name);
        DeviceSettings { name: name.to_string(), ..found.cloned().unwrap_or_default() }
    }

    pub fn set(&mut self, id: &str, settings: DeviceSettings) {
        self.contents.devices.insert(id.to_string(), settings);
        self.unsaved = true;
    }

    pub fn programs(&self) -> &BTreeMap<String, f32> {
        &self.contents.programs
    }

    /// `None` lets the program follow everything else again.
    pub fn set_program(&mut self, id: &str, level: Option<f32>) {
        let id: String = id.chars().take(128).collect();
        if id.is_empty() {
            return;
        }
        match level {
            Some(level) => {
                if !self.contents.programs.contains_key(&id)
                    && self.contents.programs.len() >= MAX_STORED_PROGRAMS
                {
                    return;
                }
                let level = if level.is_finite() { level.clamp(0.0, 500.0) } else { 100.0 };
                self.contents.programs.insert(id, level);
            }
            None => {
                self.contents.programs.remove(&id);
            }
        }
        self.unsaved = true;
    }

    pub fn curves(&self) -> &BTreeMap<String, Vec<Band>> {
        &self.contents.curves
    }

    /// `None` deletes it.
    pub fn set_curve(&mut self, name: &str, bands: Option<Vec<Band>>) {
        let name: String = name.trim().chars().take(40).collect();
        if name.is_empty() {
            return;
        }
        match bands {
            Some(bands) => {
                if !self.contents.curves.contains_key(&name)
                    && self.contents.curves.len() >= MAX_STORED_CURVES
                {
                    return;
                }
                let clean: Vec<Band> =
                    bands.into_iter().take(MAX_EQ_BANDS).map(Band::sanitized).collect();
                self.contents.curves.insert(name, clean);
            }
            None => {
                self.contents.curves.remove(&name);
            }
        }
        self.unsaved = true;
    }

    pub fn preferences(&self) -> &Preferences {
        &self.contents.app
    }

    pub fn change_preferences(&mut self, how: impl FnOnce(&mut Preferences)) {
        how(&mut self.contents.app);
        self.unsaved = true;
    }

    /// Writes the file if something changed. Goes through a second file, so that a power cut
    /// leaves either the old settings or the new ones.
    pub fn save(&mut self) -> io::Result<()> {
        if !self.unsaved {
            return Ok(());
        }
        self.contents.version = 1;
        write_atomic(&self.path, &serde_json::to_string_pretty(&self.contents)?)?;
        self.unsaved = false;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "{11111111-1111-1111-1111-111111111111}";
    const B: &str = "{22222222-2222-2222-2222-222222222222}";

    /// A folder of its own for every test, gone afterwards.
    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("yelloud-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            Self(path)
        }
        fn store(&self) -> Store {
            Store::open(self.0.join("settings.json"))
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn loud(name: &str, changed: u64) -> DeviceSettings {
        let band = Band { shape: Shape::Bell, hz: 2500.0, db: -3.5, q: 1.2 };
        DeviceSettings {
            name: name.into(),
            changed,
            volume: 230.0,
            sound: Sound::Movie,
            night: true,
            tuning: Some(Tuning {
                headphone: "X".into(),
                by: "Y".into(),
                preamp_db: -5.0,
                bands: vec![band],
            }),
            equalizer: Equalizer { on: true, bands: vec![band; 3] },
            ..Default::default()
        }
    }

    #[test]
    fn settings_come_back_after_a_restart() {
        let folder = Folder::new("restart");
        let mut store = folder.store();
        store.set(A, loud("Speakers", 5));
        store.save().unwrap();

        let store = folder.store();
        assert_eq!(store.get(A, "Speakers"), loud("Speakers", 5));
        assert_eq!(store.get(B, "Headphones").volume, 100.0, "devices do not share settings");
    }

    #[test]
    fn a_device_with_a_new_identity_keeps_its_settings() {
        let folder = Folder::new("identity");
        let mut store = folder.store();
        store.set("{old}", DeviceSettings { volume: 120.0, ..loud("Speakers", 1) });
        store.set("{newer}", DeviceSettings { volume: 180.0, ..loud("Speakers", 2) });
        assert_eq!(store.get(A, "Speakers").volume, 180.0);
        assert_eq!(store.get(A, "").volume, 100.0, "no name is not a match");
    }

    #[test]
    fn a_damaged_file_is_kept_and_does_not_stop_the_app() {
        let folder = Folder::new("damaged");
        std::fs::create_dir_all(&folder.0).unwrap();
        std::fs::write(folder.0.join("settings.json"), "{ not json").unwrap();
        let mut store = folder.store();
        assert_eq!(store.get(A, "Speakers").volume, 100.0);
        store.set(A, loud("Speakers", 1));
        store.save().unwrap();
        let kept = std::fs::read_to_string(folder.0.join("settings.damaged.json")).unwrap();
        assert_eq!(kept, "{ not json");
    }

    #[test]
    fn missing_fields_get_their_defaults() {
        let folder = Folder::new("missing");
        std::fs::create_dir_all(&folder.0).unwrap();
        let text = format!(r#"{{ "devices": {{ "{A}": {{ "volume": 140.0 }} }} }}"#);
        std::fs::write(folder.0.join("settings.json"), text).unwrap();
        let expected = DeviceSettings { name: "S".into(), volume: 140.0, ..Default::default() };
        assert_eq!(folder.store().get(A, "S"), expected);
    }

    #[test]
    fn programs_and_curves_come_back_too() {
        let folder = Folder::new("programs");
        let mut store = folder.store();
        let band = Band { shape: Shape::Bell, hz: 64.0, db: 4.0, q: 1.4 };
        store.set_program("chrome.exe", Some(900.0));
        store.set_program("discord.exe", Some(60.0));
        store.set_program("discord.exe", None);
        store.set_curve("Warm", Some(vec![band]));
        store.save().unwrap();
        let store = folder.store();
        assert_eq!(store.programs(), &BTreeMap::from([("chrome.exe".to_string(), 500.0)]));
        assert_eq!(store.curves()["Warm"], [band]);
    }

    #[test]
    fn muting_keeps_the_volume() {
        let muted = DeviceSettings { volume: 180.0, muted: true, ..Default::default() };
        assert_eq!(muted.to_params().volume_percent, 0.0);
        assert_eq!(DeviceSettings { muted: false, ..muted }.to_params().volume_percent, 180.0);
    }

    #[test]
    fn tuning_and_equalizer_use_separate_bands() {
        let p = loud("Speakers", 1).to_params();
        let used: Vec<usize> = (0..EQ_BANDS).filter(|i| p.bands[*i].kind != EqKind::Off).collect();
        assert_eq!(used, [0, 10, 11, 12]);
        assert_eq!((p.volume_percent, p.preset, p.preamp_db), (230.0, Preset::MovieNight, -5.0));

        let mut off = loud("Speakers", 1);
        off.equalizer.on = false;
        off.tuning = None;
        let p = off.to_params();
        assert!(p.bands.iter().all(|b| b.kind == EqKind::Off) && p.preamp_db == 0.0);
    }
}
