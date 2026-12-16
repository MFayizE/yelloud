//! Native Windows COM Audio Processing Object (`osb_win_apo.dll`) hosted inside `audiodg.exe`.
//!
//! Implements `IAudioProcessingObject`, `IAudioProcessingObjectConfiguration`,
//! `IAudioProcessingObjectRT`, `IAudioSystemEffects`, and `IAudioSystemEffects2`.

use osb_dsp::presets::Preset;
use osb_dsp::{BoosterEngine, BoosterParams};
use osb_shm::ShmView;
use std::cell::UnsafeCell;
use std::ffi::c_void;
use std::ptr::{copy_nonoverlapping, null_mut};
use std::sync::atomic::{AtomicU32, Ordering};
use windows::core::{implement, Interface, GUID, HRESULT, PCWSTR};
use windows::Win32::Foundation::{
    BOOL, CLASS_E_CLASSNOTAVAILABLE, E_INVALIDARG, E_NOINTERFACE, E_NOTIMPL, E_POINTER, HMODULE,
    S_FALSE, S_OK,
};
use windows::Win32::Media::Audio::Apo::{
    APOERR_APO_LOCKED, APOERR_FORMAT_NOT_SUPPORTED, APOERR_NOT_INITIALIZED, APO_BUFFER_FLAGS,
    APO_CONNECTION_DESCRIPTOR, APO_CONNECTION_PROPERTY, APO_FLAG, APO_FLAG_BITSPERSAMPLE_MUST_MATCH,
    APO_FLAG_FRAMESPERSECOND_MUST_MATCH, APO_FLAG_INPLACE, APO_REG_PROPERTIES, BUFFER_SILENT,
    BUFFER_VALID, IAudioMediaType, IAudioProcessingObject, IAudioProcessingObjectConfiguration,
    IAudioProcessingObjectConfiguration_Impl, IAudioProcessingObjectRT,
    IAudioProcessingObjectRT_Impl, IAudioProcessingObject_Impl, IAudioSystemEffects,
    IAudioSystemEffects2, IAudioSystemEffects2_Impl, IAudioSystemEffects_Impl,
    UNCOMPRESSEDAUDIOFORMAT,
};
use windows::Win32::Media::Multimedia::KSDATAFORMAT_SUBTYPE_IEEE_FLOAT;
use windows::Win32::System::Com::{
    CoTaskMemAlloc, IClassFactory, IClassFactory_Impl,
};

/// Unique COM CLSID for Open Sound Booster APO: `{7E5A9B2C-4F18-4D9A-9C3E-8B7F2A1D6E40}`
pub const OSB_APO_CLSID: GUID = GUID::from_u128(0x7e5a9b2c_4f18_4d9a_9c3e_8b7f2a1d6e40);
pub const OSB_APO_CLSID_STR: &str = "{7E5A9B2C-4F18-4D9A-9C3E-8B7F2A1D6E40}";

static ACTIVE_OBJECTS: AtomicU32 = AtomicU32::new(0);

fn record_stage(stage: u32) {
    if let Some(v) = ShmView::open(false) {
        let s = v.state();
        if s.is_valid() {
            s.apo_stage.store(stage, Ordering::Relaxed);
        }
    }
}

fn apo_log(msg: &str) {
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(r"C:\ProgramData\OpenSoundBooster\apo.log")
    {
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

fn preset_from_id(id: u32) -> Preset {
    match id {
        1 => Preset::LaptopSpeakers,
        2 => Preset::MovieNight,
        3 => Preset::VoiceMeetings,
        4 => Preset::PureUnity,
        _ => Preset::CleanBoost,
    }
}

struct ApoState {
    initialized: bool,
    locked: bool,
    sample_rate: f64,
    channels: usize,
    engine: Option<BoosterEngine>,
    shm: Option<ShmView>,
    shm_retry_counter: u32,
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
        }
    }
}

#[implement(
    IAudioProcessingObject,
    IAudioProcessingObjectConfiguration,
    IAudioProcessingObjectRT,
    IAudioSystemEffects2,
    IAudioSystemEffects
)]
struct OpenSoundBoosterApo {
    inner: UnsafeCell<ApoState>,
}

impl OpenSoundBoosterApo {
    fn new() -> Self {
        ACTIVE_OBJECTS.fetch_add(1, Ordering::SeqCst);
        Self {
            inner: UnsafeCell::new(ApoState::default()),
        }
    }

    #[inline]
    unsafe fn state_mut(&self) -> &mut ApoState {
        &mut *self.inner.get()
    }
}

impl Drop for OpenSoundBoosterApo {
    fn drop(&mut self) {
        ACTIVE_OBJECTS.fetch_sub(1, Ordering::SeqCst);
    }
}

impl IAudioSystemEffects_Impl for OpenSoundBoosterApo_Impl {}

impl IAudioSystemEffects2_Impl for OpenSoundBoosterApo_Impl {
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

impl IAudioProcessingObject_Impl for OpenSoundBoosterApo_Impl {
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
            props.clsid = OSB_APO_CLSID;
            props.Flags = APO_FLAG(
                APO_FLAG_INPLACE.0
                    | APO_FLAG_FRAMESPERSECOND_MUST_MATCH.0
                    | APO_FLAG_BITSPERSAMPLE_MUST_MATCH.0,
            );
            copy_utf16_fixed("Open Sound Booster System APO", &mut props.szFriendlyName);
            copy_utf16_fixed("Open Sound Booster Contributors", &mut props.szCopyrightInfo);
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

    fn Initialize(&self, cbdatasize: u32, _pbydata: *const u8) -> windows_core::Result<()> {
        record_stage(4);
        apo_log(&format!("Initialize: cbdatasize={cbdatasize}"));
        let st = unsafe { self.state_mut() };
        st.initialized = true;
        if st.shm.is_none() {
            st.shm = ShmView::open(false);
        }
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

impl IAudioProcessingObjectConfiguration_Impl for OpenSoundBoosterApo_Impl {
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
            let _out_desc = &*(*ppoutputconnections);

            if let Some(fmt_iface) = in_desc.pFormat.as_ref() {
                let mut fmt = UNCOMPRESSEDAUDIOFORMAT::default();
                fmt_iface.GetUncompressedAudioFormat(&mut fmt)?;
                st.sample_rate = (fmt.fFramesPerSecond as f64).clamp(8000.0, 384000.0);
                st.channels = (fmt.dwSamplesPerFrame as usize).clamp(1, 8);
            }
        }

        let mut engine = BoosterEngine::new(st.sample_rate);
        if st.shm.is_none() {
            st.shm = ShmView::open(false);
        }
        if let Some(shm) = st.shm.as_ref() {
            let s = shm.state();
            if s.is_valid() {
                s.apo_sample_rate
                    .store(st.sample_rate as u32, Ordering::Relaxed);
                s.apo_channels.store(st.channels as u32, Ordering::Relaxed);
                engine.apply_params(BoosterParams {
                    volume_percent: s.volume_percent(),
                    preset: preset_from_id(s.preset_id()),
                    bypass: s.bypass(),
                    ceiling_dbtp: s.ceiling_dbtp(),
                });
            }
        }

        st.engine = Some(engine);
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

impl IAudioProcessingObjectRT_Impl for OpenSoundBoosterApo_Impl {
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

        let ch = st.channels.max(1);
        let total_samples = frames * ch;

        if in_prop.u32BufferFlags == BUFFER_SILENT || in_prop.pBuffer == 0 || frames == 0 {
            if out_prop.pBuffer != 0 && out_prop.pBuffer != in_prop.pBuffer && total_samples > 0 {
                unsafe {
                    std::ptr::write_bytes(out_prop.pBuffer as *mut f32, 0, total_samples);
                }
            }
            out_prop.u32BufferFlags = BUFFER_SILENT;
            return;
        }

        out_prop.u32BufferFlags = BUFFER_VALID;
        if out_prop.pBuffer == 0 {
            return;
        }

        unsafe {
            let in_ptr = in_prop.pBuffer as *const f32;
            let out_ptr = out_prop.pBuffer as *mut f32;
            if out_prop.pBuffer != in_prop.pBuffer {
                copy_nonoverlapping(in_ptr, out_ptr, total_samples);
            }

            let Some(engine) = st.engine.as_mut() else {
                return;
            };

            // Lazily retry opening shared state if installer created it after audiodg started
            if st.shm.is_none() {
                st.shm_retry_counter = st.shm_retry_counter.wrapping_add(1);
                if st.shm_retry_counter % 100 == 0 {
                    st.shm = ShmView::open(false);
                }
            }

            if let Some(shm) = st.shm.as_ref() {
                let s = shm.state();
                if s.is_valid() {
                    let vol = s.volume_percent();
                    let preset = preset_from_id(s.preset_id());
                    let bypass = s.bypass();
                    let ceiling = s.ceiling_dbtp();
                    let cur = engine.params();
                    if vol != cur.volume_percent
                        || preset != cur.preset
                        || bypass != cur.bypass
                        || ceiling != cur.ceiling_dbtp
                    {
                        engine.apply_params(BoosterParams {
                            volume_percent: vol,
                            preset,
                            bypass,
                            ceiling_dbtp: ceiling,
                        });
                    }
                }
            }

            let out_slice = std::slice::from_raw_parts_mut(out_ptr, total_samples);
            match ch {
                2 => engine.process_interleaved_stereo(out_slice),
                1 => {
                    for s in out_slice.iter_mut() {
                        let (l, _) = engine.process_frame(*s, *s);
                        *s = l;
                    }
                }
                _ => {
                    // Multichannel (e.g. 5.1/7.1): process FL/FR with full DSP and apply
                    // effective overall gain + soft safety ceiling to remaining channels.
                    for frame in out_slice.chunks_exact_mut(ch) {
                        let in_l = frame[0];
                        let in_r = frame[1];
                        let (out_l, out_r) = engine.process_frame(in_l, in_r);
                        frame[0] = out_l;
                        frame[1] = out_r;

                        let in_mag = in_l.abs().max(in_r.abs());
                        let ratio = if in_mag > 1.0e-4 {
                            (out_l.abs().max(out_r.abs()) / in_mag).clamp(0.0, 5.0)
                        } else if engine.params().bypass {
                            1.0
                        } else {
                            (engine.params().volume_percent * 0.01).clamp(0.0, 4.0)
                        };
                        for c in &mut frame[2..] {
                            *c = (*c * ratio).clamp(-0.94, 0.94);
                        }
                    }
                }
            }

            if let Some(shm) = st.shm.as_ref() {
                let s = shm.state();
                if s.is_valid() {
                    let m = engine.meters();
                    s.input_lufs_bits
                        .store(m.input_momentary_lufs.to_bits(), Ordering::Relaxed);
                    s.output_lufs_bits
                        .store(m.output_momentary_lufs.to_bits(), Ordering::Relaxed);
                    s.short_term_lufs_bits
                        .store(m.output_short_term_lufs.to_bits(), Ordering::Relaxed);
                    s.true_peak_dbtp_bits
                        .store(m.output_true_peak_dbtp.to_bits(), Ordering::Relaxed);
                    s.agc_gain_db_bits
                        .store(m.agc_gain_db.to_bits(), Ordering::Relaxed);
                    s.limiter_gr_db_bits
                        .store(m.limiter_gr_db.to_bits(), Ordering::Relaxed);
                    s.apo_sample_rate
                        .store(st.sample_rate as u32, Ordering::Relaxed);
                    s.apo_channels.store(st.channels as u32, Ordering::Relaxed);
                    s.apo_stage.store(7, Ordering::Relaxed);
                    s.heartbeat_counter.fetch_add(1, Ordering::Relaxed);
                }
            }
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
        if punkouter.is_some() {
            apo_log("CreateInstance: rejected CLASS_E_NOAGGREGATION");
            return Err(windows::Win32::Foundation::CLASS_E_NOAGGREGATION.into());
        }
        if riid.is_null() || ppvobject.is_null() {
            return Err(E_POINTER.into());
        }
        let apo: IAudioProcessingObject = OpenSoundBoosterApo::new().into();
        let hr = unsafe { apo.query(&*riid, ppvobject) };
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
    if *rclsid != OSB_APO_CLSID {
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
    // Registration is managed cleanly by `osb-apo-setup.exe` with full backup/restore.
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
