//! Parameter smoothing to prevent zipper noise and clicks on live adjustments.

use crate::math::time_constant_coeff;

#[derive(Debug, Clone, Copy)]
pub struct OnePoleSmoother {
    current: f32,
    target: f32,
    coeff: f32,
}

impl OnePoleSmoother {
    pub fn new(initial: f32, time_ms: f32, sample_rate: f32) -> Self {
        let coeff = time_constant_coeff(time_ms * 0.001, sample_rate);
        Self {
            current: initial,
            target: initial,
            coeff,
        }
    }

    pub fn set_sample_rate(&mut self, time_ms: f32, sample_rate: f32) {
        self.coeff = time_constant_coeff(time_ms * 0.001, sample_rate);
    }

    #[inline]
    pub fn set_target(&mut self, target: f32) {
        self.target = target;
    }

    #[inline]
    pub fn reset(&mut self, value: f32) {
        self.current = value;
        self.target = value;
    }

    #[inline]
    pub fn next(&mut self) -> f32 {
        self.current = self.target + self.coeff * (self.current - self.target);
        if (self.target - self.current).abs() < 1.0e-7 {
            self.current = self.target;
        }
        self.current
    }

    #[inline]
    pub fn current(&self) -> f32 {
        self.current
    }
}
