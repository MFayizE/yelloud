//! State shared between the app and the thread that plays the test tone.

use osb_dsp::{BoosterParams, MeterSnapshot};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct EngineTelemetry {
    pub input_momentary_lufs: f32,
    pub output_momentary_lufs: f32,
    pub output_short_term_lufs: f32,
    pub output_true_peak_dbtp: f32,
    pub agc_gain_db: f32,
    pub limiter_gr_db: f32,
    pub is_running: bool,
}

impl Default for EngineTelemetry {
    /// Silence.
    fn default() -> Self {
        Self {
            input_momentary_lufs: -70.0,
            output_momentary_lufs: -70.0,
            output_short_term_lufs: -70.0,
            output_true_peak_dbtp: -120.0,
            agc_gain_db: 0.0,
            limiter_gr_db: 0.0,
            is_running: false,
        }
    }
}

#[derive(Default)]
pub struct SharedEngineState {
    params: Mutex<BoosterParams>,
    telemetry: Mutex<EngineTelemetry>,
    /// The system APO already processes whatever this process plays.
    system_apo_active: AtomicBool,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

impl SharedEngineState {
    pub fn set_params(&self, params: BoosterParams) {
        *lock(&self.params) = params;
    }

    pub fn params(&self) -> BoosterParams {
        *lock(&self.params)
    }

    pub fn set_system_apo_active(&self, active: bool) {
        self.system_apo_active.store(active, Ordering::Relaxed);
    }

    pub fn system_apo_active(&self) -> bool {
        self.system_apo_active.load(Ordering::Relaxed)
    }

    pub fn publish_meters(&self, m: MeterSnapshot) {
        *lock(&self.telemetry) = EngineTelemetry {
            input_momentary_lufs: m.input_momentary_lufs,
            output_momentary_lufs: m.output_momentary_lufs,
            output_short_term_lufs: m.output_short_term_lufs,
            output_true_peak_dbtp: m.output_true_peak_dbtp,
            agc_gain_db: m.agc_gain_db,
            limiter_gr_db: m.limiter_gr_db,
            is_running: true,
        };
    }

    pub fn publish_silence(&self) {
        *lock(&self.telemetry) = EngineTelemetry::default();
    }

    pub fn telemetry(&self) -> EngineTelemetry {
        *lock(&self.telemetry)
    }
}
