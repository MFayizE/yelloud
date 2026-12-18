//! Cross-process lock-free memory-mapped state (`C:\ProgramData\Yelloud\state.shm`)
//! shared between `audiodg.exe` (`yelloud_apo.dll`) and `yelloud.exe`.
//!
//! Every playback device has its own block: the app writes the settings in it, the APO the meters.
//! Nothing is boosted unless the app is running and says so.

mod settings;

pub use settings::OutputSettings;

use yelloud_dsp::BoosterParams;
use std::path::Path;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicU8, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_DIRECTORY,
    FILE_ATTRIBUTE_NORMAL, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_ALWAYS,
    OPEN_EXISTING,
};
use windows::Win32::System::Memory::{
    CreateFileMappingW, MapViewOfFile, UnmapViewOfFile, FILE_MAP_ALL_ACCESS, FILE_MAP_READ,
    MEMORY_MAPPED_VIEW_ADDRESS, PAGE_READONLY, PAGE_READWRITE,
};

pub const SHM_DIR: &str = r"C:\ProgramData\Yelloud";
pub const SHM_PATH: &str = r"C:\ProgramData\Yelloud\state.shm";
pub const SHM_MAGIC: u32 = 0x594C_4431; // "YLD1"
pub const SHM_VERSION: u32 = 1;
const SHM_SIZE: usize = 32 * 1024;
/// The app counts as running this long after its last sign of life.
const ALIVE_FOR_MS: u64 = 10_000;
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

/// One playback device.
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
    pub settings: OutputSettings,
}

impl OutputState {
    fn id(&self) -> u128 {
        ((self.id_high.load(Ordering::Acquire) as u128) << 64)
            | self.id_low.load(Ordering::Acquire) as u128
    }

    fn clear(&self) {
        self.id_low.store(0, Ordering::Release);
        self.reset_meters();
        for field in [&self.sample_rate, &self.channels, &self.stage] {
            field.store(0, Ordering::Relaxed);
        }
        self.heartbeat.store(0, Ordering::Relaxed);
        self.settings.store(&BoosterParams::default());
        self.id_high.store(0, Ordering::Release);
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
pub struct ShmState {
    pub magic: AtomicU32,
    pub version: AtomicU32,

    /// How far Windows got with loading the APO the last time, for any device.
    pub apo_stage: AtomicU32,
    /// The user wants sound to be boosted. Off means that everything passes through untouched.
    /// Stored as a raw byte rather than `AtomicBool` so arbitrary bytes in shared memory can never
    /// violate Rust's `bool` validity invariant.
    boosting: AtomicU8,
    _pad: [u8; 3],
    /// Last sign of life of the app, in milliseconds since 1970.
    app_seen: AtomicU64,

    outputs: [OutputState; MAX_OUTPUTS],
}

const _: () = assert!(std::mem::size_of::<ShmState>() <= SHM_SIZE);

impl ShmState {
    pub fn init_defaults(&self) {
        self.apo_stage.store(0, Ordering::Relaxed);
        self.boosting.store(0, Ordering::Relaxed);
        self.app_seen.store(0, Ordering::Relaxed);
        self.outputs.iter().for_each(OutputState::clear);
        self.magic.store(SHM_MAGIC, Ordering::Release);
        self.version.store(SHM_VERSION, Ordering::Release);
    }

    pub fn output(&self, id: OutputId) -> Option<&OutputState> {
        self.outputs.iter().find(|o| o.id() == id.0)
    }

    /// Waits briefly for any earlier slot in `0..limit` that has claimed `high` and is mid-init
    /// (`id_low == 0`) to finish publishing `id_low` or clear itself. Uses a single shared deadline
    /// across all slots so adversarial half-claimed slots cannot stall callers.
    fn wait_earlier_in_flight(&self, high: u64, low: u64, limit: usize) {
        if low == 0 {
            return;
        }
        let mut deadline: Option<Instant> = None;
        for earlier in &self.outputs[..limit] {
            if earlier.id_high.load(Ordering::Acquire) == high
                && earlier.id_low.load(Ordering::Acquire) == 0
            {
                let limit_at = *deadline.get_or_insert_with(|| Instant::now() + Duration::from_millis(20));
                let mut spins = 0u32;
                while earlier.id_high.load(Ordering::Acquire) == high
                    && earlier.id_low.load(Ordering::Acquire) == 0
                {
                    if spins < 64 {
                        std::hint::spin_loop();
                        spins += 1;
                    } else if Instant::now() >= limit_at {
                        return;
                    } else {
                        std::thread::yield_now();
                    }
                }
            }
        }
    }

    fn settled_output(&self, id: OutputId) -> Option<&OutputState> {
        let idx = self.outputs.iter().position(|o| o.id() == id.0)?;
        let (high, low) = ((id.0 >> 64) as u64, id.0 as u64);
        self.wait_earlier_in_flight(high, low, idx);
        self.output(id)
    }

    /// Finds the block of a device, or sets one up. `None` when the table is full.
    pub fn claim_output(&self, id: OutputId) -> Option<&OutputState> {
        if let Some(found) = self.settled_output(id) {
            return Some(found);
        }
        let (high, low) = ((id.0 >> 64) as u64, id.0 as u64);
        let (mine_idx, mine) = self.outputs.iter().enumerate().find(|(_, o)| {
            o.id() == 0
                && o.id_high
                    .compare_exchange(0, high, Ordering::AcqRel, Ordering::Relaxed)
                    .is_ok()
        })?;
        mine.reset_meters();
        mine.settings.store(&BoosterParams::default());
        mine.id_low.store(low, Ordering::Release);

        // Wait for any earlier slot that is mid-initialization for the same `id_high` so
        // `self.output(id)` deterministically settles on the lowest-index claimant.
        std::sync::atomic::fence(Ordering::SeqCst);
        self.wait_earlier_in_flight(high, low, mine_idx);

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

    /// To be called by the app at least every few seconds, as long as it runs. If it crashes, the
    /// boost must not stay on with nobody there to turn it down.
    pub fn app_is_here(&self, boosting: bool) {
        self.boosting.store(u8::from(boosting), Ordering::Relaxed);
        self.app_seen.store(now_ms(), Ordering::Relaxed);
    }

    /// Whether sound is to be changed at all.
    #[inline]
    pub fn is_boosting(&self) -> bool {
        // The file outlives reboots, and clocks can be set back, so a time in the future is no
        // sign of life either.
        self.boosting.load(Ordering::Relaxed) != 0
            && now_ms().abs_diff(self.app_seen.load(Ordering::Relaxed)) < ALIVE_FOR_MS
    }
}

/// Cheap enough for the audio thread: Windows answers this from shared memory.
fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |t| t.as_millis() as u64)
}

/// Where the shared state lives. Debug builds can be pointed elsewhere, so tests never touch the
/// settings of an installed copy.
fn state_path() -> String {
    #[cfg(debug_assertions)]
    if let Ok(path) = std::env::var("YELLOUD_STATE_FILE") {
        return path;
    }
    SHM_PATH.to_string()
}

pub struct ShmView {
    file: HANDLE,
    mapping: HANDLE,
    ptr: NonNull<ShmState>,
}

unsafe impl Send for ShmView {}
unsafe impl Sync for ShmView {}

impl ShmView {
    /// Open existing shared state file (or create if `create == true`).
    /// Rejects symlinks, junctions, directories, and hardlinked files.
    pub fn open(create: bool) -> Option<Self> {
        Self::open_inner(create, false)
    }

    /// Open existing shared state file read-only (for status/stage inspection without write access).
    pub fn open_readonly() -> Option<Self> {
        Self::open_inner(false, true)
    }

    fn open_inner(create: bool, readonly: bool) -> Option<Self> {
        let path = state_path();
        let file_path = Path::new(&path);
        if let Some(parent) = file_path.parent() {
            if parent.symlink_metadata().ok().is_some_and(|m| m.file_type().is_symlink()) {
                return None;
            }
        }
        if !create && !file_path.exists() {
            return None;
        }
        let wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
        let disp = if create { OPEN_ALWAYS } else { OPEN_EXISTING };
        let desired_access = if readonly {
            FILE_GENERIC_READ.0
        } else {
            FILE_GENERIC_READ.0 | FILE_GENERIC_WRITE.0
        };

        unsafe {
            let file = CreateFileW(
                PCWSTR(wide.as_ptr()),
                desired_access,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                None,
                disp,
                FILE_ATTRIBUTE_NORMAL | FILE_FLAG_OPEN_REPARSE_POINT,
                None,
            )
            .ok()?;
            if file == INVALID_HANDLE_VALUE || file.is_invalid() {
                return None;
            }

            let mut info = BY_HANDLE_FILE_INFORMATION::default();
            if GetFileInformationByHandle(file, &mut info).is_err()
                || (info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT.0) != 0
                || (info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY.0) != 0
                || info.nNumberOfLinks > 1
            {
                let _ = CloseHandle(file);
                return None;
            }
            if readonly {
                let size = ((info.nFileSizeHigh as u64) << 32) | (info.nFileSizeLow as u64);
                if size < SHM_SIZE as u64 {
                    let _ = CloseHandle(file);
                    return None;
                }
            }

            let (protect, map_size, map_access) = if readonly {
                (PAGE_READONLY, 0u32, FILE_MAP_READ)
            } else {
                (PAGE_READWRITE, SHM_SIZE as u32, FILE_MAP_ALL_ACCESS)
            };

            let mapping = match CreateFileMappingW(file, None, protect, 0, map_size, None) {
                Ok(m) if !m.is_invalid() => m,
                _ => {
                    let _ = CloseHandle(file);
                    return None;
                }
            };

            let addr = MapViewOfFile(mapping, map_access, 0, 0, SHM_SIZE);
            let Some(ptr) = NonNull::new(addr.Value as *mut ShmState) else {
                let _ = CloseHandle(mapping);
                let _ = CloseHandle(file);
                return None;
            };

            let view = Self { file, mapping, ptr };
            if create && !readonly && !view.state().is_valid() {
                view.state().init_defaults();
            }
            Some(view)
        }
    }

    #[inline]
    pub fn state(&self) -> &ShmState {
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

    fn blank() -> Box<ShmState> {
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
        for round in 1..=64u128 {
            state.init_defaults();
            let id = OutputId(round << 64 | round);
            let barrier = std::sync::Barrier::new(8);
            std::thread::scope(|s| {
                for _ in 0..8 {
                    s.spawn(|| {
                        barrier.wait();
                        state
                            .claim_output(id)
                            .map(|o| o.heartbeat.fetch_add(1, Ordering::Relaxed))
                    });
                }
            });
            assert_eq!(state.outputs.iter().filter(|o| o.id() == id.0).count(), 1);
            assert_eq!(state.output(id).unwrap().heartbeat.load(Ordering::Relaxed), 8);
        }
    }

    #[test]
    fn nothing_is_boosted_without_the_app() {
        let state = blank();
        state.init_defaults();
        assert!(!state.is_boosting());
        state.app_is_here(true);
        assert!(state.is_boosting());
        state.app_is_here(false);
        assert!(!state.is_boosting(), "switched off");
        state.app_is_here(true);
        for seen in [now_ms() - ALIVE_FOR_MS - 1, now_ms() + 2 * ALIVE_FOR_MS] {
            state.app_seen.store(seen, Ordering::Relaxed);
            assert!(!state.is_boosting(), "the app is gone");
        }
    }

    #[test]
    fn a_new_device_starts_at_its_normal_volume() {
        let state = blank();
        state.init_defaults();
        let output = state.claim_output(OutputId(9 << 64 | 9)).unwrap();
        assert_eq!(output.settings.load(), Some(BoosterParams::default()));
    }

    /// During an update the audio engine still runs the old effect, which holds on to the smaller
    /// state file of its version.
    #[test]
    fn an_old_state_file_in_use_can_be_upgraded() {
        let path = std::env::temp_dir().join(format!("yelloud-upgrade-{}.shm", std::process::id()));
        let mut old = vec![0_u8; 4096];
        for (i, word) in [SHM_MAGIC, SHM_VERSION - 1].into_iter().enumerate() {
            old[i * 4..][..4].copy_from_slice(&word.to_le_bytes());
        }
        std::fs::write(&path, old).unwrap();
        std::env::set_var("YELLOUD_STATE_FILE", &path);

        use std::os::windows::io::AsRawHandle;
        let file = std::fs::OpenOptions::new().read(true).write(true).open(&path).unwrap();
        unsafe {
            let handle = HANDLE(file.as_raw_handle());
            let mapping = CreateFileMappingW(handle, None, PAGE_READWRITE, 0, 4096, None).unwrap();
            let held = MapViewOfFile(mapping, FILE_MAP_ALL_ACCESS, 0, 0, 4096);
            assert!(!held.Value.is_null());

            let view = ShmView::open(true).expect("the file can grow while in use");
            assert!(view.state().is_valid());
            assert!(view.state().claim_output(OutputId(5 << 64 | 5)).is_some());
            // The old effect sees that the file is not for it any more.
            assert_eq!(*(held.Value as *const u32).add(1), SHM_VERSION);

            let _ = UnmapViewOfFile(held);
            let _ = CloseHandle(mapping);
        }
        drop(file);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn non_boolean_byte_in_boosting_is_safe() {
        let state = blank();
        state.init_defaults();
        state.app_seen.store(now_ms(), Ordering::Relaxed);
        state.boosting.store(0x42, Ordering::Relaxed);
        assert!(state.is_boosting());
        state.boosting.store(0, Ordering::Relaxed);
        assert!(!state.is_boosting());
    }

    #[test]
    fn wait_earlier_in_flight_is_bounded_across_many_slots() {
        let state = blank();
        state.init_defaults();
        let high = 0xCAFE_u64;
        for slot in &state.outputs[..30] {
            slot.id_high.store(high, Ordering::Relaxed);
            slot.id_low.store(0, Ordering::Relaxed);
        }
        let started = Instant::now();
        let claimed = state.claim_output(OutputId((high as u128) << 64 | 1));
        assert!(claimed.is_some());
        assert!(
            started.elapsed() < Duration::from_millis(250),
            "shared deadline should prevent multi-second stalls across adversarial slots"
        );
    }
}
