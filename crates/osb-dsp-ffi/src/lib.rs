//! C-ABI FFI wrapper around `osb-dsp` for Windows COM APOs, Linux PipeWire, and macOS CoreAudio HAL.

use osb_dsp::presets::Preset;
use osb_dsp::{BoosterEngine, BoosterParams, MeterSnapshot};

#[repr(C)]
pub struct OsbHandle {
    engine: BoosterEngine,
}

#[no_mangle]
pub extern "C" fn osb_create(sample_rate: f64) -> *mut OsbHandle {
    let boxed = Box::new(OsbHandle {
        engine: BoosterEngine::new(sample_rate),
    });
    Box::into_raw(boxed)
}

/// # Safety
/// `handle` must be a valid pointer returned by `osb_create` and not previously freed.
#[no_mangle]
pub unsafe extern "C" fn osb_destroy(handle: *mut OsbHandle) {
    if !handle.is_null() {
        drop(Box::from_raw(handle));
    }
}

/// # Safety
/// `handle` must be valid.
#[no_mangle]
pub unsafe extern "C" fn osb_set_sample_rate(handle: *mut OsbHandle, sample_rate: f64) {
    if let Some(h) = handle.as_mut() {
        h.engine.set_sample_rate(sample_rate);
    }
}

/// # Safety
/// `handle` must be valid.
#[no_mangle]
pub unsafe extern "C" fn osb_set_params(
    handle: *mut OsbHandle,
    volume_percent: f32,
    preset_id: u32,
    bypass: u8,
    ceiling_dbtp: f32,
) {
    if let Some(h) = handle.as_mut() {
        let preset = match preset_id {
            1 => Preset::LaptopSpeakers,
            2 => Preset::MovieNight,
            3 => Preset::VoiceMeetings,
            4 => Preset::PureUnity,
            _ => Preset::CleanBoost,
        };
        h.engine.apply_params(BoosterParams {
            volume_percent,
            preset,
            bypass: bypass != 0,
            ceiling_dbtp,
        });
    }
}

/// Process stereo interleaved `f32` frames in-place.
/// # Safety
/// `handle` must be valid and `interleaved` must point to at least `frames * 2` floats.
#[no_mangle]
pub unsafe extern "C" fn osb_process_interleaved_f32(
    handle: *mut OsbHandle,
    interleaved: *mut f32,
    frames: usize,
) {
    if let Some(h) = handle.as_mut() {
        if !interleaved.is_null() && frames > 0 {
            let slice = core::slice::from_raw_parts_mut(interleaved, frames * 2);
            h.engine.process_interleaved_stereo(slice);
        }
    }
}

/// # Safety
/// `handle` and `out_meters` must be valid pointers.
#[no_mangle]
pub unsafe extern "C" fn osb_get_meters(handle: *const OsbHandle, out_meters: *mut MeterSnapshot) {
    if let (Some(h), Some(out)) = (handle.as_ref(), out_meters.as_mut()) {
        *out = h.engine.meters();
    }
}
