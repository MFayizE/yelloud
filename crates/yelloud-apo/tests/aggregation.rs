//! Drives the APO through its DLL entry point the way `audiodg.exe` does: through COM
//! aggregation. A plain, non-aggregated `CreateInstance` succeeding proves nothing about whether
//! Windows will load the APO.

use yelloud_dsp::presets::Preset;
use yelloud_dsp::BoosterParams;
use yelloud_shm::{OutputId, ShmView, STAGE_PROCESSING};
use yelloud_apo::{DllGetClassObject, YELLOUD_APO_CLSID};
use std::cell::UnsafeCell;
use std::ffi::c_void;
use std::mem::ManuallyDrop;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Once;
use windows::core::{implement, Interface, GUID, HRESULT};
use windows::Win32::Foundation::{BOOL, E_NOINTERFACE, E_NOTIMPL, S_OK};
use windows::Win32::Media::Audio::Apo::*;
use windows::Win32::Media::Audio::{
    PKEY_AudioEndpoint_Disable_SysFx, PKEY_AudioEndpoint_GUID, WAVEFORMATEX,
};
use windows::Win32::Media::Multimedia::KSDATAFORMAT_SUBTYPE_IEEE_FLOAT;
use windows::Win32::System::Com::IClassFactory;
use windows::Win32::UI::Shell::PropertiesSystem::{
    IPropertyStore, IPropertyStore_Impl, PROPERTYKEY,
};
use windows_core::{IUnknown, IUnknown_Vtbl, PROPVARIANT};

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

fn create(factory: &IClassFactory, outer: *mut c_void, iid: &GUID) -> (HRESULT, *mut c_void) {
    let mut out = null_mut();
    let hr = unsafe {
        (factory.vtable().CreateInstance)(factory.as_raw(), outer, iid, &mut out)
    };
    (hr, out)
}

/// Stand-in for the audio engine's controlling object.
#[repr(C)]
struct Outer {
    vtbl: &'static IUnknown_Vtbl,
    refs: AtomicU32,
    inner: UnsafeCell<*mut c_void>,
}

static OUTER_VTBL: IUnknown_Vtbl = IUnknown_Vtbl {
    QueryInterface: outer_qi,
    AddRef: outer_add_ref,
    Release: outer_release,
};

unsafe extern "system" fn outer_qi(
    this: *mut c_void,
    iid: *const GUID,
    out: *mut *mut c_void,
) -> HRESULT {
    if *iid == IUnknown::IID {
        outer_add_ref(this);
        *out = this;
        return S_OK;
    }
    let inner = *(*(this as *const Outer)).inner.get();
    ((**(inner as *const *const IUnknown_Vtbl)).QueryInterface)(inner, iid, out)
}

unsafe extern "system" fn outer_add_ref(this: *mut c_void) -> u32 {
    (*(this as *const Outer)).refs.fetch_add(1, Ordering::SeqCst) + 1
}

unsafe extern "system" fn outer_release(this: *mut c_void) -> u32 {
    (*(this as *const Outer)).refs.fetch_sub(1, Ordering::SeqCst) - 1
}

impl Outer {
    fn new() -> Box<Self> {
        Box::new(Self {
            vtbl: &OUTER_VTBL,
            refs: AtomicU32::new(1),
            inner: UnsafeCell::new(null_mut()),
        })
    }

    fn as_raw(&self) -> *mut c_void {
        self as *const Self as *mut c_void
    }

    fn aggregate(&self, factory: &IClassFactory) {
        let (hr, inner) = create(factory, self.as_raw(), &IUnknown::IID);
        assert_eq!(hr, S_OK, "audiodg cannot load an APO that refuses aggregation");
        unsafe { *self.inner.get() = inner };
    }

    fn query<I: Interface>(&self) -> I {
        let mut out = null_mut();
        unsafe {
            (self.vtbl.QueryInterface)(self.as_raw(), &I::IID, &mut out).ok().unwrap();
            I::from_raw(out)
        }
    }

    fn release_inner(&self) -> u32 {
        unsafe {
            let inner = *self.inner.get();
            ((**(inner as *const *const IUnknown_Vtbl)).Release)(inner)
        }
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

#[implement(IAudioMediaType)]
struct FloatFormat {
    channels: u32,
}

impl IAudioMediaType_Impl for FloatFormat_Impl {
    fn IsCompressedFormat(&self) -> windows_core::Result<BOOL> {
        Ok(false.into())
    }
    fn IsEqual(&self, _other: Option<&IAudioMediaType>) -> windows_core::Result<u32> {
        Ok(0)
    }
    fn GetAudioFormat(&self) -> *mut WAVEFORMATEX {
        null_mut()
    }
    fn GetUncompressedAudioFormat(
        &self,
        out: *mut UNCOMPRESSEDAUDIOFORMAT,
    ) -> windows_core::Result<()> {
        unsafe {
            *out = UNCOMPRESSEDAUDIOFORMAT {
                guidFormatType: KSDATAFORMAT_SUBTYPE_IEEE_FLOAT,
                dwSamplesPerFrame: self.channels,
                dwBytesPerSampleContainer: 4,
                dwValidBitsPerSample: 32,
                fFramesPerSecond: 48_000.0,
                dwChannelMask: 0,
            }
        };
        Ok(())
    }
}

fn descriptor(channels: u32) -> APO_CONNECTION_DESCRIPTOR {
    APO_CONNECTION_DESCRIPTOR {
        u32MaxFrameCount: 480,
        pFormat: ManuallyDrop::new(Some(FloatFormat { channels }.into())),
        ..Default::default()
    }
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

/// Property store with a single value.
#[implement(IPropertyStore)]
struct OneProperty {
    key: PROPERTYKEY,
    value: PROPVARIANT,
}

const TEST_OUTPUT: &str = "{0B0B0B0B-1111-2222-3333-444444444444}";

impl IPropertyStore_Impl for OneProperty_Impl {
    fn GetCount(&self) -> windows_core::Result<u32> {
        Ok(1)
    }
    fn GetAt(&self, _index: u32, _key: *mut PROPERTYKEY) -> windows_core::Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn GetValue(&self, key: *const PROPERTYKEY) -> windows_core::Result<PROPVARIANT> {
        let key = unsafe { &*key };
        assert_eq!((key.fmtid, key.pid), (self.key.fmtid, self.key.pid));
        Ok(self.value.clone())
    }
    fn SetValue(&self, _k: *const PROPERTYKEY, _v: *const PROPVARIANT) -> windows_core::Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn Commit(&self) -> windows_core::Result<()> {
        Ok(())
    }
}

/// Initializes the APO the way Windows does, for [`TEST_OUTPUT`]. `switched_off`: the user turned
/// audio enhancements off for this device.
fn initialize(outer: &Outer, switched_off: bool) {
    let endpoint = OneProperty {
        key: PKEY_AudioEndpoint_GUID,
        value: PROPVARIANT::from(TEST_OUTPUT),
    };
    let effects = OneProperty {
        key: PKEY_AudioEndpoint_Disable_SysFx,
        value: PROPVARIANT::from(switched_off as u32),
    };
    let init = APOInitSystemEffects2 {
        APOInit: APOInitBaseStruct {
            cbSize: std::mem::size_of::<APOInitSystemEffects2>() as u32,
            clsid: YELLOUD_APO_CLSID,
        },
        pAPOEndpointProperties: ManuallyDrop::new(Some(endpoint.into())),
        pAPOSystemEffectsProperties: ManuallyDrop::new(Some(effects.into())),
        ..Default::default()
    };
    let bytes = unsafe {
        std::slice::from_raw_parts(&init as *const _ as *const u8, std::mem::size_of_val(&init))
    };
    unsafe { outer.query::<IAudioProcessingObject>().Initialize(bytes).unwrap() };
    drop(ManuallyDrop::into_inner(init.pAPOEndpointProperties));
    drop(ManuallyDrop::into_inner(init.pAPOSystemEffectsProperties));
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
    initialize(&outer, false);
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
    initialize(&switched_off, true);
    let beats = output.heartbeat.load(Ordering::Relaxed);
    set(0.0);
    assert!(measured_gain_db(&switched_off).abs() < 0.01, "the Windows switch must be obeyed");
    assert_eq!(output.heartbeat.load(Ordering::Relaxed), beats, "and not count as boosting");
}
