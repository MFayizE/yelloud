//! ITU-R BS.1770-4 K-weighted Loudness Meter (Momentary 400 ms & Short-Term 3 s)
//! + Noise-Gated Smart Loudness AGC.

use crate::biquad::{BiquadCoeffs, BiquadStereo};
use crate::math::{db_to_linear, time_constant_coeff};

const SHORT_TERM_BLOCKS: usize = 30; // 30 * 100ms = 3.0 seconds
const MOMENTARY_BLOCKS: usize = 4; // 4 * 100ms = 400 ms

#[derive(Debug, Clone)]
pub struct KWeightedLufsMeter {
    pre_filter: BiquadStereo,
    rlb_filter: BiquadStereo,
    block_samples: usize,
    sample_counter: usize,
    accum_sq: f64,
    blocks: [f64; SHORT_TERM_BLOCKS],
    block_idx: usize,
    filled_blocks: usize,
    momentary_lufs: f32,
    short_term_lufs: f32,
}

impl KWeightedLufsMeter {
    pub fn new(sample_rate: f64) -> Self {
        let block_samples = (libm::round(sample_rate * 0.1) as usize).max(1);
        Self {
            pre_filter: BiquadStereo::new(BiquadCoeffs::k_weight_pre(sample_rate)),
            rlb_filter: BiquadStereo::new(BiquadCoeffs::k_weight_rlb(sample_rate)),
            block_samples,
            sample_counter: 0,
            accum_sq: 0.0,
            blocks: [0.0; SHORT_TERM_BLOCKS],
            block_idx: 0,
            filled_blocks: 0,
            momentary_lufs: -70.0,
            short_term_lufs: -70.0,
        }
    }

    pub fn set_sample_rate(&mut self, sample_rate: f64) {
        self.pre_filter
            .set_coeffs(BiquadCoeffs::k_weight_pre(sample_rate));
        self.rlb_filter
            .set_coeffs(BiquadCoeffs::k_weight_rlb(sample_rate));
        self.block_samples = (libm::round(sample_rate * 0.1) as usize).max(1);
        self.reset();
    }

    pub fn reset(&mut self) {
        self.pre_filter.reset();
        self.rlb_filter.reset();
        self.sample_counter = 0;
        self.accum_sq = 0.0;
        self.blocks = [0.0; SHORT_TERM_BLOCKS];
        self.block_idx = 0;
        self.filled_blocks = 0;
        self.momentary_lufs = -70.0;
        self.short_term_lufs = -70.0;
    }

    #[inline]
    pub fn push_sample(&mut self, l: f32, r: f32) {
        let (pl, pr) = self.pre_filter.process_sample(l, r);
        let (kl, kr) = self.rlb_filter.process_sample(pl, pr);

        // BS.1770 stereo sum of channel mean-squares (G_L = G_R = 1.0)
        self.accum_sq += (kl as f64) * (kl as f64) + (kr as f64) * (kr as f64);
        self.sample_counter += 1;

        if self.sample_counter >= self.block_samples {
            let block_mean = self.accum_sq / (self.block_samples as f64);
            self.accum_sq = 0.0;
            self.sample_counter = 0;

            self.blocks[self.block_idx] = block_mean;
            self.block_idx = (self.block_idx + 1) % SHORT_TERM_BLOCKS;
            if self.filled_blocks < SHORT_TERM_BLOCKS {
                self.filled_blocks += 1;
            }

            // Momentary (last 400 ms = 4 blocks)
            let m_count = self.filled_blocks.min(MOMENTARY_BLOCKS);
            let mut m_sum = 0.0;
            for i in 0..m_count {
                let idx = (self.block_idx + SHORT_TERM_BLOCKS - 1 - i) % SHORT_TERM_BLOCKS;
                m_sum += self.blocks[idx];
            }
            let m_mean = m_sum / (m_count as f64);
            self.momentary_lufs = if m_mean > 1.0e-10 {
                (-0.691 + 10.0 * libm::log10(m_mean)) as f32
            } else {
                -70.0
            };

            // Short-term (last 3.0 s = 30 blocks)
            let mut s_sum = 0.0;
            for i in 0..self.filled_blocks {
                s_sum += self.blocks[i];
            }
            let s_mean = s_sum / (self.filled_blocks as f64);
            self.short_term_lufs = if s_mean > 1.0e-10 {
                (-0.691 + 10.0 * libm::log10(s_mean)) as f32
            } else {
                -70.0
            };
        }
    }

    #[inline]
    pub fn momentary_lufs(&self) -> f32 {
        self.momentary_lufs
    }

    #[inline]
    pub fn short_term_lufs(&self) -> f32 {
        self.short_term_lufs
    }
}

/// Real-time LUFS-guided Automatic Gain Controller (AGC) with silence freeze.
#[derive(Debug, Clone)]
pub struct LoudnessAgc {
    meter: KWeightedLufsMeter,
    current_gain_db: f32,
    attack_coeff: f32,
    release_coeff: f32,
    target_lufs: f32,
    max_boost_db: f32,
    amount: f32,
}

impl LoudnessAgc {
    pub fn new(sample_rate: f64) -> Self {
        let sr = sample_rate as f32;
        Self {
            meter: KWeightedLufsMeter::new(sample_rate),
            current_gain_db: 0.0,
            attack_coeff: time_constant_coeff(0.15, sr),  // Pull down fairly quickly
            release_coeff: time_constant_coeff(1.20, sr), // Bring up smoothly
            target_lufs: -12.0,
            max_boost_db: 18.0,
            amount: 0.0,
        }
    }

    pub fn set_sample_rate(&mut self, sample_rate: f64) {
        let sr = sample_rate as f32;
        self.meter.set_sample_rate(sample_rate);
        self.attack_coeff = time_constant_coeff(0.15, sr);
        self.release_coeff = time_constant_coeff(1.20, sr);
    }

    pub fn configure(&mut self, target_lufs: f32, max_boost_db: f32, amount: f32) {
        self.target_lufs = target_lufs.clamp(-24.0, -5.0);
        self.max_boost_db = max_boost_db.clamp(0.0, 24.0);
        self.amount = amount.clamp(0.0, 1.0);
    }

    pub fn reset(&mut self) {
        self.meter.reset();
        self.current_gain_db = 0.0;
    }

    #[inline]
    pub fn current_gain_db(&self) -> f32 {
        self.current_gain_db
    }

    #[inline]
    pub fn momentary_lufs(&self) -> f32 {
        self.meter.momentary_lufs()
    }

    #[inline]
    pub fn short_term_lufs(&self) -> f32 {
        self.meter.short_term_lufs()
    }

    #[inline]
    pub fn process_sample(&mut self, l: f32, r: f32) -> (f32, f32) {
        self.meter.push_sample(l, r);

        if self.amount <= 1.0e-4 {
            self.current_gain_db *= self.attack_coeff;
            let g = db_to_linear(self.current_gain_db);
            return (l * g, r * g);
        }

        let m_lufs = self.meter.momentary_lufs();
        let s_lufs = self.meter.short_term_lufs();

        // Freeze AGC gain during silence/pauses (below -52 LUFS) so noise floor never swells.
        let desired_db = if m_lufs <= -52.0 {
            self.current_gain_db
        } else {
            // Blend momentary (fast responsiveness) and short-term (stability)
            let est_lufs = if s_lufs > -52.0 {
                0.65 * m_lufs + 0.35 * s_lufs
            } else {
                m_lufs
            };
            let raw_delta = (self.target_lufs - est_lufs).clamp(-12.0, self.max_boost_db);
            raw_delta * self.amount
        };

        let coeff = if desired_db < self.current_gain_db {
            self.attack_coeff
        } else {
            self.release_coeff
        };
        self.current_gain_db = coeff * self.current_gain_db + (1.0 - coeff) * desired_db;

        let gain = db_to_linear(self.current_gain_db);
        (l * gain, r * gain)
    }
}
