//! The system tray icon: Yelloud rounded tile with the 2-wave monogram and boost/mute badges.

use std::io;
use windows_sys::Win32::UI::HiDpi::{GetDpiForSystem, GetSystemMetricsForDpi};
use windows_sys::Win32::UI::WindowsAndMessaging::SM_CXSMICON;
use winreg::enums::HKEY_CURRENT_USER;
use winreg::RegKey;

const NAVY: [u8; 3] = [0x0B, 0x12, 0x20];
const WHITE: [u8; 3] = [0xFF, 0xFF, 0xFF];
const YELLOW: [u8; 3] = [0xFF, 0xD4, 0x00];
const ORANGE: [u8; 3] = [0xFF, 0x8A, 0x00];
const SLATE: [u8; 3] = [0x5B, 0x6B, 0x7F];
const LIGHT_SLATE: [u8; 3] = [0x93, 0xA3, 0xB8];
const RED: [u8; 3] = [0xEF, 0x44, 0x44];

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Look {
    pub level: f32,
    pub muted: bool,
    pub paused: bool,
    pub light_taskbar: bool,
    /// Width and height in pixels.
    pub size: u32,
}

fn lerp_color(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    let t = t.clamp(0.0, 1.0);
    [
        (a[0] as f32 + (b[0] as f32 - a[0] as f32) * t).round() as u8,
        (a[1] as f32 + (b[1] as f32 - a[1] as f32) * t).round() as u8,
        (a[2] as f32 + (b[2] as f32 - a[2] as f32) * t).round() as u8,
    ]
}

fn blend(dst: [f32; 4], src: [u8; 3], alpha: f32) -> [f32; 4] {
    let a = alpha.clamp(0.0, 1.0);
    [
        dst[0] * (1.0 - a) + src[0] as f32 * a,
        dst[1] * (1.0 - a) + src[1] as f32 * a,
        dst[2] * (1.0 - a) + src[2] as f32 * a,
        dst[3] * (1.0 - a) + 255.0 * a,
    ]
}

fn sd_rounded_box(px: f32, py: f32, bx: f32, by: f32, r: f32) -> f32 {
    let qx = px.abs() - bx + r;
    let qy = py.abs() - by + r;
    let ox = qx.max(0.0);
    let oy = qy.max(0.0);
    (ox * ox + oy * oy).sqrt() + qx.max(qy).min(0.0) - r
}

fn sd_segment(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let pax = px - ax;
    let pay = py - ay;
    let bax = bx - ax;
    let bay = by - ay;
    let h = ((pax * bax + pay * bay) / (bax * bax + bay * bay)).clamp(0.0, 1.0);
    let dx = pax - bax * h;
    let dy = pay - bay * h;
    (dx * dx + dy * dy).sqrt()
}

#[allow(clippy::too_many_arguments)]
fn sd_triangle(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32, cx: f32, cy: f32) -> f32 {
    let e0x = bx - ax;
    let e0y = by - ay;
    let e1x = cx - bx;
    let e1y = cy - by;
    let e2x = ax - cx;
    let e2y = ay - cy;

    let v0x = px - ax;
    let v0y = py - ay;
    let v1x = px - bx;
    let v1y = py - by;
    let v2x = px - cx;
    let v2y = py - cy;

    let pq0 = ((v0x * e0x + v0y * e0y) / (e0x * e0x + e0y * e0y)).clamp(0.0, 1.0);
    let pq1 = ((v1x * e1x + v1y * e1y) / (e1x * e1x + e1y * e1y)).clamp(0.0, 1.0);
    let pq2 = ((v2x * e2x + v2y * e2y) / (e2x * e2x + e2y * e2y)).clamp(0.0, 1.0);

    let d0x = v0x - e0x * pq0;
    let d0y = v0y - e0y * pq0;
    let d1x = v1x - e1x * pq1;
    let d1y = v1y - e1y * pq1;
    let d2x = v2x - e2x * pq2;
    let d2y = v2y - e2y * pq2;

    let s = (e0x * e2y - e0y * e2x).signum();
    let d0 = (d0x * d0x + d0y * d0y, s * (v0x * e0y - v0y * e0x));
    let d1 = (d1x * d1x + d1y * d1y, s * (v1x * e1y - v1y * e1x));
    let d2 = (d2x * d2x + d2y * d2y, s * (v2x * e2y - v2y * e2x));

    let min_sq = d0.0.min(d1.0).min(d2.0);
    let min_cross = d0.1.min(d1.1).min(d2.1);
    -min_sq.sqrt() * min_cross.signum()
}

fn sd_arc(px: f32, py: f32, cx: f32, cy: f32, r: f32, half_angle: f32, half_thick: f32) -> f32 {
    let dx = px - cx;
    let dy = py - cy;
    let ang = dy.atan2(dx).abs();
    let dist = if ang <= half_angle {
        ((dx * dx + dy * dy).sqrt() - r).abs()
    } else {
        let ex = r * half_angle.cos();
        let ey = r * half_angle.sin();
        let ux = dx - ex;
        let uy = dy.abs() - ey;
        (ux * ux + uy * uy).sqrt()
    };
    dist - half_thick
}

/// How much of a spot is inside a shape, from the distance to its edge.
fn cover(distance: f32, soft: f32) -> f32 {
    (0.5 - distance / soft).clamp(0.0, 1.0)
}

/// Color at one spot, with both coordinates from 0 to 1. The result is multiplied with its alpha.
fn sample_pixel(nx: f32, ny: f32, look: Look) -> [f32; 4] {
    // From here on the tile reaches from -1 to 1.
    let px = nx * 2.0 - 1.0;
    let py = ny * 2.0 - 1.0;
    let pixel = 2.0 / look.size as f32;
    let soft = pixel * 0.5;

    let (tile, rim, rim_alpha) =
        if look.light_taskbar { (WHITE, NAVY, 0.22) } else { (NAVY, YELLOW, 0.42) };

    let tile_d = sd_rounded_box(px, py, 0.98, 0.98, 0.46);
    let in_tile = cover(tile_d, soft);
    if in_tile == 0.0 {
        return [0.0; 4];
    }
    let mut out = blend([0.0; 4], tile, in_tile);
    let on_rim = cover((tile_d + pixel * 0.5).abs() - pixel * 0.5, soft);
    out = blend(out, rim, on_rim * rim_alpha * in_tile);

    // The Yelloud symbol, tilted by 13 degrees. Where there are few pixels, it is larger and its
    // two waves are further apart, or they would run into each other.
    let small = look.size < 24;
    let scale = if small { 1.14 } else { 1.04 };
    let (s, c) = (-13.0_f32).to_radians().sin_cos();
    let (x, y) = (px / scale, py / scale);
    let (rx, ry) = (x * c - y * s, x * s + y * c);
    let (near, far) = if small { (0.45, 0.72) } else { (0.43, 0.66) };

    let play = sd_triangle(rx, ry, -0.50, -0.44, -0.50, 0.44, 0.14, 0.0) - 0.10;
    let wave1 = sd_arc(rx, ry, -0.05, 0.0, near, 0.58, 0.07);
    let wave2 = sd_arc(rx, ry, -0.05, 0.0, far, 0.62, 0.07);
    let symbol = match (look.muted || look.paused, look.light_taskbar) {
        (true, true) => SLATE,
        (true, false) => LIGHT_SLATE,
        _ => lerp_color(YELLOW, ORANGE, (ry + 0.54) / 1.08),
    };
    out = blend(out, symbol, cover(play.min(wave1).min(wave2) * scale, soft));

    if look.muted {
        // A red badge with a cross.
        let (bx, by) = (px - 0.56, py - 0.56);
        let badge = (bx * bx + by * by).sqrt();
        out = blend(out, tile, cover(badge - 0.46, soft));
        out = blend(out, RED, cover(badge - 0.38, soft));
        let cross = sd_segment(bx, by, -0.14, -0.14, 0.14, 0.14)
            .min(sd_segment(bx, by, 0.14, -0.14, -0.14, 0.14));
        out = blend(out, WHITE, cover(cross - 0.055, soft));
    } else if look.level > 100.0 && !look.paused {
        // A dot for "louder than normal". Yellow would not show on white.
        let dot = ((px - 0.62).powi(2) + (py + 0.62).powi(2)).sqrt();
        out = blend(out, tile, cover(dot - 0.32, soft));
        let color = if look.light_taskbar { ORANGE } else { YELLOW };
        out = blend(out, color, cover(dot - 0.22, soft));
    }
    // The badges end where the tile ends.
    let outside = in_tile * 255.0 / out[3].max(1.0);
    if out[3] > in_tile * 255.0 { out.map(|v| v * outside) } else { out }
}

/// RGBA, row by row from the top (4x4 supersampled for crisp DPI scaling).
pub fn draw(look: Look) -> Vec<u8> {
    let n = look.size;
    let mut pixels = Vec::with_capacity((n * n * 4) as usize);
    const SUB: u32 = 4;
    let inv = 1.0 / (n * SUB) as f32;
    let samples = (SUB * SUB) as f32;

    for y in 0..n {
        for x in 0..n {
            let mut acc = [0.0_f32; 4];
            for sy in 0..SUB {
                for sx in 0..SUB {
                    let nx = (x * SUB + sx) as f32 * inv + inv * 0.5;
                    let ny = (y * SUB + sy) as f32 * inv + inv * 0.5;
                    let s = sample_pixel(nx, ny, look);
                    acc[0] += s[0];
                    acc[1] += s[1];
                    acc[2] += s[2];
                    acc[3] += s[3];
                }
            }
            // Windows wants the plain color next to the alpha. Multiplied with it, as it is here,
            // every soft edge would turn out too dark.
            let alpha = acc[3] / samples;
            let plain = |sum: f32| (sum / samples * 255.0 / alpha.max(1.0)).round().min(255.0) as u8;
            pixels.extend([plain(acc[0]), plain(acc[1]), plain(acc[2]), alpha.round() as u8]);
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

    fn has_color(pixels: &[u8], target: [u8; 3]) -> bool {
        pixels.as_chunks::<4>().0.iter().any(|p| {
            p[3] > 200
                && p[0].abs_diff(target[0]) < 24
                && p[1].abs_diff(target[1]) < 24
                && p[2].abs_diff(target[2]) < 24
        })
    }

    #[test]
    fn every_size_gives_a_full_picture() {
        for size in [16, 20, 24, 32, 48] {
            let look = Look { level: 200.0, muted: true, paused: false, light_taskbar: true, size };
            assert_eq!(draw(look).len(), (size * size * 4) as usize);
        }
    }

    #[test]
    fn adapts_tile_to_light_and_dark_taskbar() {
        let dark = draw(Look { level: 100.0, muted: false, paused: false, light_taskbar: false, size: 32 });
        let light = draw(Look { level: 100.0, muted: false, paused: false, light_taskbar: true, size: 32 });
        assert!(has_color(&dark, NAVY));
        assert!(has_color(&light, WHITE));
    }

    #[test]
    fn soft_edges_keep_their_color() {
        let white = draw(Look { level: 100.0, muted: false, paused: false, light_taskbar: true, size: 32 });
        let soft = white.as_chunks::<4>().0.iter().filter(|p| (1..255).contains(&p[3]));
        // A white tile with a thin navy line: nothing on its edge is darker than that line.
        assert!(soft.clone().count() > 0);
        assert!(soft.into_iter().all(|p| p[0] > 180), "grey halo around the tile");
    }

    #[test]
    fn boost_above_100_draws_yellow_badge_and_muted_draws_red_badge() {
        let normal = draw(Look { level: 100.0, muted: false, paused: false, light_taskbar: false, size: 32 });
        let boosted = draw(Look { level: 200.0, muted: false, paused: false, light_taskbar: false, size: 32 });
        let muted = draw(Look { level: 200.0, muted: true, paused: false, light_taskbar: false, size: 32 });
        assert_ne!(normal, boosted);
        assert!(has_color(&muted, RED));
    }
}
