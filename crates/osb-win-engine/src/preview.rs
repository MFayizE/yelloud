//! Built-in live WASAPI Preview Player (plays either a clean harmonic test signal
//! or any `.wav` file directly through `osb-dsp` to your physical speakers/headphones).
//! Allows immediate A/B testing of 0%..500% boost and presets even without a virtual driver.

use crate::bridge::{stereo_f32_format, BridgeError};
use crate::device::{get_device_by_id, ComGuard};
use crate::shared::SharedEngineState;
use hound::{SampleFormat, WavReader};
use osb_dsp::BoosterEngine;
use std::f32::consts::PI;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use windows::core::{w, GUID};
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::{
    IAudioClient, IAudioRenderClient, AUDCLNT_SHAREMODE_SHARED,
    AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
    AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, WAVEFORMATEX,
};
use windows::Win32::System::Com::CLSCTX_ALL;
use windows::Win32::System::Threading::{
    AvRevertMmThreadCharacteristics, AvSetMmThreadCharacteristicsW, CreateEventW, SetEvent,
    WaitForMultipleObjects,
};

pub enum PreviewSource {
    /// Rich acoustic-style multi-harmonic reference tone (-24 dBFS so boost headroom is obvious)
    ReferenceChord,
    /// User-selected WAV file looped cleanly
    WavSamples { samples_stereo: Vec<f32> },
}

impl PreviewSource {
    pub fn from_wav(path: &Path) -> Result<Self, Box<dyn std::error::Error>> {
        let mut reader = WavReader::open(path)?;
        let spec = reader.spec();
        let ch = spec.channels as usize;
        let raw: Vec<f32> = match spec.sample_format {
            SampleFormat::Float => reader.samples::<f32>().collect::<Result<Vec<_>, _>>()?,
            SampleFormat::Int => {
                let scale = (1_i64 << (spec.bits_per_sample - 1)) as f32;
                reader
                    .samples::<i32>()
                    .map(|s| s.map(|v| v as f32 / scale))
                    .collect::<Result<Vec<_>, _>>()?
            }
        };
        let stereo = if ch == 1 {
            raw.iter().flat_map(|&s| [s, s]).collect()
        } else {
            raw
        };
        Ok(Self::WavSamples {
            samples_stereo: stereo,
        })
    }
}

pub struct PreviewPlayer {
    stop_flag: Arc<AtomicBool>,
    stop_event: HANDLE,
    thread: Option<JoinHandle<()>>,
    state: Arc<SharedEngineState>,
}

unsafe impl Send for PreviewPlayer {}

impl PreviewPlayer {
    pub fn start(
        target_device_id: String,
        source: PreviewSource,
        state: Arc<SharedEngineState>,
    ) -> Result<Self, BridgeError> {
        let stop_flag = Arc::new(AtomicBool::new(false));
        let stop_event = unsafe { CreateEventW(None, true, false, None)? };

        let t_stop = Arc::clone(&stop_flag);
        let t_state = Arc::clone(&state);
        let stop_raw = stop_event.0 as usize;

        state.set_running(true);
        state.set_idle_silence(false);

        let handle = thread::Builder::new()
            .name("osb-preview-player".into())
            .spawn(move || {
                let evt = HANDLE(stop_raw as *mut _);
                let _ = run_preview_loop(&target_device_id, source, t_stop, evt, t_state);
            })
            .expect("spawn preview thread");

        Ok(Self {
            stop_flag,
            stop_event,
            thread: Some(handle),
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
        if let Some(h) = self.thread.take() {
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

impl Drop for PreviewPlayer {
    fn drop(&mut self) {
        self.stop();
    }
}

fn run_preview_loop(
    target_id: &str,
    source: PreviewSource,
    stop_flag: Arc<AtomicBool>,
    stop_event: HANDLE,
    state: Arc<SharedEngineState>,
) -> Result<(), BridgeError> {
    let _com = ComGuard::init_mta();
    let mut task_idx = 0_u32;
    let mmcss = unsafe { AvSetMmThreadCharacteristicsW(w!("Pro Audio"), &mut task_idx) }.ok();

    let dev = get_device_by_id(target_id)?;
    let client: IAudioClient = unsafe { dev.Activate(CLSCTX_ALL, None)? };

    let sample_rate = unsafe {
        let mix = client.GetMixFormat()?;
        let sr = (*mix).nSamplesPerSec;
        windows::Win32::System::Com::CoTaskMemFree(Some(mix as *const _));
        sr
    };

    let fmt = stereo_f32_format(sample_rate);
    let audio_event = unsafe { CreateEventW(None, false, false, None)? };

    unsafe {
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

        client.SetEventHandle(audio_event)?;
        let buf_frames = client.GetBufferSize()? as usize;
        let render: IAudioRenderClient = client.GetService()?;

        let mut engine = BoosterEngine::new(sample_rate as f64);
        let mut work_buf = vec![0.0_f32; buf_frames.max(2048) * 2];
        let mut phase = 0_u64;
        let mut wav_idx = 0_usize;

        client.Start()?;
        let handles = [audio_event, stop_event];

        while !stop_flag.load(Ordering::Relaxed) {
            let res = WaitForMultipleObjects(&handles, false, 100);
            if stop_flag.load(Ordering::Relaxed) || res.0 == WAIT_OBJECT_0.0 + 1 {
                break;
            }

            let padding = client.GetCurrentPadding().unwrap_or(0) as usize;
            let avail = buf_frames.saturating_sub(padding);
            if avail == 0 {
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

            let block = &mut work_buf[..avail * 2];
            match &source {
                PreviewSource::ReferenceChord => {
                    for frame in block.chunks_exact_mut(2) {
                        let t = (phase as f32) / (sample_rate as f32);
                        // Warm -24 dBFS chord with gentle modulation so LUFS/AGC & boost are clearly audible
                        let mod_env = 0.65 + 0.35 * (2.0 * PI * 0.4 * t).sin();
                        let s = 0.055
                            * mod_env
                            * (0.50 * (2.0 * PI * 220.0 * t).sin()
                                + 0.30 * (2.0 * PI * 329.63 * t).sin()
                                + 0.20 * (2.0 * PI * 440.0 * t).sin());
                        frame[0] = s;
                        frame[1] = s;
                        phase += 1;
                    }
                }
                PreviewSource::WavSamples { samples_stereo } => {
                    if samples_stereo.is_empty() {
                        block.fill(0.0);
                    } else {
                        for frame in block.chunks_exact_mut(2) {
                            frame[0] = samples_stereo[wav_idx];
                            frame[1] = samples_stereo[(wav_idx + 1) % samples_stereo.len()];
                            wav_idx = (wav_idx + 2) % samples_stereo.len();
                        }
                    }
                }
            }

            // With the APO attached the tone is boosted downstream; doing it here too would apply
            // the volume twice.
            if !state.system_apo_active() {
                engine.process_interleaved_stereo(block);
            }

            if let Ok(ptr) = render.GetBuffer(avail as u32) {
                let out = std::slice::from_raw_parts_mut(ptr as *mut f32, avail * 2);
                out.copy_from_slice(block);
                let _ = render.ReleaseBuffer(avail as u32, 0);
            }
            state.publish_meters(engine.meters(), 50.0, 0.0);
        }

        let _ = client.Stop();
        let _ = CloseHandle(audio_event);
    }

    if let Some(h) = mmcss {
        unsafe {
            let _ = AvRevertMmThreadCharacteristics(h);
        }
    }
    state.set_running(false);
    Ok(())
}
