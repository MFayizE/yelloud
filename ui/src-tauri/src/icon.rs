//! The tray icon is a tiny version of the window: it fills up with the level, and what is above
//! 100% is yellow.

use std::io;
use windows_sys::Win32::UI::HiDpi::{GetDpiForSystem, GetSystemMetricsForDpi};
use windows_sys::Win32::UI::WindowsAndMessaging::SM_CXSMICON;
use winreg::enums::HKEY_CURRENT_USER;
use winreg::RegKey;

const INK: [u8; 3] = [0x15, 0x18, 0x1A];
const LIGHT: [u8; 3] = [0xE8, 0xED, 0xEC];
const LOUD: [u8; 3] = [0xFF, 0xC6, 0x0A];

/// Share of the way up, as in the window: the first 100% take 40% of it.
fn position(level: f32) -> f32 {
    if level <= 100.0 { level / 100.0 * 0.4 } else { 0.4 + (level - 100.0) / 400.0 * 0.6 }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Look {
    pub level: f32,
    pub muted: bool,
    pub paused: bool,
    pub light_taskbar: bool,
    /// Width and height in pixels.
    pub size: u32,
}

/// RGBA, row by row from the top.
pub fn draw(look: Look) -> Vec<u8> {
    let n = look.size as i32;
    let line = (look.size / 16).max(1) as i32;
    let ink = if look.light_taskbar { INK } else { LIGHT };
    let inner = n - 2 * line;
    let rows_at = |level: f32| (position(level) * inner as f32).round() as i32;
    let normal_rows = rows_at(look.level.min(100.0));
    // A little above 100% has to show, even if it is less than a pixel.
    let loud_rows = if look.level > 100.0 { (rows_at(look.level) - rows_at(100.0)).max(1) } else { 0 };

    let mut pixels = Vec::with_capacity((n * n * 4) as usize);
    for y in 0..n {
        for x in 0..n {
            let edge = x < line || y < line || x >= n - line || y >= n - line;
            let from_floor = n - line - 1 - y;
            let color = if edge {
                Some(ink)
            } else if look.muted {
                // Crossed out.
                ((x + y - (n - 1)).abs() <= line / 2).then_some(ink)
            } else if look.paused {
                None
            } else if from_floor < normal_rows {
                Some(ink)
            } else if from_floor < normal_rows + loud_rows {
                Some(LOUD)
            } else {
                None
            };
            match color {
                Some([r, g, b]) => pixels.extend([r, g, b, 255]),
                None => pixels.extend([0, 0, 0, 0]),
            }
        }
    }
    pixels
}

/// Exactly the size Windows shows, so it is not blurred by scaling.
pub fn size() -> u32 {
    let size = unsafe { GetSystemMetricsForDpi(SM_CXSMICON, GetDpiForSystem()) };
    size.clamp(16, 64) as u32
}

pub fn taskbar_is_light() -> bool {
    let read = || -> io::Result<u32> {
        RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize")?
            .get_value("SystemUsesLightTheme")
    };
    read().unwrap_or(0) != 0
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Colors of the middle column from the floor up, without the frame.
    fn column(level: f32, size: u32) -> Vec<[u8; 4]> {
        let look = Look { level, muted: false, paused: false, light_taskbar: false, size };
        let pixels = draw(look);
        let at = |y: u32| {
            let i = ((y * size + size / 2) * 4) as usize;
            [pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]]
        };
        (1..size - 1).rev().map(at).collect()
    }

    fn count(column: &[[u8; 4]], [r, g, b]: [u8; 3]) -> usize {
        column.iter().filter(|c| **c == [r, g, b, 255]).count()
    }

    #[test]
    fn it_fills_up_with_the_level() {
        assert_eq!(count(&column(0.0, 16), LIGHT), 0);
        assert!(count(&column(50.0, 16), LIGHT) < count(&column(100.0, 16), LIGHT));
        assert_eq!(count(&column(500.0, 16), LOUD) + count(&column(500.0, 16), LIGHT), 14);
    }

    #[test]
    fn yellow_means_above_100_and_shows_at_once() {
        assert_eq!(count(&column(100.0, 16), LOUD), 0);
        assert_eq!(count(&column(105.0, 16), LOUD), 1);
        assert!(count(&column(300.0, 16), LOUD) > 2);
    }

    #[test]
    fn every_size_gives_a_full_picture() {
        for size in [16, 20, 24, 32, 48] {
            let look = Look { level: 200.0, muted: true, paused: false, light_taskbar: true, size };
            assert_eq!(draw(look).len(), (size * size * 4) as usize);
        }
    }
}
