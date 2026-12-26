// SPDX-License-Identifier: MIT
//! Drawing. Every operation goes through here: colors to the target's pixels and back, clipping
//! to the DC's region, fills, patterns, blits with any of the 256 raster operations, DIBs,
//! lines and shapes, and the DC's state.

use super::objects::{select, stock};
use super::types::*;
use super::{dc, free_dc, gobj, new_dc};
use crate::api::*;

const PATCOPY: u32 = 0x00f0_0021;
const SRCCOPY: u32 = 0x00cc_0020;

/// An 8-bit channel value scaled into its mask.
pub fn channel(v: u32, mask: u32) -> u32 {
    if mask == 0 {
        return 0;
    }
    let shift = mask.trailing_zeros();
    let bits = (mask >> shift).trailing_ones();
    let max = (1u64 << bits) - 1;
    (((u64::from(v) * max + 127) / 255) as u32) << shift
}

pub fn unchannel(p: u32, mask: u32) -> u32 {
    if mask == 0 {
        return 0;
    }
    let shift = mask.trailing_zeros();
    let max = u64::from(mask >> shift);
    (u64::from((p & mask) >> shift) * 255 / max) as u32
}

/// Pixels and how their values are colours: what is read from a DC, a pattern or a DIB.
#[derive(Clone, Copy)]
pub struct Surface {
    pub target: Pixels,
    pub palette: [u32; 256],
    pub has_palette: bool,
    pub org_x: i32,
    pub org_y: i32,
    pub bk_color: u32,
}

fn luminance(color: u32) -> u32 {
    let (r, g, b) = (color & 0xff, color >> 8 & 0xff, color >> 16 & 0xff);
    (r * 30 + g * 59 + b * 11) / 100
}

fn masks_of(t: &Pixels) -> [u32; 3] {
    if t.rmask | t.gmask | t.bmask != 0 {
        [t.rmask, t.gmask, t.bmask]
    } else if t.bpp == 16 {
        [0xf800, 0x07e0, 0x001f]
    } else {
        [0xff0000, 0xff00, 0xff]
    }
}

/// A COLORREF as a pixel value of a target with this palette.
fn pixel_of(t: &Pixels, palette: Option<&[u32; 256]>, color: u32) -> u32 {
    let c = [color & 0xff, color >> 8 & 0xff, color >> 16 & 0xff];
    match t.bpp {
        1 => u32::from(luminance(color) >= 128),
        4 | 8 => {
            let Some(palette) = palette else {
                return luminance(color);
            };
            let n = if t.bpp == 4 { 16 } else { 256 };
            let distance = |q: u32| -> i64 {
                [16, 8, 0]
                    .iter()
                    .zip(c)
                    .map(|(&s, v)| (i64::from(q >> s & 0xff) - i64::from(v)).pow(2))
                    .sum()
            };
            (0..n)
                .min_by_key(|&i| distance(palette[i as usize]))
                .unwrap_or(0)
        }
        _ => masks_of(t)
            .iter()
            .zip(c)
            .fold(0, |p, (&m, v)| p | channel(v, m)),
    }
}

/// A pixel value as a COLORREF.
fn color_of(t: &Pixels, palette: Option<&[u32; 256]>, p: u32) -> u32 {
    match t.bpp {
        1 => {
            if p != 0 {
                0xff_ffff
            } else {
                0
            }
        }
        4 | 8 => match palette {
            None => (p & 0xff) * 0x01_0101,
            Some(palette) => {
                let q = palette[(p & 0xff) as usize];
                (q >> 16 & 0xff) | (q & 0xff00) | (q & 0xff) << 16
            }
        },
        _ => {
            let [r, g, b] = masks_of(t);
            unchannel(p, r) | unchannel(p, g) << 8 | unchannel(p, b) << 16
        }
    }
}

fn inside(t: &Pixels, x: i32, y: i32) -> bool {
    t.pixels != 0 && x >= 0 && y >= 0 && (x as u32) < t.w && (y as u32) < t.h
}

fn row(t: &Pixels, y: i32) -> u32 {
    t.pixels.wrapping_add((y as u32).wrapping_mul(t.pitch))
}

/// The rectangle `r` of `to`, from `from` at `r` moved by `offset`, as far as both pictures
/// reach; `bpp` is the same for both and a whole number of bytes.
fn copy_rows(from: &Pixels, to: &Pixels, r: Rect, offset: (i32, i32)) {
    let left = r.l.max(0).max(-offset.0);
    let right = r.r.min(to.w as i32).min(from.w as i32 - offset.0);
    let top = r.t.max(0).max(-offset.1);
    let bottom = r.b.min(to.h as i32).min(from.h as i32 - offset.1);
    if left >= right || top >= bottom || from.pixels == 0 {
        return;
    }
    let bytes = to.bpp / 8;
    let length = ((right - left) as u32 * bytes) as usize;
    // Within one picture, moved down: from the bottom, or a row would be copied from a copy.
    let upward = from.pixels == to.pixels && offset.1 < 0;
    for i in 0..bottom - top {
        let y = if upward { bottom - 1 - i } else { top + i };
        let source = row(from, y + offset.1).wrapping_add((left + offset.0) as u32 * bytes);
        let target = row(to, y).wrapping_add(left as u32 * bytes);
        // SAFETY: both rows lie in their pictures' memory; `copy` allows them to overlap.
        unsafe {
            std::ptr::copy(
                rc_runtime::mem::slice(source, length).as_ptr(),
                rc_runtime::mem::slice(target, length).as_mut_ptr(),
                length,
            );
        }
    }
}

/// The pixel at target coordinates.
pub fn read(t: &Pixels, x: i32, y: i32) -> u32 {
    if !inside(t, x, y) {
        return 0;
    }
    let (row, x) = (row(t, y), x as u32);
    match t.bpp {
        1 => u32::from(ld8(row + x / 8) >> (7 - (x & 7))) & 1,
        4 => u32::from(ld8(row + x / 2) >> if x & 1 != 0 { 0 } else { 4 }) & 15,
        8 => ld8(row + x).into(),
        16 => ld16(row + 2 * x).into(),
        24 => u32::from(ld16(row + 3 * x)) | u32::from(ld8(row + 3 * x + 2)) << 16,
        _ => ld32(row + 4 * x),
    }
}

pub fn write(t: &Pixels, x: i32, y: i32, v: u32) {
    if !inside(t, x, y) {
        return;
    }
    let (row, x) = (row(t, y), x as u32);
    match t.bpp {
        1 => {
            let a = row + x / 8;
            let m = 0x80u8 >> (x & 7);
            st8(a, if v != 0 { ld8(a) | m } else { ld8(a) & !m });
        }
        4 => {
            let a = row + x / 2;
            let (old, v) = (ld8(a), (v & 15) as u8);
            st8(
                a,
                if x & 1 != 0 {
                    (old & 0xf0) | v
                } else {
                    (old & 0x0f) | v << 4
                },
            );
        }
        8 => st8(row + x, v as u8),
        16 => st16(row + 2 * x, v as u16),
        24 => {
            st16(row + 3 * x, v as u16);
            st8(row + 3 * x + 2, (v >> 16) as u8);
        }
        _ => st32(row + 4 * x, v),
    }
}

impl Surface {
    /// A bitmap, with its color table.
    pub fn of_bitmap(b: &Gobj) -> Surface {
        Surface {
            target: b.pixel_view(),
            palette: b.colors,
            has_palette: b.ncolors != 0,
            org_x: 0,
            org_y: 0,
            bk_color: 0,
        }
    }

    fn colors(&self) -> Option<&[u32; 256]> {
        self.has_palette.then_some(&self.palette)
    }

    pub fn color(&self, x: i32, y: i32) -> u32 {
        color_of(&self.target, self.colors(), read(&self.target, x, y))
    }
}

impl Dc {
    /// Logical to device coordinates of the DC (viewport and window origins).
    pub fn x(&self, x: i32) -> i32 {
        x.wrapping_sub(self.worg_x).wrapping_add(self.vorg_x)
    }
    pub fn y(&self, y: i32) -> i32 {
        y.wrapping_sub(self.worg_y).wrapping_add(self.vorg_y)
    }

    fn colors(&self) -> Option<&[u32; 256]> {
        (self.has_palette != 0).then_some(&self.palette)
    }

    pub fn pixel(&self, color: u32) -> u32 {
        pixel_of(&self.target, self.colors(), color)
    }

    pub fn colorref(&self, p: u32) -> u32 {
        color_of(&self.target, self.colors(), p)
    }

    /// What this DC shows, to read from it.
    pub fn surface(&self) -> Surface {
        Surface {
            target: self.target,
            palette: self.palette,
            has_palette: self.has_palette != 0,
            org_x: self.org_x,
            org_y: self.org_y,
            bk_color: self.bk_color,
        }
    }

    /// Where the DC draws, in target coordinates.
    pub fn region(&self) -> Rgn {
        let bounds = Rect::new(0, 0, self.target.w as i32, self.target.h as i32);
        let mut g = if self.vis.n >= 0 {
            self.vis
        } else {
            Rgn::from(bounds)
        };
        if self.has_clip {
            let mut c = self.clip;
            c.offset(self.org_x, self.org_y);
            g.and(&c);
        }
        g.and_rect(bounds);
        g
    }

    /// Where a rectangle (DC device coordinates) is drawn, in target coordinates.
    fn clipped(&self, r: Rect) -> Rgn {
        let mut g = self.region();
        g.and_rect(r.offset(self.org_x, self.org_y));
        g
    }

    /// Fill a rectangle (DC device coordinates) with a COLORREF, clipped.
    pub fn fill(&self, r: Rect, color: u32) {
        if self.target.pixels == 0 {
            return;
        }
        let v = self.pixel(color);
        for x in self.clipped(r).rects() {
            for y in x.t..x.b {
                if self.target.bpp == 32 {
                    let at = row(&self.target, y) + 4 * x.l as u32;
                    bytes(at, 4 * (x.r - x.l) as usize)
                        .as_chunks_mut::<4>()
                        .0
                        .fill(v.to_le_bytes());
                } else {
                    for k in x.l..x.r {
                        write(&self.target, k, y, v);
                    }
                }
            }
        }
    }

    /// Set one pixel (DC device coordinates), clipped.
    pub fn plot(&self, x: i32, y: i32, pixel: u32) {
        let (tx, ty) = (x.wrapping_add(self.org_x), y.wrapping_add(self.org_y));
        if (self.vis.n >= 0 && !self.vis.has(tx, ty)) || (self.has_clip && !self.clip.has(x, y)) {
            return;
        }
        write(&self.target, tx, ty, pixel);
    }

    /// Fill with the brush `brush` (0: the DC's) and a raster operation.
    pub fn pattern_fill(&self, r: Rect, brush: u32, rop: u32) {
        if self.target.pixels == 0 {
            return;
        }
        let b = Brush::of(self, brush);
        if matches!(b, Brush::None) && uses(rop, 2) {
            return; // a null brush paints nothing
        }
        if let Brush::Solid(color) = b {
            if rop == PATCOPY {
                self.fill(r, color);
                return;
            }
        }
        let use_d = uses(rop, 0);
        for g in self.clipped(r).rects() {
            for y in g.t..g.b {
                for x in g.l..g.r {
                    let dst = if use_d {
                        self.colorref(read(&self.target, x, y))
                    } else {
                        0
                    };
                    let v = rop3(rop, b.at(x, y), 0, dst);
                    write(&self.target, x, y, self.pixel(v));
                }
            }
        }
    }
}

/// The result of ternary operation `rop` (its index, bits 16-23 of the code) on pattern, source
/// and destination, bit by bit.
fn rop3(rop: u32, p: u32, s: u32, d: u32) -> u32 {
    let index = (rop >> 16) & 0xff;
    let mut r = 0;
    for k in 0..8 {
        if index & (1 << k) != 0 {
            r |= if k & 4 != 0 { p } else { !p }
                & if k & 2 != 0 { s } else { !s }
                & if k & 1 != 0 { d } else { !d };
        }
    }
    r & 0xff_ffff
}

/// Whether the operation depends on operand `which`: 0 destination, 1 source, 2 pattern.
fn uses(rop: u32, which: u32) -> bool {
    let index = (rop >> 16) & 0xff;
    (0..8u32).any(|k| (index >> k) & 1 != (index >> (k ^ (1 << which))) & 1)
}

/// The brush's color at a target pixel.
enum Brush {
    None,
    Solid(u32),
    Pattern {
        source: Box<Surface>,
        text: u32,
        bk: u32,
    },
}

impl Brush {
    fn of(d: &Dc, handle: u32) -> Brush {
        let handle = match (handle, d.brush) {
            (0, 0) => stock(0),
            (0, b) => b,
            (h, _) => h,
        };
        let Some(o) = gobj(handle, OB_BRUSH).filter(|o| o.style != 1) else {
            return Brush::None;
        };
        let pattern = (o.style == 3)
            .then(|| gobj(o.pattern, OB_BITMAP))
            .flatten()
            .filter(|b| b.pixels != 0 && b.w != 0 && b.h != 0);
        let Some(b) = pattern else {
            return Brush::Solid(o.color);
        };
        Brush::Pattern {
            source: Box::new(Surface::of_bitmap(b)),
            text: d.text_color,
            bk: d.bk_color,
        }
    }

    fn at(&self, x: i32, y: i32) -> u32 {
        match self {
            Brush::None => 0,
            Brush::Solid(c) => *c,
            Brush::Pattern { source, text, bk } => {
                let t = &source.target;
                let (px, py) = ((x as u32 % t.w) as i32, (y as u32 % t.h) as i32);
                if t.bpp == 1 {
                    // A monochrome pattern: 1 background, 0 text color.
                    if read(t, px, py) != 0 {
                        *bk
                    } else {
                        *text
                    }
                } else {
                    source.color(px, py)
                }
            }
        }
    }
}

/// A rectangle of a copy: position and size, negative sizes mirroring.
#[derive(Clone, Copy)]
struct Area {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

/// The destination and source areas with positive sizes, and whether to mirror.
fn normalise(mut d: Area, mut s: Area) -> (Area, Area, bool, bool) {
    let flip_x = (d.w < 0) != (s.w < 0);
    let flip_y = (d.h < 0) != (s.h < 0);
    for a in [&mut d, &mut s] {
        if a.w < 0 {
            a.x = a.x.wrapping_add(a.w);
            a.w = a.w.wrapping_neg();
        }
        if a.h < 0 {
            a.y = a.y.wrapping_add(a.h);
            a.h = a.h.wrapping_neg();
        }
    }
    (d, s, flip_x, flip_y)
}

/// The source coordinate of destination offset `o` of `dn`, in `sn` source pixels.
fn scale(o: i32, dn: i32, sn: i32, flip: bool) -> i32 {
    let r = if flip { dn - 1 - o } else { o };
    if sn == dn {
        r
    } else {
        (i64::from(r) * i64::from(sn) / i64::from(dn.max(1))) as i32
    }
}

/// Copy (and scale) from `s` to `d` with raster operation `rop`, device coordinates of each.
fn blit(d: &Dc, to: Area, s: Option<&Surface>, from: Area, rop: u32) {
    if d.target.pixels == 0 || to.w == 0 || to.h == 0 {
        return;
    }
    let (use_s, use_d, use_p) = (uses(rop, 1), uses(rop, 0), uses(rop, 2));
    let s = s.filter(|s| use_s && s.target.pixels != 0);
    if use_s && s.is_none() {
        return;
    }
    let (to, from, flip_x, flip_y) = normalise(to, from);
    let brush = if use_p { Brush::of(d, 0) } else { Brush::None };
    let same_format = |s: &Surface| {
        let (a, b) = (&s.target, &d.target);
        a.bpp == b.bpp
            && a.rmask == b.rmask
            && a.gmask == b.gmask
            && a.bmask == b.bmask
            && (b.bpp > 8 || s.palette == d.palette)
    };
    let raw = rop == SRCCOPY && s.is_some_and(same_format);
    let src_mono = s.is_some_and(|s| s.target.bpp == 1 && d.target.bpp != 1);
    let dst_mono = s.is_some_and(|s| d.target.bpp == 1 && s.target.bpp != 1);
    let g = d.clipped(Rect::new(to.x, to.y, to.x + to.w, to.y + to.h));
    // A copy as it is, pixel for pixel: whole rows at once. A program that draws its view in
    // memory and copies it to the window (the map editors) does little else.
    let whole = to.w == from.w && to.h == from.h && !flip_x && !flip_y && d.target.bpp % 8 == 0;
    if let Some(s) = s.filter(|_| raw && whole) {
        let offset = (
            from.x - d.org_x - to.x + s.org_x,
            from.y - d.org_y - to.y + s.org_y,
        );
        for r in g.rects() {
            copy_rows(&s.target, &d.target, *r, offset);
        }
        return;
    }
    for r in g.rects() {
        for ty in r.t..r.b {
            let py = from.y + scale(ty - d.org_y - to.y, to.h, from.h, flip_y);
            for tx in r.l..r.r {
                let px = from.x + scale(tx - d.org_x - to.x, to.w, from.w, flip_x);
                let mut sv = 0;
                if let Some(s) = s {
                    let (sx, sy) = (px + s.org_x, py + s.org_y);
                    if raw {
                        if inside(&s.target, sx, sy) {
                            write(&d.target, tx, ty, read(&s.target, sx, sy));
                        }
                        continue;
                    }
                    sv = if src_mono {
                        // 1 background, 0 text color
                        if read(&s.target, sx, sy) != 0 {
                            d.bk_color
                        } else {
                            d.text_color
                        }
                    } else {
                        let color = s.color(sx, sy);
                        match dst_mono {
                            false => color,
                            true if color == s.bk_color & 0xff_ffff => 0xff_ffff, // background becomes 1
                            true => 0,
                        }
                    };
                }
                let dv = if use_d {
                    d.colorref(read(&d.target, tx, ty))
                } else {
                    0
                };
                let pv = if use_p { brush.at(tx, ty) } else { 0 };
                write(&d.target, tx, ty, d.pixel(rop3(rop, pv, sv, dv)));
            }
        }
    }
}

/// A DIB to draw from (with its color table as the palette).
fn dib(bits: u32, bmi: u32, usage: u32, palette_from: &[u32; 256]) -> Option<Surface> {
    let (w, h) = (ld32(bmi + 4) as i32, ld32(bmi + 8) as i32);
    let (header, bpp) = (ld32(bmi), u32::from(ld16(bmi + 14)));
    let (compression, used) = (ld32(bmi + 16), ld32(bmi + 32));
    if w <= 0 || h == 0 || bits == 0 || (compression != 0 && compression != 3) {
        return None;
    }
    let rows = h.unsigned_abs();
    let stride = (w as u32).wrapping_mul(bpp).div_ceil(32) * 4;
    let (base, pitch) = if h > 0 {
        (
            bits.wrapping_add((rows - 1).wrapping_mul(stride)),
            stride.wrapping_neg(),
        )
    } else {
        (bits, stride)
    };
    let mut masks = match bpp {
        16 => [0x7c00, 0x03e0, 0x001f],
        24.. => [0xff0000, 0xff00, 0xff],
        _ => [0; 3],
    };
    if compression == 3 {
        masks = [ld32(bmi + 40), ld32(bmi + 44), ld32(bmi + 48)];
    }
    let mut s = Surface {
        target: Pixels {
            pixels: base,
            w: w as u32,
            h: rows,
            pitch,
            bpp,
            rmask: masks[0],
            gmask: masks[1],
            bmask: masks[2],
        },
        palette: [0; 256],
        has_palette: false,
        org_x: 0,
        org_y: 0,
        bk_color: 0,
    };
    if bpp <= 8 {
        let n = if used != 0 { used } else { 1 << bpp };
        for i in 0..n.min(256) {
            s.palette[i as usize] = if usage == 1 {
                palette_from[usize::from(ld16(bmi + header + 2 * i) & 0xff)]
            } else {
                ld32(bmi + header + 4 * i) & 0xff_ffff
            };
        }
        s.has_palette = true;
    }
    Some(s)
}

fn draw_dib(d: &Dc, to: Area, bits: u32, bmi: u32, usage: u32, from: Area, rop: u32) {
    if d.target.pixels == 0 || to.w == 0 || to.h == 0 || from.w == 0 || from.h == 0 {
        return;
    }
    let Some(s) = dib(bits, bmi, usage, &d.palette) else {
        return;
    };
    let bpp = u32::from(ld16(bmi + 14));
    // A 1-bit DIB reads bit by bit, through its two-colour table.
    let color = |x, y| {
        if bpp == 1 {
            let q = s.palette[read(&s.target, x, y) as usize];
            (q >> 16 & 0xff) | (q & 0xff00) | (q & 0xff) << 16
        } else {
            s.color(x, y)
        }
    };
    let (to, from, flip_x, flip_y) = normalise(to, from);
    let g = d.clipped(Rect::new(to.x, to.y, to.x + to.w, to.y + to.h));
    let use_d = uses(rop, 0);
    let raw = rop == SRCCOPY
        && bpp == d.target.bpp
        && d.target.bpp >= 16
        && s.target.rmask == d.target.rmask
        && s.target.gmask == d.target.gmask
        && s.target.bmask == d.target.bmask;
    for r in g.rects() {
        for ty in r.t..r.b {
            let py = from.y + scale(ty - d.org_y - to.y, to.h, from.h, flip_y);
            if py < 0 || py as u32 >= s.target.h {
                continue;
            }
            for tx in r.l..r.r {
                let px = from.x + scale(tx - d.org_x - to.x, to.w, from.w, flip_x);
                if px < 0 || px as u32 >= s.target.w {
                    continue;
                }
                if raw {
                    write(&d.target, tx, ty, read(&s.target, px, py));
                    continue;
                }
                let dv = if use_d {
                    d.colorref(read(&d.target, tx, ty))
                } else {
                    0
                };
                write(&d.target, tx, ty, d.pixel(rop3(rop, 0, color(px, py), dv)));
            }
        }
    }
}

/// Copy a DIB into a bitmap, stretched to its size.
pub fn draw_dib_into(bitmap: u32, bits: u32, bmi: u32, usage: u32) {
    let Some(b) = gobj(bitmap, OB_BITMAP) else {
        return;
    };
    let hdc = new_dc();
    if let Some(d) = dc(hdc) {
        d.target = b.pixel_view();
        let (w, h) = (ld32(bmi + 4) as i32, (ld32(bmi + 8) as i32).wrapping_abs());
        let to = Area {
            x: 0,
            y: 0,
            w: b.w as i32,
            h: b.h as i32,
        };
        draw_dib(d, to, bits, bmi, usage, Area { x: 0, y: 0, w, h }, SRCCOPY);
    }
    free_dc(hdc);
}

/// (style, width, color) of the DC's pen.
fn pen(d: &Dc) -> (u32, u32, u32) {
    let h = if d.pen != 0 { d.pen } else { stock(7) };
    gobj(h, OB_PEN).map_or((0, 1, 0), |p| (p.style, p.pwidth, p.color))
}

/// A pixel of the pen with the DC's ROP2 (R2_BLACK 1 ... R2_WHITE 16).
fn pen_plot(d: &Dc, x: i32, y: i32, color: u32) {
    let rop2 = if d.rop2 != 0 { d.rop2 } else { 13 };
    if rop2 == 13 {
        d.plot(x, y, d.pixel(color));
        return;
    }
    let dst = d.colorref(read(&d.target, x + d.org_x, y + d.org_y));
    let p = color;
    let v = match rop2 {
        1 => 0,
        6 => !dst,
        7 => p ^ dst,
        9 => p & dst,
        10 => !(p ^ dst),
        11 => return,
        15 => p | dst,
        16 => 0xff_ffff,
        _ => p,
    };
    d.plot(x, y, d.pixel(v & 0xff_ffff));
}

/// A line in device coordinates without its last point, as GDI draws it.
fn line(d: &Dc, from: (i32, i32), to: (i32, i32)) {
    let (style, width, color) = pen(d);
    if style == 5 || d.target.pixels == 0 {
        return;
    }
    let ((mut x, mut y), (x1, y1)) = (from, to);
    // Far outside any picture there is nothing to draw, and no end to the walk.
    if [x, y, x1, y1].iter().any(|v| v.unsigned_abs() > 0x10_0000) {
        return;
    }
    let (dx, dy) = ((x1 - x).abs(), -(y1 - y).abs());
    let (sx, sy) = (if x < x1 { 1 } else { -1 }, if y < y1 { 1 } else { -1 });
    let mut err = dx + dy;
    let width = width.min(1024) as i32;
    let lo = -(width - 1) / 2;
    while x != x1 || y != y1 {
        for j in lo..lo + width {
            for i in lo..lo + width {
                pen_plot(d, x + i, y + j, color);
            }
        }
        let e2 = 2 * err;
        if e2 >= dy {
            err += dy;
            x += sx;
        }
        if e2 <= dx {
            err += dx;
            y += sy;
        }
    }
}

fn point(d: &Dc, p: u32) -> (i32, i32) {
    (d.x(ld32(p) as i32), d.y(ld32(p + 4) as i32))
}

/// The brush inside, the pen's frame.
fn rectangle(hdc: u32, l: u32, t: u32, r: u32, b: u32) -> u32 {
    let Some(d) = dc(hdc) else {
        return 0;
    };
    let (l, t) = (d.x(l as i32), d.y(t as i32));
    let (r, b) = (d.x(r as i32), d.y(b as i32));
    let style = pen(d).0;
    let inset = i32::from(style != 5);
    d.pattern_fill(
        Rect::new(l + inset, t + inset, r - inset, b - inset),
        0,
        PATCOPY,
    );
    if style != 5 {
        line(d, (l, t), (r - 1, t));
        line(d, (r - 1, t), (r - 1, b - 1));
        line(d, (r - 1, b - 1), (l, b - 1));
        line(d, (l, b - 1), (l, t));
    }
    1
}

fn put_point(p: u32, x: i32, y: i32) {
    if p != 0 {
        st32(p, x as u32);
        st32(p + 4, y as u32);
    }
}

fn convert_points(hdc: u32, points: u32, n: u32, sign: i32) -> u32 {
    let Some(d) = dc(hdc) else {
        return 0;
    };
    let (ox, oy) = (d.vorg_x - d.worg_x, d.vorg_y - d.worg_y);
    for i in 0..n {
        let p = points + 8 * i;
        put_point(
            p,
            (ld32(p) as i32).wrapping_add(sign * ox),
            (ld32(p + 4) as i32).wrapping_add(sign * oy),
        );
    }
    1
}

/// A setter or getter of one of the DC's modes: the old value.
fn mode(hdc: u32, field: fn(&mut Dc) -> &mut u32, new: Option<u32>) -> u32 {
    let Some(d) = dc(hdc) else {
        return 0;
    };
    let f = field(d);
    let old = *f;
    if let Some(v) = new {
        *f = v;
    }
    old
}

fn saved_state(d: &Dc) -> DcState {
    DcState {
        bitmap: d.bitmap,
        font: d.font,
        pen: d.pen,
        brush: d.brush,
        text_color: d.text_color,
        bk_color: d.bk_color,
        bk_mode: d.bk_mode,
        text_align: d.text_align,
        rop2: d.rop2,
        map_mode: d.map_mode,
        cur_x: d.cur_x,
        cur_y: d.cur_y,
        vorg_x: d.vorg_x,
        vorg_y: d.vorg_y,
        worg_x: d.worg_x,
        worg_y: d.worg_y,
        has_clip: d.has_clip,
        clip: d.clip,
    }
}

stdcall! {
    fn bit_blt(c, hdc, x, y, w, h, source, sx, sy, rop) {
        let s = dc(source).map(|s| (s.surface(), s.x(sx as i32), s.y(sy as i32)));
        let Some(d) = dc(hdc) else {
            return 0;
        };
        let to = Area { x: d.x(x as i32), y: d.y(y as i32), w: w as i32, h: h as i32 };
        let from = Area { x: s.as_ref().map_or(0, |s| s.1), y: s.as_ref().map_or(0, |s| s.2), ..to };
        blit(d, to, s.as_ref().map(|s| &s.0), from, rop);
        1
    }
    fn stretch_blt(c, hdc, x, y, w, h, source, sx, sy, sw, sh, rop) {
        let s = dc(source).map(|s| (s.surface(), s.x(sx as i32), s.y(sy as i32)));
        let Some(d) = dc(hdc) else {
            return 0;
        };
        let to = Area { x: d.x(x as i32), y: d.y(y as i32), w: w as i32, h: h as i32 };
        let from = Area {
            x: s.as_ref().map_or(0, |s| s.1),
            y: s.as_ref().map_or(0, |s| s.2),
            w: sw as i32,
            h: sh as i32,
        };
        blit(d, to, s.as_ref().map(|s| &s.0), from, rop);
        1
    }
    fn pat_blt(c, hdc, x, y, w, h, rop) {
        let Some(d) = dc(hdc) else {
            return 0;
        };
        let to = Area { x: d.x(x as i32), y: d.y(y as i32), w: w as i32, h: h as i32 };
        let (a, ..) = normalise(to, to);
        d.pattern_fill(Rect::new(a.x, a.y, a.x + a.w, a.y + a.h), 0, rop);
        1
    }
    // The source rectangle is counted from the DIB's top as it is shown.
    fn stretch_di_bits(c, hdc, x, y, w, h, sx, sy, sw, sh, bits, bmi, usage, rop) {
        let Some(d) = dc(hdc) else {
            return 0;
        };
        let height = ld32(bmi + 8) as i32;
        let rows = height.wrapping_abs();
        let mut sy = sy as i32;
        if height > 0 {
            sy = rows - sy - sh as i32; // bottom-up: y counts from the bottom row
        }
        let to = Area { x: d.x(x as i32), y: d.y(y as i32), w: w as i32, h: h as i32 };
        let from = Area { x: sx as i32, y: sy, w: sw as i32, h: sh as i32 };
        draw_dib(d, to, bits, bmi, usage, from, rop);
        rows as u32
    }
    fn set_di_bits_to_device(c, hdc, x, y, w, h, sx, sy, _start, lines, bits, bmi, usage) {
        let Some(d) = dc(hdc) else {
            return 0;
        };
        let height = ld32(bmi + 8) as i32;
        let (w, h) = (w as i32, h as i32);
        let mut sy = sy as i32;
        if height > 0 {
            sy = height - sy - h;
        }
        let to = Area { x: d.x(x as i32), y: d.y(y as i32), w, h };
        draw_dib(d, to, bits, bmi, usage, Area { x: sx as i32, y: sy, w, h }, SRCCOPY);
        lines
    }
    fn move_to_ex(c, hdc, x, y, old) {
        let Some(d) = dc(hdc) else {
            return 0;
        };
        put_point(old, d.cur_x, d.cur_y);
        (d.cur_x, d.cur_y) = (x as i32, y as i32);
        1
    }
    fn line_to(c, hdc, x, y) {
        let Some(d) = dc(hdc) else {
            return 0;
        };
        line(d, (d.x(d.cur_x), d.y(d.cur_y)), (d.x(x as i32), d.y(y as i32)));
        (d.cur_x, d.cur_y) = (x as i32, y as i32);
        1
    }
    fn get_current_position_ex(c, hdc, out) {
        let Some(d) = dc(hdc) else {
            return 0;
        };
        st32(out, d.cur_x as u32);
        st32(out + 4, d.cur_y as u32);
        1
    }
    fn rectangle_f(c, hdc, l, t, r, b) { rectangle(hdc, l, t, r, b) }
    // Drawn as a rectangle.
    fn round_rect(c, hdc, l, t, r, b, _w, _h) { rectangle(hdc, l, t, r, b) }
    fn ellipse(c, hdc, l, t, r, b) {
        let Some(d) = dc(hdc) else {
            return 0;
        };
        let (l, t) = (d.x(l as i32), d.y(t as i32));
        let (r, b) = (d.x(r as i32), d.y(b as i32));
        // In half pixels: centre (cx, cy), radii (ax, ay).
        let (cx, cy) = (i64::from(l) + i64::from(r) - 1, i64::from(t) + i64::from(b) - 1);
        let (ax, ay) = (i64::from(r) - i64::from(l), i64::from(b) - i64::from(t));
        let (style, _, color) = pen(d);
        if ax <= 0 || ay <= 0 || ax > 0x10000 || ay > 0x10000 {
            return 1;
        }
        for y in t..b {
            let fy = 2 * i64::from(y) - cy;
            let k = ay * ay - fy * fy;
            if k < 0 {
                continue;
            }
            let half = ax * k.isqrt() / ay; // half pixels
            let (x0, x1) = (((cx - half + 1) / 2) as i32, ((cx + half + 1) / 2) as i32);
            d.pattern_fill(Rect::new(x0 + 1, y, x1, y + 1), 0, PATCOPY);
            if style != 5 {
                pen_plot(d, x0, y, color);
                pen_plot(d, x1, y, color);
            }
        }
        1
    }
    fn polyline(c, hdc, points, n) {
        let Some(d) = dc(hdc) else {
            return 0;
        };
        for i in 0..n.saturating_sub(1) {
            line(d, point(d, points + 8 * i), point(d, points + 8 * i + 8));
        }
        1
    }
    // Filled even-odd, then outlined.
    fn polygon(c, hdc, points, n) {
        let Some(d) = dc(hdc) else {
            return 0;
        };
        if !(2..=4096).contains(&n) {
            return 1;
        }
        let corners: Vec<(i32, i32)> = (0..n).map(|i| point(d, points + 8 * i)).collect();
        let edges = || corners.iter().zip(corners.iter().cycle().skip(1));
        let top = corners.iter().map(|c| c.1).min().unwrap_or(0).max(-0x10000);
        let bottom = corners.iter().map(|c| c.1).max().unwrap_or(0).min(0x10000);
        for y in top..bottom {
            let mut cross: Vec<i32> = edges()
                .filter(|(a, b)| (y >= a.1 && y < b.1) || (y >= b.1 && y < a.1))
                .map(|(a, b)| {
                    let run = i64::from(y - a.1) * i64::from(b.0 - a.0) / i64::from(b.1 - a.1);
                    a.0 + run as i32
                })
                .take(64)
                .collect();
            cross.sort_unstable();
            for &[a, b] in cross.as_chunks::<2>().0 {
                d.pattern_fill(Rect::new(a, y, b, y + 1), 0, PATCOPY);
            }
        }
        for (&a, &b) in edges() {
            line(d, a, b);
        }
        1
    }
    fn create_compatible_dc(c, _hdc) { new_dc() }
    fn delete_dc(c, hdc) {
        free_dc(hdc);
        1
    }
    fn save_dc(c, hdc) {
        let Some(d) = dc(hdc).filter(|d| (d.nsaved as usize) < d.saved.len()) else {
            return 0;
        };
        d.saved[d.nsaved as usize] = saved_state(d);
        d.nsaved += 1;
        d.nsaved as u32
    }
    // n > 0 a level SaveDC returned, n < 0 that many back.
    fn restore_dc(c, hdc, n) {
        let Some(d) = dc(hdc) else {
            return 0;
        };
        let n = n as i32;
        let level = if n < 0 { d.nsaved + n } else { n - 1 };
        if level < 0 || level >= d.nsaved {
            return 0;
        }
        let s = d.saved[level as usize];
        if s.bitmap != d.bitmap && s.bitmap != 0 {
            select(hdc, s.bitmap);
        }
        let Some(d) = dc(hdc) else {
            return 0;
        };
        (d.font, d.pen, d.brush) = (s.font, s.pen, s.brush);
        (d.text_color, d.bk_color, d.bk_mode) = (s.text_color, s.bk_color, s.bk_mode);
        (d.text_align, d.rop2, d.map_mode) = (s.text_align, s.rop2, s.map_mode);
        (d.cur_x, d.cur_y) = (s.cur_x, s.cur_y);
        (d.vorg_x, d.vorg_y, d.worg_x, d.worg_y) = (s.vorg_x, s.vorg_y, s.worg_x, s.worg_y);
        (d.has_clip, d.clip) = (s.has_clip, s.clip);
        d.nsaved = level;
        1
    }
    fn set_bk_mode(c, hdc, v) { mode(hdc, |d| &mut d.bk_mode, Some(v)) }
    fn get_bk_mode(c, hdc) { mode(hdc, |d| &mut d.bk_mode, None) }
    fn set_rop2(c, hdc, v) { mode(hdc, |d| &mut d.rop2, Some(v)) }
    fn get_rop2(c, hdc) { mode(hdc, |d| &mut d.rop2, None) }
    fn set_map_mode(c, hdc, v) { mode(hdc, |d| &mut d.map_mode, Some(v)) }
    fn get_map_mode(c, hdc) { mode(hdc, |d| &mut d.map_mode, None) }
    fn get_bk_color(c, hdc) { mode(hdc, |d| &mut d.bk_color, None) }
    fn get_text_color(c, hdc) { mode(hdc, |d| &mut d.text_color, None) }
    fn get_text_align(c, hdc) { mode(hdc, |d| &mut d.text_align, None) }
    // Origins only; extents are kept as 1:1.
    fn set_viewport_org_ex(c, hdc, x, y, old) {
        let Some(d) = dc(hdc) else {
            return 0;
        };
        put_point(old, d.vorg_x, d.vorg_y);
        (d.vorg_x, d.vorg_y) = (x as i32, y as i32);
        1
    }
    fn offset_viewport_org_ex(c, hdc, x, y, old) {
        let Some(d) = dc(hdc) else {
            return 0;
        };
        put_point(old, d.vorg_x, d.vorg_y);
        d.vorg_x = d.vorg_x.wrapping_add(x as i32);
        d.vorg_y = d.vorg_y.wrapping_add(y as i32);
        1
    }
    fn get_viewport_org_ex(c, hdc, out) {
        let Some(d) = dc(hdc) else {
            return 0;
        };
        put_point(out, d.vorg_x, d.vorg_y);
        1
    }
    fn set_window_org_ex(c, hdc, x, y, old) {
        let Some(d) = dc(hdc) else {
            return 0;
        };
        put_point(old, d.worg_x, d.worg_y);
        (d.worg_x, d.worg_y) = (x as i32, y as i32);
        1
    }
    fn offset_window_org_ex(c, hdc, x, y, old) {
        let Some(d) = dc(hdc) else {
            return 0;
        };
        put_point(old, d.worg_x, d.worg_y);
        d.worg_x = d.worg_x.wrapping_add(x as i32);
        d.worg_y = d.worg_y.wrapping_add(y as i32);
        1
    }
    fn get_window_org_ex(c, hdc, out) {
        let Some(d) = dc(hdc) else {
            return 0;
        };
        put_point(out, d.worg_x, d.worg_y);
        1
    }
    // Extents: 1:1 is kept; the old extent is (1, 1).
    fn set_ext(c, _hdc, _x, _y, old) {
        put_point(old, 1, 1);
        1
    }
    fn scale_ext(c, _hdc, _xn, _xd, _yn, _yd, old) {
        put_point(old, 1, 1);
        1
    }
    fn get_ext(c, _hdc, out) {
        put_point(out, 1, 1);
        1
    }
    fn lp_to_dp(c, hdc, points, n) { convert_points(hdc, points, n, 1) }
    fn dp_to_lp(c, hdc, points, n) { convert_points(hdc, points, n, -1) }
    fn set_stretch_blt_mode(c, _hdc, _mode) { 1 }
    fn set_brush_org_ex(c, _hdc, _x, _y, old) {
        put_point(old, 0, 0);
        1
    }
    fn get_nearest_color(c, hdc, color) {
        dc(hdc).map_or(color, |d| d.colorref(d.pixel(color & 0xff_ffff)))
    }
    fn get_dc_org_ex(c, hdc, out) {
        let Some(d) = dc(hdc) else {
            return 0;
        };
        put_point(out, d.org_x, d.org_y);
        1
    }
    // No printer escapes.
    fn escape(c, _hdc, _code, _size, _in, _out) { 0 }
}

pub fn register_all() {
    register(
        "GDI32.dll",
        &[
            ("BitBlt", bit_blt),
            ("StretchBlt", stretch_blt),
            ("PatBlt", pat_blt),
            ("StretchDIBits", stretch_di_bits),
            ("SetDIBitsToDevice", set_di_bits_to_device),
            ("MoveToEx", move_to_ex),
            ("LineTo", line_to),
            ("GetCurrentPositionEx", get_current_position_ex),
            ("Rectangle", rectangle_f),
            ("RoundRect", round_rect),
            ("Ellipse", ellipse),
            ("Polyline", polyline),
            ("Polygon", polygon),
            ("CreateCompatibleDC", create_compatible_dc),
            ("DeleteDC", delete_dc),
            ("SaveDC", save_dc),
            ("RestoreDC", restore_dc),
            ("SetBkMode", set_bk_mode),
            ("GetBkMode", get_bk_mode),
            ("GetBkColor", get_bk_color),
            ("GetTextColor", get_text_color),
            ("GetTextAlign", get_text_align),
            ("SetROP2", set_rop2),
            ("GetROP2", get_rop2),
            ("SetMapMode", set_map_mode),
            ("GetMapMode", get_map_mode),
            ("SetViewportOrgEx", set_viewport_org_ex),
            ("OffsetViewportOrgEx", offset_viewport_org_ex),
            ("GetViewportOrgEx", get_viewport_org_ex),
            ("SetWindowOrgEx", set_window_org_ex),
            ("OffsetWindowOrgEx", offset_window_org_ex),
            ("GetWindowOrgEx", get_window_org_ex),
            ("SetViewportExtEx", set_ext),
            ("SetWindowExtEx", set_ext),
            ("ScaleViewportExtEx", scale_ext),
            ("ScaleWindowExtEx", scale_ext),
            ("GetViewportExtEx", get_ext),
            ("GetWindowExtEx", get_ext),
            ("LPtoDP", lp_to_dp),
            ("DPtoLP", dp_to_lp),
            ("SetStretchBltMode", set_stretch_blt_mode),
            ("SetBrushOrgEx", set_brush_org_ex),
            ("GetNearestColor", get_nearest_color),
            ("GetDCOrgEx", get_dc_org_ex),
            ("Escape", escape),
        ],
    );
}
