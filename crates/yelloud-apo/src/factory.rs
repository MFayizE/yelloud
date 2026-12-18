//! COM `IClassFactory` implementation for `YelloudApo`.

use crate::com::{inner_query_interface, inner_release, YelloudApo};
use crate::{apo_log, fmt_guid, record_stage, ACTIVE_OBJECTS, SERVER_LOCKS};
use std::ffi::c_void;
use std::ptr::null_mut;
use std::sync::atomic::Ordering;
use windows::core::{implement, Interface, GUID};
use windows::Win32::Foundation::{BOOL, E_NOINTERFACE, E_POINTER};
use windows::Win32::System::Com::{IClassFactory, IClassFactory_Impl};
use windows_core::IUnknown;

#[implement(IClassFactory)]
pub(crate) struct ApoClassFactory;

impl ApoClassFactory {
    pub(crate) fn new() -> Self {
        ACTIVE_OBJECTS.fetch_add(1, Ordering::SeqCst);
        Self
    }
}

impl Drop for ApoClassFactory {
    fn drop(&mut self) {
        ACTIVE_OBJECTS.fetch_sub(1, Ordering::SeqCst);
    }
}

impl IClassFactory_Impl for ApoClassFactory_Impl {
    fn CreateInstance(
        &self,
        punkouter: Option<&windows_core::IUnknown>,
        riid: *const GUID,
        ppvobject: *mut *mut c_void,
    ) -> windows_core::Result<()> {
        record_stage(2);
        let riid_str = if riid.is_null() {
            "NULL".to_string()
        } else {
            fmt_guid(unsafe { &*riid })
        };
        apo_log(&format!(
            "CreateInstance: punkouter_some={} riid={}",
            punkouter.is_some(),
            riid_str
        ));
        if riid.is_null() || ppvobject.is_null() {
            return Err(E_POINTER.into());
        }
        unsafe { *ppvobject = null_mut() };
        // COM rule: an aggregator may only ask for the non-delegating IUnknown.
        if punkouter.is_some() && unsafe { *riid } != IUnknown::IID {
            return Err(E_NOINTERFACE.into());
        }
        let hr = unsafe {
            let unknown = YelloudApo::create(punkouter);
            let hr = inner_query_interface(unknown, riid, ppvobject);
            inner_release(unknown);
            hr
        };
        apo_log(&format!("CreateInstance: query hr=0x{:08X}", hr.0 as u32));
        hr.ok()
    }

    fn LockServer(&self, flock: BOOL) -> windows_core::Result<()> {
        if flock.as_bool() {
            SERVER_LOCKS.fetch_add(1, Ordering::SeqCst);
        } else {
            let _ = SERVER_LOCKS.try_update(Ordering::SeqCst, Ordering::SeqCst, |v| {
                v.checked_sub(1)
            });
        }
        Ok(())
    }
}
