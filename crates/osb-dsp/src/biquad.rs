//! High-precision 64-bit accumulator biquad filters & Linkwitz-Riley LR4 crossovers.

use core::f64::consts::PI;
use libm::{cos, pow, sin, sqrt};

use crate::math::flush_denormal_f64;

#[derive(Debug, Clone, Copy)]
pub struct BiquadCoeffs {
    pub b0: f64,
    pub b1: f64,
    pub b2: f64,
    pub a1: f64,
    pub a2: f64,
}

impl Default for BiquadCoeffs {
    fn default() -> Self {
        Self {
            b0: 1.0,
            b1: 0.0,
            b2: 0.0,
            a1: 0.0,
            a2: 0.0,
        }
    }
}

impl BiquadCoeffs {
    pub fn identity() -> Self {
        Self::default()
    }

    /// 2nd-order Butterworth / RBJ Low-Pass Filter.
    pub fn lowpass(sample_rate: f64, freq_hz: f64, q: f64) -> Self {
        let fc = freq_hz.clamp(10.0, sample_rate * 0.45);
        let w0 = 2.0 * PI * fc / sample_rate;
        let cos_w0 = cos(w0);
        let alpha = sin(w0) / (2.0 * q);
        let a0 = 1.0 + alpha;
        Self {
            b0: ((1.0 - cos_w0) * 0.5) / a0,
            b1: (1.0 - cos_w0) / a0,
            b2: ((1.0 - cos_w0) * 0.5) / a0,
            a1: (-2.0 * cos_w0) / a0,
            a2: (1.0 - alpha) / a0,
        }
    }

    /// 2nd-order Butterworth / RBJ High-Pass Filter.
    pub fn highpass(sample_rate: f64, freq_hz: f64, q: f64) -> Self {
        let fc = freq_hz.clamp(5.0, sample_rate * 0.45);
        let w0 = 2.0 * PI * fc / sample_rate;
        let cos_w0 = cos(w0);
        let alpha = sin(w0) / (2.0 * q);
        let a0 = 1.0 + alpha;
        Self {
            b0: ((1.0 + cos_w0) * 0.5) / a0,
            b1: -(1.0 + cos_w0) / a0,
            b2: ((1.0 + cos_w0) * 0.5) / a0,
            a1: (-2.0 * cos_w0) / a0,
            a2: (1.0 - alpha) / a0,
        }
    }

    /// RBJ Constant-0dB-peak Band-Pass Filter.
    pub fn bandpass(sample_rate: f64, freq_hz: f64, q: f64) -> Self {
        let fc = freq_hz.clamp(10.0, sample_rate * 0.45);
        let w0 = 2.0 * PI * fc / sample_rate;
        let cos_w0 = cos(w0);
        let alpha = sin(w0) / (2.0 * q);
        let a0 = 1.0 + alpha;
        Self {
            b0: alpha / a0,
            b1: 0.0,
            b2: -alpha / a0,
            a1: (-2.0 * cos_w0) / a0,
            a2: (1.0 - alpha) / a0,
        }
    }

    /// RBJ Peaking EQ Filter.
    pub fn peaking(sample_rate: f64, freq_hz: f64, q: f64, gain_db: f64) -> Self {
        if gain_db.abs() < 1.0e-4 {
            return Self::identity();
        }
        let fc = freq_hz.clamp(10.0, sample_rate * 0.45);
        let a = pow(10.0, gain_db / 40.0);
        let w0 = 2.0 * PI * fc / sample_rate;
        let cos_w0 = cos(w0);
        let alpha = sin(w0) / (2.0 * q);
        let a0 = 1.0 + alpha / a;
        Self {
            b0: (1.0 + alpha * a) / a0,
            b1: (-2.0 * cos_w0) / a0,
            b2: (1.0 - alpha * a) / a0,
            a1: (-2.0 * cos_w0) / a0,
            a2: (1.0 - alpha / a) / a0,
        }
    }

    /// RBJ High-Shelf Filter.
    pub fn high_shelf(sample_rate: f64, freq_hz: f64, q: f64, gain_db: f64) -> Self {
        if gain_db.abs() < 1.0e-4 {
            return Self::identity();
        }
        let fc = freq_hz.clamp(20.0, sample_rate * 0.45);
        let a = pow(10.0, gain_db / 40.0);
        let w0 = 2.0 * PI * fc / sample_rate;
        let cos_w0 = cos(w0);
        let alpha = sin(w0) / (2.0 * q);
        let two_sqrt_a_alpha = 2.0 * sqrt(a) * alpha;
        let a0 = (a + 1.0) - (a - 1.0) * cos_w0 + two_sqrt_a_alpha;
        Self {
            b0: (a * ((a + 1.0) + (a - 1.0) * cos_w0 + two_sqrt_a_alpha)) / a0,
            b1: (-2.0 * a * ((a - 1.0) + (a + 1.0) * cos_w0)) / a0,
            b2: (a * ((a + 1.0) + (a - 1.0) * cos_w0 - two_sqrt_a_alpha)) / a0,
            a1: (2.0 * ((a - 1.0) - (a + 1.0) * cos_w0)) / a0,
            a2: ((a + 1.0) - (a - 1.0) * cos_w0 - two_sqrt_a_alpha) / a0,
        }
    }

    /// ITU-R BS.1770-4 Stage 1 K-weighting pre-filter (high shelf +4 dB @ ~1681.97 Hz)
    /// computed via bilinear transform so it works accurately at any sample rate.
    pub fn k_weight_pre(sample_rate: f64) -> Self {
        // Analog parameters from ITU-R BS.1770-4
        let db = 3.999843853973347;
        let f0 = 1681.974450955533;
        let q = 0.7071752369554196;

        let k = libm::tan(PI * f0 / sample_rate);
        let vh = pow(10.0, db / 20.0);
        let vb = pow(vh, 0.4996667741545416);
        let a0 = 1.0 + k / q + k * k;
        Self {
            b0: (vh + vb * k / q + k * k) / a0,
            b1: (2.0 * (k * k - vh)) / a0,
            b2: (vh - vb * k / q + k * k) / a0,
            a1: (2.0 * (k * k - 1.0)) / a0,
            a2: (1.0 - k / q + k * k) / a0,
        }
    }

    /// ITU-R BS.1770-4 Stage 2 Revised Low-frequency B-weighting (RLB) high-pass filter.
    pub fn k_weight_rlb(sample_rate: f64) -> Self {
        let f0 = 38.13547087602444;
        let q = 0.5003270373238773;
        let k = libm::tan(PI * f0 / sample_rate);
        let a0 = 1.0 + k / q + k * k;
        Self {
            b0: 1.0 / a0,
            b1: -2.0 / a0,
            b2: 1.0 / a0,
            a1: (2.0 * (k * k - 1.0)) / a0,
            a2: (1.0 - k / q + k * k) / a0,
        }
    }
}

/// Direct Form II Transposed stereo biquad filter with 64-bit internal state.
#[derive(Debug, Clone, Copy, Default)]
pub struct BiquadStereo {
    c: BiquadCoeffs,
    z1_l: f64,
    z2_l: f64,
    z1_r: f64,
    z2_r: f64,
}

impl BiquadStereo {
    pub fn new(coeffs: BiquadCoeffs) -> Self {
        Self {
            c: coeffs,
            ..Default::default()
        }
    }

    pub fn set_coeffs(&mut self, coeffs: BiquadCoeffs) {
        self.c = coeffs;
    }

    pub fn reset(&mut self) {
        self.z1_l = 0.0;
        self.z2_l = 0.0;
        self.z1_r = 0.0;
        self.z2_r = 0.0;
    }

    #[inline]
    pub fn process_sample(&mut self, l: f32, r: f32) -> (f32, f32) {
        let xl = l as f64;
        let yl = self.c.b0 * xl + self.z1_l;
        self.z1_l = flush_denormal_f64(self.c.b1 * xl - self.c.a1 * yl + self.z2_l);
        self.z2_l = flush_denormal_f64(self.c.b2 * xl - self.c.a2 * yl);

        let xr = r as f64;
        let yr = self.c.b0 * xr + self.z1_r;
        self.z1_r = flush_denormal_f64(self.c.b1 * xr - self.c.a1 * yr + self.z2_r);
        self.z2_r = flush_denormal_f64(self.c.b2 * xr - self.c.a2 * yr);

        (yl as f32, yr as f32)
    }
}

/// 4th-order Linkwitz-Riley (24 dB/oct) crossover splitter.
/// LP + HP outputs sum with flat magnitude response when summed in phase.
#[derive(Debug, Clone, Copy)]
pub struct Lr4Crossover {
    lp1: BiquadStereo,
    lp2: BiquadStereo,
    hp1: BiquadStereo,
    hp2: BiquadStereo,
}

impl Lr4Crossover {
    pub fn new(sample_rate: f64, cutoff_hz: f64) -> Self {
        let q = core::f64::consts::FRAC_1_SQRT_2;
        let lp = BiquadCoeffs::lowpass(sample_rate, cutoff_hz, q);
        let hp = BiquadCoeffs::highpass(sample_rate, cutoff_hz, q);
        Self {
            lp1: BiquadStereo::new(lp),
            lp2: BiquadStereo::new(lp),
            hp1: BiquadStereo::new(hp),
            hp2: BiquadStereo::new(hp),
        }
    }

    pub fn set_cutoff(&mut self, sample_rate: f64, cutoff_hz: f64) {
        let q = core::f64::consts::FRAC_1_SQRT_2;
        let lp = BiquadCoeffs::lowpass(sample_rate, cutoff_hz, q);
        let hp = BiquadCoeffs::highpass(sample_rate, cutoff_hz, q);
        self.lp1.set_coeffs(lp);
        self.lp2.set_coeffs(lp);
        self.hp1.set_coeffs(hp);
        self.hp2.set_coeffs(hp);
    }

    pub fn reset(&mut self) {
        self.lp1.reset();
        self.lp2.reset();
        self.hp1.reset();
        self.hp2.reset();
    }

    /// Split stereo sample into `(low, high)` tuple.
    #[inline]
    pub fn split(&mut self, l: f32, r: f32) -> ((f32, f32), (f32, f32)) {
        let (ll1, lr1) = self.lp1.process_sample(l, r);
        let low = self.lp2.process_sample(ll1, lr1);

        let (hl1, hr1) = self.hp1.process_sample(l, r);
        let high = self.hp2.process_sample(hl1, hr1);

        (low, high)
    }
}

/// Simple 1st-order stereo DC-blocking filter (~5 Hz corner).
#[derive(Debug, Clone, Copy, Default)]
pub struct DcBlockerStereo {
    r: f64,
    x_prev_l: f64,
    y_prev_l: f64,
    x_prev_r: f64,
    y_prev_r: f64,
}

impl DcBlockerStereo {
    pub fn new(sample_rate: f64) -> Self {
        let r = 1.0 - (2.0 * PI * 5.0 / sample_rate).min(0.05);
        Self {
            r,
            ..Default::default()
        }
    }

    pub fn set_sample_rate(&mut self, sample_rate: f64) {
        self.r = 1.0 - (2.0 * PI * 5.0 / sample_rate).min(0.05);
    }

    pub fn reset(&mut self) {
        self.x_prev_l = 0.0;
        self.y_prev_l = 0.0;
        self.x_prev_r = 0.0;
        self.y_prev_r = 0.0;
    }

    #[inline]
    pub fn process_sample(&mut self, l: f32, r: f32) -> (f32, f32) {
        let xl = l as f64;
        let yl = flush_denormal_f64(xl - self.x_prev_l + self.r * self.y_prev_l);
        self.x_prev_l = xl;
        self.y_prev_l = yl;

        let xr = r as f64;
        let yr = flush_denormal_f64(xr - self.x_prev_r + self.r * self.y_prev_r);
        self.x_prev_r = xr;
        self.y_prev_r = yr;

        (yl as f32, yr as f32)
    }
}
