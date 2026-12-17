//! 3-Band Linkwitz-Riley (LR4) Noise-Gated Upward/Downward Compressor.
//!
//! Lifts quiet dialogue and detail independently across Low (<200 Hz),
//! Mid (200 Hz - 3.5 kHz), and High (>3.5 kHz) bands without muddying or pumping,
//! while gating below -56 dBFS so silent background hiss is never amplified.

use crate::biquad::Lr4Crossover;
use crate::math::{db_to_linear, linear_to_db, time_constant_coeff};
use crate::smoothing::Fade;
use crate::{Layout, MAX_CHANNELS};

/// Levels change slowly compared to samples, so gains are worked out only this often. The
/// logarithms and powers would otherwise cost more than everything else together.
const FRAMES_PER_UPDATE: u32 = 16;
const GATE_THRESH_DB: f32 = -56.0;
const UPWARD_THRESH_DB: f32 = -20.0;

#[derive(Debug, Clone, Copy)]
struct BandDynamics {
    env_sq: f32,
    gain: f32,
    target_gain: f32,
    attack_coeff: f32,
    release_coeff: f32,
    gain_coeff: f32,
    upward_ratio: f32,
    max_upward_gain_db: f32,
    downward_thresh_db: f32,
    downward_ratio: f32,
}

impl BandDynamics {
    fn new(sample_rate: f32, attack_ms: f32, release_ms: f32) -> Self {
        Self {
            env_sq: 0.0,
            gain: 1.0,
            target_gain: 1.0,
            attack_coeff: time_constant_coeff(attack_ms * 0.001, sample_rate),
            release_coeff: time_constant_coeff(release_ms * 0.001, sample_rate),
            gain_coeff: time_constant_coeff(0.015, sample_rate),
            upward_ratio: 1.0,
            max_upward_gain_db: 12.0,
            downward_thresh_db: -6.0,
            downward_ratio: 2.0,
        }
    }

    fn reset(&mut self) {
        self.env_sq = 0.0;
        self.gain = 1.0;
        self.target_gain = 1.0;
    }

    fn update(&mut self, amount: f32) {
        let level_db = linear_to_db(libm::sqrtf(self.env_sq.max(0.0)));
        let mut gain_db = 0.0_f32;

        // Upward compression in active region (above noise floor gate, below upward threshold).
        if level_db > GATE_THRESH_DB && level_db < UPWARD_THRESH_DB {
            // Smooth fade-in over the first 10 dB above the gate to avoid gate chatter.
            let gate_fade = ((level_db - GATE_THRESH_DB) / 10.0).clamp(0.0, 1.0);
            let ratio = 1.0 + (self.upward_ratio - 1.0) * amount;
            let lift_db = (UPWARD_THRESH_DB - level_db) * (1.0 - 1.0 / ratio);
            gain_db = (lift_db * gate_fade).min(self.max_upward_gain_db * amount);
        } else if level_db > self.downward_thresh_db {
            // Gentle downward peak taming on very loud band content.
            let ratio = 1.0 + (self.downward_ratio - 1.0) * amount;
            gain_db = -(level_db - self.downward_thresh_db) * (1.0 - 1.0 / ratio);
        }
        self.target_gain = db_to_linear(gain_db);
    }

    /// Follows the level of this band across all channels, which keeps the stereo image in place.
    #[inline]
    fn next_gain(&mut self, power: f32) -> f32 {
        let c = if power > self.env_sq { self.attack_coeff } else { self.release_coeff };
        self.env_sq = c * self.env_sq + (1.0 - c) * power;
        self.gain = self.gain_coeff * self.gain + (1.0 - self.gain_coeff) * self.target_gain;
        self.gain
    }
}

#[derive(Debug, Clone)]
pub struct MultibandCompressor {
    low_mid_split: Lr4Crossover,
    mid_high_split: Lr4Crossover,
    bands: [BandDynamics; 3],
    layout: Layout,
    amount: f32,
    /// Splitting and joining the bands shifts phases, so even that has to fade in.
    mix: Fade,
    until_update: u32,
}

impl MultibandCompressor {
    pub fn new(sample_rate: f64, layout: Layout) -> Self {
        let sr = sample_rate as f32;
        let low = BandDynamics {
            upward_ratio: 1.5,
            max_upward_gain_db: 7.0,
            downward_thresh_db: -8.0,
            downward_ratio: 2.5,
            ..BandDynamics::new(sr, 15.0, 180.0)
        };
        let mid = BandDynamics {
            upward_ratio: 2.2,
            max_upward_gain_db: 12.0,
            downward_thresh_db: -7.0,
            downward_ratio: 2.2,
            ..BandDynamics::new(sr, 8.0, 120.0)
        };
        let high = BandDynamics {
            upward_ratio: 1.7,
            max_upward_gain_db: 8.0,
            downward_thresh_db: -9.0,
            downward_ratio: 2.4,
            ..BandDynamics::new(sr, 5.0, 90.0)
        };
        Self {
            low_mid_split: Lr4Crossover::new(sample_rate, 200.0),
            mid_high_split: Lr4Crossover::new(sample_rate, 3500.0),
            bands: [low, mid, high],
            layout,
            amount: 0.0,
            mix: Fade::new(20.0, sr),
            until_update: 0,
        }
    }

    pub fn set_amount(&mut self, amount: f32) {
        self.amount = amount.clamp(0.0, 1.0);
        self.mix.set(self.amount > 1.0e-4);
    }

    pub fn reset(&mut self) {
        self.low_mid_split.reset();
        self.mid_high_split.reset();
        self.bands.iter_mut().for_each(BandDynamics::reset);
    }

    #[inline]
    pub fn process(&mut self, frame: &mut [f32]) {
        if !self.mix.is_active() {
            return;
        }
        let mut split = [[0.0_f32; 3]; MAX_CHANNELS];
        let mut power = [0.0_f32; 3];
        for ch in self.layout.full_range() {
            let (low, rest) = self.low_mid_split.split(ch, frame[ch]);
            let (mid, high) = self.mid_high_split.split(ch, rest);
            split[ch] = [low, mid, high];
            for (sum, x) in power.iter_mut().zip(split[ch]) {
                *sum += x * x;
            }
        }

        let update = self.until_update == 0;
        self.until_update = if update { FRAMES_PER_UPDATE - 1 } else { self.until_update - 1 };
        let share = self.layout.power_share();
        let mut gains = [0.0_f32; 3];
        for (b, band) in self.bands.iter_mut().enumerate() {
            gains[b] = band.next_gain(power[b] * share);
            if update {
                band.update(self.amount);
            }
        }
        let mix = self.mix.next();
        for ch in self.layout.full_range() {
            let joined: f32 = split[ch].iter().zip(gains).map(|(x, g)| x * g).sum();
            frame[ch] += (joined - frame[ch]) * mix;
        }
    }
}
