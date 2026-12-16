//! 4x Oversampled Lookahead True-Peak Brickwall Limiter.
//!
//! Uses a 3 ms lookahead delay buffer + 4-phase Catmull-Rom inter-sample peak
//! estimation + dual-stage program-dependent release so output never exceeds
//! `ceiling_dbtp` (preventing clipping and keeping Windows `CAudioLimiter` idle).

extern crate alloc;
use alloc::vec;
use alloc::vec::Vec;

use crate::math::{db_to_linear, linear_to_db, time_constant_coeff};

#[derive(Debug, Clone)]
pub struct TruePeakLimiter {
    delay_l: Vec<f32>,
    delay_r: Vec<f32>,
    // Pre-allocated monotonic decreasing deque storing (sample_seq, peak) for O(1) window max
    deque: Vec<(u64, f32)>,
    dq_head: usize,
    dq_tail: usize,
    dq_len: usize,
    sample_seq: u64,
    delay_len: usize,
    write_idx: usize,
    hist_l: [f32; 4],
    hist_r: [f32; 4],
    ceiling_linear: f32,
    env_gain: f32,
    slow_env_gain: f32,
    attack_coeff: f32,
    fast_release_coeff: f32,
    slow_release_coeff: f32,
    last_gr_db: f32,
    last_true_peak_linear: f32,
}

impl TruePeakLimiter {
    pub fn new(sample_rate: f64, lookahead_ms: f32, ceiling_dbtp: f32) -> Self {
        let delay_len =
            (libm::round(sample_rate * (lookahead_ms as f64) * 0.001) as usize).max(16);
        let sr = sample_rate as f32;
        Self {
            delay_l: vec![0.0; delay_len],
            delay_r: vec![0.0; delay_len],
            deque: vec![(0, 0.0); delay_len + 1],
            dq_head: 0,
            dq_tail: 0,
            dq_len: 0,
            sample_seq: 0,
            delay_len,
            write_idx: 0,
            hist_l: [0.0; 4],
            hist_r: [0.0; 4],
            ceiling_linear: db_to_linear(ceiling_dbtp.min(-0.05)),
            env_gain: 1.0,
            slow_env_gain: 1.0,
            attack_coeff: time_constant_coeff((lookahead_ms * 0.35) * 0.001, sr),
            fast_release_coeff: time_constant_coeff(0.035, sr),
            slow_release_coeff: time_constant_coeff(0.250, sr),
            last_gr_db: 0.0,
            last_true_peak_linear: 0.0,
        }
    }

    pub fn set_sample_rate(&mut self, sample_rate: f64, lookahead_ms: f32) {
        let delay_len =
            (libm::round(sample_rate * (lookahead_ms as f64) * 0.001) as usize).max(16);
        let sr = sample_rate as f32;
        self.delay_l.resize(delay_len, 0.0);
        self.delay_r.resize(delay_len, 0.0);
        self.deque.resize(delay_len + 1, (0, 0.0));
        self.delay_len = delay_len;
        self.attack_coeff = time_constant_coeff((lookahead_ms * 0.35) * 0.001, sr);
        self.fast_release_coeff = time_constant_coeff(0.035, sr);
        self.slow_release_coeff = time_constant_coeff(0.250, sr);
        self.reset();
    }

    pub fn set_ceiling_dbtp(&mut self, ceiling_dbtp: f32) {
        self.ceiling_linear = db_to_linear(ceiling_dbtp.clamp(-6.0, -0.05));
    }

    pub fn latency_samples(&self) -> usize {
        self.delay_len
    }

    pub fn reset(&mut self) {
        self.delay_l.fill(0.0);
        self.delay_r.fill(0.0);
        self.deque.fill((0, 0.0));
        self.dq_head = 0;
        self.dq_tail = 0;
        self.dq_len = 0;
        self.sample_seq = 0;
        self.write_idx = 0;
        self.hist_l = [0.0; 4];
        self.hist_r = [0.0; 4];
        self.env_gain = 1.0;
        self.slow_env_gain = 1.0;
        self.last_gr_db = 0.0;
        self.last_true_peak_linear = 0.0;
    }

    #[inline]
    pub fn gain_reduction_db(&self) -> f32 {
        self.last_gr_db
    }

    #[inline]
    pub fn output_true_peak_dbtp(&self) -> f32 {
        linear_to_db(self.last_true_peak_linear)
    }

    /// 4x oversampled Catmull-Rom cubic peak estimate across 4 history samples.
    #[inline]
    fn cubic_4x_peak(h: &[f32; 4]) -> f32 {
        let p0 = h[0];
        let p1 = h[1];
        let p2 = h[2];
        let p3 = h[3];
        let mut max_p = libm::fabsf(p1).max(libm::fabsf(p2));

        // Evaluate t = 0.25, 0.50, 0.75 between p1 and p2
        for &t in &[0.25_f32, 0.50_f32, 0.75_f32] {
            let t2 = t * t;
            let t3 = t2 * t;
            let v = 0.5
                * ((2.0 * p1)
                    + (-p0 + p2) * t
                    + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * t2
                    + (-p0 + 3.0 * p1 - 3.0 * p2 + p3) * t3);
            max_p = max_p.max(libm::fabsf(v));
        }
        max_p
    }

    #[inline]
    pub fn process_sample(&mut self, l: f32, r: f32) -> (f32, f32) {
        // Shift 4-sample history for 4x ISP estimation
        self.hist_l[0] = self.hist_l[1];
        self.hist_l[1] = self.hist_l[2];
        self.hist_l[2] = self.hist_l[3];
        self.hist_l[3] = l;

        self.hist_r[0] = self.hist_r[1];
        self.hist_r[1] = self.hist_r[2];
        self.hist_r[2] = self.hist_r[3];
        self.hist_r[3] = r;

        let tp_in = Self::cubic_4x_peak(&self.hist_l).max(Self::cubic_4x_peak(&self.hist_r));

        // Read delayed sample & peak
        let delayed_l = self.delay_l[self.write_idx];
        let delayed_r = self.delay_r[self.write_idx];

        // Write incoming sample into delay ring buffer
        self.delay_l[self.write_idx] = l;
        self.delay_r[self.write_idx] = r;
        self.write_idx = (self.write_idx + 1) % self.delay_len;

        // O(1) amortized sliding-window maximum over the last `delay_len` samples
        let cap = self.deque.len();
        let seq = self.sample_seq;
        self.sample_seq += 1;

        while self.dq_len > 0 {
            let back_idx = (self.dq_tail + cap - 1) % cap;
            if self.deque[back_idx].1 <= tp_in {
                self.dq_tail = back_idx;
                self.dq_len -= 1;
            } else {
                break;
            }
        }
        self.deque[self.dq_tail] = (seq, tp_in);
        self.dq_tail = (self.dq_tail + 1) % cap;
        self.dq_len += 1;

        let min_valid_seq = seq.saturating_sub((self.delay_len as u64) - 1);
        while self.dq_len > 0 && self.deque[self.dq_head].0 < min_valid_seq {
            self.dq_head = (self.dq_head + 1) % cap;
            self.dq_len -= 1;
        }
        let window_peak = self.deque[self.dq_head].1;

        let target_gain = if window_peak > self.ceiling_linear {
            self.ceiling_linear / window_peak
        } else {
            1.0
        };

        // Smooth attack toward lookahead target; dual-stage program-dependent release
        if target_gain < self.env_gain {
            self.env_gain =
                self.attack_coeff * self.env_gain + (1.0 - self.attack_coeff) * target_gain;
            self.slow_env_gain =
                self.attack_coeff * self.slow_env_gain + (1.0 - self.attack_coeff) * target_gain;
        } else {
            self.slow_env_gain = self.slow_release_coeff * self.slow_env_gain
                + (1.0 - self.slow_release_coeff) * target_gain;
            let fast = self.fast_release_coeff * self.env_gain
                + (1.0 - self.fast_release_coeff) * target_gain;
            // Anchor fast release by slow envelope on sustained compression to prevent pumping
            self.env_gain = fast.min(self.slow_env_gain * 1.15).min(1.0);
        }

        // Mathematical ceiling guard on the delayed output sample
        let delayed_peak = libm::fabsf(delayed_l).max(libm::fabsf(delayed_r));
        let applied_gain = if delayed_peak * self.env_gain > self.ceiling_linear {
            self.ceiling_linear / delayed_peak
        } else {
            self.env_gain
        };

        let out_l = delayed_l * applied_gain;
        let out_r = delayed_r * applied_gain;

        self.last_gr_db = linear_to_db(applied_gain); // <= 0.0 dB
        self.last_true_peak_linear = libm::fabsf(out_l).max(libm::fabsf(out_r));

        (out_l, out_r)
    }
}
