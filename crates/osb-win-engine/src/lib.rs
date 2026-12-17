//! Windows playback devices: listing, change notifications, volume, test tone and APO self-test.

pub mod device;
mod format;
pub mod levels;
pub mod preview;
pub mod selftest;
pub mod shared;
pub mod volume;

pub use device::{
    default_render_id, get_default_render_device_info, list_render_devices, AudioDeviceInfo, DeviceError, DeviceEvent,
    DeviceWatcher,
};
pub use preview::{PreviewPlayer, PreviewSource};
pub use shared::{EngineTelemetry, SharedEngineState};
pub use volume::{get_endpoint_volume, set_endpoint_volume, EndpointVolumeWatcher, VolumeEvent};
