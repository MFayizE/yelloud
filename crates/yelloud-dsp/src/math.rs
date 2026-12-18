//! Fast, `#![no_std]`-compatible DSP math helpers.

use libm::{expf, fabsf, log10f, powf, tanhf};

pub const MIN_DB: f32 = -120.0;
pub const MIN_LINEAR: f32 = 1.0e-6;

/// Convert decibels to linear amplitude. Returns `0.0` at or below `-120 dB`.
#[inline]
pub fn db_to_linear(db: f32) -> f32 {
    if db <= MIN_DB {
        0.0
    } else {
        powf(10.0, db * 0.05)
    }
}

/// Convert linear amplitude to decibels, floored at `-120.0 dB`.
#[inline]
pub fn linear_to_db(linear: f32) -> f32 {
    let abs = fabsf(linear);
    if abs <= MIN_LINEAR {
        MIN_DB
    } else {
        20.0 * log10f(abs)
    }
}

/// Prevent IEEE-754 subnormal/denormal slowdowns and NaN/Inf poisoning in recursive filter states.
#[inline]
pub fn flush_denormal_f64(x: f64) -> f64 {
    if !x.is_finite() || x.abs() < 1.0e-24 {
        0.0
    } else {
        x
    }
}

/// Smooth hyperbolic tangent waveshaper.
#[inline]
pub fn fast_tanh(x: f32) -> f32 {
    tanhf(x)
}

/// Compute one-pole exponential smoothing coefficient for a given time constant in seconds.
#[inline]
pub fn time_constant_coeff(time_sec: f32, sample_rate: f32) -> f32 {
    if time_sec <= 0.0 || sample_rate <= 0.0 {
        0.0
    } else {
        expf(-1.0 / (time_sec * sample_rate))
    }
}
