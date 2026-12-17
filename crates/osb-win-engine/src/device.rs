//! Finding playback devices.

use thiserror::Error;
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Media::Audio::{
    eMultimedia, eRender, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
    COINIT_MULTITHREADED,
};

#[derive(Debug, Error)]
pub enum DeviceError {
    #[error("Windows COM/Audio error: {0}")]
    Windows(#[from] windows::core::Error),
}

pub(crate) struct ComGuard {
    should_uninit: bool,
}

impl ComGuard {
    pub fn init_mta() -> Self {
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        Self {
            should_uninit: hr.is_ok(),
        }
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.should_uninit {
            unsafe { CoUninitialize() };
        }
    }
}

pub(crate) unsafe fn pwstr_to_string_and_free(ptr: PWSTR) -> String {
    if ptr.is_null() {
        return String::new();
    }
    let s = ptr.to_string().unwrap_or_default();
    CoTaskMemFree(Some(ptr.0 as *const _));
    s
}

/// Core Audio ID of the device Windows plays to by default.
pub fn default_render_id() -> Result<String, DeviceError> {
    let _com = ComGuard::init_mta();
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let device = enumerator.GetDefaultAudioEndpoint(eRender, eMultimedia)?;
        Ok(pwstr_to_string_and_free(device.GetId()?))
    }
}

pub fn get_device_by_id(device_id: &str) -> Result<IMMDevice, DeviceError> {
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let wide: Vec<u16> = device_id.encode_utf16().chain(std::iter::once(0)).collect();
        let dev = enumerator.GetDevice(PCWSTR(wide.as_ptr()))?;
        Ok(dev)
    }
}
