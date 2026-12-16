//! Psychoacoustic Virtual Bass harmonic generator.
//!
//! Extracts sub-bass energy that tiny speakers cannot physically reproduce,
//! synthesizes controlled 2nd and 3rd harmonics via asymmetric soft saturation,
//! and mixes the band-limited harmonics back into the audible upper-bass range.

use crate::biquad::{BiquadCoeffs, BiquadStereo, DcBlockerStereo};
use crate::math::fast_tanh;

#[derive(Debug, Clone)]
pub struct VirtualBass {
    extract_lpf: BiquadStereo,
    cleanup_bpf: BiquadStereo,
    dc_blocker: DcBlockerStereo,
    drive: f32,
    mix: f32,
}

impl VirtualBass {
    pub fn new(sample_rate: f64) -> Self {
        let q = core::f64::consts::FRAC_1_SQRT_2;
        Self {
            extract_lpf: BiquadStereo::new(BiquadCoeffs::lowpass(sample_rate, 110.0, q)),
            cleanup_bpf: BiquadStereo::new(BiquadCoeffs::bandpass(sample_rate, 145.0, 0.9)),
            dc_blocker: DcBlockerStereo::new(sample_rate),
            drive: 2.2,
            mix: 0.0,
        }
    }

    pub fn set_sample_rate(&mut self, sample_rate: f64) {
        let q = core::f64::consts::FRAC_1_SQRT_2;
        self.extract_lpf
            .set_coeffs(BiquadCoeffs::lowpass(sample_rate, 110.0, q));
        self.cleanup_bpf
            .set_coeffs(BiquadCoeffs::bandpass(sample_rate, 145.0, 0.9));
        self.dc_blocker.set_sample_rate(sample_rate);
    }

    /// `amount` in `0.0..=1.0`.
    pub fn set_amount(&mut self, amount: f32) {
        let a = amount.clamp(0.0, 1.0);
        self.mix = a * 0.45;
        self.drive = 1.6 + a * 1.8;
    }

    pub fn reset(&mut self) {
        self.extract_lpf.reset();
        self.cleanup_bpf.reset();
        self.dc_blocker.reset();
    }

    #[inline]
    pub fn process_sample(&mut self, l: f32, r: f32) -> (f32, f32) {
        if self.mix <= 1.0e-5 {
            return (l, r);
        }

        let (sub_l, sub_r) = self.extract_lpf.process_sample(l, r);

        // Asymmetric waveshaping produces both odd (3rd) and even (2nd) harmonics.
        let sat_l = fast_tanh(sub_l * self.drive);
        let sat_r = fast_tanh(sub_r * self.drive);
        let asym_l = sat_l + 0.25 * sat_l * sat_l;
        let asym_r = sat_r + 0.25 * sat_r * sat_r;

        let (dc_l, dc_r) = self.dc_blocker.process_sample(asym_l, asym_r);
        let (harm_l, harm_r) = self.cleanup_bpf.process_sample(dc_l, dc_r);

        (l + harm_l * self.mix, r + harm_r * self.mix)
    }
}
