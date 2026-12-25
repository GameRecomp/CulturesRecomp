// SPDX-License-Identifier: MIT
//! Drawing for windows and controls: the system colors (the classic Windows 2000 scheme) and
//! their brushes, `DrawText`, 3D edges, `FillRect` and friends, bitmaps from resources, and the
//! small string and DDE helpers programs built with MFC call.

use super::resources;
use super::*;
use crate::api::*;
use crate::gdi32::types::{Dc, Rect, Rgn, OB_BRUSH};
use crate::gdi32::{self, gobj};
use rc_runtime::imports;

const DT_CENTER: u32 = 0x1;
const DT_RIGHT: u32 = 0x2;
const DT_VCENTER: u32 = 0x4;
const DT_BOTTOM: u32 = 0x8;
const DT_WORDBREAK: u32 = 0x10;
pub const DT_SINGLELINE: u32 = 0x20;
const DT_EXPANDTABS: u32 = 0x40;
const DT_NOCLIP: u32 = 0x100;
const DT_CALCRECT: u32 = 0x400;
pub const DT_NOPREFIX: u32 = 0x800;
const DT_PATH_ELLIPSIS: u32 = 0x4000;
const DT_END_ELLIPSIS: u32 = 0x8000;
const DT_WORD_ELLIPSIS: u32 = 0x40000;
const DT_HIDEPREFIX: u32 = 0x10_0000;

const DSTINVERT: u32 = 0x0055_0009;
const PATCOPY: u32 = 0x00f0_0021;
/// The longest line drawn.
const MAX_LINE: usize = 1000;
const FAR: i32 = 0x3fff_ffff;

const SYS_COLORS: [u32; 31] = [
    0xc8d0d4, 0xa56e3a, 0x6a240a, 0x808080, 0xc8d0d4, 0xffffff, 0x000000, 0x000000, 0x000000,
    0xffffff, 0xc8d0d4, 0xc8d0d4, 0x808080, 0x6a240a, 0xffffff, 0xc8d0d4, 0x808080, 0x808080,
    0x000000, 0xc8d0d4, 0xffffff, 0x404040, 0xc8d0d4, 0x000000, 0xe1ffff, 0xb5b5b5, 0x800000,
    0xf0caa6, 0xc0c0c0, 0xc8d0d4, 0xc8d0d4,
];

pub fn sys_color(i: u32) -> u32 {
    SYS_COLORS.get(i as usize).copied().unwrap_or(0)
}

static BRUSHES: Global<[u32; 31]> = Global::new([0; 31]);

pub fn sys_brush(i: u32) -> u32 {
    let Some(slot) = BRUSHES.get().get_mut(i as usize) else {
        return 0;
    };
    if *slot == 0 {
        *slot = gdi32::solid_brush(SYS_COLORS[i as usize]);
        if let Some(b) = gobj(*slot, OB_BRUSH) {
            b.stock = true;
        }
    }
    *slot
}

/// The color of a WNDCLASS hbrBackground value or a COLOR_* + 1 value; `None`: none.
pub fn brush_color(brush: u32) -> Option<u32> {
    if (1..=31).contains(&brush) {
        return Some(SYS_COLORS[brush as usize - 1]);
    }
    gobj(brush, OB_BRUSH)
        .filter(|b| b.style != 1)
        .map(|b| b.color)
}

/// The default font for controls and dialogs.
pub fn gui_font() -> u32 {
    gdi32::stock(17)
}

/// A rectangle in logical coordinates of a DC as device coordinates.
fn device_rect(d: &Dc, r: Rect) -> Rect {
    d.logical(r.l, r.t, r.r, r.b)
}

pub fn fill_brush(d: &Dc, r: Rect, brush: u32) {
    if (1..=31).contains(&brush) {
        d.fill(r, SYS_COLORS[brush as usize - 1]);
    } else {
        d.pattern_fill(r, brush, PATCOPY);
    }
}

/// A dotted rectangle drawn by inverting, so twice removes it.
pub fn focus_rect(d: &Dc, r: Rect) {
    if d.target.pixels == 0 {
        return;
    }
    let invert = |x, y| d.pattern_fill(Rect::new(x, y, x + 1, y + 1), 0, DSTINVERT);
    for x in (r.l..r.r).step_by(2) {
        invert(x, r.t);
        invert(x, r.b - 1);
    }
    for y in (r.t + 2..r.b - 1).step_by(2) {
        invert(r.l, y);
        invert(r.r - 1, y);
    }
}

/// One ring of a 3D edge; the rectangle shrinks by the sides drawn.
fn edge_ring(d: &Dc, r: &mut Rect, top_left: u32, bottom_right: u32, flags: u32) {
    if flags & 2 != 0 {
        d.fill(Rect::new(r.l, r.t, r.r, r.t + 1), top_left);
    }
    if flags & 1 != 0 {
        d.fill(Rect::new(r.l, r.t, r.l + 1, r.b), top_left);
    }
    if flags & 8 != 0 {
        d.fill(Rect::new(r.l, r.b - 1, r.r, r.b), bottom_right);
    }
    if flags & 4 != 0 {
        d.fill(Rect::new(r.r - 1, r.t, r.r, r.b), bottom_right);
    }
    r.l += i32::from(flags & 1 != 0);
    r.t += i32::from(flags & 2 != 0);
    r.r -= i32::from(flags & 4 != 0);
    r.b -= i32::from(flags & 8 != 0);
}

/// 3D edges: BDR_RAISEDOUTER 1, SUNKENOUTER 2, RAISEDINNER 4, SUNKENINNER 8; sides BF_LEFT 1,
/// TOP 2, RIGHT 4, BOTTOM 8, BF_MIDDLE 0x800, BF_ADJUST 0x2000, BF_FLAT 0x4000, BF_MONO 0x8000.
pub fn edge(d: &Dc, mut r: Rect, kind: u32, flags: u32) {
    let [light, hi, shadow, dark] = if flags & 0x8000 != 0 {
        [sys_color(6); 4]
    } else if flags & 0x4000 != 0 {
        [sys_color(16); 4]
    } else {
        [sys_color(22), sys_color(20), sys_color(16), sys_color(21)]
    };
    if kind & 3 != 0 {
        let (a, b) = if kind & 1 != 0 {
            (light, dark)
        } else {
            (shadow, hi)
        };
        edge_ring(d, &mut r, a, b, flags);
    }
    if kind & 0xc != 0 {
        let (a, b) = if kind & 4 != 0 {
            (hi, shadow)
        } else {
            (dark, light)
        };
        edge_ring(d, &mut r, a, b, flags);
    }
    if flags & 0x800 != 0 {
        d.fill(r, sys_color(15));
    }
}

// ---- text ----

fn metrics(d: &Dc) -> gdi32::text::Metrics {
    gdi32::text::metrics(gdi32::text::font_of(d))
}

/// A line without its '&' marks (unless `DT_NOPREFIX`) and where the underlined letter is.
fn strip_prefix(text: &[u8], format: u32) -> (Vec<u8>, Option<usize>) {
    let text = &text[..text.len().min(MAX_LINE)];
    let mut out = Vec::with_capacity(text.len());
    let mut under = None;
    let mut i = 0;
    while i < text.len() {
        let ch = text[i];
        i += 1;
        if ch == b'\t' && format & DT_EXPANDTABS != 0 {
            out.resize((out.len() / 8 + 1) * 8, b' ');
        } else if ch == b'&' && format & DT_NOPREFIX == 0 {
            if text.get(i) == Some(&b'&') {
                out.push(b'&');
                i += 1;
            } else if i < text.len() {
                under = Some(out.len());
            }
        } else {
            out.push(ch);
        }
    }
    (out, under)
}

fn width_of(d: &Dc, s: &[u8]) -> i32 {
    if s.is_empty() {
        0
    } else {
        gdi32::text::size(d, s).0
    }
}

/// The lines of a text: split at newlines, and at words where they do not fit.
fn lines(d: &Dc, text: &[u8], width: i32, format: u32) -> Vec<std::ops::Range<usize>> {
    let single = format & DT_SINGLELINE != 0;
    let n = text.len();
    let mut out = Vec::new();
    let mut at = 0;
    while at <= n && out.len() < 256 {
        let mut end = at;
        while end < n && (single || (text[end] != b'\n' && text[end] != b'\r')) {
            end += 1;
        }
        if format & DT_WORDBREAK != 0 && !single && width > 0 {
            while end > at && out.len() < 255 {
                let len = end - at;
                let mut fit = len;
                let wide =
                    |fit: usize| width_of(d, &strip_prefix(&text[at..at + fit], format).0) > width;
                while fit > 1 && wide(fit) {
                    let space = (1..fit).rev().find(|&i| text[at + i] == b' ');
                    fit = space.unwrap_or(fit - 1);
                }
                if fit >= len {
                    break;
                }
                out.push(at..at + fit);
                at += fit;
                while at < end && text[at] == b' ' {
                    at += 1;
                }
            }
        }
        out.push(at..end);
        if end < n && text[end] == b'\r' && text.get(end + 1) == Some(&b'\n') {
            end += 1;
        }
        at = end + 1;
        if end >= n {
            break;
        }
    }
    out
}

/// `DrawText`'s work, `r` in device coordinates: the height of the text drawn (or measured with
/// `DT_CALCRECT` into `r`).
pub fn text(d: &mut Dc, text: &[u8], r: &mut Rect, format: u32) -> i32 {
    let m = metrics(d);
    let lh = m.height;
    let spans = lines(d, text, r.r - r.l, format);
    let total = spans.len() as i32 * lh;
    if format & DT_CALCRECT != 0 {
        let widest = spans
            .iter()
            .map(|s| width_of(d, &strip_prefix(&text[s.clone()], format).0))
            .max()
            .unwrap_or(0);
        r.r = r.l + widest;
        r.b = r.t + total;
        return total;
    }
    let mut y = r.t;
    if format & DT_SINGLELINE != 0 {
        if format & DT_VCENTER != 0 {
            y = r.t + (r.b - r.t - lh) / 2;
        } else if format & DT_BOTTOM != 0 {
            y = r.b - lh;
        }
    }
    let (had, keep) = (d.has_clip, d.clip);
    if format & DT_NOCLIP == 0 {
        if !d.has_clip {
            d.clip = Rgn::from(Rect::new(-FAR, -FAR, FAR, FAR));
            d.has_clip = true;
        }
        d.clip.and_rect(*r);
    }
    for span in spans {
        let (mut line, under) = strip_prefix(&text[span], format);
        let mut w = width_of(d, &line);
        let room = r.r - r.l;
        let ellipsis = format & (DT_END_ELLIPSIS | DT_PATH_ELLIPSIS | DT_WORD_ELLIPSIS) != 0;
        if ellipsis && w > room && !line.is_empty() {
            while !line.is_empty() && width_of(d, &line) + width_of(d, b"...") > room {
                line.pop();
            }
            line.extend_from_slice(b"...");
            w = width_of(d, &line);
        }
        let x = if format & DT_CENTER != 0 {
            r.l + (room - w) / 2
        } else if format & DT_RIGHT != 0 {
            r.r - w
        } else {
            r.l
        };
        if d.bk_mode != 1 {
            d.fill(Rect::new(x, y, x + w, y + lh), d.bk_color);
        }
        gdi32::text::draw(d, x, y, &line);
        if let Some(u) = under.filter(|&u| u < line.len() && format & DT_HIDEPREFIX == 0) {
            let (ux, uw) = (width_of(d, &line[..u]), width_of(d, &line[u..=u]));
            let under_y = y + m.ascent + 1;
            d.fill(
                Rect::new(x + ux, under_y, x + ux + uw, under_y + 1),
                d.text_color,
            );
        }
        y += lh;
    }
    d.has_clip = had;
    d.clip = keep;
    total
}

/// The guest's text of `n` characters (negative: NUL-ended).
fn guest_text(s: u32, n: i32) -> Vec<u8> {
    if n < 0 {
        cstr(s).unwrap_or_default().to_vec()
    } else {
        bytes(s, (n as usize).min(0x10000)).to_vec()
    }
}

/// A single line with tabs from the DC position (x, y): its size.
fn tabbed(d: &mut Dc, s: &[u8], x: i32, y: i32, draw: bool) -> u32 {
    let mut r = Rect::new(x, y, FAR, FAR);
    let format = DT_EXPANDTABS | DT_NOPREFIX | DT_SINGLELINE;
    let mut measured = r;
    text(d, s, &mut measured, format | DT_CALCRECT);
    if draw {
        text(d, s, &mut r, format | DT_NOCLIP);
    }
    mkpoint(measured.r - measured.l, measured.b - measured.t)
}

// ---- bitmaps from resources ----

/// `LoadBitmapA`'s work: a 32-bit bitmap from a resource.
pub fn load_bitmap(instance: u32, name: u32) -> u32 {
    let Some((data, _)) = resources::resource(instance, 2, name).filter(|_| instance != 0) else {
        // a system bitmap (OBM_*), or one that is not there: a small gray one
        let bmi = vm::heap_alloc(0, 40 + 16 * 16 * 4, true);
        for (at, v) in [(0, 40), (4, 16), (8, 16)] {
            st32(bmi + at, v);
        }
        st16(bmi + 12, 1);
        st16(bmi + 14, 32);
        for i in 0..256 {
            st32(bmi + 40 + 4 * i, 0xc0c0c0);
        }
        let h = gdi32::bitmap_from_dib(bmi, bmi + 40);
        vm::heap_free(bmi);
        return h;
    };
    let (header, bpp, used) = (ld32(data), ld16(data + 14), ld32(data + 32));
    let colors = match bpp {
        ..=8 if used != 0 => used,
        ..=8 => 1 << bpp,
        _ if ld32(data + 16) == 3 => 3,
        _ => 0,
    };
    gdi32::bitmap_from_dib(data, data + header + 4 * colors)
}

// ---- characters ----

fn to_upper(a: u32, n: Option<u32>, f: fn(&u8) -> u8) {
    let n = n.unwrap_or_else(|| cstr(a).unwrap_or_default().len() as u32);
    for i in 0..n {
        st8(a + i, f(&ld8(a + i)));
    }
}

fn change_case(p: u32, f: fn(&u8) -> u8) -> u32 {
    if p < 0x10000 {
        return f(&(p as u8)).into();
    }
    to_upper(p, None, f);
    p
}

fn is_alpha(ch: u32) -> bool {
    (ch as u8).is_ascii_alphabetic() || ch & 0xff >= 0xc0
}

stdcall! {
    fn get_sys_color(cpu, i) { sys_color(i) }
    fn get_sys_color_brush(cpu, i) { sys_brush(i) }
    fn set_sys_colors(cpu, _n, _indices, _colors) { 1 }
    // The brush, or a COLOR_* + 1 value.
    fn fill_rect(cpu, hdc, r, brush) {
        if let Some(d) = gdi32::dc(hdc) {
            fill_brush(d, device_rect(d, get_rect(r)), brush);
        }
        1
    }
    // A line of the brush around the rectangle.
    fn frame_rect(cpu, hdc, r, brush) {
        if let Some(d) = gdi32::dc(hdc) {
            let r = device_rect(d, get_rect(r));
            fill_brush(d, Rect::new(r.l, r.t, r.r, r.t + 1), brush);
            fill_brush(d, Rect::new(r.l, r.b - 1, r.r, r.b), brush);
            fill_brush(d, Rect::new(r.l, r.t, r.l + 1, r.b), brush);
            fill_brush(d, Rect::new(r.r - 1, r.t, r.r, r.b), brush);
        }
        1
    }
    fn invert_rect(cpu, hdc, r) {
        if let Some(d) = gdi32::dc(hdc) {
            d.pattern_fill(device_rect(d, get_rect(r)), 0, DSTINVERT);
        }
        1
    }
    fn draw_focus_rect(cpu, hdc, r) {
        if let Some(d) = gdi32::dc(hdc) {
            focus_rect(d, device_rect(d, get_rect(r)));
        }
        1
    }
    fn draw_edge(cpu, hdc, r, kind, flags) {
        if let Some(d) = gdi32::dc(hdc) {
            edge(d, device_rect(d, get_rect(r)), kind, flags);
            if flags & 0x2000 != 0 {
                // BF_ADJUST
                let n = i32::from(kind & 3 != 0) + i32::from(kind & 0xc != 0);
                let a = get_rect(r);
                put_rect(r, Rect::new(a.l + n, a.t + n, a.r - n, a.b - n));
            }
        }
        1
    }
    // Buttons (DFC_BUTTON 4: check box, radio, push), scroll arrows (DFC_SCROLL 3) and the menu
    // check mark (DFC_MENU 2), drawn simply.
    fn draw_frame_control(cpu, hdc, rect, kind, state) {
        let Some(d) = gdi32::dc(hdc) else {
            return 0;
        };
        let r = device_rect(d, get_rect(rect));
        let (pushed, checked) = (state & 0x200 != 0, state & 0x400 != 0);
        let inner = Rect::new(r.l + 3, r.t + 3, r.r - 3, r.b - 3);
        let pressed_edge = if pushed { 0xa } else { 0x5 };
        if kind == 4 && state & 0x1f == 0x10 {
            // DFCS_BUTTONPUSH
            d.fill(r, sys_color(15));
            edge(d, r, pressed_edge, 0xf);
        } else if kind == 4 {
            d.fill(r, sys_color(5));
            edge(d, r, 0xa, 0xf);
            if checked {
                d.fill(inner, sys_color(8));
            }
        } else {
            d.fill(r, sys_color(15));
            if kind == 3 {
                edge(d, r, pressed_edge, 0xf);
            } else if kind == 2 && checked {
                d.fill(inner, sys_color(7));
            }
        }
        1
    }
    // Logical coordinates.
    fn draw_text(cpu, hdc, s, n, rect, format) {
        let Some(d) = gdi32::dc(hdc).filter(|_| s != 0) else {
            return 0;
        };
        let lr = get_rect(rect);
        let mut r = device_rect(d, lr);
        let h = text(d, &guest_text(s, n as i32), &mut r, format);
        if format & DT_CALCRECT != 0 {
            put_rect(rect, Rect::new(lr.l, lr.t, lr.l + (r.r - r.l), lr.t + (r.b - r.t)));
        }
        h as u32
    }
    // Tabs every 8 average characters.
    fn tabbed_text_out(cpu, hdc, x, y, s, n, _tabs, _positions, _origin) {
        let Some(d) = gdi32::dc(hdc) else {
            return 0;
        };
        let (x, y) = (d.x(x as i32), d.y(y as i32));
        tabbed(d, &guest_text(s, n as i32), x, y, true)
    }
    fn get_tabbed_text_extent(cpu, hdc, s, n, _tabs, _positions) {
        let Some(d) = gdi32::dc(hdc) else {
            return 0;
        };
        tabbed(d, &guest_text(s, n as i32), 0, 0, false)
    }
    // With a procedure, it draws (normally); else the text in the gray text color.
    fn gray_string(cpu, hdc, _brush, proc, data, n, x, y, _w, _h) {
        let Some(d) = gdi32::dc(hdc) else {
            return 0;
        };
        if proc != 0 {
            return imports::call_guest(cpu, proc, &[hdc, data, n]);
        }
        let keep = std::mem::replace(&mut d.text_color, sys_color(17));
        let mut r = Rect::new(d.x(x as i32), d.y(y as i32), FAR, FAR);
        let s = guest_text(data, if n == 0 { -1 } else { n as i32 });
        text(d, &s, &mut r, DT_NOCLIP | DT_SINGLELINE);
        d.text_color = keep;
        1
    }
    // Icons are handles without pictures here: drawing one draws nothing.
    fn draw_icon(cpu, _hdc, _x, _y, _icon) { 1 }
    fn draw_icon_ex(cpu, _hdc, _x, _y, _icon, _w, _h, _step, _brush, _flags) { 1 }
    fn load_bitmap_a(cpu, instance, name) { load_bitmap(instance, name) }
    // Bitmaps here; icons and cursors from the resources.
    fn load_image(cpu, instance, name, kind, _cx, _cy, _flags) {
        if kind == 0 {
            load_bitmap(instance, name)
        } else {
            resources::load_icon_or_cursor(instance, name, kind)
        }
    }
    // The same image.
    fn copy_image(cpu, image, _kind, _cx, _cy, _flags) { image }
    fn char_upper(cpu, p) { change_case(p, u8::to_ascii_uppercase) }
    fn char_lower(cpu, p) { change_case(p, u8::to_ascii_lowercase) }
    fn char_upper_buff(cpu, p, n) {
        to_upper(p, Some(n), u8::to_ascii_uppercase);
        n
    }
    fn char_lower_buff(cpu, p, n) {
        to_upper(p, Some(n), u8::to_ascii_lowercase);
        n
    }
    fn char_next(cpu, p) { if ld8(p) != 0 { p + 1 } else { p } }
    fn char_prev(cpu, start, p) { if p > start { p - 1 } else { start } }
    fn is_char_alpha(cpu, ch) { is_alpha(ch).into() }
    fn is_char_alpha_numeric(cpu, ch) { (is_alpha(ch) || (ch as u8).is_ascii_digit()).into() }
    fn is_char_upper(cpu, ch) { (ch as u8).is_ascii_uppercase().into() }
    fn is_char_lower(cpu, ch) { (ch as u8).is_ascii_lowercase().into() }
    // CharToOemA / OemToCharA: a copy.
    fn char_to_oem(cpu, source, destination) {
        let mut s = cstr(source).unwrap_or_default().to_vec();
        s.push(0);
        bytes(destination, s.len()).copy_from_slice(&s);
        1
    }
    fn message_beep(cpu, _kind) { 1 }
    fn flash_window(cpu, _hwnd, _invert) { 0 }
    fn win_help(cpu, _hwnd, _file, _command, _data) {
        eprintln!("WinHelpA: no help file is shown");
        0
    }
    // DDE parameters: the two words of lParam (no packing needed in one address space).
    fn unpack_dde_lparam(cpu, _msg, lp, low, high) {
        if low != 0 {
            st32(low, lp & 0xffff);
        }
        if high != 0 {
            st32(high, lp >> 16);
        }
        1
    }
    fn reuse_dde_lparam(cpu, _lp, _msg_in, _msg_out, low, high) { (low & 0xffff) | (high << 16) }
    fn pack_dde_lparam(cpu, _msg, low, high) { (low & 0xffff) | (high << 16) }
    fn free_dde_lparam(cpu, _msg, _lp) { 1 }
}

pub fn register_all() {
    register(
        "USER32.dll",
        &[
            ("GetSysColor", get_sys_color),
            ("GetSysColorBrush", get_sys_color_brush),
            ("SetSysColors", set_sys_colors),
            ("FillRect", fill_rect),
            ("FrameRect", frame_rect),
            ("InvertRect", invert_rect),
            ("DrawFocusRect", draw_focus_rect),
            ("DrawEdge", draw_edge),
            ("DrawFrameControl", draw_frame_control),
            ("DrawTextA", draw_text),
            ("TabbedTextOutA", tabbed_text_out),
            ("GetTabbedTextExtentA", get_tabbed_text_extent),
            ("GrayStringA", gray_string),
            ("DrawIcon", draw_icon),
            ("DrawIconEx", draw_icon_ex),
            ("LoadBitmapA", load_bitmap_a),
            ("LoadImageA", load_image),
            ("CopyImage", copy_image),
            ("CharUpperA", char_upper),
            ("CharLowerA", char_lower),
            ("CharUpperBuffA", char_upper_buff),
            ("CharLowerBuffA", char_lower_buff),
            ("CharNextA", char_next),
            ("CharPrevA", char_prev),
            ("IsCharAlphaA", is_char_alpha),
            ("IsCharAlphaNumericA", is_char_alpha_numeric),
            ("IsCharUpperA", is_char_upper),
            ("IsCharLowerA", is_char_lower),
            ("CharToOemA", char_to_oem),
            ("OemToCharA", char_to_oem),
            ("MessageBeep", message_beep),
            ("FlashWindow", flash_window),
            ("WinHelpA", win_help),
            ("UnpackDDElParam", unpack_dde_lparam),
            ("ReuseDDElParam", reuse_dde_lparam),
            ("PackDDElParam", pack_dde_lparam),
            ("FreeDDElParam", free_dde_lparam),
        ],
    );
}
