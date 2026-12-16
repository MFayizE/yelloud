//! Lock-free atomic state shared between UI/control threads and real-time audio threads.

use osb_dsp::presets::Preset;
use osb_dsp::{BoosterParams, MeterSnapshot};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct EngineTelemetry {
    pub input_momentary_lufs: f32,
    pub output_momentary_lufs: f32,
    pub output_short_term_lufs: f32,
    pub output_true_peak_dbtp: f32,
    pub agc_gain_db: f32,
    pub limiter_gr_db: f32,
    pub volume_percent: f32,
    pub buffer_fill_pct: f32,
    pub drift_ppm: f32,
    pub is_running: bool,
    pub is_idle_silence: bool,
    pub underruns: u64,
    pub overruns: u64,
}

pub struct SharedEngineState {
    volume_percent: AtomicU32,
    preset_id: AtomicU32,
    bypass: AtomicBool,
    ceiling_dbtp: AtomicU32,
    exclusive_mode: AtomicBool,
    /// The system APO already processes whatever this process plays.
    system_apo_active: AtomicBool,

    running: AtomicBool,
    idle_silence: AtomicBool,

    input_lufs: AtomicU32,
    output_lufs: AtomicU32,
    short_term_lufs: AtomicU32,
    true_peak_dbtp: AtomicU32,
    agc_gain_db: AtomicU32,
    limiter_gr_db: AtomicU32,
    buffer_fill_pct: AtomicU32,
    drift_ppm: AtomicU32,
    underruns: AtomicU64,
    overruns: AtomicU64,
}

impl Default for SharedEngineState {
    fn default() -> Self {
        Self {
            volume_percent: AtomicU32::new(100.0_f32.to_bits()),
            preset_id: AtomicU32::new(Preset::CleanBoost as u32),
            bypass: AtomicBool::new(false),
            ceiling_dbtp: AtomicU32::new((-0.5_f32).to_bits()),
            exclusive_mode: AtomicBool::new(false),
            system_apo_active: AtomicBool::new(false),
            running: AtomicBool::new(false),
            idle_silence: AtomicBool::new(true),
            input_lufs: AtomicU32::new((-70.0_f32).to_bits()),
            output_lufs: AtomicU32::new((-70.0_f32).to_bits()),
            short_term_lufs: AtomicU32::new((-70.0_f32).to_bits()),
            true_peak_dbtp: AtomicU32::new((-120.0_f32).to_bits()),
            agc_gain_db: AtomicU32::new(0.0_f32.to_bits()),
            limiter_gr_db: AtomicU32::new(0.0_f32.to_bits()),
            buffer_fill_pct: AtomicU32::new(50.0_f32.to_bits()),
            drift_ppm: AtomicU32::new(0.0_f32.to_bits()),
            underruns: AtomicU64::new(0),
            overruns: AtomicU64::new(0),
        }
    }
}

impl SharedEngineState {
    pub fn set_volume_percent(&self, percent: f32) {
        self.volume_percent
            .store(percent.clamp(0.0, 500.0).to_bits(), Ordering::Relaxed);
    }

    pub fn volume_percent(&self) -> f32 {
        f32::from_bits(self.volume_percent.load(Ordering::Relaxed))
    }

    pub fn set_preset(&self, preset: Preset) {
        self.preset_id.store(preset as u32, Ordering::Relaxed);
    }

    pub fn preset(&self) -> Preset {
        match self.preset_id.load(Ordering::Relaxed) {
            1 => Preset::LaptopSpeakers,
            2 => Preset::MovieNight,
            3 => Preset::VoiceMeetings,
            4 => Preset::PureUnity,
            _ => Preset::CleanBoost,
        }
    }

    pub fn set_bypass(&self, bypass: bool) {
        self.bypass.store(bypass, Ordering::Relaxed);
    }

    pub fn bypass(&self) -> bool {
        self.bypass.load(Ordering::Relaxed)
    }

    pub fn set_ceiling_dbtp(&self, ceiling: f32) {
        self.ceiling_dbtp
            .store(ceiling.clamp(-6.0, -0.05).to_bits(), Ordering::Relaxed);
    }

    pub fn set_exclusive_mode(&self, exclusive: bool) {
        self.exclusive_mode.store(exclusive, Ordering::Relaxed);
    }

    pub fn exclusive_mode(&self) -> bool {
        self.exclusive_mode.load(Ordering::Relaxed)
    }

    pub fn set_system_apo_active(&self, active: bool) {
        self.system_apo_active.store(active, Ordering::Relaxed);
    }

    pub fn system_apo_active(&self) -> bool {
        self.system_apo_active.load(Ordering::Relaxed)
    }

    pub fn read_params(&self) -> BoosterParams {
        BoosterParams {
            volume_percent: self.volume_percent(),
            preset: self.preset(),
            bypass: self.bypass(),
            ceiling_dbtp: f32::from_bits(self.ceiling_dbtp.load(Ordering::Relaxed)),
        }
    }

    pub fn set_running(&self, running: bool) {
        self.running.store(running, Ordering::Relaxed);
    }

    pub fn set_idle_silence(&self, idle: bool) {
        self.idle_silence.store(idle, Ordering::Relaxed);
    }

    pub fn inc_underrun(&self) {
        self.underruns.fetch_add(1, Ordering::Relaxed);
    }

    pub fn inc_overrun(&self) {
        self.overruns.fetch_add(1, Ordering::Relaxed);
    }

    pub fn reset_counters(&self) {
        self.underruns.store(0, Ordering::Relaxed);
        self.overruns.store(0, Ordering::Relaxed);
    }

    pub fn publish_meters(&self, m: MeterSnapshot, buffer_fill_pct: f32, drift_ppm: f32) {
        self.input_lufs
            .store(m.input_momentary_lufs.to_bits(), Ordering::Relaxed);
        self.output_lufs
            .store(m.output_momentary_lufs.to_bits(), Ordering::Relaxed);
        self.short_term_lufs
            .store(m.output_short_term_lufs.to_bits(), Ordering::Relaxed);
        self.true_peak_dbtp
            .store(m.output_true_peak_dbtp.to_bits(), Ordering::Relaxed);
        self.agc_gain_db
            .store(m.agc_gain_db.to_bits(), Ordering::Relaxed);
        self.limiter_gr_db
            .store(m.limiter_gr_db.to_bits(), Ordering::Relaxed);
        self.buffer_fill_pct
            .store(buffer_fill_pct.to_bits(), Ordering::Relaxed);
        self.drift_ppm.store(drift_ppm.to_bits(), Ordering::Relaxed);
    }

    pub fn telemetry(&self) -> EngineTelemetry {
        EngineTelemetry {
            input_momentary_lufs: f32::from_bits(self.input_lufs.load(Ordering::Relaxed)),
            output_momentary_lufs: f32::from_bits(self.output_lufs.load(Ordering::Relaxed)),
            output_short_term_lufs: f32::from_bits(self.short_term_lufs.load(Ordering::Relaxed)),
            output_true_peak_dbtp: f32::from_bits(self.true_peak_dbtp.load(Ordering::Relaxed)),
            agc_gain_db: f32::from_bits(self.agc_gain_db.load(Ordering::Relaxed)),
            limiter_gr_db: f32::from_bits(self.limiter_gr_db.load(Ordering::Relaxed)),
            volume_percent: self.volume_percent(),
            buffer_fill_pct: f32::from_bits(self.buffer_fill_pct.load(Ordering::Relaxed)),
            drift_ppm: f32::from_bits(self.drift_ppm.load(Ordering::Relaxed)),
            is_running: self.running.load(Ordering::Relaxed),
            is_idle_silence: self.idle_silence.load(Ordering::Relaxed),
            underruns: self.underruns.load(Ordering::Relaxed),
            overruns: self.overruns.load(Ordering::Relaxed),
        }
    }
}
