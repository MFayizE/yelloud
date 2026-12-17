//! Psychoacoustic Virtual Bass harmonic generator.
//!
//! Extracts sub-bass energy that tiny speakers cannot physically reproduce,
//! synthesizes controlled 2nd and 3rd harmonics via asymmetric soft saturation,
//! and mixes the band-limited harmonics back into the audible upper-bass range.

use crate::biquad::{Biquad, BiquadCoeffs, DcBlocker};
use crate::math::fast_tanh;
use crate::smoothing::OnePoleSmoother;

#[derive(Debug, Clone)]
pub struct VirtualBass {
    extract_lpf: Biquad,
    cleanup_bpf: Biquad,
    dc_blocker: DcBlocker,
    /// Set for the next frames by [`VirtualBass::advance`].
    drive: f32,
    mix: f32,
    drive_smoother: OnePoleSmoother,
    mix_smoother: OnePoleSmoother,
}

impl VirtualBass {
    pub fn new(sample_rate: f64) -> Self {
        let q = core::f64::consts::FRAC_1_SQRT_2;
        Self {
            extract_lpf: Biquad::new(BiquadCoeffs::lowpass(sample_rate, 110.0, q)),
            cleanup_bpf: Biquad::new(BiquadCoeffs::bandpass(sample_rate, 145.0, 0.9)),
            dc_blocker: DcBlocker::new(sample_rate),
            drive: 1.6,
            mix: 0.0,
            drive_smoother: OnePoleSmoother::new(1.6, 12.0, sample_rate as f32),
            mix_smoother: OnePoleSmoother::new(0.0, 12.0, sample_rate as f32),
        }
    }

    /// `amount` in `0.0..=1.0`.
    pub fn set_amount(&mut self, amount: f32) {
        let a = amount.clamp(0.0, 1.0);
        self.mix_smoother.set_target(a * 0.45);
        self.drive_smoother.set_target(1.6 + a * 1.8);
    }

    /// To be called once per frame, before its channels are processed.
    #[inline]
    pub fn advance(&mut self) {
        self.mix = self.mix_smoother.next();
        self.drive = self.drive_smoother.next();
    }

    pub fn reset(&mut self) {
        self.extract_lpf.reset();
        self.cleanup_bpf.reset();
        self.dc_blocker.reset();
    }

    #[inline]
    pub fn process(&mut self, channel: usize, x: f32) -> f32 {
        if self.mix <= 1.0e-5 {
            return x;
        }
        let sub = self.extract_lpf.process(channel, x);
        // Asymmetric waveshaping produces both odd (3rd) and even (2nd) harmonics.
        let saturated = fast_tanh(sub * self.drive);
        let shaped = saturated + 0.25 * saturated * saturated;
        let harmonics = self.cleanup_bpf.process(channel, self.dc_blocker.process(channel, shaped));
        x + harmonics * self.mix
    }
}
