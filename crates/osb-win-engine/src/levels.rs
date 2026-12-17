//! How loud devices are right now, across all programs.

use crate::device::{get_device_by_id, ComGuard, DeviceError};
use windows::Win32::Media::Audio::Endpoints::IAudioMeterInformation;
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
