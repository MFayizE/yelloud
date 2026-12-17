//! Built-in psychoacoustic presets tailored for different playback scenarios.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum Preset {
    CleanBoost = 0,
    LaptopSpeakers = 1,
    MovieNight = 2,
    VoiceMeetings = 3,
    PureUnity = 4,
}

#[derive(Debug, Clone, Copy)]
pub struct PresetProfile {
    pub hpf_hz: f32,
    pub virtual_bass_amount: f32,
    pub presence_db: f32,
    pub air_db: f32,
    pub upward_comp_scale: f32,
    pub agc_scale: f32,
    pub target_lufs: f32,
    pub ceiling_dbtp: f32,
}

impl Preset {
    pub fn from_id(id: u32) -> Self {
        match id {
            1 => Self::LaptopSpeakers,
            2 => Self::MovieNight,
            3 => Self::VoiceMeetings,
            4 => Self::PureUnity,
            _ => Self::CleanBoost,
        }
    }

    pub fn profile(self) -> PresetProfile {
        match self {
            Preset::CleanBoost => PresetProfile {
                hpf_hz: 30.0,
                virtual_bass_amount: 0.0,
                presence_db: 1.0,
                air_db: 0.5,
                upward_comp_scale: 0.75,
                agc_scale: 0.85,
                target_lufs: -11.5,
                ceiling_dbtp: -0.5,
            },
            Preset::LaptopSpeakers => PresetProfile {
                hpf_hz: 105.0,
                virtual_bass_amount: 0.65,
                presence_db: 3.0,
                air_db: 1.5,
                upward_comp_scale: 1.0,
                agc_scale: 1.0,
                target_lufs: -9.5,
                ceiling_dbtp: -0.5,
            },
            Preset::MovieNight => PresetProfile {
                hpf_hz: 45.0,
                virtual_bass_amount: 0.25,
                presence_db: 2.5,
                air_db: 0.5,
                upward_comp_scale: 1.2,
                agc_scale: 1.1,
                target_lufs: -11.0,
                ceiling_dbtp: -0.6,
            },
            Preset::VoiceMeetings => PresetProfile {
                hpf_hz: 120.0,
                virtual_bass_amount: 0.0,
                presence_db: 3.5,
                air_db: 1.0,
                upward_comp_scale: 1.0,
                agc_scale: 1.0,
                target_lufs: -12.0,
                ceiling_dbtp: -0.6,
            },
            Preset::PureUnity => PresetProfile {
                hpf_hz: 0.0,
                virtual_bass_amount: 0.0,
                presence_db: 0.0,
                air_db: 0.0,
                upward_comp_scale: 0.0,
                agc_scale: 0.0,
                target_lufs: -14.0,
                ceiling_dbtp: -0.3,
            },
        }
    }
}
