//! Dual-thread Event-Driven WASAPI Audio Bridge:
//! Virtual Endpoint Loopback Capture -> SPSC Lock-Free Ring Buffer -> PI ASRC -> `osb-dsp` -> Physical Render.

use crate::device::{get_device_by_id, ComGuard, DeviceError};
use crate::resampler::{DriftController, HermiteResampler};
use crate::shared::SharedEngineState;
use osb_dsp::BoosterEngine;
use ringbuf::traits::{Consumer, Observer, Producer, Split};
use ringbuf::HeapRb;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;
use thiserror::Error;
use windows::core::{w, GUID};
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::{
    IAudioCaptureClient, IAudioClient, IAudioRenderClient, AUDCLNT_BUFFERFLAGS_SILENT,
    AUDCLNT_SHAREMODE_EXCLUSIVE, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
    AUDCLNT_STREAMFLAGS_EVENTCALLBACK, AUDCLNT_STREAMFLAGS_LOOPBACK,
    AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, WAVEFORMATEX, WAVEFORMATEXTENSIBLE,
};
use windows::Win32::Media::KernelStreaming::{
    SPEAKER_FRONT_LEFT, SPEAKER_FRONT_RIGHT, WAVE_FORMAT_EXTENSIBLE,
};
use windows::Win32::Media::Multimedia::KSDATAFORMAT_SUBTYPE_IEEE_FLOAT;
use windows::Win32::System::Com::CLSCTX_ALL;
use windows::Win32::System::Threading::{
    AvRevertMmThreadCharacteristics, AvSetMmThreadCharacteristicsW, CreateEventW, SetEvent,
    WaitForMultipleObjects,
};

#[derive(Debug, Error)]
pub enum BridgeError {
    #[error("Source and target audio devices cannot be identical (would cause feedback loop)")]
    SelfLoopbackForbidden,
    #[error("Device error: {0}")]
    Device(#[from] DeviceError),
    #[error("Windows WASAPI error: {0}")]
    Windows(#[from] windows::core::Error),
    #[error("Bridge is already running")]
    AlreadyRunning,
}

#[derive(Debug, Clone)]
pub struct BridgeConfig {
    pub source_device_id: String,
    pub target_device_id: String,
    pub latency_ms: f32,
    pub exclusive_mode: bool,
}

pub(crate) fn stereo_f32_format(sample_rate: u32) -> WAVEFORMATEXTENSIBLE {
    WAVEFORMATEXTENSIBLE {
        Format: WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_EXTENSIBLE as u16,
            nChannels: 2,
            nSamplesPerSec: sample_rate,
            nAvgBytesPerSec: sample_rate * 8,
            nBlockAlign: 8,
            wBitsPerSample: 32,
            cbSize: 22,
        },
        Samples: windows::Win32::Media::Audio::WAVEFORMATEXTENSIBLE_0 {
            wValidBitsPerSample: 32,
        },
        dwChannelMask: SPEAKER_FRONT_LEFT | SPEAKER_FRONT_RIGHT,
        SubFormat: KSDATAFORMAT_SUBTYPE_IEEE_FLOAT,
    }
}

struct HandleGuard(HANDLE);
impl Drop for HandleGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

struct MmcssGuard(HANDLE);
impl MmcssGuard {
    fn enter_pro_audio() -> Self {
        let mut task_index = 0_u32;
        let handle = unsafe { AvSetMmThreadCharacteristicsW(w!("Pro Audio"), &mut task_index) }
            .unwrap_or(HANDLE::default());
        Self(handle)
    }
}
impl Drop for MmcssGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() && !self.0 .0.is_null() {
            unsafe {
                let _ = AvRevertMmThreadCharacteristics(self.0);
            }
        }
    }
}

pub struct AudioBridge {
    stop_flag: Arc<AtomicBool>,
    stop_event: HANDLE,
    capture_thread: Option<JoinHandle<()>>,
    render_thread: Option<JoinHandle<()>>,
    state: Arc<SharedEngineState>,
}

unsafe impl Send for AudioBridge {}

impl AudioBridge {
    pub fn start(
        config: BridgeConfig,
        state: Arc<SharedEngineState>,
    ) -> Result<Self, BridgeError> {
        if config.source_device_id == config.target_device_id {
            return Err(BridgeError::SelfLoopbackForbidden);
        }

        // Negotiate output sample rate from target endpoint
        let target_sample_rate = {
            let _com = ComGuard::init_mta();
            let dev = get_device_by_id(&config.target_device_id)?;
            unsafe {
                let client: IAudioClient = dev.Activate(CLSCTX_ALL, None)?;
                let mix = client.GetMixFormat()?;
                let sr = (*mix).nSamplesPerSec;
                windows::Win32::System::Com::CoTaskMemFree(Some(mix as *const _));
                sr
            }
        };

        let latency_ms = config.latency_ms.clamp(8.0, 60.0);
        let target_frames = ((target_sample_rate as f32) * latency_ms * 0.001).round() as usize;
        let rb_capacity_samples = (target_frames * 4) * 2; // 4x target headroom in stereo samples

        let rb = HeapRb::<f32>::new(rb_capacity_samples.max(4096));
        let (prod, cons) = rb.split();

        let stop_flag = Arc::new(AtomicBool::new(false));
        let stop_event = unsafe { CreateEventW(None, true, false, None)? };

        state.reset_counters();
        state.set_running(true);

        let cap_stop = Arc::clone(&stop_flag);
        let cap_state = Arc::clone(&state);
        let src_id = config.source_device_id.clone();

        let capture_thread = thread::Builder::new()
            .name("osb-wasapi-capture".into())
            .spawn(move || {
                let _ = run_capture_loop(&src_id, target_sample_rate, prod, cap_stop, cap_state);
            })
            .expect("spawn capture thread");

        let ren_stop = Arc::clone(&stop_flag);
        let ren_state = Arc::clone(&state);
        let tgt_id = config.target_device_id.clone();
        let stop_evt_raw = stop_event.0 as usize;
        let exclusive = config.exclusive_mode;

        let render_thread = thread::Builder::new()
            .name("osb-wasapi-render".into())
            .spawn(move || {
                let stop_evt = HANDLE(stop_evt_raw as *mut _);
                let _ = run_render_loop(
                    &tgt_id,
                    target_sample_rate,
                    target_frames,
                    exclusive,
                    cons,
                    ren_stop,
                    stop_evt,
                    ren_state,
                );
            })
            .expect("spawn render thread");

        Ok(Self {
            stop_flag,
            stop_event,
            capture_thread: Some(capture_thread),
            render_thread: Some(render_thread),
            state,
        })
    }

    pub fn stop(&mut self) {
        self.stop_flag.store(true, Ordering::SeqCst);
        if !self.stop_event.is_invalid() {
            unsafe {
                let _ = SetEvent(self.stop_event);
            }
        }
        if let Some(h) = self.capture_thread.take() {
            let _ = h.join();
        }
        if let Some(h) = self.render_thread.take() {
            let _ = h.join();
        }
        if !self.stop_event.is_invalid() {
            unsafe {
                let _ = CloseHandle(self.stop_event);
            }
            self.stop_event = HANDLE::default();
        }
        self.state.set_running(false);
    }
}

impl Drop for AudioBridge {
    fn drop(&mut self) {
        self.stop();
    }
}

fn run_capture_loop(
    source_id: &str,
    sample_rate: u32,
    mut prod: ringbuf::HeapProd<f32>,
    stop_flag: Arc<AtomicBool>,
    state: Arc<SharedEngineState>,
) -> Result<(), BridgeError> {
    let _com = ComGuard::init_mta();
    let _mmcss = MmcssGuard::enter_pro_audio();

    let dev = get_device_by_id(source_id)?;
    let client: IAudioClient = unsafe { dev.Activate(CLSCTX_ALL, None)? };
    let fmt = stereo_f32_format(sample_rate);
    let hns_buffer = 200_000; // 20 ms

    unsafe {
        client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            AUDCLNT_STREAMFLAGS_LOOPBACK
                | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
                | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
            hns_buffer,
            0,
            &fmt.Format as *const WAVEFORMATEX,
            Some(&GUID::zeroed()),
        )?;

        let capture: IAudioCaptureClient = client.GetService()?;
        client.Start()?;

        while !stop_flag.load(Ordering::Relaxed) {
            let mut packet_len = capture.GetNextPacketSize().unwrap_or(0);
            if packet_len == 0 {
                // Loopback endpoints stop emitting packets while idle
                state.set_idle_silence(true);
                thread::sleep(Duration::from_millis(4));
                continue;
            }

            state.set_idle_silence(false);
            while packet_len > 0 && !stop_flag.load(Ordering::Relaxed) {
                let mut data_ptr: *mut u8 = std::ptr::null_mut();
                let mut num_frames = 0_u32;
                let mut flags = 0_u32;

                if capture
                    .GetBuffer(&mut data_ptr, &mut num_frames, &mut flags, None, None)
                    .is_err()
                {
                    break;
                }

                let sample_count = (num_frames as usize) * 2;
                if (flags & (AUDCLNT_BUFFERFLAGS_SILENT.0 as u32)) != 0 || data_ptr.is_null() {
                    for _ in 0..sample_count {
                        if prod.try_push(0.0).is_err() {
                            state.inc_overrun();
                            break;
                        }
                    }
                } else {
                    let slice = std::slice::from_raw_parts(data_ptr as *const f32, sample_count);
                    let pushed = prod.push_slice(slice);
                    if pushed < sample_count {
                        state.inc_overrun();
                    }
                }

                let _ = capture.ReleaseBuffer(num_frames);
                packet_len = capture.GetNextPacketSize().unwrap_or(0);
            }
        }

        let _ = client.Stop();
    }

    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn run_render_loop(
    target_id: &str,
    sample_rate: u32,
    target_frames: usize,
    exclusive_mode: bool,
    mut cons: ringbuf::HeapCons<f32>,
    stop_flag: Arc<AtomicBool>,
    stop_event: HANDLE,
    state: Arc<SharedEngineState>,
) -> Result<(), BridgeError> {
    let _com = ComGuard::init_mta();
    let _mmcss = MmcssGuard::enter_pro_audio();

    let dev = get_device_by_id(target_id)?;
    let client: IAudioClient = unsafe { dev.Activate(CLSCTX_ALL, None)? };
    let fmt = stereo_f32_format(sample_rate);

    let audio_event = HandleGuard(unsafe { CreateEventW(None, false, false, None)? });

    let (share_mode, stream_flags, hns_period) = if exclusive_mode {
        // Attempt low-latency Exclusive mode (bypasses CAudioLimiter); fallback to Shared if rejected
        (
            AUDCLNT_SHAREMODE_EXCLUSIVE,
            AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
            100_000_i64,
        )
    } else {
        (
            AUDCLNT_SHAREMODE_SHARED,
            AUDCLNT_STREAMFLAGS_EVENTCALLBACK
                | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
                | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
            0_i64,
        )
    };

    unsafe {
        if client
            .Initialize(
                share_mode,
                stream_flags,
                hns_period,
                hns_period,
                &fmt.Format as *const WAVEFORMATEX,
                Some(&GUID::zeroed()),
            )
            .is_err()
        {
            // Fallback gracefully to shared mode if exclusive rejected by endpoint
            client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_EVENTCALLBACK
                    | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
                    | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
                0,
                0,
                &fmt.Format as *const WAVEFORMATEX,
                Some(&GUID::zeroed()),
            )?;
        }

        client.SetEventHandle(audio_event.0)?;
        let buffer_frames = client.GetBufferSize()? as usize;
        let render: IAudioRenderClient = client.GetService()?;

        let mut engine = BoosterEngine::new(sample_rate as f64);
        let mut drift = DriftController::new(target_frames);
        let mut resampler = HermiteResampler::new();
        let mut work_buf = vec![0.0_f32; buffer_frames.max(2048) * 2];

        client.Start()?;

        let wait_handles = [audio_event.0, stop_event];

        while !stop_flag.load(Ordering::Relaxed) {
            let wait_res = WaitForMultipleObjects(&wait_handles, false, 100);
            if stop_flag.load(Ordering::Relaxed) || wait_res.0 == WAIT_OBJECT_0.0 + 1 {
                break;
            }

            let padding = if exclusive_mode {
                0
            } else {
                client.GetCurrentPadding().unwrap_or(0) as usize
            };
            let avail_frames = buffer_frames.saturating_sub(padding);
            if avail_frames == 0 {
                continue;
            }

            let params = state.read_params();
            if params.volume_percent != engine.params().volume_percent
                || params.preset != engine.params().preset
                || params.bypass != engine.params().bypass
                || params.ceiling_dbtp != engine.params().ceiling_dbtp
            {
                engine.apply_params(params);
            }

            let fill_frames = cons.occupied_len() / 2;
            let dt = (avail_frames as f64) / (sample_rate as f64);
            let step_ratio = if fill_frames == 0 {
                1.0
            } else {
                drift.update(fill_frames, dt)
            };

            let slice_len = avail_frames * 2;
            let block = &mut work_buf[..slice_len];

            // If virtual source is idle (no app playing), output silence cleanly without counting an error
            if fill_frames < 8 && state.telemetry().is_idle_silence {
                block.fill(0.0);
            } else {
                let ok = resampler.process(block, step_ratio, || {
                    let l = cons.try_pop()?;
                    let r = cons.try_pop()?;
                    Some((l, r))
                });
                if !ok && !state.telemetry().is_idle_silence {
                    state.inc_underrun();
                }
            }

            engine.process_interleaved_stereo(block);

            if let Ok(out_ptr) = render.GetBuffer(avail_frames as u32) {
                let out_slice = std::slice::from_raw_parts_mut(out_ptr as *mut f32, slice_len);
                out_slice.copy_from_slice(block);
                let _ = render.ReleaseBuffer(avail_frames as u32, 0);
            }

            let fill_pct = ((fill_frames as f32) / (target_frames as f32) * 50.0).clamp(0.0, 100.0);
            state.publish_meters(engine.meters(), fill_pct, drift.drift_ppm());
        }

        let _ = client.Stop();
    }

    state.set_running(false);
    Ok(())
}
