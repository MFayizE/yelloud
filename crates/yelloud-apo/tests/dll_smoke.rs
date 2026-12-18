//! Loads the actual compiled `yelloud_apo.dll` binary via `LoadLibraryW` + `GetProcAddress`
//! to verify its exported COM entry points (`DllGetClassObject`, `DllCanUnloadNow`), COM
//! aggregation, and live shared-memory audio boosting end-to-end.

use std::cell::UnsafeCell;
use std::ffi::c_void;
use std::mem::ManuallyDrop;
use std::path::PathBuf;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicU32, Ordering};
use windows::core::{implement, Interface, GUID, HRESULT, PCSTR, PCWSTR};
use windows::Win32::Foundation::{BOOL, E_NOTIMPL, FreeLibrary, HMODULE, S_OK};
use windows::Win32::Media::Audio::Apo::*;
use windows::Win32::Media::Audio::{
    PKEY_AudioEndpoint_Disable_SysFx, PKEY_AudioEndpoint_GUID, WAVEFORMATEX,
};
use windows::Win32::Media::Multimedia::KSDATAFORMAT_SUBTYPE_IEEE_FLOAT;
use windows::Win32::System::Com::IClassFactory;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::UI::Shell::PropertiesSystem::{
    IPropertyStore, IPropertyStore_Impl, PROPERTYKEY,
};
use windows_core::{IUnknown, IUnknown_Vtbl, PROPVARIANT};
use yelloud_apo::YELLOUD_APO_CLSID;
use yelloud_dsp::math::db_to_linear;
use yelloud_shm::{OutputId, ShmView};

type DllGetClassObjectFn =
    unsafe extern "system" fn(*const GUID, *const GUID, *mut *mut c_void) -> HRESULT;
type DllCanUnloadNowFn = unsafe extern "system" fn() -> HRESULT;

struct LoadedApoDll {
    module: HMODULE,
    get_class_object: DllGetClassObjectFn,
    can_unload_now: DllCanUnloadNowFn,
}

impl LoadedApoDll {
    fn load(path: &std::path::Path) -> Self {
        let wide: Vec<u16> = path
            .as_os_str()
            .to_string_lossy()
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        unsafe {
            let module = LoadLibraryW(PCWSTR(wide.as_ptr()))
                .unwrap_or_else(|e| panic!("LoadLibraryW failed for {}: {e}", path.display()));
            let get_addr = GetProcAddress(module, PCSTR(c"DllGetClassObject".as_ptr() as *const u8))
                .expect("yelloud_apo.dll must export DllGetClassObject");
            let unload_addr =
                GetProcAddress(module, PCSTR(c"DllCanUnloadNow".as_ptr() as *const u8))
                    .expect("yelloud_apo.dll must export DllCanUnloadNow");
            Self {
                module,
                get_class_object: std::mem::transmute::<
                    unsafe extern "system" fn() -> isize,
                    DllGetClassObjectFn,
                >(get_addr),
                can_unload_now: std::mem::transmute::<
                    unsafe extern "system" fn() -> isize,
                    DllCanUnloadNowFn,
                >(unload_addr),
            }
        }
    }

    fn class_factory(&self) -> IClassFactory {
        unsafe {
            let mut out = null_mut();
            (self.get_class_object)(&YELLOUD_APO_CLSID, &IClassFactory::IID, &mut out)
                .ok()
                .expect("DllGetClassObject failed");
            IClassFactory::from_raw(out)
        }
    }

    fn can_unload_now(&self) -> HRESULT {
        unsafe { (self.can_unload_now)() }
    }
}

impl Drop for LoadedApoDll {
    fn drop(&mut self) {
        unsafe {
            let _ = FreeLibrary(self.module);
        }
    }
}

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

    fn aggregate(&self, factory: &IClassFactory) {
        let mut out = null_mut();
        let hr = unsafe {
            (factory.vtable().CreateInstance)(
                factory.as_raw(),
                self as *const Self as *mut c_void,
                &IUnknown::IID,
                &mut out,
            )
        };
        assert_eq!(hr, S_OK, "compiled DLL refused COM aggregation");
        unsafe { *self.inner.get() = out };
    }

    fn query<I: Interface>(&self) -> I {
        let mut out = null_mut();
        unsafe {
            (self.vtbl.QueryInterface)(self as *const Self as *mut c_void, &I::IID, &mut out)
                .ok()
                .unwrap();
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

#[implement(IAudioMediaType)]
struct FloatStereo;

impl IAudioMediaType_Impl for FloatStereo_Impl {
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
                dwSamplesPerFrame: 2,
                dwBytesPerSampleContainer: 4,
                dwValidBitsPerSample: 32,
                fFramesPerSecond: 48_000.0,
                dwChannelMask: 0,
            };
        }
        Ok(())
    }
}

#[implement(IPropertyStore)]
struct OneProperty {
    key: PROPERTYKEY,
    value: PROPVARIANT,
}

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

fn descriptor() -> APO_CONNECTION_DESCRIPTOR {
    APO_CONNECTION_DESCRIPTOR {
        u32MaxFrameCount: 480,
        pFormat: ManuallyDrop::new(Some(FloatStereo.into())),
        ..Default::default()
    }
}

fn initialize_apo(outer: &Outer, endpoint_guid: &str) {
    let endpoint = OneProperty {
        key: PKEY_AudioEndpoint_GUID,
        value: PROPVARIANT::from(endpoint_guid),
    };
    let effects = OneProperty {
        key: PKEY_AudioEndpoint_Disable_SysFx,
        value: PROPVARIANT::from(0u32),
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

fn resolve_dll_path() -> Option<PathBuf> {
    if let Ok(explicit) = std::env::var("YELLOUD_APO_DLL") {
        let p = PathBuf::from(explicit);
        assert!(p.is_file(), "YELLOUD_APO_DLL does not exist: {}", p.display());
        return Some(p);
    }
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("..");
    [
        root.join("ui/src-tauri/native/yelloud_apo.dll"),
        root.join("target/x86_64-pc-windows-msvc/release/yelloud_apo.dll"),
        root.join("target/release/yelloud_apo.dll"),
    ]
    .into_iter()
    .find(|candidate| candidate.is_file())
}

#[test]
fn compiled_dll_loads_and_aggregates_via_com() {
    let Some(dll_path) = resolve_dll_path() else {
        eprintln!("Skipping compiled DLL smoke test (no staged yelloud_apo.dll found; set YELLOUD_APO_DLL to require)");
        return;
    };

    let dll = LoadedApoDll::load(&dll_path);
    let factory = dll.class_factory();
    let outer = Outer::new();
    outer.aggregate(&factory);

    let apo: IAudioProcessingObject = outer.query();
    let _config: IAudioProcessingObjectConfiguration = apo.cast().unwrap();
    let rt: IAudioProcessingObjectRT = apo.cast().unwrap();
    let _fx: IAudioSystemEffects = apo.cast().unwrap();
    let _fx2: IAudioSystemEffects2 = apo.cast().unwrap();
    assert_eq!(unsafe { rt.CalcInputFrames(480) }, 480);

    drop((apo, _config, rt, _fx, _fx2, factory));
    assert_eq!(outer.release_inner(), 0);
    assert_eq!(dll.can_unload_now(), S_OK);
}

/// Invoked by Tier 2B Playwright E2E while `yelloud.exe` (`--features e2e-harness`) is running
/// with `YELLOUD_E2E_DEVICE` and `YELLOUD_STATE_FILE` set.
#[test]
#[ignore]
fn verify_live_shm_audio_boost() {
    let dll_path = resolve_dll_path().expect("YELLOUD_APO_DLL must be set");
    let device_guid = std::env::var("YELLOUD_E2E_DEVICE")
        .expect("YELLOUD_E2E_DEVICE must be set");
    let output_id = OutputId::parse(&device_guid).expect("valid device GUID");

    let shm = ShmView::open(false).expect("live state.shm must exist");
    assert!(shm.state().is_valid(), "live state.shm must have valid header");
    assert!(shm.state().is_boosting(), "live Yelloud app must report boosting active");
    let output = shm
        .state()
        .output(output_id)
        .expect("live Yelloud app must claim the E2E output block");
    let params = output
        .settings
        .load()
        .expect("live Yelloud app must write settings to SHM");
    assert!(
        (params.volume_percent - 250.0).abs() < 1.0,
        "expected UI-set volume 250%, got {}",
        params.volume_percent
    );

    let dll = LoadedApoDll::load(&dll_path);
    let factory = dll.class_factory();
    let outer = Outer::new();
    outer.aggregate(&factory);
    initialize_apo(&outer, &device_guid);

    let config: IAudioProcessingObjectConfiguration = outer.query();
    let rt: IAudioProcessingObjectRT = outer.query();
    let (input, out_desc) = (descriptor(), descriptor());

    let mut played = Vec::with_capacity(200 * 480);
    let mut max_abs = 0.0_f32;
    unsafe {
        config.LockForProcess(&[&input], &[&out_desc]).unwrap();
        for block in 0..200usize {
            let mut buf: Vec<f32> = (0..480)
                .flat_map(|i| {
                    let s = 0.1
                        * (std::f64::consts::TAU * 1000.0 * (block * 480 + i) as f64 / 48_000.0)
                            .sin() as f32;
                    [s, s]
                })
                .collect();
            let mut prop = APO_CONNECTION_PROPERTY {
                pBuffer: buf.as_mut_ptr() as usize,
                u32ValidFrameCount: 480,
                u32BufferFlags: BUFFER_VALID,
                ..Default::default()
            };
            let in_ptr: *const APO_CONNECTION_PROPERTY = &prop;
            let mut out_ptr: *mut APO_CONNECTION_PROPERTY = &mut prop;
            (rt.vtable().APOProcess)(rt.as_raw(), 1, &in_ptr, 1, &mut out_ptr);
            assert_eq!((*out_ptr).u32BufferFlags, BUFFER_VALID);
            for &s in buf.iter().step_by(2) {
                assert!(s.is_finite(), "APO produced non-finite sample");
                max_abs = max_abs.max(s.abs());
                played.push(s);
            }
        }
        config.UnlockForProcess().unwrap();
    }

    let steady = &played[48_000..];
    let power: f64 = steady.iter().map(|x| (*x as f64).powi(2)).sum::<f64>() / steady.len() as f64;
    let gain_db = 10.0 * (power.max(1e-20) / 0.005).log10();
    let ceiling = db_to_linear(-0.5) + 1e-3;

    println!("Live UI -> SHM -> DLL measured gain: {gain_db:+.2} dB (max peak: {max_abs:.4})");
    assert!(gain_db > 6.0, "expected > +6 dB boost at 250%, got {gain_db:+.2} dB");
    assert!(max_abs <= ceiling, "output peak {max_abs} exceeded ceiling {ceiling}");

    drop((config, rt, factory));
    assert_eq!(outer.release_inner(), 0);
    assert_eq!(dll.can_unload_now(), S_OK);
}
