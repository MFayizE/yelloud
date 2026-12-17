//! How loud devices are right now, across all programs.

use crate::device::{get_device_by_id, ComGuard, DeviceError};
use windows::Win32::Media::Audio::Endpoints::{IAudioEndpointVolume, IAudioMeterInformation};
use windows::Win32::Media::Audio::{
    eAll, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator, DEVICE_STATE_ACTIVE,
};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};

/// About -120 dBFS. Dither and our own test signal stay below it.
const AUDIBLE: f32 = 1.0e-6;

unsafe fn peak_of(device: &IMMDevice) -> windows::core::Result<f32> {
    let meter: IAudioMeterInformation = device.Activate(CLSCTX_ALL, None)?;
    meter.GetPeakValue()
}

/// Whether something can be heard on this device at this moment.
pub fn is_playing(device_id: &str) -> Result<bool, DeviceError> {
    let _com = ComGuard::init_mta();
    unsafe { Ok(peak_of(&get_device_by_id(device_id)?)? > AUDIBLE) }
}

/// How far the Windows volume of this device turns sound down, in dB. Zero or below, and nothing
/// at all when it is muted.
pub fn volume_db(device_id: &str) -> Result<Option<f32>, DeviceError> {
    let _com = ComGuard::init_mta();
    unsafe {
        let volume: IAudioEndpointVolume =
            get_device_by_id(device_id)?.Activate(CLSCTX_ALL, None)?;
        Ok((!volume.GetMute()?.as_bool()).then_some(volume.GetMasterVolumeLevel()?))
    }
}

/// Whether any connected device plays or records something at this moment. Recording counts,
/// because someone in a call would notice an interruption just as much.
pub fn anything_in_use() -> Result<bool, DeviceError> {
    let _com = ComGuard::init_mta();
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let devices = enumerator.EnumAudioEndpoints(eAll, DEVICE_STATE_ACTIVE)?;
        for i in 0..devices.GetCount()? {
            if peak_of(&devices.Item(i)?)? > AUDIBLE {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Build machines have no sound, so this only looks where there is some.
    #[test]
    fn the_volume_of_the_device_in_use_can_be_read() {
        if let Ok(id) = crate::device::default_render_id() {
            let volume = volume_db(&id).unwrap();
            assert!(volume.is_none_or(|v| (-200.0..=40.0).contains(&v)), "{volume:?}");
            is_playing(&id).unwrap();
        }
    }
}
