//! C-ABI FFI wrapper around `yelloud-dsp` for Windows COM APOs, Linux PipeWire, and macOS CoreAudio HAL.

use yelloud_dsp::presets::Preset;
use yelloud_dsp::{BoosterEngine, BoosterParams, MeterSnapshot};

#[repr(C)]
pub struct YelloudHandle {
    engine: BoosterEngine,
}

#[no_mangle]
pub extern "C" fn yelloud_create(sample_rate: f64) -> *mut YelloudHandle {
    let boxed = Box::new(YelloudHandle {
        engine: BoosterEngine::new(sample_rate, 2),
    });
    Box::into_raw(boxed)
}

/// # Safety
/// `handle` must be a valid pointer returned by `yelloud_create` and not previously freed.
#[no_mangle]
pub unsafe extern "C" fn yelloud_destroy(handle: *mut YelloudHandle) {
    if !handle.is_null() {
        drop(Box::from_raw(handle));
    }
}

/// # Safety
/// `handle` must be valid.
#[no_mangle]
pub unsafe extern "C" fn yelloud_set_sample_rate(handle: *mut YelloudHandle, sample_rate: f64) {
    if let Some(h) = handle.as_mut() {
        let params = *h.engine.params();
        h.engine = BoosterEngine::new(sample_rate, 2);
        h.engine.apply_params(params);
    }
}

/// # Safety
/// `handle` must be valid.
#[no_mangle]
pub unsafe extern "C" fn yelloud_set_params(
    handle: *mut YelloudHandle,
    volume_percent: f32,
    preset_id: u32,
    bypass: u8,
    ceiling_dbtp: f32,
) {
    if let Some(h) = handle.as_mut() {
        h.engine.apply_params(BoosterParams {
            volume_percent,
            preset: Preset::from_id(preset_id),
            bypass: bypass != 0,
            ceiling_dbtp,
            ..Default::default()
        });
    }
}

/// Process stereo interleaved `f32` frames in-place.
/// # Safety
/// `handle` must be valid and `interleaved` must point to at least `frames * 2` floats.
#[no_mangle]
pub unsafe extern "C" fn yelloud_process_interleaved_f32(
    handle: *mut YelloudHandle,
    interleaved: *mut f32,
    frames: usize,
) {
    if let Some(h) = handle.as_mut() {
        if !interleaved.is_null() && frames > 0 {
            let slice = core::slice::from_raw_parts_mut(interleaved, frames * 2);
            h.engine.process(slice);
        }
    }
}

/// # Safety
/// `handle` and `out_meters` must be valid pointers.
#[no_mangle]
pub unsafe extern "C" fn yelloud_get_meters(handle: *const YelloudHandle, out_meters: *mut MeterSnapshot) {
    if let (Some(h), Some(out)) = (handle.as_ref(), out_meters.as_mut()) {
        *out = h.engine.meters();
    }
}
