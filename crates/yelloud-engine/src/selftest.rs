//! Finds out whether Windows really runs the APO on a device, without making a sound.
//!
//! Registry entries only say what Windows was asked to do. Drivers and Windows versions differ in
//! what they honour, so the one reliable check is to play something and watch the APO count it.

use crate::device::{get_device_by_id, ComGuard, DeviceError};
use yelloud_shm::{OutputId, ShmView};
use std::sync::atomic::Ordering;
use std::thread::sleep;
use std::time::{Duration, Instant};
use windows::Win32::Media::Audio::{
    IAudioClient, IAudioRenderClient, AUDCLNT_SHAREMODE_SHARED, WAVEFORMATEX, WAVEFORMATEXTENSIBLE,
};
use windows::Win32::Media::KernelStreaming::WAVE_FORMAT_EXTENSIBLE;
use windows::Win32::Media::Multimedia::{KSDATAFORMAT_SUBTYPE_IEEE_FLOAT, WAVE_FORMAT_IEEE_FLOAT};
use windows::Win32::System::Com::{CoTaskMemFree, CLSCTX_ALL};

/// About -180 dBFS: far below what any converter can output even after the largest boost, but not
/// digital silence, which Windows is free to skip processing for.
const INAUDIBLE: f32 = 1.0e-9;
/// Buffers the APO must process before it counts as running.
const ENOUGH_BEATS: u64 = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Probe {
    Running,
    /// Sound was played, but never reached the APO.
    NotRunning,
    /// Nothing could be played, for example because an app has exclusive use of the device.
    /// Says nothing about the APO.
    CouldNotPlay(String),
}

struct Player {
    client: IAudioClient,
    render: IAudioRenderClient,
    frames: u32,
    channels: usize,
    bytes_per_frame: usize,
    is_float: bool,
}

unsafe fn is_ieee_float(format: *const WAVEFORMATEX) -> bool {
    let wf = *format;
    if wf.wFormatTag as u32 == WAVE_FORMAT_IEEE_FLOAT && wf.wBitsPerSample == 32 {
        return true;
    }
    if wf.wFormatTag as u32 == WAVE_FORMAT_EXTENSIBLE
        && wf.cbSize >= 22
        && wf.wBitsPerSample == 32
    {
        let ext = &*(format as *const WAVEFORMATEXTENSIBLE);
        return std::ptr::addr_of!(ext.SubFormat).read_unaligned() == KSDATAFORMAT_SUBTYPE_IEEE_FLOAT;
    }
    false
}

impl Player {
    fn open(device_id: &str) -> Result<Self, DeviceError> {
        unsafe {
            let client: IAudioClient = get_device_by_id(device_id)?.Activate(CLSCTX_ALL, None)?;
            let format = client.GetMixFormat()?;
            let WAVEFORMATEX { nChannels, nBlockAlign, .. } = *format;
            let is_float = is_ieee_float(format);
            let started = client.Initialize(AUDCLNT_SHAREMODE_SHARED, 0, 2_000_000, 0, format, None);
            CoTaskMemFree(Some(format as *const _));
            started?;
            let player = Self {
                render: client.GetService()?,
                frames: client.GetBufferSize()?,
                client,
                channels: nChannels as usize,
                bytes_per_frame: nBlockAlign as usize,
                is_float,
            };
            player.fill()?;
            player.client.Start()?;
            Ok(player)
        }
    }

    fn fill(&self) -> windows::core::Result<()> {
        unsafe {
            let free = self.frames.saturating_sub(self.client.GetCurrentPadding()?);
            if free == 0 {
                return Ok(());
            }
            let buffer = self.render.GetBuffer(free)?;
            let frames = free as usize;
            if self.is_float && self.bytes_per_frame == self.channels * 4 {
                let samples =
                    std::slice::from_raw_parts_mut(buffer as *mut f32, frames * self.channels);
                for (i, s) in samples.iter_mut().enumerate() {
                    *s = if (i / self.channels).is_multiple_of(2) { INAUDIBLE } else { -INAUDIBLE };
                }
            } else {
                std::ptr::write_bytes(buffer, 0, frames * self.bytes_per_frame);
            }
            self.render.ReleaseBuffer(free, 0)
        }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        unsafe {
            let _ = self.client.Stop();
        }
    }
}

/// Core Audio ID of the playback device with this registry key name.
pub fn render_device_id(endpoint: &str) -> String {
    format!("{{0.0.0.00000000}}.{endpoint}")
}

/// Tests one device. `patience` covers the time Windows needs to bring devices back after the
/// audio service was restarted.
pub fn probe(device_id: &str, patience: Duration) -> Probe {
    let Some(output) = OutputId::parse(device_id) else {
        return Probe::CouldNotPlay(format!("unexpected device ID {device_id}"));
    };
    let _com = ComGuard::init_mta();

    let give_up = Instant::now() + patience;
    let player = loop {
        match Player::open(device_id) {
            Ok(player) => break player,
            Err(e) if Instant::now() > give_up => return Probe::CouldNotPlay(e.to_string()),
            Err(_) => sleep(Duration::from_millis(200)),
        }
    };

    let shm = ShmView::open(false);
    let beats = || {
        shm.as_ref()
            .map(ShmView::state)
            .filter(|s| s.is_valid())
            .and_then(|s| s.output(output))
            .map(|o| o.heartbeat.load(Ordering::Relaxed))
    };
    let before = beats().unwrap_or(0);
    let end = Instant::now() + Duration::from_millis(1500);
    while Instant::now() < end {
        if beats().is_some_and(|now| now.wrapping_sub(before) >= ENOUGH_BEATS) {
            return Probe::Running;
        }
        if let Err(e) = player.fill() {
            return Probe::CouldNotPlay(e.to_string());
        }
        sleep(Duration::from_millis(20));
    }
    Probe::NotRunning
}
