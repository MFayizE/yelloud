//! Audio-thread DSP and shared-memory state owned by each `YelloudApo` instance.

use std::sync::atomic::Ordering;
use yelloud_dsp::{BoosterEngine, BoosterParams};
use yelloud_shm::{OutputId, OutputState, ShmView, STAGE_PROCESSING};

/// Silence is processed this long before the APO goes to sleep, so that the limiter plays what it
/// still holds back and the meters fall to zero instead of freezing.
pub(crate) const TAIL_SECONDS: usize = 6;

pub(crate) struct ApoState {
    pub(crate) initialized: bool,
    pub(crate) locked: bool,
    pub(crate) sample_rate: f64,
    pub(crate) channels: usize,
    pub(crate) engine: Option<BoosterEngine>,
    pub(crate) shm: Option<ShmView>,
    pub(crate) shm_retry_counter: u32,
    pub(crate) output: OutputId,
    /// Pass sound through untouched, and do not report it as boosted.
    pub(crate) switched_off: bool,
    /// Which settings the engine runs with: boosting at all, and the revision of this device's.
    pub(crate) applied: Option<(bool, Option<u32>)>,
    pub(crate) silent_frames: usize,
}

impl Default for ApoState {
    fn default() -> Self {
        Self {
            initialized: false,
            locked: false,
            sample_rate: 48_000.0,
            channels: 2,
            engine: None,
            shm: ShmView::open(false),
            shm_retry_counter: 0,
            output: OutputId::UNKNOWN,
            switched_off: false,
            applied: None,
            silent_frames: 0,
        }
    }
}

impl ApoState {
    /// Takes over settings that changed. Cheap when nothing did.
    pub(crate) fn refresh_params(&mut self) {
        let Some(engine) = self.engine.as_mut() else {
            return;
        };
        let state = self.shm.as_ref().map(ShmView::state).filter(|s| s.is_valid());
        let settings = state.and_then(|s| s.output(self.output)).map(|o| &o.settings);
        let boosting = state.is_some_and(|s| s.is_boosting());
        let wanted = Some((boosting, settings.map(|s| s.revision())));
        if self.applied == wanted {
            return;
        }
        let params = match settings.map(|s| s.load()) {
            Some(Some(params)) => params,
            // The app is changing them right now. They will be complete for the next buffer.
            Some(None) => return,
            None => BoosterParams::default(),
        };
        engine.apply_params(BoosterParams { bypass: !boosting, ..params });
        self.applied = wanted;
    }

    /// This device's block in shared memory.
    pub(crate) fn output(&self) -> Option<&OutputState> {
        let state = self.shm.as_ref()?.state();
        state.is_valid().then(|| state.output(self.output))?
    }

    pub(crate) fn claim_output(&self, stage: u32) {
        if let Some(state) = self.shm.as_ref().map(ShmView::state).filter(|s| s.is_valid()) {
            if let Some(output) = state.claim_output(self.output) {
                output.stage.store(stage, Ordering::Relaxed);
            }
        }
    }

    /// Runs real-time DSP (unless asleep) and publishes meters + heartbeat to shared memory.
    pub(crate) fn process_and_publish(&mut self, buffer: &mut [f32], asleep: bool) {
        // Lazily retry opening shared state if installer created it after audiodg started.
        if self.shm.is_none() {
            self.shm_retry_counter = self.shm_retry_counter.wrapping_add(1);
            if self.shm_retry_counter.is_multiple_of(100) {
                self.shm = ShmView::open(false);
                self.claim_output(6);
            }
        }

        if !asleep {
            self.refresh_params();
            if let Some(engine) = self.engine.as_mut() {
                engine.process(buffer);
            }
        }
        if let Some(output) = self.output() {
            if let Some(m) = self.engine.as_ref().filter(|_| !asleep).map(BoosterEngine::meters) {
                for (field, value) in [
                    (&output.input_lufs_bits, m.input_momentary_lufs),
                    (&output.output_lufs_bits, m.output_momentary_lufs),
                    (&output.short_term_lufs_bits, m.output_short_term_lufs),
                    (&output.true_peak_dbtp_bits, m.output_true_peak_dbtp),
                    (&output.agc_gain_db_bits, m.agc_gain_db),
                    (&output.limiter_gr_db_bits, m.limiter_gr_db),
                ] {
                    field.store(value.to_bits(), Ordering::Relaxed);
                }
            }
            // Keeps moving in silence, so the app can tell "attached, but silent" from "not
            // attached".
            output.stage.store(STAGE_PROCESSING, Ordering::Relaxed);
            output.heartbeat.fetch_add(1, Ordering::Relaxed);
        }
    }
}
