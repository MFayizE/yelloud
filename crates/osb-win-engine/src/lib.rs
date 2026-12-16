//! Windows WASAPI audio routing engine, ASRC drift controller, device watcher, and preview player.

pub mod bridge;
pub mod device;
pub mod preview;
pub mod resampler;
pub mod shared;
pub mod volume;

pub use bridge::{AudioBridge, BridgeConfig, BridgeError};
pub use device::{
    get_default_render_device_info, list_render_devices, AudioDeviceInfo, DeviceError, DeviceEvent,
    DeviceWatcher,
};
pub use preview::{PreviewPlayer, PreviewSource};
pub use shared::{EngineTelemetry, SharedEngineState};
pub use volume::{get_endpoint_volume, set_endpoint_volume, EndpointVolumeWatcher, VolumeEvent};
