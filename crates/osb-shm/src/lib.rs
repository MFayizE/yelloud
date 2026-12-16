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
pub const SHM_VERSION: u32 = 2;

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

    // Telemetry (written by APO in audiodg.exe, read by UI)
    pub input_lufs_bits: AtomicU32,
    pub output_lufs_bits: AtomicU32,
    pub short_term_lufs_bits: AtomicU32,
    pub true_peak_dbtp_bits: AtomicU32,
    pub agc_gain_db_bits: AtomicU32,
    pub limiter_gr_db_bits: AtomicU32,
    pub apo_sample_rate: AtomicU32,
    pub apo_channels: AtomicU32,
    pub heartbeat_counter: AtomicU64,
    pub apo_stage: AtomicU32,
}

impl OsbShmState {
    pub fn init_defaults(&self) {
        self.magic.store(SHM_MAGIC, Ordering::Release);
        self.version.store(SHM_VERSION, Ordering::Release);
        self.volume_percent_bits
            .store(100.0_f32.to_bits(), Ordering::Relaxed);
        self.preset_id.store(0, Ordering::Relaxed);
        self.bypass.store(false, Ordering::Relaxed);
        self.ceiling_dbtp_bits
            .store((-0.5_f32).to_bits(), Ordering::Relaxed);
        self.input_lufs_bits
            .store((-70.0_f32).to_bits(), Ordering::Relaxed);
        self.output_lufs_bits
            .store((-70.0_f32).to_bits(), Ordering::Relaxed);
        self.short_term_lufs_bits
            .store((-70.0_f32).to_bits(), Ordering::Relaxed);
        self.true_peak_dbtp_bits
            .store((-120.0_f32).to_bits(), Ordering::Relaxed);
        self.agc_gain_db_bits
            .store(0.0_f32.to_bits(), Ordering::Relaxed);
        self.limiter_gr_db_bits
            .store(0.0_f32.to_bits(), Ordering::Relaxed);
        self.apo_sample_rate.store(0, Ordering::Relaxed);
        self.apo_channels.store(0, Ordering::Relaxed);
        self.heartbeat_counter.store(0, Ordering::Relaxed);
        self.apo_stage.store(0, Ordering::Relaxed);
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
        let path = Path::new(SHM_PATH);
        if !create && !path.exists() {
            return None;
        }
        let wide: Vec<u16> = SHM_PATH.encode_utf16().chain(std::iter::once(0)).collect();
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

            let size = std::mem::size_of::<OsbShmState>() as u32;
            let mapping =
                match CreateFileMappingW(file, None, PAGE_READWRITE, 0, size.max(4096), None) {
                    Ok(m) if !m.is_invalid() => m,
                    _ => {
                        let _ = CloseHandle(file);
                        return None;
                    }
                };

            let addr = MapViewOfFile(mapping, FILE_MAP_ALL_ACCESS, 0, 0, size as usize);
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
