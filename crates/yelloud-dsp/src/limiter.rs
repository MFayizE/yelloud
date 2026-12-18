//! 4x Oversampled Lookahead True-Peak Brickwall Limiter.
//!
//! Uses a 3 ms lookahead delay buffer + 4-phase Catmull-Rom inter-sample peak
//! estimation + dual-stage program-dependent release so output never exceeds
//! the ceiling (preventing clipping and keeping Windows `CAudioLimiter` idle).
//!
//! All channels get the same gain, so a loud one does not pull the image to the other side.

extern crate alloc;
use alloc::vec;
use alloc::vec::Vec;

use crate::math::{db_to_linear, linear_to_db, time_constant_coeff};
use crate::peak::PeakEstimator;

#[derive(Debug, Clone)]
pub struct TruePeakLimiter {
    channels: usize,
    /// The last `delay_len` frames, interleaved.
    delay: Vec<f32>,
    /// Pre-allocated monotonic decreasing deque storing (frame number, peak) for O(1) window max
    deque: Vec<(u64, f32)>,
    dq_head: usize,
    dq_tail: usize,
    dq_len: usize,
    frame_seq: u64,
    delay_len: usize,
    write_idx: usize,
    estimator: PeakEstimator,
    /// `None`: only delay the sound.
    ceiling: Option<f32>,
    /// How much is taken off, from 0 to 1, following the peaks quickly and slowly. Kept as the
    /// distance to full gain, which a gain close to 1 could not express finely enough to return.
    reduction: f32,
    slow_reduction: f32,
    attack_coeff: f32,
    fast_release_coeff: f32,
    slow_release_coeff: f32,
    applied_gain: f32,
}

impl TruePeakLimiter {
    pub fn new(sample_rate: f64, channels: usize, lookahead_ms: f32) -> Self {
        let delay_len =
            (libm::round(sample_rate * (lookahead_ms as f64) * 0.001) as usize).max(16);
        let sr = sample_rate as f32;
        Self {
            channels,
            delay: vec![0.0; delay_len * channels],
            deque: vec![(0, 0.0); delay_len + 1],
            dq_head: 0,
            dq_tail: 0,
            dq_len: 0,
            frame_seq: 0,
            delay_len,
            write_idx: 0,
            estimator: PeakEstimator::default(),
            ceiling: None,
            reduction: 0.0,
            slow_reduction: 0.0,
            attack_coeff: time_constant_coeff((lookahead_ms * 0.35) * 0.001, sr),
            fast_release_coeff: time_constant_coeff(0.035, sr),
            slow_release_coeff: time_constant_coeff(0.250, sr),
            applied_gain: 1.0,
        }
    }

    /// `None` lets everything through untouched, but still delayed, so switching the limiter on
    /// and off does not make the sound jump.
    pub fn set_ceiling_dbtp(&mut self, ceiling_dbtp: Option<f32>) {
        self.ceiling = ceiling_dbtp.map(|c| db_to_linear(c.clamp(-6.0, -0.05)));
    }

    pub fn latency_samples(&self) -> usize {
        self.delay_len
    }

    pub fn reset(&mut self) {
        self.delay.fill(0.0);
        self.deque.fill((0, 0.0));
        self.dq_head = 0;
        self.dq_tail = 0;
        self.dq_len = 0;
        self.frame_seq = 0;
        self.write_idx = 0;
        self.estimator = PeakEstimator::default();
        self.reduction = 0.0;
        self.slow_reduction = 0.0;
        self.applied_gain = 1.0;
    }

    /// Zero or below.
    pub fn gain_reduction_db(&self) -> f32 {
        linear_to_db(self.applied_gain)
    }

    /// Highest peak among the frames in the delay buffer and the one just added.
    #[inline]
    fn window_peak(&mut self, peak: f32) -> f32 {
        let cap = self.deque.len();
        let seq = self.frame_seq;
        self.frame_seq += 1;

        while self.dq_len > 0 {
            let back_idx = (self.dq_tail + cap - 1) % cap;
            if self.deque[back_idx].1 > peak {
                break;
            }
            self.dq_tail = back_idx;
            self.dq_len -= 1;
        }
        self.deque[self.dq_tail] = (seq, peak);
        self.dq_tail = (self.dq_tail + 1) % cap;
        self.dq_len += 1;

        let oldest = seq.saturating_sub((self.delay_len as u64) - 1);
        while self.dq_len > 0 && self.deque[self.dq_head].0 < oldest {
            self.dq_head = (self.dq_head + 1) % cap;
            self.dq_len -= 1;
        }
        self.deque[self.dq_head].1
    }

    #[inline]
    pub fn process(&mut self, frame: &mut [f32]) {
        let raw_peak = self.estimator.push(frame);
        let peak = if raw_peak.is_finite() { raw_peak } else { 0.0 };
        let window_peak = self.window_peak(peak);

        let slot = &mut self.delay[self.write_idx * self.channels..][..self.channels];
        let mut delayed_peak = 0.0_f32;
        for (x, stored) in frame.iter_mut().zip(slot) {
            core::mem::swap(x, stored);
            if !x.is_finite() {
                *x = 0.0;
            }
            delayed_peak = delayed_peak.max(libm::fabsf(*x));
        }
        self.write_idx += 1;
        if self.write_idx == self.delay_len {
            self.write_idx = 0;
        }

        let target = match self.ceiling {
            Some(ceiling) if window_peak > ceiling => 1.0 - ceiling / window_peak,
            _ => 0.0,
        };

        // Smooth attack toward lookahead target; dual-stage program-dependent release
        let toward = |from: f32, coeff: f32| coeff * from + (1.0 - coeff) * target;
        if target > self.reduction {
            self.reduction = toward(self.reduction, self.attack_coeff);
            self.slow_reduction = toward(self.slow_reduction, self.attack_coeff);
        } else {
            self.slow_reduction = toward(self.slow_reduction, self.slow_release_coeff);
            // Anchor fast release by slow envelope on sustained compression to prevent pumping
            self.reduction = toward(self.reduction, self.fast_release_coeff)
                .max(1.0 - (1.0 - self.slow_reduction) * 1.15);
            if self.reduction < 1.0e-6 {
                self.reduction = 0.0;
            }
        }

        // Mathematical ceiling guard on the delayed output sample
        let gain = 1.0 - self.reduction;
        self.applied_gain = match self.ceiling {
            Some(_) if !delayed_peak.is_finite() => 0.0,
            Some(ceiling) if delayed_peak * gain > ceiling => ceiling / delayed_peak,
            _ => gain,
        };
        for x in frame {
            let y = *x * self.applied_gain;
            *x = if y.is_finite() { y } else { 0.0 };
        }
    }
}
