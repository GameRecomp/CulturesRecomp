// SPDX-License-Identifier: MIT
//! The object table: bitmaps (device-dependent ones at 32 bits, DIB sections as asked),
//! brushes, pens, stock objects, and `SelectObject`, `DeleteObject`, `GetObjectA`.

use super::types::*;
use super::{dc, draw, entry, free_object, gobj, kind_of, new_object, palette, slot, OBJ_HANDLE};
use crate::api::*;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

fn put_face(o: &mut Gobj, face: &[u8]) {
    let n = face.len().min(63);
    o.face = [0; 64];
    o.face[..n].copy_from_slice(&face[..n]);
}

fn stock_object(i: usize, kind: i32) -> &'static mut Gobj {
    // SAFETY: the entry just made or found.
    let o = unsafe { &mut *entry(&super::OBJ_TABLE[i]) };
    (o.kind, o.stock) = (kind, true);
    o
}

fn make_stock_objects() {
    let brush = |i, color, style| {
        let o = stock_object(i, OB_BRUSH);
        (o.color, o.style) = (color, style);
    };
    let pen = |i, color, style| {
        let o = stock_object(i, OB_PEN);
        (o.color, o.style, o.pwidth) = (color, style, 1);
    };
    let font = |i, face: &[u8], height, weight, pitch| {
        let o = stock_object(i, OB_FONT);
        (o.height, o.weight, o.pitch) = (height, weight, pitch);
        put_face(o, face);
    };
    brush(0, 0xffffff, 0); // WHITE_BRUSH
    brush(1, 0xc0c0c0, 0); // LTGRAY_BRUSH
    brush(2, 0x808080, 0); // GRAY_BRUSH
    brush(3, 0x404040, 0); // DKGRAY_BRUSH
    brush(4, 0x000000, 0); // BLACK_BRUSH
    brush(5, 0, 1); // NULL_BRUSH (BS_NULL)
    pen(6, 0xffffff, 0); // WHITE_PEN
    pen(7, 0x000000, 0); // BLACK_PEN
    pen(8, 0, 5); // NULL_PEN
    font(10, b"Terminal", 12, 400, 1); // OEM_FIXED_FONT
    font(11, b"Courier New", -13, 400, 1); // ANSI_FIXED_FONT
    font(12, b"MS Sans Serif", -11, 400, 2); // ANSI_VAR_FONT
    font(13, b"System", 16, 700, 2); // SYSTEM_FONT
    font(14, b"System", 16, 700, 2); // DEVICE_DEFAULT_FONT
    font(16, b"Fixedsys", 15, 400, 1); // SYSTEM_FIXED_FONT
    font(17, b"MS Sans Serif", -11, 400, 2); // DEFAULT_GUI_FONT
                                             // 15 is DEFAULT_PALETTE; 18 DC_BRUSH and 19 DC_PEN behave as white and black.
    brush(18, 0xffffff, 0);
    pen(19, 0x000000, 0);
    // 20: the default bitmap of a memory DC, 1x1 monochrome.
    let o = stock_object(20, OB_BITMAP);
    (o.w, o.h, o.bpp, o.widthbytes) = (1, 1, 1, 2);
}

/// Stock objects have fixed handles.
pub fn stock(i: u32) -> u32 {
    static MADE: AtomicBool = AtomicBool::new(false);
    if !MADE.swap(true, Relaxed) {
        make_stock_objects();
    }
    if i == 15 {
        return palette::DEFAULT_PALETTE;
    }
    let h = OBJ_HANDLE + 4 * i;
    if i <= 20 && slot(h).is_some_and(|o| o.kind != OB_FREE) {
        h
    } else {
        0
    }
}

impl Gobj {
    /// A bitmap as pixels a DC can draw into or read from.
    pub fn pixel_view(&self) -> Pixels {
        let (rmask, gmask, bmask) = match self.bpp {
            16 if !self.dib => (0xf800, 0x07e0, 0x001f),
            16 => {
                let [r, g, b] = self.masks;
                (
                    if r != 0 { r } else { 0x7c00 },
                    if g != 0 { g } else { 0x03e0 },
                    if b != 0 { b } else { 0x001f },
                )
            }
            24.. => (0xff0000, 0xff00, 0xff),
            _ => (0, 0, 0),
        };
        let (mut base, mut pitch) = (self.pixels, self.widthbytes);
        if self.bottom_up && self.h != 0 {
            base = self
                .pixels
                .wrapping_add((self.h - 1).wrapping_mul(self.widthbytes));
            pitch = self.widthbytes.wrapping_neg(); // rows upwards: addresses wrap round
        }
        Pixels {
            pixels: base,
            w: self.w,
            h: self.h,
            pitch,
            bpp: self.bpp,
            rmask,
            gmask,
            bmask,
        }
    }
}

fn copy(to: u32, from: u32, n: u32) {
    let data = bytes(from, n as usize).to_vec();
    bytes(to, n as usize).copy_from_slice(&data);
}

fn new_bitmap(w: u32, h: u32, bpp: u32, bits: u32) -> u32 {
    if w == 0 || h == 0 || w > 16384 || h > 16384 {
        return 0;
    }
    let handle = new_object(OB_BITMAP);
    let Some(b) = gobj(handle, OB_BITMAP) else {
        return 0;
    };
    (b.w, b.h, b.bpp) = (w, h, bpp);
    b.widthbytes = (w * bpp).div_ceil(16) * 2; // rows are word aligned
    b.pixels = vm::heap_alloc(0, b.widthbytes * h, true);
    b.own_pixels = true;
    if bits != 0 {
        copy(b.pixels, bits, b.widthbytes * h);
    }
    handle
}

/// A BITMAPINFO's color table into `b`; `DIB_PAL_COLORS` gives gray.
fn read_colors(b: &mut Gobj, bmi: u32, usage: u32) {
    let (header, bpp) = (ld32(bmi), ld16(bmi + 14));
    let (compression, used) = (ld32(bmi + 16), ld32(bmi + 32));
    if bpp <= 8 {
        let n = if used != 0 { used } else { 1 << bpp }.min(256);
        b.ncolors = n;
        for i in 0..n {
            b.colors[i as usize] = if usage == 1 {
                u32::from(ld16(bmi + header + 2 * i) & 0xff) * 0x01_0101
            } else {
                ld32(bmi + header + 4 * i) & 0xff_ffff // RGBQUAD: B, G, R, 0
            };
        }
    } else if compression == 3 {
        // BI_BITFIELDS: after the header, or in a V4/V5 one.
        b.masks = [ld32(bmi + 40), ld32(bmi + 44), ld32(bmi + 48)];
    }
}

/// A DIB's width and height (rows).
fn dib_size(header: u32) -> (u32, u32) {
    (ld32(header + 4), (ld32(header + 8) as i32).unsigned_abs())
}

/// A 32-bit bitmap with the picture of a DIB.
pub fn bitmap_from_dib(bmi: u32, bits: u32) -> u32 {
    let (w, h) = dib_size(bmi);
    let handle = new_bitmap(w, h, 32, 0);
    if handle != 0 {
        draw::draw_dib_into(handle, bits, bmi, 0);
    }
    handle
}

fn new_brush(style: u32, color: u32, hatch: u32, pattern: u32) -> u32 {
    let h = new_object(OB_BRUSH);
    if let Some(b) = gobj(h, OB_BRUSH) {
        (b.style, b.color, b.hatch, b.pattern) = (style, color & 0xff_ffff, hatch, pattern);
    }
    h
}

pub fn solid_brush(color: u32) -> u32 {
    new_brush(0, color, 0, 0)
}

fn new_pen(style: u32, width: u32, color: u32) -> u32 {
    let h = new_object(OB_PEN);
    if let Some(p) = gobj(h, OB_PEN) {
        (p.style, p.pwidth, p.color) = (style & 0xf, width.max(1), color & 0xff_ffff);
    }
    h
}

/// Select an object into a DC: the object it replaced.
pub fn select(hdc: u32, h: u32) -> u32 {
    let kind = kind_of(h);
    let Some(d) = dc(hdc) else {
        return 0;
    };
    let swap = |current: &mut u32, default| {
        let old = if *current != 0 {
            *current
        } else {
            stock(default)
        };
        *current = h;
        old
    };
    match kind {
        OB_BITMAP => {
            let Some(b) = gobj(h, OB_BITMAP) else {
                return 0;
            };
            let old = swap(&mut d.bitmap, 20);
            d.target = if b.pixels != 0 {
                b.pixel_view()
            } else {
                Pixels::default()
            };
            if b.bpp <= 8 && b.ncolors != 0 {
                for (i, p) in d.palette.iter_mut().enumerate() {
                    *p = if (i as u32) < b.ncolors {
                        b.colors[i]
                    } else {
                        0
                    };
                }
                d.has_palette = 1;
            }
            d.vis.n = -1;
            old
        }
        OB_FONT => swap(&mut d.font, 13),
        OB_PEN => swap(&mut d.pen, 7),
        OB_BRUSH => swap(&mut d.brush, 0),
        OB_REGION => {
            let Some(o) = gobj(h, OB_REGION) else {
                return 0;
            };
            d.has_clip = true;
            d.clip = o.rgn;
            match o.rgn.n {
                0 => 1,
                1 => 2,
                _ => 3,
            }
        }
        _ => 0,
    }
}

/// The bytes `GetObjectA` gives: BITMAP (24, DIBSECTION 84), LOGFONTA (60), LOGPEN (16),
/// LOGBRUSH (12).
fn describe(o: &Gobj, room: u32) -> Option<Vec<u8>> {
    let words = |v: &[u32]| v.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<u8>>();
    Some(match o.kind {
        OB_BITMAP => {
            let mut out = words(&[0, o.w, o.h, o.widthbytes]);
            out.extend_from_slice(&1u16.to_le_bytes());
            out.extend_from_slice(&(o.bpp as u16).to_le_bytes());
            out.extend(words(&[if o.dib { o.pixels } else { 0 }]));
            if o.dib && room >= 84 {
                // DIBSECTION: BITMAPINFOHEADER, masks, section, offset.
                let height = if o.bottom_up { o.h } else { o.h.wrapping_neg() };
                out.extend(words(&[
                    40,
                    o.w,
                    height,
                    1 | (o.bpp << 16),
                    0,
                    o.widthbytes * o.h,
                    0,
                    0,
                    o.ncolors,
                    0,
                ]));
                out.extend(words(&o.masks));
                out.resize(84, 0);
            }
            out
        }
        OB_FONT => {
            let mut out = words(&[o.height as u32, o.width as u32, 0, 0, o.weight]);
            out.resize(60, 0);
            out[20] = o.italic as u8;
            out[21] = o.underline as u8;
            out[23] = o.charset as u8;
            out[27] = o.pitch as u8;
            out[28..59].copy_from_slice(&o.face[..31]);
            out
        }
        OB_PEN => words(&[o.style, o.pwidth, 0, o.color]),
        OB_BRUSH => words(&[
            o.style,
            o.color,
            if o.style == 3 { o.pattern } else { o.hatch },
        ]),
        _ => return None,
    })
}

stdcall! {
    fn get_stock_object(c, i) { stock(i) }
    fn create_bitmap_indirect(c, p) {
        let (w, h, bpp, bits) = (ld32(p + 4), ld32(p + 8), ld16(p + 18), ld32(p + 20));
        let handle = new_bitmap(w, h, bpp.into(), 0);
        if let Some(b) = gobj(handle, OB_BITMAP).filter(|_| bits != 0) {
            let stride = ld32(p + 12).max(b.widthbytes);
            for y in 0..h {
                copy(b.pixels + y * b.widthbytes, bits + y * stride, b.widthbytes);
            }
        }
        handle
    }
    fn create_bitmap(c, w, h, planes, bpp, bits) { new_bitmap(w, h, bpp * planes.max(1), bits) }
    // As the DC's pixels (a memory DC without a bitmap of its own is monochrome).
    fn create_compatible_bitmap(c, hdc, w, h) {
        let d = dc(hdc);
        let mut bpp = match &d {
            Some(d) if d.target.pixels != 0 => d.target.bpp,
            Some(d) if d.hwnd == 0 => 1,
            _ => 32,
        };
        if bpp == 8 || bpp == 24 {
            bpp = 32;
        }
        new_bitmap(w.max(1), h.max(1), bpp, 0)
    }
    fn create_dib_section(c, _hdc, bmi, usage, out_bits, _section, _offset) {
        let (w, h) = (ld32(bmi + 4) as i32, ld32(bmi + 8) as i32);
        let bpp = u32::from(ld16(bmi + 14));
        if w <= 0 || h == 0 || bpp == 0 {
            return 0;
        }
        let rows = h.unsigned_abs();
        let handle = new_object(OB_BITMAP);
        let Some(b) = gobj(handle, OB_BITMAP) else {
            return 0;
        };
        (b.w, b.h, b.bpp) = (w as u32, rows, bpp);
        b.dib = true;
        b.bottom_up = h > 0;
        b.widthbytes = (w as u32).wrapping_mul(bpp).div_ceil(32) * 4; // DIB rows are dword aligned
        b.pixels = vm::heap_alloc(0, b.widthbytes.saturating_mul(rows), true);
        b.own_pixels = true;
        read_colors(b, bmi, usage);
        if out_bits != 0 {
            st32(out_bits, b.pixels);
        }
        if trace(c"gdi") {
            eprintln!("[gdi] DIB section {w}x{h}, {bpp} bits");
        }
        handle
    }
    // A 32-bit bitmap, filled from the DIB with CBM_INIT (4).
    fn create_di_bitmap(c, _hdc, header, init, bits, bmi, usage) {
        let (w, h) = dib_size(header);
        let handle = new_bitmap(w, h, 32, 0);
        if handle != 0 && init & 4 != 0 && bits != 0 && bmi != 0 {
            draw::draw_dib_into(handle, bits, bmi, usage);
        }
        handle
    }
    // Of the DIB section selected into the DC.
    fn set_dib_color_table(c, hdc, start, n, colors) {
        let Some(d) = dc(hdc) else {
            return 0;
        };
        let Some(b) = gobj(d.bitmap, OB_BITMAP).filter(|b| b.dib && b.bpp <= 8) else {
            return 0;
        };
        let k = n.min(256u32.saturating_sub(start));
        for i in 0..k {
            let q = ld32(colors + 4 * i) & 0xff_ffff;
            b.colors[(start + i) as usize] = q;
            d.palette[(start + i) as usize] = q;
        }
        b.ncolors = b.ncolors.max(start + k);
        d.has_palette = 1;
        k
    }
    fn get_bitmap_bits(c, h, n, out) {
        let Some(b) = gobj(h, OB_BITMAP).filter(|b| b.pixels != 0) else {
            return 0;
        };
        let n = n.min(b.widthbytes * b.h);
        copy(out, b.pixels, n);
        n
    }
    fn create_solid_brush(c, color) { solid_brush(color) }
    fn create_hatch_brush(c, hatch, color) { new_brush(2, color, hatch, 0) }
    // The brush keeps its own copy of the pattern.
    fn create_pattern_brush(c, h) {
        let Some(source) = gobj(h, OB_BITMAP) else {
            return 0;
        };
        let pattern = new_bitmap(source.w, source.h, source.bpp, 0);
        if let Some(b) = gobj(pattern, OB_BITMAP) {
            let n = source.widthbytes.min(b.widthbytes);
            let view = source.pixel_view();
            for y in 0..source.h {
                copy(b.pixels + y * b.widthbytes, view.pixels.wrapping_add(y.wrapping_mul(view.pitch)), n);
            }
            b.colors = source.colors;
            b.ncolors = source.ncolors;
        }
        new_brush(3, 0, 0, pattern) // BS_PATTERN
    }
    fn create_brush_indirect(c, p) {
        let style = ld32(p);
        new_brush(style, ld32(p + 4), ld32(p + 8), if style == 3 { ld32(p + 8) } else { 0 })
    }
    // Styles are drawn solid (PS_NULL 5 excepted).
    fn create_pen(c, style, width, color) { new_pen(style, width, color) }
    fn create_pen_indirect(c, p) { new_pen(ld32(p), ld32(p + 4), ld32(p + 12)) }
    fn select_object(c, hdc, h) { select(hdc, h) }
    fn delete_object(c, h) {
        if palette::is_palette(h) {
            palette::free(h);
            return 1;
        }
        let Some(o) = slot(h).filter(|o| o.kind != OB_FREE) else {
            return 0;
        };
        if o.kind == OB_BRUSH && o.pattern != 0 {
            free_object(o.pattern);
        }
        free_object(h);
        1
    }
    fn get_object(c, h, n, out) {
        if palette::is_palette(h) {
            if out != 0 && n >= 2 {
                st16(out, 256);
            }
            return 2;
        }
        let Some(data) = slot(h).and_then(|o| describe(o, n)) else {
            return 0;
        };
        let mut size = data.len() as u32;
        if out == 0 {
            return size;
        }
        size = size.min(n);
        bytes(out, size as usize).copy_from_slice(&data[..size as usize]);
        size
    }
    // OBJ_PEN 1, BRUSH 2, DC 3, PAL 5, FONT 6, BITMAP 7, REGION 8, MEMDC 10.
    fn get_object_type(c, h) {
        if let Some(d) = dc(h) {
            return if d.hwnd != 0 { 3 } else { 10 };
        }
        if palette::is_palette(h) {
            return 5;
        }
        [0, 7, 6, 1, 2, 8][kind_of(h) as usize]
    }
    fn get_current_object(c, hdc, kind) {
        let Some(d) = dc(hdc) else {
            return 0;
        };
        let (current, default) = match kind {
            1 => (d.pen, 7),
            2 => (d.brush, 0),
            6 => (d.font, 13),
            7 => (d.bitmap, 20),
            _ => return 0,
        };
        if current != 0 { current } else { stock(default) }
    }
}

pub fn register_all() {
    register(
        "GDI32.dll",
        &[
            ("GetStockObject", get_stock_object),
            ("CreateBitmapIndirect", create_bitmap_indirect),
            ("CreateBitmap", create_bitmap),
            ("CreateCompatibleBitmap", create_compatible_bitmap),
            ("CreateDIBSection", create_dib_section),
            ("CreateDIBitmap", create_di_bitmap),
            ("SetDIBColorTable", set_dib_color_table),
            ("GetBitmapBits", get_bitmap_bits),
            ("CreateSolidBrush", create_solid_brush),
            ("CreateHatchBrush", create_hatch_brush),
            ("CreatePatternBrush", create_pattern_brush),
            ("CreateBrushIndirect", create_brush_indirect),
            ("CreatePen", create_pen),
            ("CreatePenIndirect", create_pen_indirect),
            ("SelectObject", select_object),
            ("DeleteObject", delete_object),
            ("GetObjectA", get_object),
            ("GetObjectType", get_object_type),
            ("GetCurrentObject", get_current_object),
        ],
    );
}

// ---- for the modules still in C (objects.h, gdi32.h) ----

#[no_mangle]
pub extern "C" fn rc_gdi_stock(i: u32) -> u32 {
    stock(i)
}

#[no_mangle]
pub extern "C" fn rc_gobj_kind(h: u32) -> i32 {
    kind_of(h)
}

#[no_mangle]
pub extern "C" fn rc_gobj_free(h: u32) {
    free_object(h);
}

#[no_mangle]
pub extern "C" fn rc_gdi_bitmap_pixels(b: &Gobj, out: &mut Pixels) {
    *out = b.pixel_view();
}

#[no_mangle]
pub extern "C" fn rc_gdi_bitmap(
    h: u32,
    width: &mut u32,
    height: &mut u32,
    bpp: &mut u32,
    widthbytes: &mut u32,
    pixels: &mut u32,
) -> bool {
    let Some(b) = gobj(h, OB_BITMAP) else {
        return false;
    };
    (*width, *height, *bpp, *widthbytes, *pixels) = (b.w, b.h, b.bpp, b.widthbytes, b.pixels);
    true
}

#[no_mangle]
pub extern "C" fn rc_gdi_select(hdc: u32, h: u32) -> u32 {
    select(hdc, h)
}

#[no_mangle]
pub extern "C" fn rc_gdi_solid_brush(color: u32) -> u32 {
    solid_brush(color)
}

#[no_mangle]
pub extern "C" fn rc_gdi_bitmap_from_dib(bmi: u32, bits: u32) -> u32 {
    bitmap_from_dib(bmi, bits)
}
