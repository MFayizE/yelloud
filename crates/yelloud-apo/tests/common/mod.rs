//! Shared COM aggregation and Core Audio test scaffolding for `yelloud-apo` integration tests.

use std::cell::UnsafeCell;
use std::ffi::c_void;
use std::mem::ManuallyDrop;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicU32, Ordering};
use windows::core::{implement, Interface, GUID, HRESULT};
use windows::Win32::Foundation::{BOOL, E_NOTIMPL, S_OK};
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
use yelloud_apo::YELLOUD_APO_CLSID;

pub fn create(factory: &IClassFactory, outer: *mut c_void, iid: &GUID) -> (HRESULT, *mut c_void) {
    let mut out = null_mut();
    let hr = unsafe {
        (factory.vtable().CreateInstance)(factory.as_raw(), outer, iid, &mut out)
    };
    (hr, out)
}

/// Stand-in for `audiodg.exe`'s controlling COM aggregator.
#[repr(C)]
pub struct Outer {
    pub vtbl: &'static IUnknown_Vtbl,
    pub refs: AtomicU32,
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
    pub fn new() -> Box<Self> {
        Box::new(Self {
            vtbl: &OUTER_VTBL,
            refs: AtomicU32::new(1),
            inner: UnsafeCell::new(null_mut()),
        })
    }

    pub fn as_raw(&self) -> *mut c_void {
        self as *const Self as *mut c_void
    }

    pub fn aggregate(&self, factory: &IClassFactory) {
        let (hr, inner) = create(factory, self.as_raw(), &IUnknown::IID);
        assert_eq!(hr, S_OK, "audiodg cannot load an APO that refuses aggregation");
        unsafe { *self.inner.get() = inner };
    }

    pub fn query<I: Interface>(&self) -> I {
        let mut out = null_mut();
        unsafe {
            (self.vtbl.QueryInterface)(self.as_raw(), &I::IID, &mut out).ok().unwrap();
            I::from_raw(out)
        }
    }

    pub fn release_inner(&self) -> u32 {
        unsafe {
            let inner = *self.inner.get();
            ((**(inner as *const *const IUnknown_Vtbl)).Release)(inner)
        }
    }
}

#[implement(IAudioMediaType)]
pub struct FloatFormat {
    pub channels: u32,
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

pub fn descriptor(channels: u32) -> APO_CONNECTION_DESCRIPTOR {
    APO_CONNECTION_DESCRIPTOR {
        u32MaxFrameCount: 480,
        pFormat: ManuallyDrop::new(Some(FloatFormat { channels }.into())),
        ..Default::default()
    }
}

/// Property store with a single value.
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

/// Initializes the APO the way Windows does for `endpoint_guid`.
/// `switched_off`: the user turned audio enhancements off for this device.
#[allow(dead_code)]
pub fn initialize_for(outer: &Outer, endpoint_guid: &str, switched_off: bool) {
    let endpoint = OneProperty {
        key: PKEY_AudioEndpoint_GUID,
        value: PROPVARIANT::from(endpoint_guid),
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
