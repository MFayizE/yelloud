//! `#![no_std]` real-time DSP engine for Yelloud.
//!
//! Zero heap allocations occur while processing. Every setting can be changed while sound plays
//! without a click: stages fade in and out, and the sound is always delayed by the same 3 ms, so
//! nothing jumps when one of them starts or stops.

#![no_std]

pub mod biquad;
pub mod equalizer;
pub mod limiter;
pub mod lufs;
pub mod math;
pub mod multiband;
pub mod night;
pub mod peak;
pub mod presets;
pub mod smoothing;
pub mod virtual_bass;

use biquad::{BiquadCoeffs, DcBlocker, GlidingBiquad};
use equalizer::{EqBand, Equalizer, EQ_BANDS};
use limiter::TruePeakLimiter;
use lufs::{KWeightedLufsMeter, LoudnessAgc};
use multiband::MultibandCompressor;
use night::NightMode;
use peak::PeakMeter;
use presets::Preset;
use smoothing::{Fade, OnePoleSmoother};
use virtual_bass::VirtualBass;

/// More than Windows ever sends to a device.
pub const MAX_CHANNELS: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BoosterParams {
    /// Unified volume & boost percentage: `0.0` (mute) .. `100.0` (unity) .. `500.0` (max boost).
    pub volume_percent: f32,
    /// Active preset profile. Only matters above 100%.
    pub preset: Preset,
    /// Hard bypass switch (passes input cleanly through with zero gain).
    pub bypass: bool,
    /// Limiter true-peak ceiling in dBTP (`-6.0 .. -0.05`, default `-0.5`).
    pub ceiling_dbtp: f32,
    pub night: bool,
    /// Applied before the equalizer, to make room for bands that raise the level.
    pub preamp_db: f32,
    pub bands: [EqBand; EQ_BANDS],
}

impl Default for BoosterParams {
    fn default() -> Self {
        Self {
            volume_percent: 100.0,
            preset: Preset::CleanBoost,
            bypass: false,
            ceiling_dbtp: -0.5,
            night: false,
            preamp_db: 0.0,
            bands: [EqBand::default(); EQ_BANDS],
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

/// What the channels of a stream are for, in the order Windows uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Layout {
    channels: usize,
}

impl Layout {
    pub fn new(channels: usize) -> Self {
        Self {
            channels: channels.clamp(1, MAX_CHANNELS),
        }
    }

    pub fn channels(self) -> usize {
        self.channels
    }

    /// The low-frequency effects channel of 5.1 and 7.1. It goes to a subwoofer, so nothing that
    /// shapes the sound for speakers may touch it.
    fn low_frequency(self) -> Option<usize> {
        matches!(self.channels, 6 | 8).then_some(3)
    }

    #[inline]
    pub fn full_range(self) -> impl Iterator<Item = usize> {
        let lfe = self.low_frequency().unwrap_or(usize::MAX);
        (0..self.channels).filter(move |ch| *ch != lfe)
    }

    /// Makes the summed power of a stream comparable to the level of one channel in stereo.
    pub fn power_share(self) -> f32 {
        if self.channels == 1 { 1.0 } else { 0.5 }
    }

    /// Share of each channel in the loudness, as in BS.1770. A single channel counts twice, since
    /// it is played from both sides.
    pub fn loudness_weights(self) -> [f32; MAX_CHANNELS] {
        let mut weights = [1.0; MAX_CHANNELS];
        match self.channels {
            1 => weights[0] = 2.0,
            4 => weights[2..4].fill(1.41),
            6 | 8 => {
                weights[3] = 0.0;
                weights[4..8].fill(1.41);
            }
            _ => {}
        }
        weights
    }
}

/// Everything that only happens above 100%.
struct Boost {
    mix: Fade,
    dc_blocker: DcBlocker,
    hpf_1: GlidingBiquad,
    hpf_2: GlidingBiquad,
    virtual_bass: VirtualBass,
    presence: GlidingBiquad,
    air: GlidingBiquad,
    multiband: MultibandCompressor,
    agc: LoudnessAgc,
    rested: bool,
}

impl Boost {
    fn new(sample_rate: f64, layout: Layout) -> Self {
        Self {
            mix: Fade::new(20.0, sample_rate as f32),
            dc_blocker: DcBlocker::new(sample_rate),
            hpf_1: GlidingBiquad::default(),
            hpf_2: GlidingBiquad::default(),
            virtual_bass: VirtualBass::new(sample_rate),
            presence: GlidingBiquad::default(),
            air: GlidingBiquad::default(),
            multiband: MultibandCompressor::new(sample_rate, layout),
            agc: LoudnessAgc::new(sample_rate, layout),
            rested: true,
        }
    }

    fn reset(&mut self) {
        self.dc_blocker.reset();
        self.hpf_1.reset();
        self.hpf_2.reset();
        self.virtual_bass.reset();
        self.presence.reset();
        self.air.reset();
        self.multiband.reset();
        self.agc.reset();
    }

    fn configure(&mut self, sample_rate: f64, preset: Preset, volume_percent: f32) {
        let profile = preset.profile();
        let boost_norm = ((volume_percent - 100.0) / 400.0).clamp(0.0, 1.0);
        let strength = libm::sqrtf(boost_norm); // responsive even at 125% - 200%

        let glide = (sample_rate * 0.02) as u32;

        // High-pass filter (4th-order Butterworth via cascaded 2nd-order stages)
        let high_pass = |q| match profile.hpf_hz {
            hz if hz >= 15.0 => BiquadCoeffs::highpass(sample_rate, hz as f64, q),
            _ => BiquadCoeffs::identity(),
        };
        self.hpf_1.glide_to(high_pass(0.5411961), glide);
        self.hpf_2.glide_to(high_pass(1.3065630), glide);

        // Virtual bass & presence EQ scale smoothly with boost intensity
        self.virtual_bass.set_amount(profile.virtual_bass_amount * strength);
        let presence_db = (profile.presence_db * strength) as f64;
        let air_db = (profile.air_db * strength) as f64;
        self.presence.glide_to(BiquadCoeffs::peaking(sample_rate, 2800.0, 0.85, presence_db), glide);
        self.air.glide_to(BiquadCoeffs::high_shelf(sample_rate, 7500.0, 0.707, air_db), glide);

        self.multiband.set_amount(strength * profile.upward_comp_scale);
        self.agc.configure(
            profile.target_lufs,
            10.0 * profile.agc_scale,
            strength * profile.agc_scale,
        );
    }

    #[inline]
    fn process(&mut self, frame: &mut [f32], layout: Layout) {
        if !self.mix.is_active() {
            if !self.rested {
                self.reset();
                self.rested = true;
            }
            return;
        }
        self.rested = false;

        let mut wet = [0.0_f32; MAX_CHANNELS];
        let wet = &mut wet[..frame.len()];
        wet.copy_from_slice(frame);

        for filter in [&mut self.hpf_1, &mut self.hpf_2, &mut self.presence, &mut self.air] {
            filter.advance();
        }
        self.virtual_bass.advance();
        for ch in layout.full_range() {
            let mut x = self.dc_blocker.process(ch, wet[ch]);
            x = self.hpf_2.process(ch, self.hpf_1.process(ch, x));
            x = self.virtual_bass.process(ch, x);
            x = self.presence.process(ch, x);
            wet[ch] = self.air.process(ch, x);
        }
        self.multiband.process(wet);
        self.agc.process(wet);

        let mix = self.mix.next();
        for (dry, wet) in frame.iter_mut().zip(wet) {
            *dry = if mix == 1.0 { *wet } else { *dry + (*wet - *dry) * mix };
        }
    }
}

pub struct BoosterEngine {
    sample_rate: f64,
    layout: Layout,
    params: BoosterParams,
    equalizer: Equalizer,
    night: NightMode,
    boost: Boost,
    gain: OnePoleSmoother,
    limiter: TruePeakLimiter,
    input_meter: KWeightedLufsMeter,
    output_meter: KWeightedLufsMeter,
    peak_meter: PeakMeter,
}

impl BoosterEngine {
    /// Allocates, so not to be called while processing.
    pub fn new(sample_rate: f64, channels: usize) -> Self {
        let sr = if sample_rate.is_finite() {
            sample_rate.clamp(8000.0, 384_000.0)
        } else {
            48_000.0
        };
        let layout = Layout::new(channels);
        let mut engine = Self {
            sample_rate: sr,
            layout,
            params: BoosterParams::default(),
            equalizer: Equalizer::new(sr, layout),
            night: NightMode::new(sr, layout),
            boost: Boost::new(sr, layout),
            gain: OnePoleSmoother::new(1.0, 12.0, sr as f32),
            limiter: TruePeakLimiter::new(sr, layout.channels(), 3.0),
            input_meter: KWeightedLufsMeter::new(sr, layout),
            output_meter: KWeightedLufsMeter::new(sr, layout),
            peak_meter: PeakMeter::new(sr),
        };
        engine.apply_params(BoosterParams::default());
        engine
    }

    pub fn reset(&mut self) {
        self.equalizer.reset();
        self.night.reset();
        self.boost.reset();
        self.limiter.reset();
        self.input_meter.reset();
        self.output_meter.reset();
        self.peak_meter.reset();
    }

    pub fn latency_samples(&self) -> usize {
        self.limiter.latency_samples()
    }

    pub fn params(&self) -> &BoosterParams {
        &self.params
    }

    pub fn apply_params(&mut self, mut params: BoosterParams) {
        let or = |v: f32, instead: f32| if v.is_finite() { v } else { instead };
        params.volume_percent = or(params.volume_percent, 100.0).clamp(0.0, 500.0);
        params.ceiling_dbtp = or(params.ceiling_dbtp, -0.5).clamp(-6.0, -0.05);
        self.params = params;

        let vol = params.volume_percent;
        let boosting = !params.bypass && vol > 100.0;
        let equalizing = !params.bypass
            && (params.preamp_db != 0.0 || params.bands.iter().any(|b| b.kind != Default::default()));
        let night = params.night && !params.bypass;

        // 0%..100%: smooth perceptual attenuation taper; above: 200% -> +6 dB, 500% -> +14 dB
        let normalized = vol * 0.01;
        self.gain.set_target(match vol {
            _ if params.bypass => 1.0,
            v if v <= 0.01 => 0.0,
            v if v <= 100.0 => normalized * normalized,
            _ => normalized,
        });

        if equalizing {
            self.equalizer.set(&params.bands, params.preamp_db);
        } else {
            self.equalizer.set(&[EqBand::default(); EQ_BANDS], 0.0);
        }
        self.night.set(night);
        self.boost.mix.set(boosting);
        if boosting {
            self.boost.configure(self.sample_rate, params.preset, vol);
        }

        // With nothing that could raise the level, the sound has to stay exactly as it is.
        let ceiling = params.ceiling_dbtp.min(params.preset.profile().ceiling_dbtp);
        self.limiter.set_ceiling_dbtp((boosting || equalizing || night).then_some(ceiling));
    }

    /// Processes one sample of every channel in place.
    #[inline]
    pub fn process_frame(&mut self, frame: &mut [f32]) {
        for x in frame.iter_mut() {
            if !x.is_finite() {
                *x = 0.0;
            }
        }
        self.input_meter.push(frame);
        self.equalizer.process(frame);
        // Keep intermediate signal well below sqrt(f32::MAX) so stacked EQ bands cannot overflow
        // `x * x` to Inf in NightMode / MultibandCompressor.
        for x in frame.iter_mut() {
            *x = if x.is_finite() { x.clamp(-1.0e6, 1.0e6) } else { 0.0 };
        }
        self.night.process(frame);
        self.boost.process(frame, self.layout);
        let gain = self.gain.next();
        for x in frame.iter_mut() {
            let y = *x * gain;
            *x = if y.is_finite() { y.clamp(-1.0e6, 1.0e6) } else { 0.0 };
        }
        self.limiter.process(frame);
        self.output_meter.push(frame);
        self.peak_meter.push(frame);
    }

    /// Processes an interleaved buffer in place.
    pub fn process(&mut self, samples: &mut [f32]) {
        for frame in samples.chunks_exact_mut(self.layout.channels()) {
            self.process_frame(frame);
        }
    }

    pub fn meters(&self) -> MeterSnapshot {
        MeterSnapshot {
            input_momentary_lufs: self.input_meter.momentary_lufs(),
            output_momentary_lufs: self.output_meter.momentary_lufs(),
            output_short_term_lufs: self.output_meter.short_term_lufs(),
            output_true_peak_dbtp: self.peak_meter.dbtp(),
            agc_gain_db: self.boost.agc.current_gain_db(),
            limiter_gr_db: self.limiter.gain_reduction_db(),
            volume_percent: self.params.volume_percent,
        }
    }
}

#[cfg(test)]
mod security_tests {
    use super::*;
    use crate::equalizer::EqKind;

    #[test]
    fn stacked_max_eq_and_non_finite_samples_stay_finite_and_bounded() {
        let mut engine = BoosterEngine::new(48_000.0, 2);
        let mut params = BoosterParams {
            volume_percent: 500.0,
            night: true,
            preamp_db: 12.0,
            ceiling_dbtp: -0.05,
            ..BoosterParams::default()
        };
        params.bands.fill(EqBand { kind: EqKind::Bell, freq_hz: 1000.0, gain_db: 30.0, q: 20.0 });
        engine.apply_params(params);

        let mut buf = [0.0_f32; 2048];
        for (i, frame) in buf.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            let s = if i == 10 {
                f32::NAN
            } else if i == 11 {
                f32::INFINITY
            } else {
                0.5 * libm::sinf(2.0 * core::f32::consts::PI * 1000.0 * i as f32 / 48_000.0)
            };
            frame[0] = s;
            frame[1] = -s;
        }
        engine.process(&mut buf);
        for &x in &buf {
            assert!(x.is_finite(), "output sample became non-finite: {x}");
            assert!(x.abs() <= 1.0, "output sample exceeded full scale: {x}");
        }
    }

    #[test]
    fn extreme_sample_rate_is_clamped_without_oom() {
        let engine = BoosterEngine::new(f64::from(u32::MAX), 2);
        assert!(engine.latency_samples() < 10_000);
        let nan_engine = BoosterEngine::new(f64::NAN, 2);
        assert!(nan_engine.latency_samples() < 10_000);
    }
}
