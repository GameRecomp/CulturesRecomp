// SPDX-License-Identifier: MIT
//! Fonts and text. Text is rasterised by the platform's fonts without antialiasing, in the DC's
//! text color, over its background color when the background mode is OPAQUE (the default), and
//! drawn through the clipping of the DC.

use super::objects::stock;
use super::types::*;
use super::{dc, gobj, new_object};
use crate::api::*;
use rc_runtime::imports;

const TA_RIGHT: u32 = 2;
const TA_CENTER: u32 = 6;
const TA_BOTTOM: u32 = 8;
const TA_BASELINE: u32 = 24;
const ETO_OPAQUE: u32 = 2;
const ETO_CLIPPED: u32 = 4;
const MAX_TEXT: u32 = 2048;

pub use rc_platform::text::{Font, Metrics};

fn get_font(face: &[u8], height: i32, weight: u32, italic: bool) -> Option<Font> {
    rc_platform::text::get(face, height, weight as i32, italic)
}

/// The metrics of a font, or what is assumed without one.
pub fn metrics(f: Option<Font>) -> Metrics {
    f.map_or(Metrics::FALLBACK, Font::metrics)
}

fn face_name(o: &Gobj) -> &[u8] {
    &o.face[..o.face.iter().position(|&b| b == 0).unwrap_or(o.face.len())]
}

fn font_object(d: &Dc) -> Option<&'static mut Gobj> {
    gobj(if d.font != 0 { d.font } else { stock(13) }, OB_FONT)
}

/// The platform's font for the DC's (`None` if no font file is found).
pub fn font_of(d: &Dc) -> Option<Font> {
    let own =
        font_object(d).and_then(|f| get_font(face_name(f), f.height, f.weight, f.italic != 0));
    own.or_else(|| get_font(b"System", 16, 700, false))
}

/// Code page 1252 as a character.
fn unicode(b: u8) -> char {
    const HIGH: [u16; 32] = [
        0x20ac, 0x0081, 0x201a, 0x0192, 0x201e, 0x2026, 0x2020, 0x2021, 0x02c6, 0x2030, 0x0160,
        0x2039, 0x0152, 0x008d, 0x017d, 0x008f, 0x0090, 0x2018, 0x2019, 0x201c, 0x201d, 0x2022,
        0x2013, 0x2014, 0x02dc, 0x2122, 0x0161, 0x203a, 0x0153, 0x009d, 0x017e, 0x0178,
    ];
    let cp = if (0x80..0xa0).contains(&b) {
        u32::from(HIGH[usize::from(b - 0x80)])
    } else {
        b.into()
    };
    char::from_u32(cp).unwrap_or('?')
}

fn utf8(s: &[u8]) -> String {
    s.iter()
        .take_while(|&&b| b != 0)
        .map(|&b| unicode(b))
        .collect()
}

/// Draw code page 1252 text at (x, y) in DC device coordinates (cell top-left), clipped, in the
/// DC's text color, without background; the advance width.
pub fn draw(d: &Dc, x: i32, y: i32, s: &[u8]) -> i32 {
    let Some(f) = font_of(d).filter(|_| d.target.pixels != 0) else {
        return 0;
    };
    let v = d.pixel(d.text_color);
    f.draw(&utf8(s), |px, py| d.plot(x + px, y + py, v))
}

/// The size of code page 1252 text in the DC's font.
pub fn size(d: &Dc, s: &[u8]) -> (i32, i32) {
    font_of(d).map_or((0, 16), |f| f.size(&utf8(s)))
}

/// The guest's text of `n` characters.
fn guest_text(s: u32, n: u32) -> Vec<u8> {
    bytes(s, n.min(MAX_TEXT) as usize).to_vec()
}

/// Text at (x, y) logical, aligned as the DC says; `options`, `rect`: `ExtTextOut`'s.
fn text_out(d: &mut Dc, x: i32, y: i32, s: u32, n: u32, options: u32, rect: u32) {
    let raw = guest_text(s, n);
    let (w, h) = size(d, &raw);
    let m = metrics(font_of(d));
    let (mut x, mut y) = (d.x(x), d.y(y));
    let align = d.text_align;
    if align & TA_CENTER == TA_CENTER {
        x -= w / 2;
    } else if align & TA_RIGHT != 0 {
        x -= w;
    }
    if align & TA_BASELINE == TA_BASELINE {
        y -= m.ascent;
    } else if align & TA_BOTTOM != 0 {
        y -= h;
    }
    let r = if rect != 0 {
        let v = |at| ld32(rect + at) as i32;
        d.logical(v(0), v(4), v(8), v(12))
    } else {
        Rect::default()
    };
    if rect != 0 && options & ETO_OPAQUE != 0 {
        d.fill(r, d.bk_color);
    } else if d.bk_mode != 1 && !raw.is_empty() {
        d.fill(Rect::new(x, y, x + w, y + h), d.bk_color);
    }
    let (had, keep) = (d.has_clip, d.clip);
    if rect != 0 && options & ETO_CLIPPED != 0 {
        if !d.has_clip {
            const FAR: i32 = 0x4000_0000;
            d.clip = Rgn::from(Rect::new(-FAR, -FAR, FAR, FAR));
            d.has_clip = true;
        }
        d.clip.and_rect(r);
    }
    draw(d, x, y, &raw);
    d.has_clip = had;
    d.clip = keep;
}

#[allow(clippy::too_many_arguments)] // CreateFontA's
fn new_font(
    height: i32,
    width: i32,
    weight: u32,
    italic: u32,
    underline: u32,
    charset: u32,
    pitch: u32,
    face: &[u8],
) -> u32 {
    let h = new_object(OB_FONT);
    let Some(f) = gobj(h, OB_FONT) else {
        return 0;
    };
    (f.height, f.width) = (height, width);
    f.weight = if weight != 0 { weight } else { 400 };
    (f.italic, f.underline, f.charset, f.pitch) = (italic, underline, charset, pitch);
    let face: &[u8] = if face.is_empty() { b"Arial" } else { face };
    let n = face.len().min(63);
    f.face = [0; 64];
    f.face[..n].copy_from_slice(&face[..n]);
    if trace(c"gdi") {
        eprintln!(
            "[gdi] font \"{}\" height {height} weight {}{}",
            String::from_utf8_lossy(&face[..n]),
            f.weight,
            if italic != 0 { " italic" } else { "" }
        );
    }
    h
}

fn face_of(d: &Dc) -> Vec<u8> {
    font_object(d).map_or_else(|| b"System".to_vec(), |f| face_name(f).to_vec())
}

/// One `ENUMLOGFONTEXA` and `NEWTEXTMETRICEXA` for a family.
unsafe fn enum_face(cpu: *mut Cpu, face: &[u8], callback: u32, param: u32) -> u32 {
    let (elf, ntm) = (vm::heap_alloc(0, 188, true), vm::heap_alloc(0, 96, true));
    st32(elf, -16i32 as u32);
    st32(elf + 16, 400);
    st8(elf + 27, 0x22); // VARIABLE_PITCH | FF_SWISS
    put_str(elf + 28, 32, face);
    put_str(elf + 60, 64, face);
    put_str(elf + 124, 32, b"Regular");
    put_str(elf + 156, 32, b"Western");
    let m = metrics(get_font(face, -16, 400, false));
    let fields = [
        (0, m.height),
        (4, m.ascent),
        (8, m.descent),
        (12, m.internal_leading),
        (20, m.avg_width),
        (24, m.max_width),
        (28, 400),
        (36, 96),
        (40, 96),
    ];
    for (at, v) in fields {
        st32(ntm + at, v as u32);
    }
    for (at, v) in [(44, 0x20), (45, 0xff), (46, 0x1f), (47, 0x20), (51, 0x22)] {
        st8(ntm + at, v);
    }
    // TRUETYPE_FONTTYPE
    let r = imports::call_guest(cpu, callback, &[elf, ntm, 4, param]);
    vm::heap_free(elf);
    vm::heap_free(ntm);
    r
}

stdcall! {
    fn create_font(c, height, width, _escapement, _orientation, weight, italic, underline, _strikeout, charset, _precision, _clip, _quality, pitch, face) {
        let face = cstr(face).unwrap_or_default().to_vec();
        new_font(height as i32, width as i32, weight, italic & 0xff, underline & 0xff, charset & 0xff, pitch & 0xff, &face)
    }
    fn create_font_indirect(c, lf) {
        let face = bytes(lf + 28, 32);
        let face = face[..face.iter().position(|&b| b == 0).unwrap_or(32)].to_vec();
        new_font(
            ld32(lf) as i32,
            ld32(lf + 4) as i32,
            ld32(lf + 16),
            ld8(lf + 20).into(),
            ld8(lf + 21).into(),
            ld8(lf + 23).into(),
            ld8(lf + 27).into(),
            &face,
        )
    }
    fn set_text_color(c, hdc, color) {
        dc(hdc).map_or(0, |d| std::mem::replace(&mut d.text_color, color & 0xff_ffff))
    }
    fn set_text_align(c, hdc, align) {
        dc(hdc).map_or(0, |d| std::mem::replace(&mut d.text_align, align))
    }
    // Fonts are the platform's: none was added, so none is removed.
    fn remove_font_resource(c, _file) { 0 }
    fn text_out_a(c, hdc, x, y, s, n) {
        if let Some(d) = dc(hdc) {
            text_out(d, x as i32, y as i32, s, n, 0, 0);
        }
        1
    }
    fn ext_text_out(c, hdc, x, y, options, rect, s, n, _dx) {
        if let Some(d) = dc(hdc) {
            text_out(d, x as i32, y as i32, s, n, options, rect);
        }
        1
    }
    fn get_text_extent(c, hdc, s, n, out) {
        let Some(d) = dc(hdc) else {
            return 0;
        };
        let (w, mut h) = size(d, &guest_text(s, n));
        if let Some(f) = font_of(d) {
            h = f.metrics().height;
        }
        st32(out, w as u32);
        st32(out + 4, h as u32);
        1
    }
    fn get_text_metrics(c, hdc, t) {
        let Some(d) = dc(hdc) else {
            return 0;
        };
        let m = metrics(font_of(d));
        let o = font_object(d);
        bytes(t, 56).fill(0);
        let weight = o.as_ref().map_or(400, |o| o.weight as i32);
        let fields = [
            (0, m.height),
            (4, m.ascent),
            (8, m.descent),
            (12, m.internal_leading),
            (20, m.avg_width),
            (24, m.max_width),
            (28, weight),
            (36, 96),
            (40, 96),
        ];
        for (at, v) in fields {
            st32(t + at, v as u32);
        }
        // first, last, default and break character
        for (at, v) in [(44, 0x20), (45, 0xff), (46, 0x1f), (47, 0x20)] {
            st8(t + at, v);
        }
        st8(t + 48, o.as_ref().map_or(0, |o| o.italic as u8));
        st8(t + 49, o.as_ref().map_or(0, |o| o.underline as u8));
        // TMPF_FIXED_PITCH (1) means variable here, plus TrueType (4)
        st8(t + 51, if o.is_some_and(|o| o.pitch == 1) { 0x04 } else { 0x05 });
        1
    }
    fn get_char_width(c, hdc, first, last, out) {
        let Some(d) = dc(hdc).filter(|_| last >= first && last <= 255) else {
            return 0;
        };
        for ch in first..=last {
            st32(out + 4 * (ch - first), size(d, &[ch as u8]).0 as u32);
        }
        1
    }
    fn get_char_abc_widths(c, hdc, first, last, out) {
        let f = dc(hdc).and_then(|d| font_of(d));
        let Some(f) = f.filter(|_| last >= first && last <= 255) else {
            return 0;
        };
        for ch in first..=last {
            let (a, b, cc) = f.abc(unicode(ch as u8)).unwrap_or((0, 1, 0));
            for (i, v) in [a, b, cc].into_iter().enumerate() {
                st32(out + 12 * (ch - first) + 4 * i as u32, v as u32);
            }
        }
        1
    }
    fn get_text_face(c, hdc, n, buffer) {
        let face = dc(hdc).map_or_else(|| b"System".to_vec(), |d| face_of(d));
        if buffer == 0 {
            return face.len() as u32 + 1;
        }
        put_str(buffer, n, &face) + 1
    }
    fn enum_font_families_ex(cpu, _hdc, lf, callback, param, _flags) {
        let face = cstr(lf + 28).unwrap_or_default().to_vec();
        if !face.is_empty() {
            return enum_face(cpu, &face, callback, param);
        }
        let mut r = 1;
        for name in [&b"Arial"[..], b"Courier New", b"Times New Roman"] {
            r = enum_face(cpu, name, callback, param);
            if r == 0 {
                break;
            }
        }
        r
    }
}

pub fn register_all() {
    register(
        "GDI32.dll",
        &[
            ("CreateFontA", create_font),
            ("CreateFontIndirectA", create_font_indirect),
            ("SetTextColor", set_text_color),
            ("SetTextAlign", set_text_align),
            ("TextOutA", text_out_a),
            ("ExtTextOutA", ext_text_out),
            ("GetTextExtentPoint32A", get_text_extent),
            ("GetTextExtentPointA", get_text_extent),
            ("GetTextMetricsA", get_text_metrics),
            ("GetCharWidthA", get_char_width),
            ("GetCharWidth32A", get_char_width),
            ("GetCharABCWidthsA", get_char_abc_widths),
            ("GetTextFaceA", get_text_face),
            ("EnumFontFamiliesExA", enum_font_families_ex),
            ("RemoveFontResourceA", remove_font_resource),
        ],
    );
}
