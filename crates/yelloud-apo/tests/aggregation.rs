//! Drives the APO through its DLL entry point the way `audiodg.exe` does: through COM
//! aggregation. A plain, non-aggregated `CreateInstance` succeeding proves nothing about whether
//! Windows will load the APO.

mod common;

use common::{create, descriptor, initialize_for, FloatFormat, Outer};
use std::ptr::null_mut;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Once;
use windows::core::Interface;
use windows::Win32::Foundation::{E_NOINTERFACE, S_OK};
use windows::Win32::Media::Audio::Apo::*;
use windows::Win32::System::Com::IClassFactory;
use windows_core::IUnknown;
use yelloud_apo::{DllGetClassObject, YELLOUD_APO_CLSID};
use yelloud_dsp::presets::Preset;
use yelloud_dsp::BoosterParams;
use yelloud_shm::{OutputId, ShmView, STAGE_PROCESSING};

const TEST_OUTPUT: &str = "{0B0B0B0B-1111-2222-3333-444444444444}";

fn class_factory() -> IClassFactory {
    static STATE_FILE: Once = Once::new();
    STATE_FILE.call_once(|| {
        let name = format!("yelloud-test-{}.shm", std::process::id());
        std::env::set_var("YELLOUD_STATE_FILE", std::env::temp_dir().join(name));
    });
    unsafe {
        let mut out = null_mut();
        DllGetClassObject(&YELLOUD_APO_CLSID, &IClassFactory::IID, &mut out).ok().unwrap();
        IClassFactory::from_raw(out)
    }
}

#[test]
fn aggregated_apo_follows_com_identity_rules() {
    let factory = class_factory();
    let outer = Outer::new();

    let (hr, ptr) = create(&factory, outer.as_raw(), &IAudioProcessingObject::IID);
    assert_eq!(hr, E_NOINTERFACE, "only IUnknown may be requested while aggregating");
    assert!(ptr.is_null());

    outer.aggregate(&factory);
    assert_eq!(outer.refs.load(Ordering::SeqCst), 1, "inner must not hold its aggregator");

    let apo: IAudioProcessingObject = outer.query();
    assert_eq!(outer.refs.load(Ordering::SeqCst), 2, "interfaces count on the aggregator");
    let config: IAudioProcessingObjectConfiguration = apo.cast().unwrap();
    let rt: IAudioProcessingObjectRT = config.cast().unwrap();
    let fx: IAudioSystemEffects = rt.cast().unwrap();
    let fx2: IAudioSystemEffects2 = fx.cast().unwrap();
    let identity: IUnknown = fx2.cast().unwrap();
    assert_eq!(identity.as_raw(), outer.as_raw(), "every interface must lead to the aggregator");
    assert_eq!(unsafe { rt.CalcInputFrames(480) }, 480);

    drop((apo, config, rt, fx, fx2, identity));
    assert_eq!(outer.refs.load(Ordering::SeqCst), 1);
    assert_eq!(outer.release_inner(), 0, "inner must be destroyed by its last release");
}

#[test]
fn plain_creation_still_works() {
    let (hr, ptr) = create(&class_factory(), null_mut(), &IAudioProcessingObject::IID);
    assert_eq!(hr, S_OK);
    let apo = unsafe { IAudioProcessingObject::from_raw(ptr) };
    let rt: IAudioProcessingObjectRT = apo.cast().unwrap();
    assert_eq!(rt.cast::<IUnknown>().unwrap(), apo.cast::<IUnknown>().unwrap());
}

#[test]
fn mismatched_channel_counts_are_refused() {
    let outer = Outer::new();
    outer.aggregate(&class_factory());
    let apo: IAudioProcessingObject = outer.query();
    let stereo: IAudioMediaType = FloatFormat { channels: 2 }.into();
    let surround: IAudioMediaType = FloatFormat { channels: 8 }.into();
    unsafe {
        assert!(apo.IsInputFormatSupported(&stereo, &stereo).is_ok());
        assert!(apo.IsInputFormatSupported(&stereo, &surround).is_err());

        apo.Initialize(&[]).unwrap();
        let config: IAudioProcessingObjectConfiguration = outer.query();
        let (wide, narrow) = (descriptor(8), descriptor(2));
        assert!(config.LockForProcess(&[&wide], &[&narrow]).is_err());
    }
}

/// Plays `blocks` of 480 frames, filled by `sample(frame number)`, and returns the output of the
/// left channel. `None` stands for a buffer marked as silent.
fn play(outer: &Outer, blocks: usize, sample: impl Fn(usize) -> Option<f32>) -> Vec<f32> {
    let config: IAudioProcessingObjectConfiguration = outer.query();
    let rt: IAudioProcessingObjectRT = outer.query();
    let (input, output) = (descriptor(2), descriptor(2));
    let mut played = Vec::new();
    unsafe {
        config.LockForProcess(&[&input], &[&output]).unwrap();
        for block in 0..blocks {
            let silent = sample(block * 480).is_none();
            // A silent buffer may hold anything.
            let mut buf: Vec<f32> = (0..480)
                .flat_map(|i| [sample(block * 480 + i).unwrap_or(0.7); 2])
                .collect();
            let mut prop = APO_CONNECTION_PROPERTY {
                pBuffer: buf.as_mut_ptr() as usize,
                u32ValidFrameCount: 480,
                u32BufferFlags: if silent { BUFFER_SILENT } else { BUFFER_VALID },
                ..Default::default()
            };
            let in_ptr: *const APO_CONNECTION_PROPERTY = &prop;
            let mut out_ptr: *mut APO_CONNECTION_PROPERTY = &mut prop;
            (rt.vtable().APOProcess)(rt.as_raw(), 1, &in_ptr, 1, &mut out_ptr);
            let heard = (*out_ptr).u32BufferFlags == BUFFER_VALID;
            played.extend(buf.iter().step_by(2).map(|v| if heard { *v } else { 0.0 }));
        }
        config.UnlockForProcess().unwrap();
    }
    played
}

fn tone(i: usize) -> Option<f32> {
    Some(0.1 * (std::f64::consts::TAU * 1000.0 * i as f64 / 48_000.0).sin() as f32)
}

/// RMS gain, in dB, that the APO applies to a -20 dBFS 1 kHz stereo tone.
fn measured_gain_db(outer: &Outer) -> f32 {
    let out = play(outer, 200, tone);
    // Skip the first second while gain smoothing and loudness levelling settle.
    let power = |v: &[f32]| v.iter().map(|x| (*x as f64).powi(2)).sum::<f64>() / v.len() as f64;
    (10.0 * (power(&out[48_000..]).max(1e-20) / 0.005).log10()) as f32
}

/// One test, because all of this goes through the one state file.
#[test]
fn settings_reach_the_audio() {
    let factory = class_factory();
    let view = ShmView::open(true).expect("state file");
    let state = view.state();

    let outer = Outer::new();
    outer.aggregate(&factory);
    initialize_for(&outer, TEST_OUTPUT, false);
    let output = state
        .output(OutputId::parse(TEST_OUTPUT).unwrap())
        .expect("the APO must report under the device it was created for");
    let beats = output.heartbeat.load(Ordering::Relaxed);
    let set = |volume_percent: f32| {
        output.settings.store(&BoosterParams {
            volume_percent,
            preset: Preset::LaptopSpeakers,
            ..Default::default()
        });
    };
    let gain_at = |percent: f32| {
        set(percent);
        let db = measured_gain_db(&outer);
        println!("{percent:>5}% -> {db:+.1} dB");
        db
    };

    state.app_is_here(true);
    assert!(gain_at(0.0) < -90.0);
    assert!((gain_at(50.0) + 12.0).abs() < 0.2);
    assert!(gain_at(100.0).abs() < 0.01);
    let at_200 = gain_at(200.0);
    assert!(at_200 > 6.0);
    assert!(gain_at(500.0) > at_200);
    assert_eq!(output.stage.load(Ordering::Relaxed), STAGE_PROCESSING);
    assert_eq!(output.heartbeat.load(Ordering::Relaxed), beats + 5 * 200);

    // Another device's settings are none of our business.
    let other = OutputId::parse("{0C0C0C0C-1111-2222-3333-444444444444}").unwrap();
    set(50.0);
    let loud = BoosterParams { volume_percent: 500.0, ..Default::default() };
    state.claim_output(other).unwrap().settings.store(&loud);
    assert!((measured_gain_db(&outer) + 12.0).abs() < 0.2);

    // Settings take effect while sound plays.
    set(100.0);
    let out = play(&outer, 100, |i| {
        if i == 24_000 {
            set(50.0);
        }
        Some(0.4)
    });
    assert!((out[20_000] - 0.4).abs() < 1e-6 && (out[47_000] - 0.1).abs() < 1e-3);

    // Silence: the rest of the sound is played, then nothing, whatever the buffers hold.
    set(200.0);
    let out = play(&outer, 700, |i| if i < 4800 { tone(i) } else { None });
    assert!(out[4800..4900].iter().any(|v| v.abs() > 0.05), "the limiter still held sound back");
    assert!(out[9600..].iter().all(|v| v.abs() < 1e-3), "undefined data was played");
    let meter = |bits: &AtomicU32| f32::from_bits(bits.load(Ordering::Relaxed));
    assert!(meter(&output.output_lufs_bits) <= -70.0, "the meters must not freeze");
    assert!(meter(&output.true_peak_dbtp_bits) < -90.0);

    state.app_is_here(false);
    assert!(gain_at(0.0).abs() < 0.01, "without the app, sound passes through untouched");
    state.app_is_here(true);

    let switched_off = Outer::new();
    switched_off.aggregate(&factory);
    initialize_for(&switched_off, TEST_OUTPUT, true);
    let beats = output.heartbeat.load(Ordering::Relaxed);
    set(0.0);
    assert!(measured_gain_db(&switched_off).abs() < 0.01, "the Windows switch must be obeyed");
    assert_eq!(output.heartbeat.load(Ordering::Relaxed), beats, "and not count as boosting");
}

#[test]
fn com_security_boundary_checks() {
    use windows::Win32::Foundation::S_FALSE;
    use yelloud_apo::DllCanUnloadNow;

    let factory = class_factory();
    // Live IClassFactory must keep the DLL pinned against CoFreeUnusedLibraries.
    assert_eq!(DllCanUnloadNow(), S_FALSE);

    // Unmatched LockServer(FALSE) must not underflow server lock count.
    unsafe {
        factory.LockServer(false).unwrap();
        assert_eq!(DllCanUnloadNow(), S_FALSE);
        factory.LockServer(true).unwrap();
        assert_eq!(DllCanUnloadNow(), S_FALSE);
        factory.LockServer(false).unwrap();
    }

    // Null inner descriptor pointers must be rejected cleanly without dereferencing.
    let outer = Outer::new();
    outer.aggregate(&factory);
    let apo: IAudioProcessingObject = outer.query();
    let config: IAudioProcessingObjectConfiguration = outer.query();
    unsafe {
        apo.Initialize(&[]).unwrap();
        let null_desc: *const windows::Win32::Media::Audio::Apo::APO_CONNECTION_DESCRIPTOR =
            std::ptr::null();
        assert!(config.LockForProcess(&[null_desc], &[null_desc]).is_err());
    }
}
