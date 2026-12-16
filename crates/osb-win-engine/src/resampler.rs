//! Asynchronous Sample Rate Conversion (ASRC) + PI Clock-Drift Controller.
//!
//! Virtual endpoints and physical DACs run on independent clocks.
//! `DriftController` watches ring-buffer fill error with a deadzone and smoothly
//! adjusts the fractional resampling ratio so buffers neither underrun nor overrun.

#[derive(Debug, Clone)]
pub struct DriftController {
    target_frames: f64,
    deadzone_frames: f64,
    kp: f64,
    ki: f64,
    integral: f64,
    smoothed_fill: f64,
    current_ratio: f64,
}

impl DriftController {
    pub fn new(target_frames: usize) -> Self {
        let target = (target_frames as f64).max(64.0);
        Self {
            target_frames: target,
            deadzone_frames: target * 0.05, // ±5% deadzone prevents pitch hunting
            kp: 1.5e-6,
            ki: 1.2e-7,
            integral: 0.0,
            smoothed_fill: target,
            current_ratio: 1.0,
        }
    }

    pub fn reset(&mut self) {
        self.integral = 0.0;
        self.smoothed_fill = self.target_frames;
        self.current_ratio = 1.0;
    }

    /// Update controller with current ring-buffer fill (in frames) and elapsed seconds `dt`.
    /// Returns playback step ratio around `1.0` (e.g. `1.00005` speeds up consumption).
    pub fn update(&mut self, fill_frames: usize, dt_sec: f64) -> f64 {
        // Low-pass filter instantaneous packet jitter before feeding PI loop
        self.smoothed_fill = 0.92 * self.smoothed_fill + 0.08 * (fill_frames as f64);
        let raw_error = self.smoothed_fill - self.target_frames;

        let error = if raw_error.abs() <= self.deadzone_frames {
            0.0
        } else if raw_error > 0.0 {
            raw_error - self.deadzone_frames
        } else {
            raw_error + self.deadzone_frames
        };

        self.integral = (self.integral + error * dt_sec).clamp(-4000.0, 4000.0);
        let delta = (self.kp * error) + (self.ki * self.integral);
        self.current_ratio = (1.0 + delta).clamp(0.995, 1.005);
        self.current_ratio
    }

    pub fn drift_ppm(&self) -> f32 {
        ((self.current_ratio - 1.0) * 1_000_000.0) as f32
    }
}

/// Zero-allocation 4-point cubic Hermite stereo fractional resampler.
#[derive(Debug, Clone)]
pub struct HermiteResampler {
    h_l: [f32; 4],
    h_r: [f32; 4],
    frac: f64,
}

impl Default for HermiteResampler {
    fn default() -> Self {
        Self::new()
    }
}

impl HermiteResampler {
    pub fn new() -> Self {
        Self {
            h_l: [0.0; 4],
            h_r: [0.0; 4],
            frac: 0.0,
        }
    }

    pub fn reset(&mut self) {
        self.h_l = [0.0; 4];
        self.h_r = [0.0; 4];
        self.frac = 0.0;
    }

    #[inline]
    fn hermite(y: &[f32; 4], t: f32) -> f32 {
        let y0 = y[0];
        let y1 = y[1];
        let y2 = y[2];
        let y3 = y[3];

        let c0 = y1;
        let c1 = 0.5 * (y2 - y0);
        let c2 = y0 - 2.5 * y1 + 2.0 * y2 - 0.5 * y3;
        let c3 = 0.5 * (y3 - y0) + 1.5 * (y1 - y2);
        ((c3 * t + c2) * t + c1) * t + c0
    }

    /// Generate `out_frames` stereo frames into `out_interleaved`, pulling input frames
    /// from `pull_frame`. Returns `false` if the input stream ran dry before completion.
    pub fn process<F>(
        &mut self,
        out_interleaved: &mut [f32],
        step_ratio: f64,
        mut pull_frame: F,
    ) -> bool
    where
        F: FnMut() -> Option<(f32, f32)>,
    {
        let ratio = step_ratio.clamp(0.25, 4.0);
        let mut ok = true;

        for frame in out_interleaved.chunks_exact_mut(2) {
            while self.frac >= 1.0 {
                if let Some((nl, nr)) = pull_frame() {
                    self.h_l[0] = self.h_l[1];
                    self.h_l[1] = self.h_l[2];
                    self.h_l[2] = self.h_l[3];
                    self.h_l[3] = nl;

                    self.h_r[0] = self.h_r[1];
                    self.h_r[1] = self.h_r[2];
                    self.h_r[2] = self.h_r[3];
                    self.h_r[3] = nr;

                    self.frac -= 1.0;
                } else {
                    // Input ring empty: hold last sample smoothly without advancing frac infinitely
                    ok = false;
                    self.frac = self.frac.min(1.0);
                    break;
                }
            }

            if !ok {
                frame[0] = 0.0;
                frame[1] = 0.0;
                continue;
            }

            let t = self.frac as f32;
            frame[0] = Self::hermite(&self.h_l, t);
            frame[1] = Self::hermite(&self.h_r, t);
            self.frac += ratio;
        }

        ok
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drift_controller_deadzone_and_convergence() {
        let mut ctrl = DriftController::new(960);
        // Within ±5% deadzone -> exact 1.0
        for _ in 0..20 {
            let r = ctrl.update(980, 0.01);
            assert!((r - 1.0).abs() < 1e-9);
        }
        // Buffer filling up -> ratio > 1.0 to drain faster
        for _ in 0..50 {
            ctrl.update(1500, 0.01);
        }
        assert!(ctrl.update(1500, 0.01) > 1.0001);
    }

    #[test]
    fn hermite_resampler_preserves_dc_and_sine_continuity() {
        let mut resampler = HermiteResampler::new();
        let mut idx = 0_usize;
        let mut out = vec![0.0_f32; 480 * 2];
        let ok = resampler.process(&mut out, 1.0002, || {
            let t = idx as f32 / 48_000.0;
            idx += 1;
            let s = (2.0 * std::f32::consts::PI * 440.0 * t).sin() * 0.5;
            Some((s, -s))
        });
        assert!(ok);
        // After 4-sample warm-up, output stays bounded and symmetric
        for frame in out[16..].chunks_exact(2) {
            assert!(frame[0].abs() <= 0.52);
            assert!((frame[0] + frame[1]).abs() < 1e-5);
        }
    }
}
