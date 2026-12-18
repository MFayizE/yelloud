//! Native Windows COM Audio Processing Object (`yelloud_apo.dll`) hosted inside `audiodg.exe`.
//!
//! Implements `IAudioProcessingObject`, `IAudioProcessingObjectConfiguration`,
//! `IAudioProcessingObjectRT`, `IAudioSystemEffects`, and `IAudioSystemEffects2`.
//!
//! The audio engine only ever creates APOs through COM *aggregation*, so the object layout is
//! written by hand: `windows-rs`' `#[implement]` macro cannot produce an aggregatable object.

use yelloud_dsp::{BoosterEngine, BoosterParams};
use yelloud_shm::{OutputId, OutputState, ShmView, STAGE_PROCESSING};
use std::cell::UnsafeCell;
use std::ffi::c_void;
use std::ptr::{copy_nonoverlapping, null_mut};
use std::sync::atomic::{AtomicU32, Ordering};
use windows::core::{implement, Interface, BSTR, GUID, HRESULT, PCWSTR};
use windows_core::{ComObject, ComObjectInner, IUnknown, IUnknownImpl, IUnknown_Vtbl};
use windows::Win32::Foundation::{
    BOOL, CLASS_E_CLASSNOTAVAILABLE, E_INVALIDARG, E_NOINTERFACE, E_NOTIMPL, E_POINTER, HMODULE,
    S_FALSE, S_OK,
};
use windows::Win32::Media::Audio::Apo::{
    APOERR_APO_LOCKED, APOERR_FORMAT_NOT_SUPPORTED, APOERR_NOT_INITIALIZED,
    APOInitSystemEffects, APO_BUFFER_FLAGS,
    APO_CONNECTION_DESCRIPTOR, APO_CONNECTION_PROPERTY, APO_FLAG, APO_FLAG_BITSPERSAMPLE_MUST_MATCH,
    APO_FLAG_FRAMESPERSECOND_MUST_MATCH, APO_FLAG_INPLACE, APO_REG_PROPERTIES, BUFFER_SILENT,
    BUFFER_VALID, IAudioMediaType, IAudioProcessingObject, IAudioProcessingObjectConfiguration,
    IAudioProcessingObjectConfiguration_Impl, IAudioProcessingObjectConfiguration_Vtbl,
    IAudioProcessingObjectRT, IAudioProcessingObjectRT_Impl, IAudioProcessingObjectRT_Vtbl,
    IAudioProcessingObject_Impl, IAudioProcessingObject_Vtbl, IAudioSystemEffects,
    IAudioSystemEffects2, IAudioSystemEffects2_Impl, IAudioSystemEffects2_Vtbl,
    IAudioSystemEffects_Impl,
    UNCOMPRESSEDAUDIOFORMAT,
};
use windows::Win32::Media::Audio::{PKEY_AudioEndpoint_Disable_SysFx, PKEY_AudioEndpoint_GUID};
use windows::Win32::Media::Multimedia::KSDATAFORMAT_SUBTYPE_IEEE_FLOAT;
use windows::Win32::System::Com::{
    CoTaskMemAlloc, IClassFactory, IClassFactory_Impl,
};

/// Unique COM CLSID for Yelloud APO: `{7E5A9B2C-4F18-4D9A-9C3E-8B7F2A1D6E40}`
pub const YELLOUD_APO_CLSID: GUID = GUID::from_u128(0x7e5a9b2c_4f18_4d9a_9c3e_8b7f2a1d6e40);
pub const YELLOUD_APO_CLSID_STR: &str = "{7E5A9B2C-4F18-4D9A-9C3E-8B7F2A1D6E40}";

static ACTIVE_OBJECTS: AtomicU32 = AtomicU32::new(0);

fn record_stage(stage: u32) {
    if let Some(v) = ShmView::open(false) {
        let s = v.state();
        if s.is_valid() {
            s.apo_stage.store(stage, Ordering::Relaxed);
        }
    }
}

/// Every version of the initialization structure starts with these fields.
unsafe fn init_fields<'a>(size: u32, data: *const u8) -> Option<&'a APOInitSystemEffects> {
    let complete = size as usize >= std::mem::size_of::<APOInitSystemEffects>();
    (!data.is_null() && complete).then(|| &*(data as *const APOInitSystemEffects))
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

fn apo_log(msg: &str) {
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

fn fmt_guid(g: &GUID) -> String {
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

fn copy_utf16_fixed<const N: usize>(src: &str, dst: &mut [u16; N]) {
    dst.fill(0);
    for (i, ch) in src.encode_utf16().take(N.saturating_sub(1)).enumerate() {
        dst[i] = ch;
    }
}

/// Silence is processed this long before the APO goes to sleep, so that the limiter plays what it
/// still holds back and the meters fall to zero instead of freezing.
const TAIL_SECONDS: usize = 6;

struct ApoState {
    initialized: bool,
    locked: bool,
    sample_rate: f64,
    channels: usize,
    engine: Option<BoosterEngine>,
    shm: Option<ShmView>,
    shm_retry_counter: u32,
    output: OutputId,
    /// Pass sound through untouched, and do not report it as boosted.
    switched_off: bool,
    /// Which settings the engine runs with: boosting at all, and the revision of this device's.
    applied: Option<(bool, Option<u32>)>,
    silent_frames: usize,
}

impl ApoState {
    /// Takes over settings that changed. Cheap when nothing did.
    fn refresh_params(&mut self) {
        let Some(engine) = self.engine.as_mut() else {
            return;
        };
        let state = self.shm.as_ref().map(ShmView::state).filter(|s| s.is_valid());
        let settings = state.and_then(|s| s.output(self.output)).map(|o| &o.settings);
        let boosting = state.is_some_and(|s| s.is_boosting());
        let wanted = Some((boosting, settings.map(|s| s.revision())));
        if self.applied == wanted {
            return;
        }
        let params = match settings.map(|s| s.load()) {
            Some(Some(params)) => params,
            // The app is changing them right now. They will be complete for the next buffer.
            Some(None) => return,
            None => BoosterParams::default(),
        };
        engine.apply_params(BoosterParams { bypass: !boosting, ..params });
        self.applied = wanted;
    }

    /// This device's block in shared memory.
    fn output(&self) -> Option<&OutputState> {
        let state = self.shm.as_ref()?.state();
        state.is_valid().then(|| state.output(self.output))?
    }

    fn claim_output(&self, stage: u32) {
        if let Some(state) = self.shm.as_ref().map(ShmView::state).filter(|s| s.is_valid()) {
            if let Some(output) = state.claim_output(self.output) {
                output.stage.store(stage, Ordering::Relaxed);
            }
        }
    }
}

impl Default for ApoState {
    fn default() -> Self {
        Self {
            initialized: false,
            locked: false,
            sample_rate: 48_000.0,
            channels: 2,
            engine: None,
            shm: ShmView::open(false),
            shm_retry_counter: 0,
            output: OutputId::UNKNOWN,
            switched_off: false,
            applied: None,
            silent_frames: 0,
        }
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
struct YelloudApo {
    unknown: &'static IUnknown_Vtbl,
    apo: &'static IAudioProcessingObject_Vtbl,
    config: &'static IAudioProcessingObjectConfiguration_Vtbl,
    rt: &'static IAudioProcessingObjectRT_Vtbl,
    effects: &'static IAudioSystemEffects2_Vtbl,
    refs: AtomicU32,
    /// Not reference counted: an aggregated object must not hold a reference to its aggregator.
    outer: *mut c_void,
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

unsafe extern "system" fn inner_query_interface(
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

unsafe extern "system" fn inner_release(this: *mut c_void) -> u32 {
    let this = this as *mut YelloudApo;
    let remaining = (*this).refs.fetch_sub(1, Ordering::AcqRel) - 1;
    if remaining == 0 {
        drop(Box::from_raw(this));
    }
    remaining
}

impl YelloudApo {
    /// Allocates the object with one reference and returns its non-delegating `IUnknown`.
    fn create(outer: Option<&IUnknown>) -> *mut c_void {
        ACTIVE_OBJECTS.fetch_add(1, Ordering::SeqCst);
        let this = Box::into_raw(Box::new(Self {
            unknown: &UNKNOWN_VTBL,
            apo: &APO_VTBL,
            config: &CONFIG_VTBL,
            rt: &RT_VTBL,
            effects: &EFFECTS_VTBL,
            refs: AtomicU32::new(1),
            outer: outer.map_or(null_mut(), |o| o.as_raw()),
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
        let st = unsafe { self.state_mut() };
        if let Some(engine) = st.engine.as_mut() {
            engine.reset();
        }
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
        let st = unsafe { self.state_mut() };
        st.initialized = true;
        let init = unsafe { init_fields(cbdatasize, pbydata) };
        st.output = init.and_then(output_id).unwrap_or(OutputId::UNKNOWN);
        st.switched_off = init.is_some_and(switched_off);
        if st.shm.is_none() {
            st.shm = ShmView::open(false);
        }
        st.claim_output(4);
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

        if fmt.guidFormatType != KSDATAFORMAT_SUBTYPE_IEEE_FLOAT
            || fmt.dwBytesPerSampleContainer != 4
            || fmt.dwSamplesPerFrame == 0
            || fmt.dwSamplesPerFrame > 16
            || fmt.fFramesPerSecond < 8000.0
            || fmt.fFramesPerSecond > 384000.0
        {
            return Err(APOERR_FORMAT_NOT_SUPPORTED.into());
        }

        if let Some(opp) = poppositeformat {
            let mut opp_fmt = UNCOMPRESSEDAUDIOFORMAT::default();
            unsafe { opp.GetUncompressedAudioFormat(&mut opp_fmt)? };
            if (opp_fmt.fFramesPerSecond - fmt.fFramesPerSecond).abs() > 0.5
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
        let st = unsafe { self.state_mut() };
        if !st.initialized {
            return Err(APOERR_NOT_INITIALIZED.into());
        }
        Ok(st.channels as u32)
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
        let st = unsafe { self.state_mut() };
        if !st.initialized {
            return Err(APOERR_NOT_INITIALIZED.into());
        }
        if st.locked {
            return Err(APOERR_APO_LOCKED.into());
        }
        if u32numinputconnections != 1
            || u32numoutputconnections != 1
            || ppinputconnections.is_null()
            || ppoutputconnections.is_null()
        {
            return Err(E_INVALIDARG.into());
        }

        unsafe {
            let in_desc = &*(*ppinputconnections);
            let out_desc = &*(*ppoutputconnections);

            if let Some(fmt_iface) = in_desc.pFormat.as_ref() {
                let mut fmt = UNCOMPRESSEDAUDIOFORMAT::default();
                fmt_iface.GetUncompressedAudioFormat(&mut fmt)?;
                if let Some(out_iface) = out_desc.pFormat.as_ref() {
                    // APOProcess copies `input channels * frames` samples to the output buffer,
                    // so a narrower output would be overrun.
                    let mut out_fmt = UNCOMPRESSEDAUDIOFORMAT::default();
                    out_iface.GetUncompressedAudioFormat(&mut out_fmt)?;
                    if out_fmt.dwSamplesPerFrame != fmt.dwSamplesPerFrame {
                        return Err(APOERR_FORMAT_NOT_SUPPORTED.into());
                    }
                }
                st.sample_rate = (fmt.fFramesPerSecond as f64).clamp(8000.0, 384000.0);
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
        st.locked = true;
        record_stage(6);
        apo_log(&format!("LockForProcess OK: sr={} ch={}", st.sample_rate, st.channels));
        Ok(())
    }

    fn UnlockForProcess(&self) -> windows_core::Result<()> {
        let st = unsafe { self.state_mut() };
        st.locked = false;
        st.engine = None;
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

        let st = unsafe { self.state_mut() };
        let in_prop = unsafe { &*(*ppinputconnections) };
        let out_prop = unsafe { &mut *(*ppoutputconnections) };

        let frames = in_prop.u32ValidFrameCount as usize;
        out_prop.u32ValidFrameCount = in_prop.u32ValidFrameCount;

        let samples = frames * st.channels.max(1);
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

        let buffer = unsafe {
            let out = out_prop.pBuffer as *mut f32;
            if silent {
                // What is in a buffer marked as silent is undefined.
                std::ptr::write_bytes(out, 0, samples);
            } else if out_prop.pBuffer != in_prop.pBuffer {
                copy_nonoverlapping(in_prop.pBuffer as *const f32, out, samples);
            }
            std::slice::from_raw_parts_mut(out, samples)
        };
        if st.switched_off {
            return;
        }

        // Lazily retry opening shared state if installer created it after audiodg started
        if st.shm.is_none() {
            st.shm_retry_counter = st.shm_retry_counter.wrapping_add(1);
            if st.shm_retry_counter.is_multiple_of(100) {
                st.shm = ShmView::open(false);
                st.claim_output(6);
            }
        }

        if !asleep {
            st.refresh_params();
            if let Some(engine) = st.engine.as_mut() {
                engine.process(buffer);
            }
        }
        if let Some(output) = st.output() {
            if let Some(m) = st.engine.as_ref().filter(|_| !asleep).map(BoosterEngine::meters) {
                for (field, value) in [
                    (&output.input_lufs_bits, m.input_momentary_lufs),
                    (&output.output_lufs_bits, m.output_momentary_lufs),
                    (&output.short_term_lufs_bits, m.output_short_term_lufs),
                    (&output.true_peak_dbtp_bits, m.output_true_peak_dbtp),
                    (&output.agc_gain_db_bits, m.agc_gain_db),
                    (&output.limiter_gr_db_bits, m.limiter_gr_db),
                ] {
                    field.store(value.to_bits(), Ordering::Relaxed);
                }
            }
            // Keeps moving in silence, so the app can tell "attached, but silent" from "not
            // attached".
            output.stage.store(STAGE_PROCESSING, Ordering::Relaxed);
            output.heartbeat.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn CalcInputFrames(&self, u32outputframecount: u32) -> u32 {
        u32outputframecount
    }

    fn CalcOutputFrames(&self, u32inputframecount: u32) -> u32 {
        u32inputframecount
    }
}

#[implement(IClassFactory)]
struct ApoClassFactory;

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
            ACTIVE_OBJECTS.fetch_add(1, Ordering::SeqCst);
        } else {
            ACTIVE_OBJECTS.fetch_sub(1, Ordering::SeqCst);
        }
        Ok(())
    }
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
    let factory: IClassFactory = ApoClassFactory.into();
    let hr = factory.query(&*riid, ppv);
    if hr.is_err() {
        return E_NOINTERFACE;
    }
    S_OK
}

#[no_mangle]
pub extern "system" fn DllCanUnloadNow() -> HRESULT {
    if ACTIVE_OBJECTS.load(Ordering::SeqCst) == 0 {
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

// Keep unused lint quiet
const _: fn() = || {
    let _ = APO_BUFFER_FLAGS(0);
    let _ = E_NOTIMPL;
    let _ = HMODULE(null_mut());
    let _ = PCWSTR::null();
};
