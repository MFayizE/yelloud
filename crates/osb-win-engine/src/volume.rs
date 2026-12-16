//! Endpoint scalar volume & mute control + `IAudioEndpointVolumeCallback` listener.

use crate::device::{get_device_by_id, ComGuard, DeviceError};
use std::sync::mpsc::Sender;
use windows::core::{implement, GUID};
use windows::Win32::Media::Audio::Endpoints::{
    IAudioEndpointVolume, IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl,
};
use windows::Win32::Media::Audio::AUDIO_VOLUME_NOTIFICATION_DATA;
use windows::Win32::System::Com::CLSCTX_ALL;

#[derive(Debug, Clone, Copy)]
pub struct VolumeEvent {
    pub master_volume: f32,
    pub muted: bool,
}

#[implement(IAudioEndpointVolumeCallback)]
struct VolumeCallback {
    tx: Sender<VolumeEvent>,
}

impl IAudioEndpointVolumeCallback_Impl for VolumeCallback_Impl {
    fn OnNotify(&self, pnotify: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> windows::core::Result<()> {
        if let Some(data) = unsafe { pnotify.as_ref() } {
            let _ = self.tx.send(VolumeEvent {
                master_volume: data.fMasterVolume,
                muted: data.bMuted.as_bool(),
            });
        }
        Ok(())
    }
}

pub struct EndpointVolumeWatcher {
    endpoint: IAudioEndpointVolume,
    callback: IAudioEndpointVolumeCallback,
    _com: ComGuard,
}

impl EndpointVolumeWatcher {
    pub fn attach(device_id: &str, tx: Sender<VolumeEvent>) -> Result<Self, DeviceError> {
        let com = ComGuard::init_mta();
        unsafe {
            let dev = get_device_by_id(device_id)?;
            let endpoint: IAudioEndpointVolume = dev.Activate(CLSCTX_ALL, None)?;
            let callback: IAudioEndpointVolumeCallback = VolumeCallback { tx }.into();
            endpoint.RegisterControlChangeNotify(&callback)?;
            Ok(Self {
                endpoint,
                callback,
                _com: com,
            })
        }
    }
}

impl Drop for EndpointVolumeWatcher {
    fn drop(&mut self) {
        unsafe {
            let _ = self.endpoint.UnregisterControlChangeNotify(&self.callback);
        }
    }
}

pub fn get_endpoint_volume(device_id: &str) -> Result<(f32, bool), DeviceError> {
    let _com = ComGuard::init_mta();
    unsafe {
        let dev = get_device_by_id(device_id)?;
        let ep: IAudioEndpointVolume = dev.Activate(CLSCTX_ALL, None)?;
        let vol = ep.GetMasterVolumeLevelScalar()?;
        let muted = ep.GetMute()?.as_bool();
        Ok((vol, muted))
    }
}

pub fn set_endpoint_volume(device_id: &str, scalar: f32, muted: bool) -> Result<(), DeviceError> {
    let _com = ComGuard::init_mta();
    unsafe {
        let dev = get_device_by_id(device_id)?;
        let ep: IAudioEndpointVolume = dev.Activate(CLSCTX_ALL, None)?;
        ep.SetMasterVolumeLevelScalar(scalar.clamp(0.0, 1.0), &GUID::zeroed())?;
        ep.SetMute(muted, &GUID::zeroed())?;
        Ok(())
    }
}
