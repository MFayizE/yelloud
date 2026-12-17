//! Measured corrections for thousands of headphones, from the AutoEq project. They are part of the
//! program, so nothing is ever looked up online. `scripts/build-headphones.py` describes the file.

use crate::settings::{Band, Shape, Tuning};
use serde::Serialize;
use std::sync::Mutex;

static DATA: &[u8] = include_bytes!("../data/headphones.bin");
const BANDS: usize = 10;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Headphone {
    pub id: usize,
    pub name: &'static str,
    /// Who measured it.
    pub by: &'static str,
    pub form: &'static str,
}

/// Reads the file from front to back.
struct Reader(&'static [u8]);

impl Reader {
    fn take(&mut self, n: usize) -> &'static [u8] {
        let (taken, rest) = self.0.split_at(n);
        self.0 = rest;
        taken
    }
    fn byte(&mut self) -> u8 {
        self.take(1)[0]
    }
    fn word(&mut self) -> u16 {
        let b = self.take(2);
        u16::from_le_bytes([b[0], b[1]])
    }
    fn text(&mut self) -> &'static str {
        let n = self.byte() as usize;
        std::str::from_utf8(self.take(n)).unwrap_or("")
    }
}

/// Calls `each` with a headphone, the place of its maker in the order of trust, and a reader for
/// its filters.
fn for_each(mut each: impl FnMut(Headphone, u8, Reader)) {
    let mut r = Reader(&DATA[4..]);
    let makers: Vec<&str> = (0..r.byte()).map(|_| r.text()).collect();
    let count = r.take(4).try_into().map_or(0, u32::from_le_bytes) as usize;
    for id in 0..count {
        let name = r.text();
        let maker = r.byte();
        let form = ["over-ear", "in-ear", "earbuds"][r.byte() as usize];
        let filters = Reader(r.take(1 + 6 * BANDS));
        each(Headphone { id, name, by: makers[maker as usize], form }, maker, filters);
    }
}

pub fn tuning(id: usize) -> Option<Tuning> {
    let mut found = None;
    for_each(|h, _, mut r| {
        if h.id != id {
            return;
        }
        let preamp_db = r.byte() as f32 / -10.0;
        let bands = (0..BANDS).map(|_| {
            let (hz, db, q) = (r.word(), r.word() as i16, r.word());
            Band {
                shape: [Shape::Bell, Shape::Bell, Shape::LowShelf, Shape::HighShelf][(q >> 14) as usize],
                hz: hz as f32,
                db: db as f32 / 10.0,
                q: (q & 0x3FFF) as f32 / 100.0,
            }
        });
        found = Some(Tuning {
            headphone: h.name.into(),
            by: h.by.into(),
            preamp_db,
            bands: bands.collect(),
        });
    });
    found
}

/// Splits into words, and those where letters meet digits, so that "WH-1000XM4", "wh1000 xm4" and
/// "WH 1000XM4" are all the same.
fn words(text: &str) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    let mut before = None;
    for c in text.chars().flat_map(char::to_lowercase) {
        let kind = c.is_alphanumeric().then(|| c.is_numeric());
        if kind.is_some() {
            if kind != before {
                words.push(String::new());
            }
            words.last_mut().unwrap().push(c);
        }
        before = kind;
    }
    words
}

/// Best matches first. Every word has to occur, at least its beginning.
pub fn find(query: &str, limit: usize) -> Vec<Headphone> {
    let wanted = words(query);
    if wanted.is_empty() {
        return Vec::new();
    }
    let mut found = Vec::new();
    for_each(|h, maker, _| {
        let mut there = words(h.name);
        let matches = wanted.iter().all(|w| {
            // Whole words first, so "pro 2" does not use up the "2" of "2020".
            let at = there.iter().position(|t| t == w);
            let at = at.or_else(|| there.iter().position(|t| t.starts_with(w.as_str())));
            at.map(|i| there.swap_remove(i)).is_some()
        });
        if matches {
            // What is left over is what nobody asked for.
            found.push(((there.len(), maker, h.name.len()), h));
        }
    });
    found.sort_by_key(|(rank, h)| (*rank, h.id));
    found.into_iter().take(limit).map(|(_, h)| h).collect()
}

/// A guess from the name of a Bluetooth headphone, like "Headphones (JBL Live 770NC)".
pub fn guess(device: &str) -> Option<Headphone> {
    let name = device.split_once('(').map_or(device, |(_, rest)| rest.trim_end_matches(')'));
    let words = words(name);
    // "Headphones" or "Headset 2" could be anything.
    let telling = words.len() >= 3 || (words.len() == 2 && name.chars().any(|c| c.is_numeric()));
    let generic = ["audio", "usb", "realtek", "nvidia", "high", "device"];
    if !telling || words.iter().any(|w| generic.contains(&w.as_str())) {
        return None;
    }
    find(name, 1).into_iter().next()
}

/// The guess for the device in use. Going through all names takes too long to do every second.
pub fn guess_once(device: &str) -> Option<Headphone> {
    static LAST: Mutex<Option<(String, Option<Headphone>)>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    match &*last {
        Some((name, guess)) if name == device => guess.clone(),
        _ => {
            let guess = guess(device);
            *last = Some((device.to_string(), guess.clone()));
            guess
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn best(query: &str) -> &'static str {
        find(query, 1).first().map_or("nothing", |h| h.name)
    }

    #[test]
    fn it_is_found_however_it_is_written() {
        for query in ["WH-1000XM4", "wh1000xm4", "sony wh 1000 xm4", "xm4 wh"] {
            assert!(best(query).contains("WH-1000XM4"), "{query}: {}", best(query));
        }
        assert_eq!(best("hd600"), "Sennheiser HD 600");
        assert_eq!(best("jbl live 770"), "JBL Live 770NC");
        assert_eq!(best("no such headphone"), "nothing");
        assert!(find("  ", 10).is_empty());
    }

    #[test]
    fn the_most_careful_measurement_comes_first() {
        let all = find("Sennheiser HD 600", 10);
        assert_eq!(all[0].by, "oratory1990");
        assert!(all.len() > 3);
    }

    #[test]
    fn a_correction_is_read_as_it_was_written() {
        let all = find("JBL Live 770NC ANC on", 5);
        let t = tuning(all.iter().find(|h| h.by == "Filk").unwrap().id).unwrap();
        assert_eq!((t.preamp_db, t.bands.len()), (-3.9, 10));
        assert_eq!(t.bands[0], Band { shape: Shape::LowShelf, hz: 105.0, db: -2.8, q: 0.7 });
        assert_eq!(t.bands[5], Band { shape: Shape::HighShelf, hz: 10_000.0, db: -3.1, q: 0.7 });
        assert_eq!(t.bands[9], Band { shape: Shape::Bell, hz: 6598.0, db: -1.3, q: 6.0 });
    }

    #[test]
    fn every_entry_can_be_read() {
        let mut count = 0;
        for_each(|h, _, _| {
            assert!(!h.name.is_empty() && !h.by.is_empty());
            count += 1;
        });
        assert!(count > 8000);
        assert!(tuning(count - 1).is_some() && tuning(count).is_none());
    }

    #[test]
    fn bluetooth_names_lead_to_a_guess_and_generic_ones_do_not() {
        assert_eq!(guess("Headphones (JBL Live 770NC)").unwrap().name, "JBL Live 770NC");
        assert!(guess("Headphones (WH-1000XM4)").unwrap().name.contains("WH-1000XM4"));
        for generic in ["Speakers (Realtek(R) Audio)", "Headphones", "Headset (2- USB Audio Device)"] {
            assert_eq!(guess(generic), None, "{generic}");
        }
    }
}
