//! `#![no_std]` real-time DSP engine for Open Sound Booster.
//!
//! Zero heap allocations occur inside `process_interleaved_f32` or `process_frame`.

#![no_std]

pub mod biquad;
pub mod limiter;
pub mod lufs;
pub mod math;
pub mod multiband;
pub mod presets;
pub mod smoothing;
pub mod virtual_bass;

use biquad::{BiquadCoeffs, BiquadStereo, DcBlockerStereo};
use limiter::TruePeakLimiter;
use lufs::{KWeightedLufsMeter, LoudnessAgc};
use math::{db_to_linear, linear_to_db};
use multiband::MultibandCompressor;
use presets::Preset;
use smoothing::OnePoleSmoother;
use virtual_bass::VirtualBass;

#[derive(Debug, Clone, Copy)]
pub struct BoosterParams {
    /// Unified volume & boost percentage: `0.0` (mute) .. `100.0` (unity) .. `500.0` (max boost).
    pub volume_percent: f32,
    /// Active preset profile.
    pub preset: Preset,
    /// Hard bypass switch (passes input cleanly through with zero gain).
    pub bypass: bool,
    /// Limiter true-peak ceiling in dBTP (`-6.0 .. -0.05`, default `-0.5`).
    pub ceiling_dbtp: f32,
}

impl Default for BoosterParams {
    fn default() -> Self {
        Self {
            volume_percent: 100.0,
            preset: Preset::CleanBoost,
            bypass: false,
            ceiling_dbtp: -0.5,
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
#[repr(C)]
pub struct MeterSnapshot {
    pub input_momentary_lufs: f32,
    pub output_momentary_lufs: f32,
    pub output_short_term_lufs: f32,
    pub output_true_peak_dbtp: f32,
    pub agc_gain_db: f32,
    pub limiter_gr_db: f32,
    pub volume_percent: f32,
}

pub struct BoosterEngine {
    sample_rate: f64,
    params: BoosterParams,
    gain_smoother: OnePoleSmoother,
    dc_blocker: DcBlockerStereo,
    hpf_1: BiquadStereo,
    hpf_2: BiquadStereo,
    hpf_enabled: bool,
    virtual_bass: VirtualBass,
    presence_eq: BiquadStereo,
    air_eq: BiquadStereo,
    multiband: MultibandCompressor,
    agc: LoudnessAgc,
    limiter: TruePeakLimiter,
    input_meter: KWeightedLufsMeter,
    output_meter: KWeightedLufsMeter,
}

impl BoosterEngine {
    pub fn new(sample_rate: f64) -> Self {
        let sr = sample_rate.max(8000.0);
        let mut engine = Self {
            sample_rate: sr,
            params: BoosterParams::default(),
            gain_smoother: OnePoleSmoother::new(1.0, 12.0, sr as f32),
            dc_blocker: DcBlockerStereo::new(sr),
            hpf_1: BiquadStereo::default(),
            hpf_2: BiquadStereo::default(),
            hpf_enabled: false,
            virtual_bass: VirtualBass::new(sr),
            presence_eq: BiquadStereo::default(),
            air_eq: BiquadStereo::default(),
            multiband: MultibandCompressor::new(sr),
            agc: LoudnessAgc::new(sr),
            limiter: TruePeakLimiter::new(sr, 3.0, -0.5),
            input_meter: KWeightedLufsMeter::new(sr),
            output_meter: KWeightedLufsMeter::new(sr),
        };
        engine.apply_params(BoosterParams::default());
        engine
    }

    pub fn set_sample_rate(&mut self, sample_rate: f64) {
        let sr = sample_rate.max(8000.0);
        self.sample_rate = sr;
        self.gain_smoother.set_sample_rate(12.0, sr as f32);
        self.dc_blocker.set_sample_rate(sr);
        self.virtual_bass.set_sample_rate(sr);
        self.multiband.set_sample_rate(sr);
        self.agc.set_sample_rate(sr);
        self.limiter.set_sample_rate(sr, 3.0);
        self.input_meter.set_sample_rate(sr);
        self.output_meter.set_sample_rate(sr);
        self.apply_params(self.params);
    }

    pub fn reset(&mut self) {
        self.dc_blocker.reset();
        self.hpf_1.reset();
        self.hpf_2.reset();
        self.virtual_bass.reset();
        self.presence_eq.reset();
        self.air_eq.reset();
        self.multiband.reset();
        self.agc.reset();
        self.limiter.reset();
        self.input_meter.reset();
        self.output_meter.reset();
    }

    pub fn latency_samples(&self) -> usize {
        if self.params.bypass {
            0
        } else {
            self.limiter.latency_samples()
        }
    }

    pub fn params(&self) -> BoosterParams {
        self.params
    }

    pub fn apply_params(&mut self, mut params: BoosterParams) {
        params.volume_percent = params.volume_percent.clamp(0.0, 500.0);
        params.ceiling_dbtp = params.ceiling_dbtp.clamp(-6.0, -0.05);
        self.params = params;

        if params.bypass {
            self.gain_smoother.set_target(1.0);
            self.multiband.set_amount(0.0);
            self.agc.configure(-14.0, 0.0, 0.0);
            self.virtual_bass.set_amount(0.0);
            return;
        }

        let profile = params.preset.profile();
        let vol = params.volume_percent;

        // 0%..100%: smooth perceptual attenuation taper; 100%..500%: boost curve
        let target_linear = if vol <= 0.01 {
            0.0
        } else if vol <= 100.0 {
            let t = vol * 0.01;
            t * t
        } else {
            // 100% -> 1.0 (0 dB), 200% -> 2.0 (+6 dB), 500% -> 5.0 (+14 dB)
            vol * 0.01
        };
        self.gain_smoother.set_target(target_linear);

        // Engage psychoacoustic & dynamic stages progressively above 100%
        let boost_norm = ((vol - 100.0) / 400.0).clamp(0.0, 1.0);
        let smooth_boost = libm::sqrtf(boost_norm); // responsive even at 125% - 200%

        // High-pass filter (4th-order Butterworth via cascaded 2nd-order stages)
        if profile.hpf_hz >= 15.0 && vol > 100.0 {
            let q1 = 0.5411961;
            let q2 = 1.3065630;
            self.hpf_1
                .set_coeffs(BiquadCoeffs::highpass(self.sample_rate, profile.hpf_hz as f64, q1));
            self.hpf_2
                .set_coeffs(BiquadCoeffs::highpass(self.sample_rate, profile.hpf_hz as f64, q2));
            self.hpf_enabled = true;
        } else {
            self.hpf_enabled = false;
        }

        // Virtual bass & presence EQ scale smoothly with boost intensity
        self.virtual_bass
            .set_amount(profile.virtual_bass_amount * smooth_boost);
        self.presence_eq.set_coeffs(BiquadCoeffs::peaking(
            self.sample_rate,
            2800.0,
            0.85,
            (profile.presence_db * smooth_boost) as f64,
        ));
        self.air_eq.set_coeffs(BiquadCoeffs::high_shelf(
            self.sample_rate,
            7500.0,
            0.707,
            (profile.air_db * smooth_boost) as f64,
        ));

        self.multiband
            .set_amount((smooth_boost * profile.upward_comp_scale).clamp(0.0, 1.0));
        self.agc.configure(
            profile.target_lufs,
            10.0 * profile.agc_scale,
            (smooth_boost * profile.agc_scale).clamp(0.0, 1.0),
        );

        let ceiling = params.ceiling_dbtp.min(profile.ceiling_dbtp);
        self.limiter.set_ceiling_dbtp(ceiling);
    }

    /// Process one stereo frame in-place with zero heap allocations.
    #[inline]
    pub fn process_frame(&mut self, l: f32, r: f32) -> (f32, f32) {
        self.input_meter.push_sample(l, r);

        if self.params.bypass {
            self.output_meter.push_sample(l, r);
            return (l, r);
        }

        let gain = self.gain_smoother.next();

        // Pure attenuation path when <= 100% (keep unity/attenuation completely uncolored)
        if self.params.volume_percent <= 100.0 && gain <= 1.0001 {
            let out_l = l * gain;
            let out_r = r * gain;
            self.output_meter.push_sample(out_l, out_r);
            return (out_l, out_r);
        }

        // 1. DC block
        let (mut xl, mut xr) = self.dc_blocker.process_sample(l, r);

        // 2. Speaker-aware sub-bass HPF
        if self.hpf_enabled {
            let (h1l, h1r) = self.hpf_1.process_sample(xl, xr);
            (xl, xr) = self.hpf_2.process_sample(h1l, h1r);
        }

        // 3. Psychoacoustic virtual bass harmonics
        (xl, xr) = self.virtual_bass.process_sample(xl, xr);

        // 4. Equal-loudness presence & air shaping
        (xl, xr) = self.presence_eq.process_sample(xl, xr);
        (xl, xr) = self.air_eq.process_sample(xl, xr);

        // 5. 3-band noise-gated upward/downward compression
        (xl, xr) = self.multiband.process_sample(xl, xr);

        // 6. Real-time LUFS smart leveler
        (xl, xr) = self.agc.process_sample(xl, xr);

        // 7. User boost gain
        xl *= gain;
        xr *= gain;

        // 8. 4x oversampled lookahead true-peak brickwall limiter
        let (out_l, out_r) = self.limiter.process_sample(xl, xr);

        self.output_meter.push_sample(out_l, out_r);
        (out_l, out_r)
    }

    /// Process an interleaved stereo `f32` buffer in-place (`[L0, R0, L1, R1, ...]`).
    pub fn process_interleaved_stereo(&mut self, samples: &mut [f32]) {
        for frame in samples.chunks_exact_mut(2) {
            let (l, r) = self.process_frame(frame[0], frame[1]);
            frame[0] = l;
            frame[1] = r;
        }
    }

    pub fn meters(&self) -> MeterSnapshot {
        MeterSnapshot {
            input_momentary_lufs: self.input_meter.momentary_lufs(),
            output_momentary_lufs: self.output_meter.momentary_lufs(),
            output_short_term_lufs: self.output_meter.short_term_lufs(),
            output_true_peak_dbtp: self.limiter.output_true_peak_dbtp(),
            agc_gain_db: self.agc.current_gain_db(),
            limiter_gr_db: self.limiter.gain_reduction_db(),
            volume_percent: self.params.volume_percent,
        }
    }

    /// Helper returning effective static gain in dB for UI readouts.
    pub fn static_gain_db(&self) -> f32 {
        linear_to_db(db_to_linear(0.0) * (self.params.volume_percent * 0.01))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::f32::consts::PI;

    #[test]
    fn mute_produces_silence() {
        let mut engine = BoosterEngine::new(48_000.0);
        engine.apply_params(BoosterParams {
            volume_percent: 0.0,
            ..Default::default()
        });
        // Settle smoother (~200 ms)
        for _ in 0..9600 {
            engine.process_frame(0.5, -0.5);
        }
        let (l, r) = engine.process_frame(0.5, -0.5);
        assert!(l.abs() < 1e-6 && r.abs() < 1e-6);
    }

    #[test]
    fn unity_and_bypass_are_clean() {
        let mut engine = BoosterEngine::new(48_000.0);
        engine.apply_params(BoosterParams {
            volume_percent: 100.0,
            preset: Preset::PureUnity,
            bypass: false,
            ceiling_dbtp: -0.5,
        });
        let (l, r) = engine.process_frame(0.25, -0.35);
        assert!((l - 0.25).abs() < 1e-6);
        assert!((r + 0.35).abs() < 1e-6);
    }

    #[test]
    fn max_boost_never_exceeds_limiter_ceiling() {
        let sr = 48_000.0;
        let ceiling_dbtp = -0.5;
        let ceiling_lin = db_to_linear(ceiling_dbtp);
        let mut engine = BoosterEngine::new(sr);
        engine.apply_params(BoosterParams {
            volume_percent: 500.0,
            preset: Preset::LaptopSpeakers,
            bypass: false,
            ceiling_dbtp,
        });

        let mut max_out = 0.0_f32;
        for i in 0..48_000 {
            let t = (i as f32) / (sr as f32);
            // Hot full-scale multi-tone input pushed by 500% boost
            let sig = 0.9 * libm::sinf(2.0 * PI * 440.0 * t)
                + 0.4 * libm::sinf(2.0 * PI * 60.0 * t);
            let (ol, or) = engine.process_frame(sig, sig);
            max_out = max_out.max(ol.abs()).max(or.abs());
        }
        assert!(
            max_out <= ceiling_lin + 1e-4,
            "Exceeded ceiling: {} > {}",
            max_out,
            ceiling_lin
        );
    }

    #[test]
    fn quiet_speech_like_signal_gets_significant_lufs_lift() {
        let sr = 48_000.0;
        let mut engine = BoosterEngine::new(sr);
        engine.apply_params(BoosterParams {
            volume_percent: 350.0,
            preset: Preset::CleanBoost,
            bypass: false,
            ceiling_dbtp: -0.5,
        });

        // -30 dBFS 1 kHz tone (very quiet video/speech level)
        let amp = db_to_linear(-30.0);
        for i in 0..96_000 {
            let t = (i as f32) / (sr as f32);
            let s = amp * libm::sinf(2.0 * PI * 1000.0 * t);
            engine.process_frame(s, s);
        }
        let m = engine.meters();
        assert!(
            m.output_momentary_lufs > m.input_momentary_lufs + 10.0,
            "Expected >=10 LU lift, got in={} out={}",
            m.input_momentary_lufs,
            m.output_momentary_lufs
        );
        assert!(m.output_true_peak_dbtp <= -0.45);
    }
}
