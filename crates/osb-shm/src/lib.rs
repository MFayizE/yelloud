//! Cross-process lock-free memory-mapped state (`C:\ProgramData\OpenSoundBooster\state.shm`)
//! shared between `audiodg.exe` (`osb_win_apo.dll`) and `open-sound-booster-app.exe`.

use std::path::Path;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_SHARE_DELETE,
    FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_ALWAYS, OPEN_EXISTING,
};
use windows::Win32::System::Memory::{
    CreateFileMappingW, MapViewOfFile, UnmapViewOfFile, FILE_MAP_ALL_ACCESS,
    MEMORY_MAPPED_VIEW_ADDRESS, PAGE_READWRITE,
};

pub const SHM_DIR: &str = r"C:\ProgramData\OpenSoundBooster";
pub const SHM_PATH: &str = r"C:\ProgramData\OpenSoundBooster\state.shm";
pub const SHM_MAGIC: u32 = 0x4F53_4231; // "OSB1"
pub const SHM_VERSION: u32 = 3;
/// Version 0.1 of the app. Its settings sit at the same offsets and are carried over.
const SHM_VERSION_WITH_SAME_SETTINGS: u32 = 2;
const SHM_SIZE: usize = 4096;
const MAX_OUTPUTS: usize = 62;

/// `apo_stage` / `OutputState::stage` once audio is being processed.
pub const STAGE_PROCESSING: u32 = 7;

/// Identifies a playback device: the GUID in its Core Audio device ID and registry key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct OutputId(u128);

impl OutputId {
    /// Stands in for a device Windows did not name when it created the APO.
    pub const UNKNOWN: Self = Self(u128::MAX);

    /// Accepts a bare `{guid}` as well as a full ID such as `{0.0.0.00000000}.{guid}`.
    pub fn parse(text: &str) -> Option<Self> {
        let guid = text.trim().strip_suffix('}')?.rsplit('{').next()?;
        let hex: String = guid.chars().filter(|c| *c != '-').collect();
        if guid.len() != 36 || hex.len() != 32 {
            return None;
        }
        u128::from_str_radix(&hex, 16).ok().filter(|v| *v != 0).map(Self)
    }
}

/// Meters and life signs of one playback device, written by the APO.
#[repr(C)]
pub struct OutputState {
    id_high: AtomicU64,
    id_low: AtomicU64,
    pub input_lufs_bits: AtomicU32,
    pub output_lufs_bits: AtomicU32,
    pub short_term_lufs_bits: AtomicU32,
    pub true_peak_dbtp_bits: AtomicU32,
    pub agc_gain_db_bits: AtomicU32,
    pub limiter_gr_db_bits: AtomicU32,
    pub sample_rate: AtomicU32,
    pub channels: AtomicU32,
    pub stage: AtomicU32,
    _pad: u32,
    /// Counts processed buffers, silent ones included. Only a *moving* heartbeat means anything:
    /// the file outlives reboots.
    pub heartbeat: AtomicU64,
}

impl OutputState {
    fn id(&self) -> u128 {
        ((self.id_high.load(Ordering::Acquire) as u128) << 64)
            | self.id_low.load(Ordering::Acquire) as u128
    }

    fn clear(&self) {
        self.id_low.store(0, Ordering::Relaxed);
        self.id_high.store(0, Ordering::Release);
        self.reset_meters();
        for field in [&self.sample_rate, &self.channels, &self.stage] {
            field.store(0, Ordering::Relaxed);
        }
        self.heartbeat.store(0, Ordering::Relaxed);
    }

    fn reset_meters(&self) {
        for (field, value) in [
            (&self.input_lufs_bits, -70.0_f32),
            (&self.output_lufs_bits, -70.0),
            (&self.short_term_lufs_bits, -70.0),
            (&self.true_peak_dbtp_bits, -120.0),
            (&self.agc_gain_db_bits, 0.0),
            (&self.limiter_gr_db_bits, 0.0),
        ] {
            field.store(value.to_bits(), Ordering::Relaxed);
        }
    }
}

#[repr(C)]
pub struct OsbShmState {
    pub magic: AtomicU32,
    pub version: AtomicU32,

    // Control parameters (written by UI, read by APO)
    pub volume_percent_bits: AtomicU32,
    pub preset_id: AtomicU32,
    pub bypass: AtomicBool,
    pub _pad: [u8; 3],
    pub ceiling_dbtp_bits: AtomicU32,

    /// How far Windows got with loading the APO the last time, for any device.
    pub apo_stage: AtomicU32,
    _pad2: u32,

    outputs: [OutputState; MAX_OUTPUTS],
}

const _: () = assert!(std::mem::size_of::<OsbShmState>() <= SHM_SIZE);

impl OsbShmState {
    pub fn init_defaults(&self) {
        let keep_settings = self.magic.load(Ordering::Acquire) == SHM_MAGIC
            && self.version.load(Ordering::Acquire) == SHM_VERSION_WITH_SAME_SETTINGS;
        if !keep_settings {
            self.volume_percent_bits
                .store(100.0_f32.to_bits(), Ordering::Relaxed);
            self.preset_id.store(0, Ordering::Relaxed);
            self.bypass.store(false, Ordering::Relaxed);
            self.ceiling_dbtp_bits
                .store((-0.5_f32).to_bits(), Ordering::Relaxed);
        }
        self.apo_stage.store(0, Ordering::Relaxed);
        self.outputs.iter().for_each(OutputState::clear);
        self.magic.store(SHM_MAGIC, Ordering::Release);
        self.version.store(SHM_VERSION, Ordering::Release);
    }

    pub fn output(&self, id: OutputId) -> Option<&OutputState> {
        self.outputs.iter().find(|o| o.id() == id.0)
    }

    /// Finds the block of a device, or sets one up. `None` when the table is full.
    pub fn claim_output(&self, id: OutputId) -> Option<&OutputState> {
        if let Some(found) = self.output(id) {
            return Some(found);
        }
        let (high, low) = ((id.0 >> 64) as u64, id.0 as u64);
        let mine = self.outputs.iter().find(|o| {
            o.id() == 0
                && o.id_high
                    .compare_exchange(0, high, Ordering::AcqRel, Ordering::Relaxed)
                    .is_ok()
        })?;
        mine.reset_meters();
        mine.id_low.store(low, Ordering::Release);

        // Another instance may have claimed a block for the same device at the same time. Everyone
        // settles on the first one.
        let first = self.output(id)?;
        if !std::ptr::eq(first, mine) {
            mine.clear();
        }
        Some(first)
    }

    pub fn is_valid(&self) -> bool {
        self.magic.load(Ordering::Acquire) == SHM_MAGIC
            && self.version.load(Ordering::Relaxed) == SHM_VERSION
    }

    pub fn set_volume_percent(&self, v: f32) {
        self.volume_percent_bits
            .store(v.clamp(0.0, 500.0).to_bits(), Ordering::Relaxed);
    }

    pub fn volume_percent(&self) -> f32 {
        f32::from_bits(self.volume_percent_bits.load(Ordering::Relaxed)).clamp(0.0, 500.0)
    }

    pub fn set_preset_id(&self, id: u32) {
        self.preset_id.store(id, Ordering::Relaxed);
    }

    pub fn preset_id(&self) -> u32 {
        self.preset_id.load(Ordering::Relaxed)
    }

    pub fn set_bypass(&self, b: bool) {
        self.bypass.store(b, Ordering::Relaxed);
    }

    pub fn bypass(&self) -> bool {
        self.bypass.load(Ordering::Relaxed)
    }

    pub fn set_ceiling_dbtp(&self, c: f32) {
        self.ceiling_dbtp_bits
            .store(c.clamp(-6.0, -0.05).to_bits(), Ordering::Relaxed);
    }

    pub fn ceiling_dbtp(&self) -> f32 {
        let v = f32::from_bits(self.ceiling_dbtp_bits.load(Ordering::Relaxed));
        if v.is_finite() {
            v.clamp(-6.0, -0.05)
        } else {
            -0.5
        }
    }
}

/// Where the shared state lives. Debug builds can be pointed elsewhere, so tests never touch the
/// settings of an installed copy.
fn state_path() -> String {
    #[cfg(debug_assertions)]
    if let Ok(path) = std::env::var("OSB_STATE_FILE") {
        return path;
    }
    SHM_PATH.to_string()
}

pub struct ShmView {
    file: HANDLE,
    mapping: HANDLE,
    ptr: NonNull<OsbShmState>,
}

unsafe impl Send for ShmView {}
unsafe impl Sync for ShmView {}

impl ShmView {
    /// Open existing shared state file (or create if `create == true`).
    pub fn open(create: bool) -> Option<Self> {
        let path = state_path();
        if !create && !Path::new(&path).exists() {
            return None;
        }
        let wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
        let disp = if create { OPEN_ALWAYS } else { OPEN_EXISTING };

        unsafe {
            let file = CreateFileW(
                PCWSTR(wide.as_ptr()),
                FILE_GENERIC_READ.0 | FILE_GENERIC_WRITE.0,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                None,
                disp,
                FILE_ATTRIBUTE_NORMAL,
                None,
            )
            .ok()?;
            if file == INVALID_HANDLE_VALUE || file.is_invalid() {
                return None;
            }

            let mapping =
                match CreateFileMappingW(file, None, PAGE_READWRITE, 0, SHM_SIZE as u32, None) {
                    Ok(m) if !m.is_invalid() => m,
                    _ => {
                        let _ = CloseHandle(file);
                        return None;
                    }
                };

            let addr = MapViewOfFile(mapping, FILE_MAP_ALL_ACCESS, 0, 0, SHM_SIZE);
            let Some(ptr) = NonNull::new(addr.Value as *mut OsbShmState) else {
                let _ = CloseHandle(mapping);
                let _ = CloseHandle(file);
                return None;
            };

            let view = Self { file, mapping, ptr };
            if create && !view.state().is_valid() {
                view.state().init_defaults();
            }
            Some(view)
        }
    }

    #[inline]
    pub fn state(&self) -> &OsbShmState {
        unsafe { self.ptr.as_ref() }
    }
}

impl Drop for ShmView {
    fn drop(&mut self) {
        unsafe {
            let _ = UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS {
                Value: self.ptr.as_ptr() as *mut _,
            });
            let _ = CloseHandle(self.mapping);
            let _ = CloseHandle(self.file);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blank() -> Box<OsbShmState> {
        unsafe { Box::new(std::mem::zeroed()) }
    }

    #[test]
    fn output_ids_parse_from_both_notations() {
        let guid = "{78090949-2a41-49fd-948a-b1ec2ba1672d}";
        let id = OutputId::parse(guid).unwrap();
        assert_eq!(OutputId::parse(&format!("{{0.0.0.00000000}}.{guid}")), Some(id));
        assert_eq!(OutputId::parse(&guid.to_uppercase()), Some(id));
        for bad in ["", "{}", "{00000000-0000-0000-0000-000000000000}", "{0.0.0.00000000}", "x"] {
            assert_eq!(OutputId::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn each_output_gets_its_own_block() {
        let state = blank();
        state.init_defaults();
        let a = OutputId(1 << 70 | 5);
        let b = OutputId(1 << 70 | 6);
        state.claim_output(a).unwrap().heartbeat.store(9, Ordering::Relaxed);
        state.claim_output(b).unwrap();
        assert_eq!(state.claim_output(a).unwrap().heartbeat.load(Ordering::Relaxed), 9);
        assert_eq!(state.output(b).unwrap().heartbeat.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn a_full_table_is_not_overwritten() {
        let state = blank();
        state.init_defaults();
        for n in 1..=MAX_OUTPUTS as u128 {
            assert!(state.claim_output(OutputId(n << 64 | n)).is_some());
        }
        assert!(state.claim_output(OutputId(u128::MAX - 1)).is_none());
        assert!(state.output(OutputId(1 << 64 | 1)).is_some());
    }

    #[test]
    fn simultaneous_claims_settle_on_one_block() {
        let state = blank();
        state.init_defaults();
        let id = OutputId(7 << 64 | 7);
        std::thread::scope(|s| {
            for _ in 0..8 {
                s.spawn(|| state.claim_output(id).map(|o| o.heartbeat.fetch_add(1, Ordering::Relaxed)));
            }
        });
        assert_eq!(state.outputs.iter().filter(|o| o.id() == id.0).count(), 1);
    }

    #[test]
    fn upgrading_from_version_2_keeps_the_settings() {
        let state = blank();
        state.magic.store(SHM_MAGIC, Ordering::Relaxed);
        state.version.store(2, Ordering::Relaxed);
        state.set_volume_percent(250.0);
        state.set_preset_id(3);
        state.init_defaults();
        assert!(state.is_valid());
        assert_eq!((state.volume_percent(), state.preset_id()), (250.0, 3));
    }
}
