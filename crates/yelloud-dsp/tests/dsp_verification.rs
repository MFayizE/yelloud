//! Measures the engine from the outside, with tones.

use yelloud_dsp::equalizer::{response_db, EqBand, EqKind};
use yelloud_dsp::math::db_to_linear;
use yelloud_dsp::presets::Preset;
use yelloud_dsp::{BoosterEngine, BoosterParams};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::f64::consts::TAU;

const SR: usize = 48_000;

struct CountingAllocator;

thread_local! {
    static COUNT_ALLOCS: Cell<bool> = const { Cell::new(false) };
    static ALLOC_COUNT: Cell<usize> = const { Cell::new(0) };
}

unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        COUNT_ALLOCS.with(|enabled| {
            if enabled.get() {
                ALLOC_COUNT.with(|c| c.set(c.get() + 1));
            }
        });
        System.alloc(layout)
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        System.dealloc(ptr, layout);
    }
}

#[global_allocator]
static GLOBAL: CountingAllocator = CountingAllocator;

fn params(volume_percent: f32, preset: Preset) -> BoosterParams {
    BoosterParams { volume_percent, preset, ..Default::default() }
}

/// Every switch on at once.
fn everything() -> BoosterParams {
    let mut p = params(400.0, Preset::LaptopSpeakers);
    p.night = true;
    p.preamp_db = -4.0;
    for (i, band) in p.bands.iter_mut().enumerate() {
        *band = bell(40.0 * 1.35_f32.powi(i as i32), if i % 2 == 0 { 4.0 } else { -4.0 }, 1.4);
    }
    p
}

fn bell(freq_hz: f32, gain_db: f32, q: f32) -> EqBand {
    EqBand { kind: EqKind::Bell, freq_hz, gain_db, q }
}

fn tone(freq: f64, level_db: f32, i: usize) -> f32 {
    db_to_linear(level_db) * (TAU * freq * i as f64 / SR as f64).sin() as f32
}

/// Level of `freq` in each channel, in dB relative to a sine with peak 1, over the last half of
/// `seconds`. `input` gives each channel's sample.
fn levels(
    engine: &mut BoosterEngine,
    channels: usize,
    seconds: f64,
    freq: f64,
    input: impl Fn(usize, usize) -> f32,
) -> Vec<f64> {
    let frames = (SR as f64 * seconds) as usize;
    // A whole number of periods, so other frequencies do not leak in.
    let measured = ((frames / 2) as f64 * freq / SR as f64).floor() * SR as f64 / freq;
    let start = frames - measured.round() as usize;
    let mut sums = vec![(0.0, 0.0); channels];
    for i in 0..frames {
        let mut frame: Vec<f32> = (0..channels).map(|ch| input(ch, i)).collect();
        engine.process_frame(&mut frame);
        if i >= start {
            let (s, c) = (TAU * freq * i as f64 / SR as f64).sin_cos();
            for (sum, x) in sums.iter_mut().zip(&frame) {
                sum.0 += *x as f64 * s;
                sum.1 += *x as f64 * c;
            }
        }
    }
    let n = (frames - start) as f64;
    sums.iter().map(|(a, b)| 20.0 * (2.0 * a.hypot(*b) / n).max(1e-9).log10()).collect()
}

fn gain_db(p: BoosterParams, freq: f64, level_db: f32) -> f64 {
    let mut engine = BoosterEngine::new(SR as f64, 2);
    engine.apply_params(p);
    levels(&mut engine, 2, 3.0, freq, |_, i| tone(freq, level_db, i))[0] - level_db as f64
}

#[test]
fn zero_allocations_during_audio_processing() {
    let mut engine = BoosterEngine::new(SR as f64, 2);
    let mut buffer = vec![0.1_f32; 480 * 2];

    ALLOC_COUNT.with(|c| c.set(0));
    COUNT_ALLOCS.with(|e| e.set(true));
    engine.apply_params(everything());
    for _ in 0..100 {
        engine.process(&mut buffer);
    }
    COUNT_ALLOCS.with(|e| e.set(false));
    assert_eq!(ALLOC_COUNT.with(|c| c.get()), 0);
}

#[test]
fn mute_produces_silence() {
    assert!(gain_db(params(0.0, Preset::CleanBoost), 1000.0, -6.0) < -120.0);
}

/// Bit for bit, apart from the constant delay, even at full scale.
#[test]
fn unity_and_bypass_change_nothing() {
    let mut off = everything();
    off.bypass = true;
    for p in [params(100.0, Preset::LaptopSpeakers), off] {
        let mut engine = BoosterEngine::new(SR as f64, 2);
        engine.apply_params(p);
        let delay = engine.latency_samples();
        let input: Vec<f32> = (0..9600).map(|i| tone(997.0, 0.0, i)).collect();
        for (i, x) in input.iter().enumerate() {
            let mut frame = [*x, -*x];
            engine.process_frame(&mut frame);
            if i >= delay {
                assert_eq!(frame, [input[i - delay], -input[i - delay]], "frame {i}");
            }
        }
    }
}

#[test]
fn switching_everything_off_leads_back_to_the_untouched_sound() {
    let mut engine = BoosterEngine::new(SR as f64, 2);
    engine.apply_params(everything());
    let delay = engine.latency_samples();
    let at = |i: usize| tone(997.0, -3.0, i);
    for i in 0..SR * 6 {
        if i == SR {
            engine.apply_params(params(100.0, Preset::CleanBoost));
        }
        let mut frame = [at(i); 2];
        engine.process_frame(&mut frame);
        if i > SR * 5 {
            assert_eq!(frame[0], at(i - delay), "frame {i}");
        }
    }
}

#[test]
fn volume_rises_all_the_way_from_0_to_500_percent() {
    let gains: Vec<f64> = [0.0, 25.0, 50.0, 100.0, 200.0, 350.0, 500.0]
        .map(|v| gain_db(params(v, Preset::CleanBoost), 1000.0, -34.0))
        .to_vec();
    assert!(gains.windows(2).all(|w| w[1] > w[0] + 1.0), "{gains:?}");
    assert!((gains[2] + 12.04).abs() < 0.05, "{gains:?}");
    assert!(gains[3].abs() < 0.01, "{gains:?}");
}

#[test]
fn nothing_exceeds_the_ceiling() {
    let ceiling = db_to_linear(-0.5) + 1e-4;
    for channels in [1, 2, 6, 8] {
        for p in [params(500.0, Preset::LaptopSpeakers), everything()] {
            let mut engine = BoosterEngine::new(SR as f64, channels);
            engine.apply_params(p);
            for i in 0..SR {
                let x = tone(440.0, -1.0, i) + tone(60.0, -8.0, i);
                let mut frame = vec![x; channels];
                engine.process_frame(&mut frame);
                assert!(frame.iter().all(|v| v.abs() <= ceiling), "{channels} channels: {frame:?}");
            }
        }
    }
}

#[test]
fn quiet_sound_gets_a_lot_louder() {
    assert!(gain_db(params(350.0, Preset::CleanBoost), 1000.0, -30.0) > 10.0);
}

#[test]
fn hiss_is_not_lifted_beyond_the_plain_boost() {
    let gain = gain_db(params(500.0, Preset::MovieNight), 800.0, -65.0);
    // 500% alone is +14 dB. The compressor and leveler must not add to that on noise.
    assert!(gain < 19.0, "{gain:.1} dB");
}

#[test]
fn equalizer_matches_its_curve() {
    let mut p = params(100.0, Preset::CleanBoost);
    p.preamp_db = -6.0;
    p.bands[0] = EqBand { kind: EqKind::LowShelf, freq_hz: 105.0, gain_db: 5.5, q: 0.7 };
    p.bands[4] = bell(1000.0, -4.2, 1.1);
    p.bands[12] = bell(3150.0, 3.0, 2.5);
    p.bands[19] = EqBand { kind: EqKind::HighShelf, freq_hz: 10_000.0, gain_db: -3.5, q: 0.7 };
    for freq in [30.0, 105.0, 400.0, 1000.0, 3150.0, 8000.0, 15_000.0] {
        let expected = response_db(&p.bands, SR as f64, freq) - 6.0;
        let measured = gain_db(p, freq, -30.0);
        assert!((measured - expected).abs() < 0.1, "{freq} Hz: {measured:.2}, not {expected:.2}");
    }
}

#[test]
fn night_mode_brings_loud_and_quiet_closer_together() {
    let mut p = params(100.0, Preset::CleanBoost);
    p.night = true;
    let at = |level: f32| level as f64 + gain_db(p, 1000.0, level);
    // A sine's average level is 3 dB below its peak.
    assert!((at(-24.0) + 24.0).abs() < 0.5, "speech moved to {:.1}", at(-24.0));
    let (loud, quiet) = (at(-3.0), at(-45.0));
    assert!(loud - quiet < 22.0, "42 dB apart became {:.1}", loud - quiet);
    assert!(at(-75.0) < -74.0, "noise lifted to {:.1}", at(-75.0));
    let bass = gain_db(p, 40.0, -24.0) - gain_db(p, 1000.0, -24.0);
    assert!(bass < -2.0, "bass against speech {bass:.1} dB");
}

/// Level of everything that is neither the tone nor slow enough to be a gain change.
fn loudest_click(changes: &[BoosterParams]) -> f64 {
    let mut engine = BoosterEngine::new(SR as f64, 2);
    engine.apply_params(changes[0]);
    let each = SR / 2;
    // A second difference at a low frequency leaves next to nothing of the tone itself.
    let (mut a, mut b, mut worst) = (0.0_f64, 0.0_f64, 0.0_f64);
    for i in 0..each * changes.len() {
        if i % each == 0 {
            engine.apply_params(changes[i / each]);
        }
        let mut frame = [tone(200.0, -20.0, i); 2];
        engine.process_frame(&mut frame);
        let x = frame[0] as f64;
        if i > each / 2 {
            worst = worst.max((x - 2.0 * b + a).abs());
        }
        (a, b) = (b, x);
    }
    worst
}

#[test]
fn changing_settings_does_not_click() {
    let base = params(100.0, Preset::LaptopSpeakers);
    let with = |f: fn(&mut BoosterParams)| {
        let mut p = base;
        f(&mut p);
        p
    };
    let eq = with(|p| {
        p.bands[3] = bell(200.0, 9.0, 1.0);
        p.preamp_db = -6.0;
    });
    let boosted = with(|p| p.volume_percent = 220.0);
    let bypassed = with(|p| {
        p.volume_percent = 220.0;
        p.bypass = true;
    });
    for (name, change) in [
        ("equalizer", [base, eq, base]),
        ("night mode", [base, with(|p| p.night = true), base]),
        ("crossing 100%", [base, with(|p| p.volume_percent = 103.0), base]),
        ("bypass", [boosted, bypassed, boosted]),
        ("preset", [boosted, with(|p| { p.volume_percent = 220.0; p.preset = Preset::CleanBoost }), boosted]),
    ] {
        let click = loudest_click(&change);
        // The loudest of these tones alone reaches 0.0004. A jump by half its height, 0.2.
        assert!(click < 0.004, "{name}: {click:.5}");
    }
}

/// The front channels are silent while the centre speaks, as in most films.
#[test]
fn every_surround_channel_stays_clean() {
    for (channels, boosted) in [(6, 250.0), (8, 250.0), (6, 60.0)] {
        let freq = |ch: usize| [500.0, 700.0, 1100.0, 60.0, 1300.0, 1700.0, 1900.0, 2300.0][ch];
        for speaking in [0, 2, 3, channels - 1] {
            let mut engine = BoosterEngine::new(SR as f64, channels);
            engine.apply_params(params(boosted, Preset::CleanBoost));
            let f = freq(speaking);
            let (mut sum, mut tone_s, mut tone_c, mut others) = (0.0, 0.0, 0.0, 0.0_f32);
            // The leveler moves the gain for some seconds, which would count as distortion.
            let n = SR;
            for i in 0..SR * 9 {
                let mut frame = vec![0.0; channels];
                frame[speaking] = tone(f, -26.0, i);
                engine.process_frame(&mut frame);
                if i >= SR * 8 {
                    let x = frame[speaking] as f64;
                    let (s, c) = (TAU * f * i as f64 / SR as f64).sin_cos();
                    sum += x * x;
                    tone_s += x * s;
                    tone_c += x * c;
                }
                frame[speaking] = 0.0;
                others = frame.iter().fold(others, |m, v| m.max(v.abs()));
            }
            let total = sum / n as f64;
            let clean = 2.0 * (tone_s.powi(2) + tone_c.powi(2)) / (n as f64).powi(2);
            let distortion = ((total - clean).max(0.0) / total).sqrt();
            assert!(distortion < 0.01, "channel {speaking} of {channels}: {:.1}%", distortion * 100.0);
            assert_eq!(others, 0.0, "channel {speaking} of {channels} leaks");
            if boosted > 100.0 {
                assert!(total > 2.0 * db_to_linear(-26.0).powi(2) as f64, "not boosted");
            }
        }
    }
}

#[test]
fn surround_channels_keep_their_balance() {
    let mut engine = BoosterEngine::new(SR as f64, 6);
    engine.apply_params(params(250.0, Preset::CleanBoost));
    let level = |ch: usize| -30.0 - 3.0 * ch as f32;
    let out = levels(&mut engine, 6, 3.0, 1000.0, |ch, i| tone(1000.0, level(ch), i));
    let gains: Vec<f64> = (0..6).filter(|ch| *ch != 3).map(|ch| out[ch] - level(ch) as f64).collect();
    assert!(gains.iter().all(|g| (g - gains[0]).abs() < 0.2), "{gains:?}");
}

#[test]
fn the_peak_meter_shows_peaks_and_lets_go_of_them() {
    for volume in [50.0, 100.0, 200.0] {
        let mut engine = BoosterEngine::new(SR as f64, 2);
        engine.apply_params(params(volume, Preset::PureUnity));
        let mut highest = 0.0_f32;
        for i in 0..SR {
            let mut frame = [tone(997.0, -20.0, i); 2];
            engine.process_frame(&mut frame);
            if i > SR / 2 {
                highest = highest.max(frame[0].abs());
                let shown = engine.meters().output_true_peak_dbtp;
                let real = 20.0 * highest.log10();
                assert!(i < SR * 3 / 4 || (shown - real).abs() < 0.3, "{shown} instead of {real}");
            }
        }
        for _ in 0..SR {
            engine.process_frame(&mut [0.0; 2]);
        }
        let shown = engine.meters().output_true_peak_dbtp;
        let before = 20.0 * highest.log10();
        assert!((before - shown - 20.0).abs() < 1.0, "fell from {before} to {shown} in a second");
    }
}
