use osb_dsp::math::db_to_linear;
use osb_dsp::presets::Preset;
use osb_dsp::{BoosterEngine, BoosterParams};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::f32::consts::PI;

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

#[test]
fn zero_allocations_during_audio_processing() {
    let mut engine = BoosterEngine::new(48_000.0);
    engine.apply_params(BoosterParams {
        volume_percent: 400.0,
        preset: Preset::LaptopSpeakers,
        bypass: false,
        ceiling_dbtp: -0.5,
    });

    let mut buffer = vec![0.1_f32; 480 * 2];

    ALLOC_COUNT.with(|c| c.set(0));
    COUNT_ALLOCS.with(|e| e.set(true));

    for _ in 0..100 {
        engine.process_interleaved_stereo(&mut buffer);
    }

    COUNT_ALLOCS.with(|e| e.set(false));
    let allocs = ALLOC_COUNT.with(|c| c.get());
    assert_eq!(allocs, 0, "Expected 0 allocations in audio path, found {}", allocs);
}

#[test]
fn monotonic_volume_range_from_0_to_500_percent() {
    let sr = 48_000.0;
    let test_levels = [0.0, 25.0, 50.0, 100.0, 200.0, 350.0, 500.0];
    let mut prev_rms = -1.0_f64;

    for &vol in &test_levels {
        let mut engine = BoosterEngine::new(sr);
        engine.apply_params(BoosterParams {
            volume_percent: vol,
            preset: Preset::CleanBoost,
            bypass: false,
            ceiling_dbtp: -0.5,
        });

        let amp = db_to_linear(-34.0);
        let mut sum_sq = 0.0_f64;
        let total = 48_000;
        let measure_start = 24_000;

        for i in 0..total {
            let t = i as f32 / sr as f32;
            let s = amp * (2.0 * PI * 1000.0 * t).sin();
            let (ol, _) = engine.process_frame(s, s);
            if i >= measure_start {
                sum_sq += (ol as f64) * (ol as f64);
            }
        }
        let rms = (sum_sq / ((total - measure_start) as f64)).sqrt();
        assert!(
            rms > prev_rms,
            "Volume {:.0}% did not increase RMS monotonically: {} <= {}",
            vol,
            rms,
            prev_rms
        );
        prev_rms = rms;
    }
}

#[test]
fn silence_noise_gate_prevents_hiss_amplification() {
    let sr = 48_000.0;
    let mut engine = BoosterEngine::new(sr);
    engine.apply_params(BoosterParams {
        volume_percent: 500.0,
        preset: Preset::MovieNight,
        bypass: false,
        ceiling_dbtp: -0.5,
    });

    // -65 dBFS quiet background noise floor
    let amp = db_to_linear(-65.0);
    let mut out_sq = 0.0_f64;
    for i in 0..48_000 {
        let t = i as f32 / sr as f32;
        let s = amp * (2.0 * PI * 800.0 * t).sin();
        let (ol, _) = engine.process_frame(s, s);
        if i >= 24_000 {
            out_sq += (ol as f64) * (ol as f64);
        }
    }
    let out_rms_db = 10.0 * (out_sq / 24_000.0).max(1e-12).log10();
    // Static gain at 500% is +14 dB (-65 + 14 = -51 dBFS); upward comp/AGC must NOT add another +20 dB on noise
    assert!(
        out_rms_db < -45.0,
        "Noise floor boosted too aggressively: {:.2} dBFS",
        out_rms_db
    );
}
