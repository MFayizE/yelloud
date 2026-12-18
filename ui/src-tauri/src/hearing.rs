//! An estimate of how much the ears had to take this week.
//!
//! The World Health Organization considers 80 dB for 40 hours a week safe for adults. Every 3 dB
//! more halve the time. A PC cannot measure how loud a headphone is, only how loud the signal is,
//! so this assumes a headphone that reaches 100 dB with loud music at full volume, which is the
//! limit for new ones in Europe.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// Level of a headphone at full volume for a signal of 0 LUFS.
const FULL_SCALE_DB: f32 = 110.0;
const SAFE_DB: f32 = 80.0;
const SAFE_SECONDS: f64 = 40.0 * 3600.0;
/// Far below the safe level, time does not matter.
const HARMLESS_DB: f32 = 65.0;
/// More than that would no longer be easing but turning off.
const MAX_EASE_DB: f32 = -12.0;

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
struct Day {
    /// Share of what is safe in a week.
    share: f64,
    seconds: u32,
}

#[derive(Debug, Default)]
pub struct Hearing {
    path: PathBuf,
    /// By day, counted since 1970.
    days: BTreeMap<u32, Day>,
    unsaved: u32,
    ease_db: f32,
}

/// `loudness`: of the sound that leaves the PC, in LUFS. `volume_db`: how far the volume of the
/// device turns it down.
pub fn estimate_db(loudness: f32, volume_db: f32) -> f32 {
    FULL_SCALE_DB + loudness + volume_db.min(0.0)
}

impl Hearing {
    pub fn open(path: PathBuf) -> Self {
        let text = crate::settings::read_limited(&path).unwrap_or_default();
        Self { days: serde_json::from_str(&text).unwrap_or_default(), path, ..Default::default() }
    }

    /// One second of listening.
    pub fn listen(&mut self, today: u32, level_db: f32) {
        let day = self.days.entry(today).or_default();
        day.seconds += 1;
        if level_db > HARMLESS_DB {
            day.share += 10.0_f64.powf((level_db - SAFE_DB) as f64 / 10.0) / SAFE_SECONDS;
        }
        self.unsaved += 1;
        // Losing a minute does not matter. Writing every second would.
        if self.unsaved >= 60 {
            self.save(today);
        }
    }

    pub fn save(&mut self, today: u32) {
        if self.unsaved == 0 {
            return;
        }
        self.days.retain(|day, _| day + 7 > today);
        if let Ok(text) = serde_json::to_string(&self.days) {
            let _ = crate::settings::write_atomic(&self.path, &text);
        }
        self.unsaved = 0;
    }

    /// Share of the safe amount, and hours, over the last seven days.
    pub fn week(&self, today: u32) -> (f32, f32) {
        let week = self.days.iter().filter(|(day, _)| **day + 7 > today && **day <= today);
        let (share, seconds) = week.fold((0.0, 0), |(s, n), (_, d)| (s + d.share, n + d.seconds));
        (share as f32, seconds as f32 / 3600.0)
    }

    /// Once a week's worth is used up, brings the level down to what can be heard for as long as
    /// one likes. So slowly that it is hardly noticed. `level_db`: `None` when nothing plays.
    /// To be called every second. Returns by how much to turn down.
    pub fn ease(&mut self, today: u32, wanted: bool, level_db: Option<f32>) -> f32 {
        let used_up = self.week(today).0 >= 1.0;
        if !wanted || !used_up {
            self.ease_db = (self.ease_db + 0.5).min(0.0);
        } else if let Some(level) = level_db {
            if level > SAFE_DB {
                self.ease_db = (self.ease_db - 0.05).max(MAX_EASE_DB);
            } else if level < SAFE_DB - 4.0 {
                self.ease_db = (self.ease_db + 0.02).min(0.0);
            }
        }
        self.ease_db
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOUR: u32 = 3600;

    fn after(hours: u32, level_db: f32) -> Hearing {
        let mut h = Hearing { unsaved: 0, ..Default::default() };
        for second in 0..hours * HOUR {
            h.listen(100, level_db);
            h.unsaved = second % 50; // Never reaches the disk.
        }
        h
    }

    #[test]
    fn it_follows_the_guideline() {
        assert!((after(40, 80.0).week(100).0 - 1.0).abs() < 0.01);
        assert!((after(20, 83.0).week(100).0 - 1.0).abs() < 0.01);
        assert!((after(4, 90.0).week(100).0 - 1.0).abs() < 0.01);
        assert_eq!(after(10, 60.0).week(100), (0.0, 10.0));
    }

    #[test]
    fn a_week_later_it_is_forgotten() {
        let h = after(4, 90.0);
        assert!(h.week(106).0 > 0.9);
        assert_eq!(h.week(107), (0.0, 0.0));
    }

    #[test]
    fn it_eases_only_when_wanted_and_needed() {
        let mut fresh = after(1, 80.0);
        assert_eq!(fresh.ease(100, true, Some(95.0)), 0.0, "plenty left");
        let mut full = after(5, 90.0);
        assert_eq!(full.ease(100, false, Some(95.0)), 0.0, "not wanted");

        // Eases until the level is safe, no further, and never at once.
        let first = full.ease(100, true, Some(88.0));
        assert!((-0.1..0.0).contains(&first));
        let mut ease = 0.0;
        for _ in 0..600 {
            ease = full.ease(100, true, Some(88.0 + ease));
        }
        assert!((-8.2..=-7.8).contains(&ease), "{ease}");
        for _ in 0..10_000 {
            ease = full.ease(100, true, Some(120.0));
        }
        assert_eq!(ease, MAX_EASE_DB);
        for _ in 0..30 {
            ease = full.ease(100, false, None);
        }
        assert_eq!(ease, 0.0);
    }

    #[test]
    fn the_estimate_goes_with_signal_and_volume() {
        assert_eq!(estimate_db(-10.0, 0.0), 100.0);
        assert_eq!(estimate_db(-14.0, -16.0), 80.0);
    }
}
