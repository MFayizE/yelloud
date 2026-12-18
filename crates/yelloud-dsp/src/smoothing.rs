//! Parameter smoothing to prevent zipper noise and clicks on live adjustments.

use crate::math::time_constant_coeff;

#[derive(Debug, Clone, Copy)]
pub struct OnePoleSmoother {
    /// Distance still to go. Kept instead of the position, because near the target the steps
    /// would be too small to register in a position, which would then never arrive.
    distance: f32,
    target: f32,
    coeff: f32,
}

impl OnePoleSmoother {
    pub fn new(initial: f32, time_ms: f32, sample_rate: f32) -> Self {
        let coeff = time_constant_coeff(time_ms * 0.001, sample_rate);
        Self {
            distance: 0.0,
            target: initial,
            coeff,
        }
    }

    #[inline]
    pub fn set_target(&mut self, target: f32) {
        self.distance += self.target - target;
        self.target = target;
    }

    #[inline]
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> f32 {
        self.distance *= self.coeff;
        if self.distance.abs() < 1.0e-7 {
            self.distance = 0.0;
        }
        self.target + self.distance
    }
}

/// Crossfade position that moves between 0 and 1 in a straight line and really arrives.
#[derive(Debug, Clone, Copy)]
pub struct Fade {
    position: f32,
    target: f32,
    step: f32,
}

impl Fade {
    pub fn new(time_ms: f32, sample_rate: f32) -> Self {
        Self {
            position: 0.0,
            target: 0.0,
            step: 1.0 / (time_ms * 0.001 * sample_rate).max(1.0),
        }
    }

    #[inline]
    pub fn set(&mut self, on: bool) {
        self.target = if on { 1.0 } else { 0.0 };
    }

    /// False once faded out completely.
    #[inline]
    pub fn is_active(&self) -> bool {
        self.position > 0.0 || self.target > 0.0
    }

    #[inline]
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> f32 {
        let distance = self.target - self.position;
        self.position = if distance.abs() <= self.step {
            self.target
        } else {
            self.position + self.step.copysign(distance)
        };
        self.position
    }
}
