//! Drives the APO through its DLL entry point the way `audiodg.exe` does: through COM
//! aggregation. A plain, non-aggregated `CreateInstance` succeeding proves nothing about whether
//! Windows will load the APO.

use osb_shm::ShmView;
use osb_win_apo::{DllGetClassObject, OSB_APO_CLSID};
use std::cell::UnsafeCell;
use std::ffi::c_void;
use std::mem::ManuallyDrop;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicU32, Ordering};
use windows::core::{implement, Interface, GUID, HRESULT};
use windows::Win32::Foundation::{BOOL, E_NOINTERFACE, S_OK};
use windows::Win32::Media::Audio::Apo::*;
use windows::Win32::Media::Audio::WAVEFORMATEX;
use windows::Win32::Media::Multimedia::KSDATAFORMAT_SUBTYPE_IEEE_FLOAT;
use windows::Win32::System::Com::IClassFactory;
use windows_core::{IUnknown, IUnknown_Vtbl};

fn class_factory() -> IClassFactory {
    unsafe {
        let mut out = null_mut();
        DllGetClassObject(&OSB_APO_CLSID, &IClassFactory::IID, &mut out).ok().unwrap();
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

/// RMS gain, in dB, that the APO applies to a -20 dBFS 1 kHz stereo tone.
fn measured_gain_db(outer: &Outer) -> f32 {
    let config: IAudioProcessingObjectConfiguration = outer.query();
    let rt: IAudioProcessingObjectRT = outer.query();
    let (input, output) = (descriptor(2), descriptor(2));
    let (mut in_sq, mut out_sq) = (0.0_f64, 0.0_f64);
    unsafe {
        config.LockForProcess(&[&input], &[&output]).unwrap();
        for block in 0..200 {
            let mut buf: Vec<f32> = (0..480)
                .flat_map(|i| {
                    let t = (block * 480 + i) as f32 / 48_000.0;
                    let v = 0.1 * (std::f32::consts::TAU * 1000.0 * t).sin();
                    [v, v]
                })
                .collect();
            // Skip the first second while gain smoothing and loudness levelling settle.
            let measure = block >= 100;
            if measure {
                in_sq += buf.iter().map(|v| (*v as f64).powi(2)).sum::<f64>();
            }
            let mut prop = APO_CONNECTION_PROPERTY {
                pBuffer: buf.as_mut_ptr() as usize,
                u32ValidFrameCount: 480,
                u32BufferFlags: BUFFER_VALID,
                ..Default::default()
            };
            let in_ptr: *const APO_CONNECTION_PROPERTY = &prop;
            let mut out_ptr: *mut APO_CONNECTION_PROPERTY = &mut prop;
            (rt.vtable().APOProcess)(rt.as_raw(), 1, &in_ptr, 1, &mut out_ptr);
            if measure {
                out_sq += buf.iter().map(|v| (*v as f64).powi(2)).sum::<f64>();
            }
        }
        config.UnlockForProcess().unwrap();
    }
    (10.0 * (out_sq.max(1e-20) / in_sq).log10()) as f32
}

/// The APO reads its settings from the real `state.shm`, so this overwrites the live ones while it
/// runs (and puts them back). Run with `--ignored`.
#[test]
#[ignore = "temporarily changes the live booster settings"]
fn volume_reaches_the_audio() {
    struct Restore(ShmView, [u8; 4096]);
    impl Restore {
        fn bytes(view: &ShmView) -> *mut u8 {
            view.state() as *const _ as *mut u8
        }
    }
    impl Drop for Restore {
        fn drop(&mut self) {
            let len = std::mem::size_of_val(self.0.state());
            unsafe { std::ptr::copy_nonoverlapping(self.1.as_ptr(), Self::bytes(&self.0), len) };
        }
    }
    let view = ShmView::open(false).expect("state.shm (install the APO first)");
    let mut saved = [0_u8; 4096];
    let len = std::mem::size_of_val(view.state());
    unsafe { std::ptr::copy_nonoverlapping(Restore::bytes(&view), saved.as_mut_ptr(), len) };
    let live = Restore(view, saved);
    let state = live.0.state();

    let outer = Outer::new();
    outer.aggregate(&class_factory());
    unsafe { outer.query::<IAudioProcessingObject>().Initialize(&[]).unwrap() };

    state.set_bypass(false);
    state.set_preset_id(1);
    let gain_at = |percent: f32| {
        state.set_volume_percent(percent);
        let db = measured_gain_db(&outer);
        println!("{percent:>5}% -> {db:+.1} dB");
        db
    };
    assert!(gain_at(0.0) < -90.0);
    assert!((gain_at(50.0) + 12.0).abs() < 0.2);
    assert!(gain_at(100.0).abs() < 0.1);
    let at_200 = gain_at(200.0);
    assert!(at_200 > 6.0);
    assert!(gain_at(500.0) > at_200);

    state.set_bypass(true);
    assert!(gain_at(0.0).abs() < 0.1, "bypass must pass audio through untouched");
}
