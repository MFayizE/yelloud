//! Windows playback devices: which one is in use, whether it plays, and the APO self-test.

pub mod device;
pub mod levels;
pub mod selftest;

pub use device::{default_render_id, DeviceError};
