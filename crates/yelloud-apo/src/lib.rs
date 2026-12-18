//! Native Windows COM Audio Processing Object (`yelloud_apo.dll`) hosted inside `audiodg.exe`.
//!
//! Implements `IAudioProcessingObject`, `IAudioProcessingObjectConfiguration`,
//! `IAudioProcessingObjectRT`, `IAudioSystemEffects`, and `IAudioSystemEffects2`.

mod com;
mod factory;
mod state;

use factory::ApoClassFactory;
use std::ffi::c_void;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicU32, Ordering};
use windows::core::{Interface, GUID, HRESULT};
use windows::Win32::Foundation::{CLASS_E_CLASSNOTAVAILABLE, E_INVALIDARG, E_NOINTERFACE, S_FALSE, S_OK};
use windows::Win32::System::Com::IClassFactory;
use yelloud_shm::ShmView;

/// Unique COM CLSID for Yelloud APO: `{7E5A9B2C-4F18-4D9A-9C3E-8B7F2A1D6E40}`
pub const YELLOUD_APO_CLSID: GUID = GUID::from_u128(0x7e5a9b2c_4f18_4d9a_9c3e_8b7f2a1d6e40);
pub const YELLOUD_APO_CLSID_STR: &str = "{7E5A9B2C-4F18-4D9A-9C3E-8B7F2A1D6E40}";

pub(crate) static ACTIVE_OBJECTS: AtomicU32 = AtomicU32::new(0);
pub(crate) static SERVER_LOCKS: AtomicU32 = AtomicU32::new(0);

pub(crate) fn record_stage(stage: u32) {
    if let Some(v) = ShmView::open(false) {
        let s = v.state();
        if s.is_valid() {
            s.apo_stage.store(stage, Ordering::Relaxed);
        }
    }
}

#[cfg(debug_assertions)]
pub(crate) fn apo_log(msg: &str) {
    use std::io::Write;
    const PATH: &str = r"C:\ProgramData\Yelloud\apo.log";
    const MAX_BYTES: u64 = 256 * 1024;

    let full = std::fs::metadata(PATH).is_ok_and(|m| m.len() > MAX_BYTES);
    let mut how = std::fs::OpenOptions::new();
    how.create(true);
    if full {
        how.write(true).truncate(true);
    } else {
        how.append(true);
    }
    if let Ok(mut f) = how.open(PATH) {
        let _ = writeln!(f, "{msg}");
    }
}

#[cfg(not(debug_assertions))]
#[inline]
pub(crate) fn apo_log(_msg: &str) {}

pub(crate) fn fmt_guid(g: &GUID) -> String {
    format!(
        "{{{:08X}-{:04X}-{:04X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}}}",
        g.data1,
        g.data2,
        g.data3,
        g.data4[0],
        g.data4[1],
        g.data4[2],
        g.data4[3],
        g.data4[4],
        g.data4[5],
        g.data4[6],
        g.data4[7]
    )
}

/// COM DLL entry point invoked by Windows to instantiate `YelloudApo`'s class factory.
///
/// # Safety
/// `rclsid`, `riid`, and `ppv` must either be null (returning `E_INVALIDARG`) or point to valid,
/// properly aligned memory for the duration of the call, per the Win32 `DllGetClassObject` contract.
#[no_mangle]
pub unsafe extern "system" fn DllGetClassObject(
    rclsid: *const GUID,
    riid: *const GUID,
    ppv: *mut *mut c_void,
) -> HRESULT {
    if rclsid.is_null() || riid.is_null() || ppv.is_null() {
        return E_INVALIDARG;
    }
    *ppv = null_mut();
    if *rclsid != YELLOUD_APO_CLSID {
        return CLASS_E_CLASSNOTAVAILABLE;
    }
    record_stage(1);
    apo_log(&format!("DllGetClassObject: riid={}", fmt_guid(&*riid)));
    let factory: IClassFactory = ApoClassFactory::new().into();
    let hr = factory.query(&*riid, ppv);
    if hr.is_err() {
        return E_NOINTERFACE;
    }
    S_OK
}

#[no_mangle]
pub extern "system" fn DllCanUnloadNow() -> HRESULT {
    if ACTIVE_OBJECTS.load(Ordering::SeqCst) == 0 && SERVER_LOCKS.load(Ordering::SeqCst) == 0 {
        S_OK
    } else {
        S_FALSE
    }
}

#[no_mangle]
pub extern "system" fn DllRegisterServer() -> HRESULT {
    // Registration is managed cleanly by `yelloud-helper.exe` with full backup/restore.
    S_OK
}

#[no_mangle]
pub extern "system" fn DllUnregisterServer() -> HRESULT {
    S_OK
}
