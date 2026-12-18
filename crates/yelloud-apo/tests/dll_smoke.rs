//! Loads the actual compiled `yelloud_apo.dll` binary via `LoadLibraryW` + `GetProcAddress`
//! to verify its exported COM entry points (`DllGetClassObject`, `DllCanUnloadNow`), COM
//! aggregation, and live shared-memory audio boosting end-to-end.

mod common;

use common::{descriptor, initialize_for, Outer};
use std::ffi::c_void;
use std::path::PathBuf;
use std::ptr::null_mut;
use windows::core::{Interface, GUID, HRESULT, PCSTR, PCWSTR};
use windows::Win32::Foundation::{FreeLibrary, HMODULE, S_OK};
use windows::Win32::Media::Audio::Apo::*;
use windows::Win32::System::Com::IClassFactory;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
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
    initialize_for(&outer, &device_guid, false);

    let config: IAudioProcessingObjectConfiguration = outer.query();
    let rt: IAudioProcessingObjectRT = outer.query();
    let (input, out_desc) = (descriptor(2), descriptor(2));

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
