// SPDX-License-Identifier: MIT
//! Logical palettes, the background colour, and single pixels.
//!
//! A palette is a host table of up to 256 colours. Selecting one into a DC gives an 8-bit
//! target its colours (`RealizePalette`); with a 16- or 32-bit target it only matters for the
//! COLORREFs that name palette entries (`PALETTEINDEX`).

use super::dc;
use super::draw::{channel, unchannel};
use super::types::Dc;
use crate::api::*;
use std::sync::{Mutex, MutexGuard};

const PALETTES: usize = 16;
const HANDLE: u32 = 0x0006_0000;
pub const DEFAULT_PALETTE: u32 = 0x0500_0000;
const CLR_INVALID: u32 = u32::MAX;

struct Palettes {
    /// Index 0 is not used: its handle stands for the default palette.
    list: [Option<Vec<u32>>; PALETTES],
    /// Palette handle selected into a DC, by the low bits of the DC's handle.
    selected: [u32; 64],
}

static TABLE: Mutex<Palettes> = Mutex::new(Palettes {
    list: [const { None }; PALETTES],
    selected: [0; 64],
});

fn palettes() -> MutexGuard<'static, Palettes> {
    lock(&TABLE)
}

fn index(h: u32) -> Option<usize> {
    let off = h.checked_sub(HANDLE)?;
    (off % 4 == 0 && ((off / 4) as usize) < PALETTES).then_some((off / 4) as usize)
}

pub fn is_palette(h: u32) -> bool {
    index(h).is_some_and(|i| palettes().list[i].is_some())
}

pub fn free(h: u32) {
    if let Some(i) = index(h) {
        palettes().list[i] = None;
    }
}

/// The colour (0x00RRGGBB) of entry `k` of the palette selected into `hdc`.
fn entry(hdc: u32, k: u32) -> Option<u32> {
    let p = palettes();
    let i = index(p.selected[(hdc % 64) as usize])?;
    p.list[i].as_ref()?.get(k as usize).copied()
}

fn masks(d: &Dc) -> [u32; 3] {
    let t = &d.target;
    if t.rmask | t.gmask | t.bmask != 0 {
        [t.rmask, t.gmask, t.bmask]
    } else if t.bpp == 16 {
        [0xf800, 0x07e0, 0x001f]
    } else {
        [0xff0000, 0xff00, 0xff]
    }
}

/// The COLORREF 0x00BBGGRR (or a `PALETTEINDEX` 0x01iiiiii) as the target's pixel.
fn to_pixel(d: &Dc, mut color: u32, hdc: u32) -> u32 {
    if color >> 24 == 1 {
        let k = color & 0xffff;
        let rgb = entry(hdc, k).unwrap_or(0);
        color = (rgb >> 16 & 0xff) | (rgb & 0xff00) | (rgb & 0xff) << 16;
        if d.target.bpp == 8 {
            return k;
        }
    }
    let c = [color & 0xff, color >> 8 & 0xff, color >> 16 & 0xff];
    if d.target.bpp == 8 {
        // The nearest colour of the DC's palette.
        let distance = |q: u32| -> i64 {
            [16, 8, 0]
                .iter()
                .zip(c)
                .map(|(&s, v)| (i64::from(q >> s & 0xff) - i64::from(v)).pow(2))
                .sum()
        };
        return (0..256u32)
            .min_by_key(|&k| distance(d.palette[k as usize]))
            .unwrap_or(0);
    }
    masks(d)
        .iter()
        .zip(c)
        .fold(0, |p, (&m, v)| p | channel(v, m))
}

fn to_color(d: &Dc, p: u32) -> u32 {
    if d.target.bpp == 8 {
        let q = d.palette[(p & 0xff) as usize];
        return (q >> 16 & 0xff) | (q & 0xff00) | (q & 0xff) << 16;
    }
    let [r, g, b] = masks(d);
    unchannel(p, r) | unchannel(p, g) << 8 | unchannel(p, b) << 16
}

/// The address of pixel (x, y) (logical) of the DC's target, or `None` outside where it draws.
fn pixel_address(d: &Dc, x: i32, y: i32) -> Option<u32> {
    let t = &d.target;
    let (dx, dy) = (d.x(x), d.y(y));
    let (x, y) = (dx.wrapping_add(d.org_x), dy.wrapping_add(d.org_y));
    if t.pixels == 0 || x < 0 || y < 0 || x as u32 >= t.w || y as u32 >= t.h || t.bpp < 8 {
        return None;
    }
    if (d.vis.n >= 0 && !d.vis.has(x, y)) || (d.has_clip && !d.clip.has(dx, dy)) {
        return None;
    }
    let row = t.pixels.wrapping_add((y as u32).wrapping_mul(t.pitch));
    Some(row.wrapping_add(x as u32 * (t.bpp / 8)))
}

stdcall! {
    // LOGPALETTE: version, count, then PALETTEENTRY (r, g, b, flags) each.
    fn create_palette(c, p) {
        let n = u32::from(ld16(p + 2)).min(256);
        let mut t = palettes();
        let Some(i) = (1..PALETTES).find(|&i| t.list[i].is_none()) else {
            return 0;
        };
        t.list[i] = Some(
            (0..n)
                .map(|k| {
                    let e = p + 4 + 4 * k;
                    u32::from(ld8(e)) << 16 | u32::from(ld8(e + 1)) << 8 | u32::from(ld8(e + 2))
                })
                .collect(),
        );
        HANDLE + 4 * i as u32
    }
    // The palette selected before.
    fn select_palette(c, hdc, h, _background) {
        let old = std::mem::replace(&mut palettes().selected[(hdc % 64) as usize], h);
        if old != 0 { old } else { HANDLE }
    }
    // The entries of the selected palette become an 8-bit target's colours.
    fn realize_palette(c, hdc) {
        let colors = {
            let p = palettes();
            index(p.selected[(hdc % 64) as usize]).and_then(|i| p.list[i].clone())
        };
        let (Some(colors), Some(d)) = (colors, dc(hdc)) else {
            return 0;
        };
        d.palette[..colors.len()].copy_from_slice(&colors);
        d.has_palette = 1;
        colors.len() as u32
    }
    fn set_bk_color(c, hdc, color) {
        dc(hdc).map_or(CLR_INVALID, |d| std::mem::replace(&mut d.bk_color, color))
    }
    // The colour it set.
    fn set_pixel(c, hdc, x, y, color) {
        let Some(d) = dc(hdc) else {
            return CLR_INVALID;
        };
        let Some(a) = pixel_address(d, x as i32, y as i32) else {
            return CLR_INVALID;
        };
        let p = to_pixel(d, color, hdc);
        match d.target.bpp {
            8 => st8(a, p as u8),
            16 => st16(a, p as u16),
            24 => {
                st16(a, p as u16);
                st8(a + 2, (p >> 16) as u8);
            }
            _ => st32(a, p),
        }
        to_color(d, p)
    }
    fn get_pixel(c, hdc, x, y) {
        let Some(d) = dc(hdc) else {
            return CLR_INVALID;
        };
        let Some(a) = pixel_address(d, x as i32, y as i32) else {
            return CLR_INVALID;
        };
        let p = match d.target.bpp {
            8 => ld8(a).into(),
            16 => ld16(a).into(),
            24 => u32::from(ld16(a)) | u32::from(ld8(a + 2)) << 16,
            _ => ld32(a),
        };
        to_color(d, p)
    }
}

pub fn register_all() {
    register(
        "GDI32.dll",
        &[
            ("CreatePalette", create_palette),
            ("SelectPalette", select_palette),
            ("RealizePalette", realize_palette),
            ("SetBkColor", set_bk_color),
            ("SetPixel", set_pixel),
            ("GetPixel", get_pixel),
        ],
    );
}

// ---- for the modules still in C (gdi32.h) ----

#[no_mangle]
pub extern "C" fn rc_gdi_is_palette(h: u32) -> bool {
    is_palette(h)
}

#[no_mangle]
pub extern "C" fn rc_gdi_free_palette(h: u32) {
    free(h);
}
