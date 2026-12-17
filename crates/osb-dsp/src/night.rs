//! Night mode: loud scenes get quieter, quiet ones louder, and deep bass, which walls let
//! through, is turned down. Normal speech stays where it is.

use crate::biquad::{BiquadCoeffs, GlidingBiquad};
use crate::math::{db_to_linear, linear_to_db, time_constant_coeff};
use crate::smoothing::Fade;
use crate::Layout;

/// Average level of normal speech in films and videos. It is left as it is.
const CENTRE_DB: f32 = -27.0;
const RATIO: f32 = 3.0;
const MAX_LIFT_DB: f32 = 9.0;
const MAX_CUT_DB: f32 = -18.0;
/// Below this there is only noise. It is not lifted.
const NOISE_DB: f32 = -60.0;
const BASS_HZ: f64 = 90.0;
const BASS_DB: f64 = -6.0;
const FRAMES_PER_UPDATE: u32 = 16;

#[derive(Debug, Clone)]
pub struct NightMode {
    sample_rate: f64,
    layout: Layout,
    amount: Fade,
    bass: GlidingBiquad,
    /// Average power over the last few hundredths of a second, and the same falling off slowly.
    average: f32,
    held: f32,
    average_coeff: f32,
    release_coeff: f32,
    gain: f32,
    gain_step: f32,
    until_update: u32,
}

impl NightMode {
    pub fn new(sample_rate: f64, layout: Layout) -> Self {
        let sr = sample_rate as f32;
        Self {
            sample_rate,
            layout,
            amount: Fade::new(200.0, sr / FRAMES_PER_UPDATE as f32),
            bass: GlidingBiquad::default(),
            average: 0.0,
            held: 0.0,
            average_coeff: time_constant_coeff(0.015, sr),
            release_coeff: time_constant_coeff(0.500, sr),
            gain: 1.0,
            gain_step: 0.0,
            until_update: 0,
        }
    }

    pub fn set(&mut self, on: bool) {
        self.amount.set(on);
        let bass = if on {
            BiquadCoeffs::low_shelf(self.sample_rate, BASS_HZ, 0.7, BASS_DB)
        } else {
            BiquadCoeffs::identity()
        };
        self.bass.glide_to(bass, (self.sample_rate * 0.05) as u32);
    }

    /// Gain for sound of this average level.
    fn gain_db(level_db: f32) -> f32 {
        let gain = ((CENTRE_DB - level_db) * (1.0 - 1.0 / RATIO)).clamp(MAX_CUT_DB, MAX_LIFT_DB);
        if gain > 0.0 {
            gain * ((level_db - NOISE_DB) / 10.0).clamp(0.0, 1.0)
        } else {
            gain
        }
    }

    #[inline]
    pub fn process(&mut self, frame: &mut [f32]) {
        if !self.amount.is_active() && !self.bass.is_active() && self.gain == 1.0 {
            self.reset();
            return;
        }
        self.bass.advance();
        let mut power = 0.0;
        for ch in self.layout.full_range() {
            frame[ch] = self.bass.process(ch, frame[ch]);
            power += frame[ch] * frame[ch];
        }
        power *= self.layout.power_share();
        self.average = self.average_coeff * self.average + (1.0 - self.average_coeff) * power;
        self.held = (self.release_coeff * self.held + (1.0 - self.release_coeff) * self.average)
            .max(self.average);

        if self.until_update == 0 {
            self.until_update = FRAMES_PER_UPDATE;
            let level_db = linear_to_db(libm::sqrtf(self.held));
            let target = db_to_linear(Self::gain_db(level_db) * self.amount.next());
            // One short step behind instead of an abrupt change. Arrives exactly at 1.
            self.gain_step = (target - self.gain) / FRAMES_PER_UPDATE as f32;
            if self.gain_step.abs() < 1.0e-7 {
                self.gain = target;
                self.gain_step = 0.0;
            }
        }
        self.until_update -= 1;
        self.gain += self.gain_step;
        for x in frame {
            *x *= self.gain;
        }
    }

    pub fn reset(&mut self) {
        self.bass.reset();
        self.average = 0.0;
        self.held = 0.0;
    }
}
