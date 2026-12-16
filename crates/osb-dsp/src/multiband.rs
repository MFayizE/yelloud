//! 3-Band Linkwitz-Riley (LR4) Noise-Gated Upward/Downward Compressor.
//!
//! Lifts quiet dialogue and detail independently across Low (<200 Hz),
//! Mid (200 Hz - 3.5 kHz), and High (>3.5 kHz) bands without muddying or pumping,
//! while gating below -56 dBFS so silent background hiss is never amplified.

use crate::biquad::Lr4Crossover;
use crate::math::{db_to_linear, linear_to_db, time_constant_coeff};

#[derive(Debug, Clone, Copy)]
struct BandDynamics {
    env_sq: f32,
    gain_smooth: f32,
    attack_coeff: f32,
    release_coeff: f32,
    gain_smooth_coeff: f32,
    upward_thresh_db: f32,
    upward_ratio: f32,
    downward_thresh_db: f32,
    downward_ratio: f32,
    gate_thresh_db: f32,
    max_upward_gain_db: f32,
}

impl BandDynamics {
    fn new(sample_rate: f32, attack_ms: f32, release_ms: f32) -> Self {
        Self {
            env_sq: 0.0,
            gain_smooth: 1.0,
            attack_coeff: time_constant_coeff(attack_ms * 0.001, sample_rate),
            release_coeff: time_constant_coeff(release_ms * 0.001, sample_rate),
            gain_smooth_coeff: time_constant_coeff(0.015, sample_rate),
            upward_thresh_db: -20.0,
            upward_ratio: 1.0,
            downward_thresh_db: -6.0,
            downward_ratio: 2.0,
            gate_thresh_db: -56.0,
            max_upward_gain_db: 12.0,
        }
    }

    fn set_sample_rate(&mut self, sample_rate: f32, attack_ms: f32, release_ms: f32) {
        self.attack_coeff = time_constant_coeff(attack_ms * 0.001, sample_rate);
        self.release_coeff = time_constant_coeff(release_ms * 0.001, sample_rate);
        self.gain_smooth_coeff = time_constant_coeff(0.015, sample_rate);
    }

    fn reset(&mut self) {
        self.env_sq = 0.0;
        self.gain_smooth = 1.0;
    }

    #[inline]
    fn process(&mut self, l: f32, r: f32, amount: f32) -> (f32, f32) {
        if amount <= 1.0e-4 {
            return (l, r);
        }

        // Stereo-linked energy envelope preserves stereo imaging.
        let power = 0.5 * (l * l + r * r);
        let c = if power > self.env_sq {
            self.attack_coeff
        } else {
            self.release_coeff
        };
        self.env_sq = c * self.env_sq + (1.0 - c) * power;
        let rms = libm::sqrtf(self.env_sq.max(0.0));
        let level_db = linear_to_db(rms);

        let mut target_gain_db = 0.0_f32;

        // Upward compression in active region (above noise floor gate, below upward threshold).
        if level_db > self.gate_thresh_db && level_db < self.upward_thresh_db {
            // Smooth fade-in from gate_thresh_db to gate_thresh_db + 10 dB to avoid gate chatter.
            let gate_fade = ((level_db - self.gate_thresh_db) / 10.0).clamp(0.0, 1.0);
            let deficit_db = self.upward_thresh_db - level_db;
            let effective_ratio = 1.0 + (self.upward_ratio - 1.0) * amount;
            let lift_db = deficit_db * (1.0 - 1.0 / effective_ratio);
            target_gain_db = (lift_db * gate_fade).min(self.max_upward_gain_db * amount);
        } else if level_db > self.downward_thresh_db {
            // Gentle downward peak taming on very loud band content.
            let excess_db = level_db - self.downward_thresh_db;
            let effective_ratio = 1.0 + (self.downward_ratio - 1.0) * amount;
            target_gain_db = -excess_db * (1.0 - 1.0 / effective_ratio);
        }

        let target_gain = db_to_linear(target_gain_db);
        self.gain_smooth =
            self.gain_smooth_coeff * self.gain_smooth + (1.0 - self.gain_smooth_coeff) * target_gain;

        (l * self.gain_smooth, r * self.gain_smooth)
    }
}

#[derive(Debug, Clone)]
pub struct MultibandCompressor {
    low_mid_split: Lr4Crossover,
    mid_high_split: Lr4Crossover,
    low_band: BandDynamics,
    mid_band: BandDynamics,
    high_band: BandDynamics,
    amount: f32,
}

impl MultibandCompressor {
    pub fn new(sample_rate: f64) -> Self {
        let sr = sample_rate as f32;
        let mut low_band = BandDynamics::new(sr, 15.0, 180.0);
        low_band.upward_ratio = 1.5;
        low_band.max_upward_gain_db = 7.0;
        low_band.downward_thresh_db = -8.0;
        low_band.downward_ratio = 2.5;

        let mut mid_band = BandDynamics::new(sr, 8.0, 120.0);
        mid_band.upward_ratio = 2.2;
        mid_band.max_upward_gain_db = 12.0;
        mid_band.downward_thresh_db = -7.0;
        mid_band.downward_ratio = 2.2;

        let mut high_band = BandDynamics::new(sr, 5.0, 90.0);
        high_band.upward_ratio = 1.7;
        high_band.max_upward_gain_db = 8.0;
        high_band.downward_thresh_db = -9.0;
        high_band.downward_ratio = 2.4;

        Self {
            low_mid_split: Lr4Crossover::new(sample_rate, 200.0),
            mid_high_split: Lr4Crossover::new(sample_rate, 3500.0),
            low_band,
            mid_band,
            high_band,
            amount: 0.0,
        }
    }

    pub fn set_sample_rate(&mut self, sample_rate: f64) {
        let sr = sample_rate as f32;
        self.low_mid_split.set_cutoff(sample_rate, 200.0);
        self.mid_high_split.set_cutoff(sample_rate, 3500.0);
        self.low_band.set_sample_rate(sr, 15.0, 180.0);
        self.mid_band.set_sample_rate(sr, 8.0, 120.0);
        self.high_band.set_sample_rate(sr, 5.0, 90.0);
    }

    pub fn set_amount(&mut self, amount: f32) {
        self.amount = amount.clamp(0.0, 1.0);
    }

    pub fn reset(&mut self) {
        self.low_mid_split.reset();
        self.mid_high_split.reset();
        self.low_band.reset();
        self.mid_band.reset();
        self.high_band.reset();
    }

    #[inline]
    pub fn process_sample(&mut self, l: f32, r: f32) -> (f32, f32) {
        if self.amount <= 1.0e-4 {
            return (l, r);
        }

        let ((low_l, low_r), (mh_l, mh_r)) = self.low_mid_split.split(l, r);
        let ((mid_l, mid_r), (high_l, high_r)) = self.mid_high_split.split(mh_l, mh_r);

        let (pl_l, pl_r) = self.low_band.process(low_l, low_r, self.amount);
        let (pm_l, pm_r) = self.mid_band.process(mid_l, mid_r, self.amount);
        let (ph_l, ph_r) = self.high_band.process(high_l, high_r, self.amount);

        (pl_l + pm_l + ph_l, pl_r + pm_r + ph_r)
    }
}
