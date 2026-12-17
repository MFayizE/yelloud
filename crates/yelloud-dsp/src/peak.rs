//! Peaks, including the ones between two samples that only show up once a converter plays them.

use crate::math::{linear_to_db, time_constant_coeff};
use crate::MAX_CHANNELS;

/// Estimates the highest point of the waveform with a Catmull-Rom curve at 4x the sample rate.
#[derive(Debug, Clone, Default)]
pub struct PeakEstimator {
    history: [[f32; 4]; MAX_CHANNELS],
}

impl PeakEstimator {
    /// Highest point over all channels, between the third and second newest frame.
    #[inline]
    pub fn push(&mut self, frame: &[f32]) -> f32 {
        let mut peak = 0.0_f32;
        for (h, x) in self.history.iter_mut().zip(frame) {
            *h = [h[1], h[2], h[3], *x];
            peak = peak.max(Self::curve_peak(h));
        }
        peak
    }

    #[inline]
    fn curve_peak(&[p0, p1, p2, p3]: &[f32; 4]) -> f32 {
        let a = -p0 + p2;
        let b = 2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3;
        let c = -p0 + 3.0 * p1 - 3.0 * p2 + p3;
        let at = |t: f32| libm::fabsf(p1 + 0.5 * t * (a + t * (b + t * c)));
        libm::fabsf(p1).max(libm::fabsf(p2)).max(at(0.25)).max(at(0.5)).max(at(0.75))
    }
}

/// Peak level for display. Jumps up at once and falls by about 20 dB per second, so nothing is
/// missed no matter how rarely it is read.
#[derive(Debug, Clone)]
pub struct PeakMeter {
    estimator: PeakEstimator,
    peak: f32,
    fall: f32,
}

impl PeakMeter {
    pub fn new(sample_rate: f64) -> Self {
        Self {
            estimator: PeakEstimator::default(),
            peak: 0.0,
            fall: time_constant_coeff(0.434, sample_rate as f32),
        }
    }

    pub fn reset(&mut self) {
        self.estimator = PeakEstimator::default();
        self.peak = 0.0;
    }

    #[inline]
    pub fn push(&mut self, frame: &[f32]) {
        self.peak = self.estimator.push(frame).max(self.peak * self.fall);
    }

    pub fn dbtp(&self) -> f32 {
        linear_to_db(self.peak)
    }
}
