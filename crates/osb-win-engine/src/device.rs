//! Windows MMDevice enumeration, virtual-device detection, and IMMNotificationClient hot-plug watcher.

use serde::{Deserialize, Serialize};
use std::sync::mpsc::Sender;
use thiserror::Error;
use windows::core::{implement, PCWSTR, PWSTR};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::{BOOL, E_FAIL};
use windows::Win32::Media::Audio::{
    eConsole, eMultimedia, eRender, IAudioClient, IMMDevice, IMMDeviceEnumerator,
    IMMNotificationClient, IMMNotificationClient_Impl, MMDeviceEnumerator, DEVICE_STATE,
    DEVICE_STATE_ACTIVE, EDataFlow, ERole,
};
use windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
    COINIT_MULTITHREADED, STGM_READ,
};
use windows::Win32::UI::Shell::PropertiesSystem::PROPERTYKEY;

#[derive(Debug, Error)]
pub enum DeviceError {
    #[error("Windows COM/Audio error: {0}")]
    Windows(#[from] windows::core::Error),
    #[error("No active audio device found")]
    NoDevice,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioDeviceInfo {
    pub id: String,
    pub name: String,
    pub is_default: bool,
    pub is_virtual: bool,
    pub sample_rate: u32,
    pub channels: u16,
}

#[derive(Debug, Clone)]
pub enum DeviceEvent {
    DefaultChanged { device_id: String },
    DeviceAdded { device_id: String },
    DeviceRemoved { device_id: String },
    DeviceStateChanged { device_id: String, state: u32 },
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

pub fn is_virtual_device_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let markers = [
        "open sound booster",
        "virtual audio driver",
        "vb-audio",
        "cable input",
        "voicemeeter",
        "fxsound",
        "virtual speaker",
        "steam streaming",
        "nvidia broadcast",
    ];
    markers.iter().any(|m| lower.contains(m))
}

unsafe fn read_device_info(
    device: &IMMDevice,
    default_id: &str,
) -> Result<AudioDeviceInfo, windows::core::Error> {
    let id_ptr = device.GetId()?;
    let id = pwstr_to_string_and_free(id_ptr);

    let store = device.OpenPropertyStore(STGM_READ)?;
    let prop = store.GetValue(&PKEY_Device_FriendlyName)?;
    let name = match PropVariantToStringAlloc(&prop) {
        Ok(p) => pwstr_to_string_and_free(p),
        Err(_) => String::from("Unknown Audio Device"),
    };

    let (sample_rate, channels) = match device.Activate::<IAudioClient>(CLSCTX_ALL, None) {
        Ok(client) => match client.GetMixFormat() {
            Ok(fmt_ptr) if !fmt_ptr.is_null() => {
                let fmt = *fmt_ptr;
                CoTaskMemFree(Some(fmt_ptr as *const _));
                (fmt.nSamplesPerSec, fmt.nChannels)
            }
            _ => (48_000, 2),
        },
        Err(_) => (48_000, 2),
    };

    Ok(AudioDeviceInfo {
        is_default: id == default_id,
        is_virtual: is_virtual_device_name(&name),
        id,
        name,
        sample_rate,
        channels,
    })
}

pub fn list_render_devices() -> Result<Vec<AudioDeviceInfo>, DeviceError> {
    let _com = ComGuard::init_mta();
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;

        let default_id = enumerator
            .GetDefaultAudioEndpoint(eRender, eMultimedia)
            .and_then(|d| d.GetId())
            .map(|p| pwstr_to_string_and_free(p))
            .unwrap_or_default();

        let collection = enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
        let count = collection.GetCount()?;
        let mut devices = Vec::with_capacity(count as usize);

        for i in 0..count {
            if let Ok(dev) = collection.Item(i) {
                if let Ok(info) = read_device_info(&dev, &default_id) {
                    devices.push(info);
                }
            }
        }
        Ok(devices)
    }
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

pub fn get_default_render_device_info() -> Result<AudioDeviceInfo, DeviceError> {
    let devices = list_render_devices()?;
    devices
        .into_iter()
        .find(|d| d.is_default)
        .ok_or(DeviceError::NoDevice)
}

#[implement(IMMNotificationClient)]
struct NotificationClient {
    tx: Sender<DeviceEvent>,
}

impl IMMNotificationClient_Impl for NotificationClient_Impl {
    fn OnDeviceStateChanged(
        &self,
        pwstrdeviceid: &PCWSTR,
        dwnewstate: DEVICE_STATE,
    ) -> windows::core::Result<()> {
        let id = unsafe { pwstrdeviceid.to_string().unwrap_or_default() };
        let _ = self.tx.send(DeviceEvent::DeviceStateChanged {
            device_id: id,
            state: dwnewstate.0,
        });
        Ok(())
    }

    fn OnDeviceAdded(&self, pwstrdeviceid: &PCWSTR) -> windows::core::Result<()> {
        let id = unsafe { pwstrdeviceid.to_string().unwrap_or_default() };
        let _ = self.tx.send(DeviceEvent::DeviceAdded { device_id: id });
        Ok(())
    }

    fn OnDeviceRemoved(&self, pwstrdeviceid: &PCWSTR) -> windows::core::Result<()> {
        let id = unsafe { pwstrdeviceid.to_string().unwrap_or_default() };
        let _ = self.tx.send(DeviceEvent::DeviceRemoved { device_id: id });
        Ok(())
    }

    fn OnDefaultDeviceChanged(
        &self,
        flow: EDataFlow,
        role: ERole,
        pwstrdefaultdeviceid: &PCWSTR,
    ) -> windows::core::Result<()> {
        if flow == eRender && (role == eMultimedia || role == eConsole) {
            let id = unsafe { pwstrdefaultdeviceid.to_string().unwrap_or_default() };
            let _ = self.tx.send(DeviceEvent::DefaultChanged { device_id: id });
        }
        Ok(())
    }

    fn OnPropertyValueChanged(
        &self,
        _pwstrdeviceid: &PCWSTR,
        _key: &PROPERTYKEY,
    ) -> windows::core::Result<()> {
        Ok(())
    }
}

/// Active RAII registration for Windows `IMMNotificationClient`.
pub struct DeviceWatcher {
    enumerator: IMMDeviceEnumerator,
    client: IMMNotificationClient,
    _com: ComGuard,
}

impl DeviceWatcher {
    pub fn start(tx: Sender<DeviceEvent>) -> Result<Self, DeviceError> {
        let com = ComGuard::init_mta();
        unsafe {
            let enumerator: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let client: IMMNotificationClient = NotificationClient { tx }.into();
            enumerator.RegisterEndpointNotificationCallback(&client)?;
            Ok(Self {
                enumerator,
                client,
                _com: com,
            })
        }
    }
}

impl Drop for DeviceWatcher {
    fn drop(&mut self) {
        unsafe {
            let _ = self
                .enumerator
                .UnregisterEndpointNotificationCallback(&self.client);
        }
    }
}

// Keep unused lint quiet if BOOL/E_FAIL aren't needed elsewhere
const _: fn() = || {
    let _ = BOOL(0);
    let _ = E_FAIL;
};
