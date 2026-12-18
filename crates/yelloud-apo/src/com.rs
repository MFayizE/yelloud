//! Hand-rolled aggregatable COM object (`YelloudApo`) and Core Audio APO interface impls.
//!
//! `audiodg.exe` only creates APOs through COM *aggregation*, which `windows-rs`' `#[implement]`
//! macro cannot generate.

use crate::state::{ApoState, TAIL_SECONDS};
use crate::{apo_log, fmt_guid, record_stage, ACTIVE_OBJECTS, YELLOUD_APO_CLSID};
use std::cell::UnsafeCell;
use std::ffi::c_void;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Mutex;
use windows::core::{Interface, BSTR, GUID, HRESULT};
use windows::Win32::Foundation::{E_INVALIDARG, E_NOINTERFACE, E_NOTIMPL, E_POINTER, S_OK};
use windows::Win32::Media::Audio::Apo::{
    APOERR_APO_LOCKED, APOERR_FORMAT_NOT_SUPPORTED, APOERR_NOT_INITIALIZED, APOInitSystemEffects,
    APO_CONNECTION_DESCRIPTOR, APO_CONNECTION_PROPERTY, APO_FLAG,
    APO_FLAG_BITSPERSAMPLE_MUST_MATCH, APO_FLAG_FRAMESPERSECOND_MUST_MATCH, APO_FLAG_INPLACE,
    APO_REG_PROPERTIES, BUFFER_SILENT, BUFFER_VALID, IAudioMediaType, IAudioProcessingObject,
    IAudioProcessingObjectConfiguration, IAudioProcessingObjectConfiguration_Impl,
    IAudioProcessingObjectConfiguration_Vtbl, IAudioProcessingObjectRT,
    IAudioProcessingObjectRT_Impl, IAudioProcessingObjectRT_Vtbl, IAudioProcessingObject_Impl,
    IAudioProcessingObject_Vtbl, IAudioSystemEffects, IAudioSystemEffects2,
    IAudioSystemEffects2_Impl, IAudioSystemEffects2_Vtbl, IAudioSystemEffects_Impl,
    UNCOMPRESSEDAUDIOFORMAT,
};
use windows::Win32::Media::Audio::{PKEY_AudioEndpoint_Disable_SysFx, PKEY_AudioEndpoint_GUID};
use windows::Win32::Media::Multimedia::KSDATAFORMAT_SUBTYPE_IEEE_FLOAT;
use windows::Win32::System::Com::CoTaskMemAlloc;
use windows_core::{ComObject, ComObjectInner, IUnknown, IUnknownImpl, IUnknown_Vtbl};
use yelloud_dsp::BoosterEngine;
use yelloud_shm::{OutputId, ShmView};

/// Every version of the initialization structure starts with these fields.
unsafe fn init_fields<'a>(size: u32, data: *const u8) -> Option<&'a APOInitSystemEffects> {
    let complete = size as usize >= std::mem::size_of::<APOInitSystemEffects>();
    let aligned = (data as usize).is_multiple_of(std::mem::align_of::<APOInitSystemEffects>());
    (!data.is_null() && complete && aligned).then(|| &*(data as *const APOInitSystemEffects))
}

fn format_is_supported(fmt: &UNCOMPRESSEDAUDIOFORMAT) -> bool {
    fmt.guidFormatType == KSDATAFORMAT_SUBTYPE_IEEE_FLOAT
        && fmt.dwBytesPerSampleContainer == 4
        && (1..=16).contains(&fmt.dwSamplesPerFrame)
        && (8000.0..=384_000.0).contains(&fmt.fFramesPerSecond)
}

struct ProcessGuard<'a>(&'a AtomicBool);

impl Drop for ProcessGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

/// The device this instance was created for.
fn output_id(init: &APOInitSystemEffects) -> Option<OutputId> {
    let properties = init.pAPOEndpointProperties.as_ref()?;
    let value = unsafe { properties.GetValue(&PKEY_AudioEndpoint_GUID) }.ok()?;
    OutputId::parse(&BSTR::try_from(&value).ok()?.to_string())
}

/// Whether the user turned audio enhancements off for this device. Windows runs the effects all the
/// same and expects each of them to respect the setting.
fn switched_off(init: &APOInitSystemEffects) -> bool {
    let value = unsafe {
        init.pAPOSystemEffectsProperties
            .as_ref()
            .and_then(|p| p.GetValue(&PKEY_AudioEndpoint_Disable_SysFx).ok())
    };
    value.and_then(|v| u32::try_from(&v).ok()).is_some_and(|v| v != 0)
}

fn copy_utf16_fixed<const N: usize>(src: &str, dst: &mut [u16; N]) {
    dst.fill(0);
    for (i, ch) in src.encode_utf16().take(N.saturating_sub(1)).enumerate() {
        dst[i] = ch;
    }
}

/// Aggregatable COM object.
///
/// The vtable pointers must stay the first fields, in this order: an interface pointer handed to
/// a client is the address of its slot, and the `OFFSET` in each `*_VTBL` static walks from that
/// slot back to the start of the object.
///
/// Slot 0 is the *non-delegating* `IUnknown`, which owns the reference count and the real
/// `QueryInterface`. Every other slot forwards its `IUnknown` methods to `outer`, the controlling
/// unknown: the aggregator when there is one, otherwise slot 0.
#[repr(C)]
pub(crate) struct YelloudApo {
    unknown: &'static IUnknown_Vtbl,
    apo: &'static IAudioProcessingObject_Vtbl,
    config: &'static IAudioProcessingObjectConfiguration_Vtbl,
    rt: &'static IAudioProcessingObjectRT_Vtbl,
    effects: &'static IAudioSystemEffects2_Vtbl,
    refs: AtomicU32,
    /// Not reference counted: an aggregated object must not hold a reference to its aggregator.
    outer: *mut c_void,
    control_lock: Mutex<()>,
    initialized: AtomicBool,
    locked: AtomicBool,
    channels: AtomicU32,
    reset_requested: AtomicBool,
    in_process: AtomicBool,
    inner: UnsafeCell<ApoState>,
}

static UNKNOWN_VTBL: IUnknown_Vtbl = IUnknown_Vtbl {
    QueryInterface: inner_query_interface,
    AddRef: inner_add_ref,
    Release: inner_release,
};
static APO_VTBL: IAudioProcessingObject_Vtbl =
    IAudioProcessingObject_Vtbl::new::<YelloudApo, -1>();
static CONFIG_VTBL: IAudioProcessingObjectConfiguration_Vtbl =
    IAudioProcessingObjectConfiguration_Vtbl::new::<YelloudApo, -2>();
static RT_VTBL: IAudioProcessingObjectRT_Vtbl =
    IAudioProcessingObjectRT_Vtbl::new::<YelloudApo, -3>();
static EFFECTS_VTBL: IAudioSystemEffects2_Vtbl =
    IAudioSystemEffects2_Vtbl::new::<YelloudApo, -4>();

pub(crate) unsafe extern "system" fn inner_query_interface(
    this: *mut c_void,
    iid: *const GUID,
    ppv: *mut *mut c_void,
) -> HRESULT {
    if iid.is_null() || ppv.is_null() {
        return E_POINTER;
    }
    let slot = match *iid {
        IUnknown::IID => 0,
        IAudioProcessingObject::IID => 1,
        IAudioProcessingObjectConfiguration::IID => 2,
        IAudioProcessingObjectRT::IID => 3,
        IAudioSystemEffects::IID | IAudioSystemEffects2::IID => 4,
        _ => {
            *ppv = null_mut();
            return E_NOINTERFACE;
        }
    };
    let iface = (this as *mut *const IUnknown_Vtbl).add(slot);
    // AddRef through the returned pointer, so slots 1.. count on the controlling unknown.
    ((**iface).AddRef)(iface as *mut c_void);
    *ppv = iface as *mut c_void;
    S_OK
}

unsafe extern "system" fn inner_add_ref(this: *mut c_void) -> u32 {
    let this = this as *const YelloudApo;
    (*this).refs.fetch_add(1, Ordering::Relaxed) + 1
}

pub(crate) unsafe extern "system" fn inner_release(this: *mut c_void) -> u32 {
    let this = this as *const YelloudApo;
    let remaining = (*this).refs.fetch_sub(1, Ordering::AcqRel) - 1;
    if remaining == 0 {
        drop(Box::from_raw(this as *mut YelloudApo));
    }
    remaining
}

impl YelloudApo {
    /// Allocates the object with one reference and returns its non-delegating `IUnknown`.
    pub(crate) fn create(outer: Option<&IUnknown>) -> *mut c_void {
        ACTIVE_OBJECTS.fetch_add(1, Ordering::SeqCst);
        let this = Box::into_raw(Box::new(Self {
            unknown: &UNKNOWN_VTBL,
            apo: &APO_VTBL,
            config: &CONFIG_VTBL,
            rt: &RT_VTBL,
            effects: &EFFECTS_VTBL,
            refs: AtomicU32::new(1),
            outer: outer.map_or(null_mut(), |o| o.as_raw()),
            control_lock: Mutex::new(()),
            initialized: AtomicBool::new(false),
            locked: AtomicBool::new(false),
            channels: AtomicU32::new(2),
            reset_requested: AtomicBool::new(false),
            in_process: AtomicBool::new(false),
            inner: UnsafeCell::new(ApoState::default()),
        }));
        if outer.is_none() {
            unsafe { (*this).outer = this as *mut c_void };
        }
        this as *mut c_void
    }

    #[inline]
    unsafe fn outer_vtbl(&self) -> &IUnknown_Vtbl {
        &**(self.outer as *const *const IUnknown_Vtbl)
    }

    #[inline]
    #[allow(clippy::mut_from_ref)]
    unsafe fn state_mut(&self) -> &mut ApoState {
        &mut *self.inner.get()
    }
}

/// Only here because `IUnknownImpl::to_object` is bounded on it.
impl ComObjectInner for YelloudApo {
    type Outer = Self;

    fn into_object(self) -> ComObject<Self> {
        unreachable!("YelloudApo is only created through its class factory")
    }
}

/// `IUnknown` as seen through slots 1.., i.e. forwarded to the controlling unknown. The generated
/// interface vtables call the first three methods; the rest only exist to satisfy the trait.
impl IUnknownImpl for YelloudApo {
    type Impl = Self;

    unsafe fn QueryInterface(&self, iid: *const GUID, interface: *mut *mut c_void) -> HRESULT {
        (self.outer_vtbl().QueryInterface)(self.outer, iid, interface)
    }

    fn AddRef(&self) -> u32 {
        unsafe { (self.outer_vtbl().AddRef)(self.outer) }
    }

    unsafe fn Release(self_: *mut Self) -> u32 {
        let outer = (*self_).outer;
        let release = (*self_).outer_vtbl().Release;
        release(outer)
    }

    fn get_impl(&self) -> &Self {
        self
    }

    fn get_impl_mut(&mut self) -> &mut Self {
        self
    }

    fn into_inner(self) -> Self {
        self
    }

    fn is_reference_count_one(&self) -> bool {
        self.refs.load(Ordering::Acquire) == 1
    }

    unsafe fn GetTrustLevel(&self, _value: *mut i32) -> HRESULT {
        E_NOTIMPL
    }

    unsafe fn from_inner_ref(inner: &Self) -> &Self {
        inner
    }

    fn to_object(&self) -> ComObject<Self>
    where
        Self: ComObjectInner<Outer = Self>,
    {
        unreachable!("YelloudApo is only created through its class factory")
    }

    const INNER_OFFSET_IN_POINTERS: usize = 0;
}

impl Drop for YelloudApo {
    fn drop(&mut self) {
        ACTIVE_OBJECTS.fetch_sub(1, Ordering::SeqCst);
    }
}

impl IAudioSystemEffects_Impl for YelloudApo {}

impl IAudioSystemEffects2_Impl for YelloudApo {
    fn GetEffectsList(
        &self,
        ppeffectsids: *mut *mut GUID,
        pceffects: *mut u32,
        _event: windows::Win32::Foundation::HANDLE,
    ) -> windows_core::Result<()> {
        if !ppeffectsids.is_null() {
            unsafe { *ppeffectsids = null_mut() };
        }
        if !pceffects.is_null() {
            unsafe { *pceffects = 0 };
        }
        Ok(())
    }
}

impl IAudioProcessingObject_Impl for YelloudApo {
    fn Reset(&self) -> windows_core::Result<()> {
        self.reset_requested.store(true, Ordering::Release);
        Ok(())
    }

    fn GetLatency(&self) -> windows_core::Result<i64> {
        // Report 3 ms lookahead latency in 100-ns REFERENCE_TIME units (30,000)
        Ok(30_000)
    }

    fn GetRegistrationProperties(&self) -> windows_core::Result<*mut APO_REG_PROPERTIES> {
        record_stage(3);
        apo_log("GetRegistrationProperties called");
        let num_ifaces = 1_usize;
        let alloc_bytes =
            std::mem::size_of::<APO_REG_PROPERTIES>() + (num_ifaces - 1) * std::mem::size_of::<GUID>();

        unsafe {
            let ptr = CoTaskMemAlloc(alloc_bytes) as *mut APO_REG_PROPERTIES;
            if ptr.is_null() {
                return Err(windows::Win32::Foundation::E_OUTOFMEMORY.into());
            }
            std::ptr::write_bytes(ptr as *mut u8, 0, alloc_bytes);

            let props = &mut *ptr;
            props.clsid = YELLOUD_APO_CLSID;
            props.Flags = APO_FLAG(
                APO_FLAG_INPLACE.0
                    | APO_FLAG_FRAMESPERSECOND_MUST_MATCH.0
                    | APO_FLAG_BITSPERSAMPLE_MUST_MATCH.0,
            );
            copy_utf16_fixed("Yelloud System APO", &mut props.szFriendlyName);
            copy_utf16_fixed("Yelloud Contributors", &mut props.szCopyrightInfo);
            props.u32MajorVersion = 1;
            props.u32MinorVersion = 0;
            props.u32MinInputConnections = 1;
            props.u32MaxInputConnections = 1;
            props.u32MinOutputConnections = 1;
            props.u32MaxOutputConnections = 1;
            props.u32MaxInstances = u32::MAX;
            props.u32NumAPOInterfaces = num_ifaces as u32;

            let iface_ptr = props.iidAPOInterfaceList.as_mut_ptr();
            *iface_ptr.add(0) = IAudioProcessingObject::IID;

            Ok(ptr)
        }
    }

    fn Initialize(&self, cbdatasize: u32, pbydata: *const u8) -> windows_core::Result<()> {
        record_stage(4);
        apo_log(&format!("Initialize: cbdatasize={cbdatasize}"));
        let _guard = self.control_lock.lock().unwrap_or_else(|e| e.into_inner());
        if self.locked.load(Ordering::Acquire) {
            return Err(APOERR_APO_LOCKED.into());
        }
        let st = unsafe { self.state_mut() };
        let init = unsafe { init_fields(cbdatasize, pbydata) };
        st.output = init.and_then(output_id).unwrap_or(OutputId::UNKNOWN);
        st.switched_off = init.is_some_and(switched_off);
        if st.shm.is_none() {
            st.shm = ShmView::open(false);
        }
        st.claim_output(4);
        self.initialized.store(true, Ordering::Release);
        Ok(())
    }

    fn IsInputFormatSupported(
        &self,
        poppositeformat: Option<&IAudioMediaType>,
        prequestedinputformat: Option<&IAudioMediaType>,
    ) -> windows_core::Result<IAudioMediaType> {
        record_stage(5);
        let Some(req) = prequestedinputformat else {
            return Err(E_POINTER.into());
        };
        let mut fmt = UNCOMPRESSEDAUDIOFORMAT::default();
        unsafe { req.GetUncompressedAudioFormat(&mut fmt)? };
        apo_log(&format!(
            "IsInputFormatSupported: fmt={} ch={} sr={} bps={} valid={}",
            fmt_guid(&fmt.guidFormatType),
            fmt.dwSamplesPerFrame,
            fmt.fFramesPerSecond,
            fmt.dwBytesPerSampleContainer,
            fmt.dwValidBitsPerSample
        ));

        if !format_is_supported(&fmt) {
            return Err(APOERR_FORMAT_NOT_SUPPORTED.into());
        }

        if let Some(opp) = poppositeformat {
            let mut opp_fmt = UNCOMPRESSEDAUDIOFORMAT::default();
            unsafe { opp.GetUncompressedAudioFormat(&mut opp_fmt)? };
            if !format_is_supported(&opp_fmt)
                || (opp_fmt.fFramesPerSecond - fmt.fFramesPerSecond).abs() > 0.5
                || opp_fmt.guidFormatType != fmt.guidFormatType
                || opp_fmt.dwSamplesPerFrame != fmt.dwSamplesPerFrame
            {
                return Err(APOERR_FORMAT_NOT_SUPPORTED.into());
            }
        }

        Ok(req.clone())
    }

    fn IsOutputFormatSupported(
        &self,
        poppositeformat: Option<&IAudioMediaType>,
        prequestedoutputformat: Option<&IAudioMediaType>,
    ) -> windows_core::Result<IAudioMediaType> {
        self.IsInputFormatSupported(poppositeformat, prequestedoutputformat)
    }

    fn GetInputChannelCount(&self) -> windows_core::Result<u32> {
        if !self.initialized.load(Ordering::Acquire) {
            return Err(APOERR_NOT_INITIALIZED.into());
        }
        Ok(self.channels.load(Ordering::Acquire))
    }
}

impl IAudioProcessingObjectConfiguration_Impl for YelloudApo {
    fn LockForProcess(
        &self,
        u32numinputconnections: u32,
        ppinputconnections: *const *const APO_CONNECTION_DESCRIPTOR,
        u32numoutputconnections: u32,
        ppoutputconnections: *const *const APO_CONNECTION_DESCRIPTOR,
    ) -> windows_core::Result<()> {
        let _guard = self.control_lock.lock().unwrap_or_else(|e| e.into_inner());
        if !self.initialized.load(Ordering::Acquire) {
            return Err(APOERR_NOT_INITIALIZED.into());
        }
        if self.locked.load(Ordering::Acquire) {
            return Err(APOERR_APO_LOCKED.into());
        }
        if u32numinputconnections != 1
            || u32numoutputconnections != 1
            || ppinputconnections.is_null()
            || ppoutputconnections.is_null()
        {
            return Err(E_INVALIDARG.into());
        }

        let (in_ptr, out_ptr) = unsafe { (*ppinputconnections, *ppoutputconnections) };
        if in_ptr.is_null() || out_ptr.is_null() {
            return Err(E_POINTER.into());
        }

        let st = unsafe { self.state_mut() };
        unsafe {
            let in_desc = &*in_ptr;
            let out_desc = &*out_ptr;
            st.max_frames = in_desc.u32MaxFrameCount.min(out_desc.u32MaxFrameCount) as usize;

            if let Some(fmt_iface) = in_desc.pFormat.as_ref() {
                let mut fmt = UNCOMPRESSEDAUDIOFORMAT::default();
                fmt_iface.GetUncompressedAudioFormat(&mut fmt)?;
                if !format_is_supported(&fmt) {
                    return Err(APOERR_FORMAT_NOT_SUPPORTED.into());
                }
                if let Some(out_iface) = out_desc.pFormat.as_ref() {
                    // APOProcess copies `input channels * frames` samples to the output buffer,
                    // so a narrower or non-float output would overrun.
                    let mut out_fmt = UNCOMPRESSEDAUDIOFORMAT::default();
                    out_iface.GetUncompressedAudioFormat(&mut out_fmt)?;
                    if !format_is_supported(&out_fmt)
                        || out_fmt.dwSamplesPerFrame != fmt.dwSamplesPerFrame
                    {
                        return Err(APOERR_FORMAT_NOT_SUPPORTED.into());
                    }
                }
                st.sample_rate = (fmt.fFramesPerSecond as f64).clamp(8000.0, 384_000.0);
                st.channels = (fmt.dwSamplesPerFrame as usize).clamp(1, 16);
            }
        }

        if st.shm.is_none() {
            st.shm = ShmView::open(false);
        }
        st.claim_output(6);
        if let Some(output) = st.output() {
            output.sample_rate.store(st.sample_rate as u32, Ordering::Relaxed);
            output.channels.store(st.channels as u32, Ordering::Relaxed);
        }
        st.engine = Some(BoosterEngine::new(st.sample_rate, st.channels));
        st.applied = None;
        st.silent_frames = 0;
        st.refresh_params();
        self.reset_requested.store(false, Ordering::Release);
        self.channels.store(st.channels as u32, Ordering::Release);
        self.locked.store(true, Ordering::Release);
        record_stage(6);
        apo_log(&format!("LockForProcess OK: sr={} ch={}", st.sample_rate, st.channels));
        Ok(())
    }

    fn UnlockForProcess(&self) -> windows_core::Result<()> {
        let _guard = self.control_lock.lock().unwrap_or_else(|e| e.into_inner());
        self.locked.store(false, Ordering::Release);
        while self.in_process.load(Ordering::Acquire) {
            std::hint::spin_loop();
        }
        let st = unsafe { self.state_mut() };
        st.engine = None;
        st.max_frames = 0;
        Ok(())
    }
}

impl IAudioProcessingObjectRT_Impl for YelloudApo {
    fn APOProcess(
        &self,
        u32numinputconnections: u32,
        ppinputconnections: *const *const APO_CONNECTION_PROPERTY,
        u32numoutputconnections: u32,
        ppoutputconnections: *mut *mut APO_CONNECTION_PROPERTY,
    ) {
        if u32numinputconnections == 0
            || u32numoutputconnections == 0
            || ppinputconnections.is_null()
            || ppoutputconnections.is_null()
        {
            return;
        }
        if !self.locked.load(Ordering::Acquire) {
            return;
        }
        if self
            .in_process
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return;
        }
        let _rt_guard = ProcessGuard(&self.in_process);
        if !self.locked.load(Ordering::Acquire) {
            return;
        }

        let (in_ptr, out_ptr) = unsafe { (*ppinputconnections, *ppoutputconnections) };
        if in_ptr.is_null() || out_ptr.is_null() {
            return;
        }

        let st = unsafe { self.state_mut() };
        if self.reset_requested.swap(false, Ordering::AcqRel) {
            if let Some(engine) = st.engine.as_mut() {
                engine.reset();
            }
        }
        let in_prop = unsafe { &*in_ptr };
        let out_prop = unsafe { &mut *out_ptr };

        let frames = in_prop.u32ValidFrameCount as usize;
        if st.max_frames > 0 && frames > st.max_frames {
            out_prop.u32ValidFrameCount = 0;
            out_prop.u32BufferFlags = BUFFER_SILENT;
            return;
        }
        out_prop.u32ValidFrameCount = in_prop.u32ValidFrameCount;

        let Some(samples) = frames.checked_mul(st.channels.max(1)) else {
            out_prop.u32ValidFrameCount = 0;
            out_prop.u32BufferFlags = BUFFER_SILENT;
            return;
        };
        let silent = in_prop.u32BufferFlags == BUFFER_SILENT || in_prop.pBuffer == 0;
        st.silent_frames = if silent { st.silent_frames.saturating_add(frames) } else { 0 };
        let asleep = st.silent_frames > st.sample_rate as usize * TAIL_SECONDS;

        out_prop.u32BufferFlags = if silent && (asleep || st.switched_off) {
            BUFFER_SILENT
        } else {
            BUFFER_VALID
        };
        if frames == 0 || out_prop.pBuffer == 0 {
            return;
        }

        let out = out_prop.pBuffer as *mut f32;
        if !(out as usize).is_multiple_of(std::mem::align_of::<f32>()) {
            out_prop.u32ValidFrameCount = 0;
            out_prop.u32BufferFlags = BUFFER_SILENT;
            return;
        }

        let buffer = unsafe {
            if silent {
                // What is in a buffer marked as silent is undefined.
                std::ptr::write_bytes(out, 0, samples);
            } else if out_prop.pBuffer != in_prop.pBuffer {
                let src = in_prop.pBuffer as *const f32;
                if !(src as usize).is_multiple_of(std::mem::align_of::<f32>()) {
                    std::ptr::write_bytes(out, 0, samples);
                } else {
                    std::ptr::copy(src, out, samples);
                }
            }
            std::slice::from_raw_parts_mut(out, samples)
        };
        if st.switched_off {
            return;
        }

        st.process_and_publish(buffer, asleep);
    }

    fn CalcInputFrames(&self, u32outputframecount: u32) -> u32 {
        u32outputframecount
    }

    fn CalcOutputFrames(&self, u32inputframecount: u32) -> u32 {
        u32inputframecount
    }
}
