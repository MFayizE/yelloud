//! The settings of one device, written by the app while the audio engine may be reading them.

use yelloud_dsp::equalizer::{EqBand, EqKind, EQ_BANDS};
use yelloud_dsp::presets::Preset;
use yelloud_dsp::BoosterParams;
use std::sync::atomic::{fence, AtomicU32, Ordering};

#[repr(C)]
struct Band {
    kind: AtomicU32,
    freq_bits: AtomicU32,
    gain_bits: AtomicU32,
    q_bits: AtomicU32,
}

/// Guarded by a sequence lock, so the reader never waits: it only sees that it has to look again.
#[repr(C)]
pub struct OutputSettings {
    /// Odd while the settings are being written.
    revision: AtomicU32,
    volume_bits: AtomicU32,
    preset: AtomicU32,
    ceiling_bits: AtomicU32,
    night: AtomicU32,
    preamp_bits: AtomicU32,
    _reserved: [u32; 2],
    bands: [Band; EQ_BANDS],
}

impl OutputSettings {
    /// Changes with every [`OutputSettings::store`].
    #[inline]
    pub fn revision(&self) -> u32 {
        self.revision.load(Ordering::Acquire)
    }

    /// Only the app calls this, and only from one thread at a time. `bypass` is not stored: it
    /// applies to all devices.
    pub fn store(&self, p: &BoosterParams) {
        // Also recovers from a writer that was killed half way.
        let writing = self.revision.load(Ordering::Relaxed) | 1;
        self.revision.store(writing, Ordering::Relaxed);
        fence(Ordering::Release);

        let put = |to: &AtomicU32, v: f32| to.store(v.to_bits(), Ordering::Relaxed);
        put(&self.volume_bits, p.volume_percent);
        put(&self.ceiling_bits, p.ceiling_dbtp);
        put(&self.preamp_bits, p.preamp_db);
        self.preset.store(p.preset as u32, Ordering::Relaxed);
        self.night.store(p.night as u32, Ordering::Relaxed);
        for (to, band) in self.bands.iter().zip(&p.bands) {
            to.kind.store(band.kind as u32, Ordering::Relaxed);
            put(&to.freq_bits, band.freq_hz);
            put(&to.gain_bits, band.gain_db);
            put(&to.q_bits, band.q);
        }

        self.revision.store(writing.wrapping_add(1), Ordering::Release);
    }

    /// `None` while the app is in the middle of a change. Just try again later.
    pub fn load(&self) -> Option<BoosterParams> {
        let before = self.revision();
        if before & 1 == 1 {
            return None;
        }
        let get = |from: &AtomicU32| f32::from_bits(from.load(Ordering::Relaxed));
        let mut bands = [EqBand::default(); EQ_BANDS];
        for (band, from) in bands.iter_mut().zip(&self.bands) {
            *band = EqBand {
                kind: EqKind::from_id(from.kind.load(Ordering::Relaxed)),
                freq_hz: get(&from.freq_bits),
                gain_db: get(&from.gain_bits),
                q: get(&from.q_bits),
            };
        }
        let params = BoosterParams {
            volume_percent: get(&self.volume_bits),
            preset: Preset::from_id(self.preset.load(Ordering::Relaxed)),
            bypass: false,
            ceiling_dbtp: get(&self.ceiling_bits),
            night: self.night.load(Ordering::Relaxed) != 0,
            preamp_db: get(&self.preamp_bits),
            bands,
        };
        fence(Ordering::Acquire);
        (self.revision.load(Ordering::Relaxed) == before).then_some(params)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all_equal(v: f32) -> BoosterParams {
        BoosterParams {
            volume_percent: v,
            preset: Preset::MovieNight,
            bypass: false,
            ceiling_dbtp: v,
            night: true,
            preamp_db: v,
            bands: [EqBand { kind: EqKind::HighShelf, freq_hz: v, gain_db: v, q: v }; EQ_BANDS],
        }
    }

    #[test]
    fn settings_survive_the_trip() {
        let settings: OutputSettings = unsafe { std::mem::zeroed() };
        let before = settings.revision();
        settings.store(&all_equal(7.5));
        assert_eq!(settings.load(), Some(all_equal(7.5)));
        assert_ne!(settings.revision(), before);
    }

    #[test]
    fn a_reader_never_sees_half_a_change() {
        let settings: OutputSettings = unsafe { std::mem::zeroed() };
        settings.store(&all_equal(0.0));
        let done = std::sync::atomic::AtomicBool::new(false);
        std::thread::scope(|s| {
            s.spawn(|| {
                (0..200_000).for_each(|i| settings.store(&all_equal(i as f32)));
                done.store(true, Ordering::Relaxed);
            });
            while !done.load(Ordering::Relaxed) {
                if let Some(p) = settings.load() {
                    assert_eq!(p, all_equal(p.volume_percent));
                }
            }
        });
        assert_eq!(settings.load(), Some(all_equal(199_999.0)));
    }

    #[test]
    fn a_writer_killed_half_way_does_not_block_the_next() {
        let settings: OutputSettings = unsafe { std::mem::zeroed() };
        settings.revision.store(41, Ordering::Relaxed);
        assert_eq!(settings.load(), None);
        settings.store(&all_equal(1.0));
        assert_eq!(settings.load(), Some(all_equal(1.0)));
    }
}
