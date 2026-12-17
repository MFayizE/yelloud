//! High-precision 64-bit biquad filters & Linkwitz-Riley LR4 crossovers. One filter serves all
//! channels of a stream: they share the coefficients and have their own memory.

use core::f64::consts::PI;
use libm::{cos, pow, sin, sqrt};

use crate::math::flush_denormal_f64;
use crate::MAX_CHANNELS;

#[derive(Debug, Clone, Copy, PartialEq)]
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

    /// RBJ Low-Shelf Filter.
    pub fn low_shelf(sample_rate: f64, freq_hz: f64, q: f64, gain_db: f64) -> Self {
        if gain_db.abs() < 1.0e-4 {
            return Self::identity();
        }
        let fc = freq_hz.clamp(10.0, sample_rate * 0.45);
        let a = pow(10.0, gain_db / 40.0);
        let w0 = 2.0 * PI * fc / sample_rate;
        let cos_w0 = cos(w0);
        let alpha = sin(w0) / (2.0 * q);
        let two_sqrt_a_alpha = 2.0 * sqrt(a) * alpha;
        let a0 = (a + 1.0) + (a - 1.0) * cos_w0 + two_sqrt_a_alpha;
        Self {
            b0: (a * ((a + 1.0) - (a - 1.0) * cos_w0 + two_sqrt_a_alpha)) / a0,
            b1: (2.0 * a * ((a - 1.0) - (a + 1.0) * cos_w0)) / a0,
            b2: (a * ((a + 1.0) - (a - 1.0) * cos_w0 - two_sqrt_a_alpha)) / a0,
            a1: (-2.0 * ((a - 1.0) + (a + 1.0) * cos_w0)) / a0,
            a2: ((a + 1.0) + (a - 1.0) * cos_w0 - two_sqrt_a_alpha) / a0,
        }
    }

    /// How much a tone of this frequency is raised or lowered.
    pub fn gain_db_at(&self, sample_rate: f64, freq_hz: f64) -> f64 {
        let w = 2.0 * PI * freq_hz / sample_rate;
        let (c1, s1, c2, s2) = (cos(w), sin(w), cos(2.0 * w), sin(2.0 * w));
        let power = |c: f64, x: f64, y: f64| {
            let (re, im) = (c + x * c1 + y * c2, x * s1 + y * s2);
            re * re + im * im
        };
        10.0 * libm::log10(power(self.b0, self.b1, self.b2) / power(1.0, self.a1, self.a2))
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

/// Direct Form II Transposed biquad filter with 64-bit internal state.
#[derive(Debug, Clone, Copy)]
pub struct Biquad {
    c: BiquadCoeffs,
    z: [[f64; 2]; MAX_CHANNELS],
}

impl Default for Biquad {
    fn default() -> Self {
        Self::new(BiquadCoeffs::identity())
    }
}

impl Biquad {
    pub fn new(coeffs: BiquadCoeffs) -> Self {
        Self {
            c: coeffs,
            z: [[0.0; 2]; MAX_CHANNELS],
        }
    }

    pub fn set_coeffs(&mut self, coeffs: BiquadCoeffs) {
        self.c = coeffs;
    }

    pub fn reset(&mut self) {
        self.z = [[0.0; 2]; MAX_CHANNELS];
    }

    #[inline]
    pub fn process(&mut self, channel: usize, x: f32) -> f32 {
        let z = &mut self.z[channel];
        let x = x as f64;
        let y = self.c.b0 * x + z[0];
        z[0] = flush_denormal_f64(self.c.b1 * x - self.c.a1 * y + z[1]);
        z[1] = flush_denormal_f64(self.c.b2 * x - self.c.a2 * y);
        y as f32
    }
}

/// A filter that glides to new settings, so it can be changed while sound plays. Every filter on
/// the way is stable, because the stable ones form a convex region.
#[derive(Debug, Clone, Copy, Default)]
pub struct GlidingBiquad {
    filter: Biquad,
    target: BiquadCoeffs,
    step: BiquadCoeffs,
    frames_left: u32,
}

impl GlidingBiquad {
    pub fn glide_to(&mut self, target: BiquadCoeffs, frames: u32) {
        if target == self.target {
            return;
        }
        self.target = target;
        self.frames_left = frames.max(1);
        let n = self.frames_left as f64;
        let from = self.filter.c;
        self.step = BiquadCoeffs {
            b0: (target.b0 - from.b0) / n,
            b1: (target.b1 - from.b1) / n,
            b2: (target.b2 - from.b2) / n,
            a1: (target.a1 - from.a1) / n,
            a2: (target.a2 - from.a2) / n,
        };
    }

    /// False once the filter has come to rest at doing nothing.
    #[inline]
    pub fn is_active(&self) -> bool {
        self.frames_left > 0 || self.target != BiquadCoeffs::identity()
    }

    /// To be called once per frame, before its channels are processed.
    #[inline]
    pub fn advance(&mut self) {
        if self.frames_left == 0 {
            return;
        }
        self.frames_left -= 1;
        let (c, d) = (&mut self.filter.c, &self.step);
        if self.frames_left == 0 {
            *c = self.target;
        } else {
            c.b0 += d.b0;
            c.b1 += d.b1;
            c.b2 += d.b2;
            c.a1 += d.a1;
            c.a2 += d.a2;
        }
    }

    #[inline]
    pub fn process(&mut self, channel: usize, x: f32) -> f32 {
        self.filter.process(channel, x)
    }

    pub fn reset(&mut self) {
        self.filter.reset();
    }
}

/// 4th-order Linkwitz-Riley (24 dB/oct) crossover splitter.
/// LP + HP outputs sum with flat magnitude response when summed in phase.
#[derive(Debug, Clone)]
pub struct Lr4Crossover {
    lp1: Biquad,
    lp2: Biquad,
    hp1: Biquad,
    hp2: Biquad,
}

impl Lr4Crossover {
    pub fn new(sample_rate: f64, cutoff_hz: f64) -> Self {
        let q = core::f64::consts::FRAC_1_SQRT_2;
        let lp = BiquadCoeffs::lowpass(sample_rate, cutoff_hz, q);
        let hp = BiquadCoeffs::highpass(sample_rate, cutoff_hz, q);
        Self {
            lp1: Biquad::new(lp),
            lp2: Biquad::new(lp),
            hp1: Biquad::new(hp),
            hp2: Biquad::new(hp),
        }
    }

    pub fn reset(&mut self) {
        for f in [&mut self.lp1, &mut self.lp2, &mut self.hp1, &mut self.hp2] {
            f.reset();
        }
    }

    /// Splits a sample into low and high.
    #[inline]
    pub fn split(&mut self, channel: usize, x: f32) -> (f32, f32) {
        let low = self.lp1.process(channel, x);
        let high = self.hp1.process(channel, x);
        (self.lp2.process(channel, low), self.hp2.process(channel, high))
    }
}

/// Simple 1st-order DC-blocking filter (~5 Hz corner).
#[derive(Debug, Clone, Copy)]
pub struct DcBlocker {
    r: f64,
    /// Previous input and output.
    z: [[f64; 2]; MAX_CHANNELS],
}

impl DcBlocker {
    pub fn new(sample_rate: f64) -> Self {
        Self {
            r: 1.0 - (2.0 * PI * 5.0 / sample_rate).min(0.05),
            z: [[0.0; 2]; MAX_CHANNELS],
        }
    }

    pub fn reset(&mut self) {
        self.z = [[0.0; 2]; MAX_CHANNELS];
    }

    #[inline]
    pub fn process(&mut self, channel: usize, x: f32) -> f32 {
        let z = &mut self.z[channel];
        let x = x as f64;
        let y = flush_denormal_f64(x - z[0] + self.r * z[1]);
        *z = [x, y];
        y as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f64 = 48_000.0;

    /// The specified gain at the centre of a bell, and at the flat end of a shelf.
    #[test]
    fn filters_do_what_their_settings_say() {
        for gain in [-12.0, -3.0, 4.5, 12.0] {
            let bell = BiquadCoeffs::peaking(SR, 1000.0, 1.4, gain);
            assert!((bell.gain_db_at(SR, 1000.0) - gain).abs() < 0.01);
            assert!(bell.gain_db_at(SR, 20.0).abs() < 0.05);

            let low = BiquadCoeffs::low_shelf(SR, 105.0, 0.7, gain);
            assert!((low.gain_db_at(SR, 5.0) - gain).abs() < 0.1);
            assert!((low.gain_db_at(SR, 105.0) - gain / 2.0).abs() < 0.1);
            assert!(low.gain_db_at(SR, 5_000.0).abs() < 0.05);

            let high = BiquadCoeffs::high_shelf(SR, 8_000.0, 0.7, gain);
            assert!((high.gain_db_at(SR, 20_000.0) - gain).abs() < 0.3);
            assert!(high.gain_db_at(SR, 100.0).abs() < 0.05);
        }
    }

    #[test]
    fn a_glide_ends_exactly_at_its_target() {
        let mut f = GlidingBiquad::default();
        assert!(!f.is_active());
        let bell = BiquadCoeffs::peaking(SR, 1000.0, 1.0, 6.0);
        f.glide_to(bell, 480);
        (0..480).for_each(|_| f.advance());
        assert_eq!(f.filter.c, bell);
        assert!(f.is_active());
        f.glide_to(BiquadCoeffs::identity(), 480);
        (0..480).for_each(|_| f.advance());
        assert!(!f.is_active());
    }
}
