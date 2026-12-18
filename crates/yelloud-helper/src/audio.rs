//! The real sound system behind [`crate::keeper::Audio`].

use crate::keeper::Audio;
use yelloud_endpoints::restart_audio_service;
use yelloud_shm::ShmView;
use yelloud_engine::levels::anything_in_use;
use yelloud_engine::selftest::{probe, render_device_id, Probe};
use std::io;
use std::sync::atomic::Ordering;
use std::thread::sleep;
use std::time::Duration;

pub struct WindowsAudio;

/// How far Windows got with loading the APO, or 0 if it never tried.
pub fn load_stage() -> u32 {
    ShmView::open_readonly()
        .filter(|v| v.state().is_valid())
        .map_or(0, |v| v.state().apo_stage.load(Ordering::Relaxed))
}

impl Audio for WindowsAudio {
    fn probe(&self, endpoint: &str, patience: Duration) -> Probe {
        probe(&render_device_id(endpoint), patience)
    }

    fn restart(&self) -> io::Result<()> {
        if let Some(view) = ShmView::open(false).filter(|v| v.state().is_valid()) {
            view.state().apo_stage.store(0, Ordering::Relaxed);
        }
        restart_audio_service()
    }

    fn loaded(&self) -> bool {
        load_stage() > 0
    }
}

/// Looks several times, because the meters only cover the last hundredth of a second. When in
/// doubt, something is playing.
pub fn is_quiet() -> bool {
    (0..5).all(|_| {
        sleep(Duration::from_millis(40));
        matches!(anything_in_use(), Ok(false))
    })
}
