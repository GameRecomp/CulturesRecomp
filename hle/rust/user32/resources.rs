// SPDX-License-Identifier: MIT
//! What a program does before its first window exists: resources (cursors, icons, accelerators,
//! strings), window classes, registered messages, `wsprintf` and rectangles.

use super::{input, window};
use crate::api::*;
use crate::c;
use crate::gdi32;
use crate::kernel32::file;
use rc_runtime::resource::{find_resource, Key};
use rc_runtime::{imports, process};
use std::sync::atomic::Ordering::Relaxed;

// ---- window classes ----

const CLASSES: usize = 128;

pub struct Class {
    pub name: Vec<u8>,
    pub atom: u32,
    pub style: u32,
    pub wndproc: u32,
    pub cls_extra: u32,
    pub wnd_extra: u32,
    pub instance: u32,
    pub icon: u32,
    pub cursor: u32,
    pub background: u32,
    pub menu_name: u32,
    pub icon_small: u32,
    pub data: [u8; 64],
}

/// Entries are never removed: windows keep their class's index.
static CLASS_TABLE: Global<Vec<Class>> = Global::new(Vec::new());

pub fn class(i: usize) -> Option<&'static mut Class> {
    CLASS_TABLE.get().get_mut(i)
}

/// A class by name (or "#atom"), case-insensitive.
pub fn find_class(name: &[u8]) -> Option<usize> {
    let classes = CLASS_TABLE.get();
    if let Some(n) = name.strip_prefix(b"#") {
        let atom: u32 = std::str::from_utf8(n)
            .ok()
            .and_then(|n| n.parse().ok())
            .unwrap_or(0);
        if let Some(i) = classes.iter().position(|k| k.atom == atom) {
            return Some(i);
        }
    }
    classes
        .iter()
        .position(|k| k.name.eq_ignore_ascii_case(name))
}

/// The class of a name, made if there is none.
fn class_slot(name: &[u8]) -> Option<usize> {
    if let Some(i) = find_class(name) {
        return Some(i); // registered again: replaced
    }
    let classes = CLASS_TABLE.get();
    if classes.len() == CLASSES {
        return None;
    }
    classes.push(Class {
        name: name.to_vec(),
        atom: 0xc000 + classes.len() as u32,
        style: 0,
        wndproc: 0,
        cls_extra: 0,
        wnd_extra: 0,
        instance: 0,
        icon: 0,
        cursor: 0,
        background: 0,
        menu_name: 0,
        icon_small: 0,
        data: [0; 64],
    });
    Some(classes.len() - 1)
}

/// A built-in class whose window procedure is the host function `proc` (controls, dialogs).
pub fn builtin_class(
    name: &str,
    style: u32,
    proc: GuestFn,
    wnd_extra: u32,
    background: u32,
    cursor: u32,
) {
    let import = format!("WndProc::{name}");
    register("USER32_CLASS", &[(&import, proc)]);
    let address = imports::address("USER32_CLASS", &import);
    if let Some(k) = class_slot(name.as_bytes()).and_then(class) {
        k.name = name.as_bytes().to_vec();
        (k.style, k.wndproc, k.wnd_extra) = (style, address, wnd_extra);
        (k.background, k.cursor) = (background, cursor);
    }
}

/// A class name argument: a string, or an atom.
pub fn class_name(name: u32) -> Vec<u8> {
    if name < 0x10000 {
        format!("#{name}").into_bytes()
    } else {
        cstr(name)
            .unwrap_or_default()
            .iter()
            .take(63)
            .copied()
            .collect()
    }
}

fn class_arg(name: u32) -> Option<&'static mut Class> {
    find_class(&class_name(name)).and_then(class)
}

/// WNDCLASSA, or WNDCLASSEXA from its second field on (`p` past cbSize; `small` its icon).
fn register_wndclass(p: u32, small: u32) -> u32 {
    let text = class_name(ld32(p + 36));
    let Some(w) = class_slot(&text).and_then(class) else {
        return 0;
    };
    w.name = text;
    (w.style, w.wndproc, w.cls_extra) = (ld32(p), ld32(p + 4), ld32(p + 8));
    (w.wnd_extra, w.instance, w.icon) = (ld32(p + 12), ld32(p + 16), ld32(p + 20));
    (w.cursor, w.background, w.menu_name) = (ld32(p + 24), ld32(p + 28), ld32(p + 32));
    w.icon_small = small;
    w.atom
}

fn class_fields(k: &Class) -> [u32; 9] {
    [
        k.style,
        k.wndproc,
        k.cls_extra,
        k.wnd_extra,
        k.instance,
        k.icon,
        k.cursor,
        k.background,
        k.menu_name,
    ]
}

// ---- icons and accelerators ----

/// Icons are handles only.
static NEXT_RESOURCE: Global<u32> = Global::new(0x0001_0100);

fn new_icon() -> u32 {
    let n = NEXT_RESOURCE.get();
    *n += 4;
    *n
}

const ACCELS: usize = 32;
const ACCEL_HANDLE: u32 = 0x0009_0000;

/// The program's RT_ACCELERATOR tables (address, entries): entries of {u16 flags, u16 key,
/// u16 command, u16 pad}, the last flagged 0x80.
static ACCEL_TABLES: Global<Vec<(u32, u32)>> = Global::new(Vec::new());

/// A resource of the executable, by number or by the guest string `name`.
pub fn resource(module: u32, kind: u32, name: u32) -> Option<(u32, u32)> {
    let base = process::rc_proc.image_base.load(Relaxed);
    if module != base || base == 0 {
        return None;
    }
    let key = if name < 0x10000 {
        Key::Id(name)
    } else {
        Key::Name(cstr(name)?)
    };
    find_resource(base, kind, key)
}

// ---- cursors ----
//
// A cursor is one of the system's (LoadCursorA with a standard id), one of the program's own
// resources, or an image a program made (CreateIconIndirect), shown by the platform over the
// window as the mouse's own pointer.

const CURSORS: usize = 64;
const CURSOR_HANDLE: u32 = 0x0003_0000;
const ARROW: i32 = 0;

#[derive(Clone)]
struct Image {
    argb: Vec<u32>,
    w: i32,
    h: i32,
    hx: i32,
    hy: i32,
}

struct Cursor {
    system: i32,
    /// The program's cursor resource it was made from, or 0.
    resource: u32,
    image: Option<Image>,
}

struct Cursors {
    /// Index 0 is not used.
    list: [Option<Cursor>; CURSORS],
    current: u32,
    set: bool,
    /// The display counter `ShowCursor` keeps.
    count: i32,
    shown: Option<bool>,
}

static CURSOR_TABLE: Global<Cursors> = Global::new(Cursors {
    list: [const { None }; CURSORS],
    current: 0,
    set: false,
    count: 0,
    shown: None,
});

fn cursor_index(h: u32) -> Option<usize> {
    let off = h.checked_sub(CURSOR_HANDLE)?;
    (off % 4 == 0 && ((off / 4) as usize) < CURSORS).then_some((off / 4) as usize)
}

fn cursor_new(system: i32, resource: u32, image: Option<Image>) -> u32 {
    let t = CURSOR_TABLE.get();
    let Some(i) = (1..CURSORS).find(|&i| t.list[i].is_none()) else {
        return 0;
    };
    t.list[i] = Some(Cursor {
        system,
        resource,
        image,
    });
    CURSOR_HANDLE + 4 * i as u32
}

fn cursor_find(wanted: impl Fn(&Cursor) -> bool) -> Option<u32> {
    let t = CURSOR_TABLE.get();
    let i = t
        .list
        .iter()
        .position(|c| c.as_ref().is_some_and(&wanted))?;
    Some(CURSOR_HANDLE + 4 * i as u32)
}

fn system_cursor_handle(system: i32) -> u32 {
    cursor_find(|c| c.image.is_none() && c.system == system)
        .unwrap_or_else(|| cursor_new(system, 0, None))
}

/// The system's arrow (as `LoadCursorA(0, IDC_ARROW)` gives it).
pub fn arrow_cursor() -> u32 {
    system_cursor_handle(ARROW)
}

/// The standard cursors (IDC_*) as the platform's (`rc/platform.h`).
fn system_cursor(id: u32) -> i32 {
    match id {
        32513 => 1,  // IDC_IBEAM
        32514 => 2,  // IDC_WAIT
        32515 => 4,  // IDC_CROSS
        32642 => 8,  // IDC_SIZENWSE
        32643 => 9,  // IDC_SIZENESW
        32644 => 10, // IDC_SIZEWE
        32645 => 11, // IDC_SIZENS
        32646 => 5,  // IDC_SIZEALL
        32648 => 6,  // IDC_NO
        32649 => 7,  // IDC_HAND
        32650 => 3,  // IDC_APPSTARTING
        _ => ARROW,
    }
}

/// A cursor image of the program's (RT_CURSOR): the hot spot (two 16-bit words), then a bitmap
/// as in a .ico file: a BITMAPINFOHEADER whose height counts the colour image and the AND mask
/// below it, the colour table, the colour image (bottom row first) and the 1-bit AND mask.
fn cursor_image(data: &[u8]) -> Option<Image> {
    let half = |at: usize| {
        Some(u32::from(u16::from_le_bytes(
            data.get(at..at + 2)?.try_into().ok()?,
        )))
    };
    let word = |at: usize| Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?));
    let (hx, hy) = (half(0)?, half(2)?);
    let bi = 4;
    let (header, w, h) = (word(bi)? as usize, word(bi + 4)?, word(bi + 8)? / 2);
    let (bpp, used) = (half(bi + 14)?, word(bi + 32)?);
    if w == 0 || h == 0 || w > 256 || h > 256 || ![1, 4, 8, 24, 32].contains(&bpp) {
        return None;
    }
    let colours = match bpp {
        ..=8 if used != 0 => used.min(256),
        ..=8 => 1 << bpp,
        _ => 0,
    };
    let (w, h) = (w as usize, h as usize);
    let pal = bi + header;
    let bits = pal + 4 * colours as usize;
    let stride = (w * bpp as usize).div_ceil(32) * 4;
    let mask_stride = w.div_ceil(32) * 4;
    let mask = bits + stride * h;
    if mask + mask_stride * h > data.len() {
        return None;
    }
    // A 32-bit image with its own alpha.
    let alpha = bpp == 32 && (0..w * h).any(|i| data[bits + 4 * i + 3] != 0);
    let mut argb = vec![0u32; w * h];
    for y in 0..h {
        let row = bits + (h - 1 - y) * stride;
        let mask_row = mask + (h - 1 - y) * mask_stride;
        for x in 0..w {
            let rgb = if bpp <= 8 {
                let bit = x * bpp as usize;
                let index = u32::from(data[row + bit / 8] >> (8 - bpp as usize - bit % 8))
                    & ((1 << bpp) - 1);
                if index < colours {
                    word(pal + 4 * index as usize)? & 0xff_ffff
                } else {
                    0
                }
            } else if bpp == 24 {
                let p = row + 3 * x;
                u32::from(data[p + 2]) << 16 | u32::from(data[p + 1]) << 8 | u32::from(data[p])
            } else {
                let q = word(row + 4 * x)?;
                if alpha {
                    argb[y * w + x] = if q >> 24 != 0 { q } else { 0 };
                    continue;
                }
                q & 0xff_ffff
            };
            argb[y * w + x] = if (data[mask_row + x / 8] >> (7 - x % 8)) & 1 != 0 {
                // The screen XORed with the image: transparent where that is (nearly) black,
                // which barely changes the screen, and black where it would invert it.
                let bright = (rgb >> 16 & 0xff) + (rgb >> 8 & 0xff) + (rgb & 0xff) > 3 * 64;
                if bright {
                    0xff00_0000
                } else {
                    0
                }
            } else {
                0xff00_0000 | rgb
            };
        }
    }
    Some(Image {
        argb,
        w: w as i32,
        h: h as i32,
        hx: hx as i32,
        hy: hy as i32,
    })
}

/// The program's cursor `name`: the image its group (RT_GROUP_CURSOR) lists with the most
/// colours, at the largest size up to 32 x 32 if it has one.
fn own_cursor(instance: u32, name: u32) -> Option<u32> {
    let (group, size) = resource(instance, 12, name).filter(|r| r.1 >= 6)?;
    if let Some(h) = cursor_find(|c| c.resource == group) {
        return Some(h);
    }
    let (mut best, mut best_score) = (0, 0);
    for i in 0..u32::from(ld16(group + 4)) {
        if 6 + 14 * (i + 1) > size {
            break;
        }
        let e = group + 6 + 14 * i;
        let (w, bits, id) = (
            u32::from(ld16(e)),
            u32::from(ld16(e + 6)),
            u32::from(ld16(e + 12)),
        );
        let score = if w <= 32 { 0x10000 } else { 0 } + bits * 256 + (w & 0xff);
        if score > best_score {
            (best_score, best) = (score, id);
        }
    }
    if best == 0 {
        return None;
    }
    let (at, n) = resource(instance, 1, best)?;
    let image = cursor_image(bytes(at, n as usize))?;
    Some(cursor_new(-1, group, Some(image))).filter(|&h| h != 0)
}

/// `LoadImageA` for icons (1) and cursors (2).
pub fn load_icon_or_cursor(instance: u32, name: u32, kind: u32) -> u32 {
    if kind == 2 {
        let own = (instance != 0)
            .then(|| own_cursor(instance, name))
            .flatten();
        return own.unwrap_or_else(arrow_cursor);
    }
    new_icon()
}

/// The first image of a .cur file (an icon directory: type 2, one 16-byte entry per image with
/// its hot spot, size and offset), or of an animated cursor (.ani: a RIFF "ACON" whose LIST
/// "fram" holds .cur files as "icon" chunks); a cursor made from it.
fn cursor_from_file(f: &[u8]) -> Option<u32> {
    let word = |at: usize| Some(u32::from_le_bytes(f.get(at..at + 4)?.try_into().ok()?));
    if f.len() >= 12 && &f[..4] == b"RIFF" && &f[8..12] == b"ACON" {
        let mut at = 12;
        while at + 8 <= f.len() {
            let len = word(at + 4)? as usize;
            if &f[at..at + 4] == b"LIST" {
                at += 12; // into the list: "LIST", size, type
                continue;
            }
            if &f[at..at + 4] == b"icon" && at + 8 + len <= f.len() {
                return cursor_from_file(&f[at + 8..at + 8 + len]);
            }
            at = at.checked_add(8 + len + (len & 1))?;
        }
        return None;
    }
    if f.len() < 6 + 16 || f[2] != 2 || f[4] == 0 {
        return None;
    }
    let (size, off) = (word(14)? as usize, word(18)? as usize);
    // As a resource: the hot spot, then the bitmap.
    let mut data = f[10..14].to_vec();
    data.extend_from_slice(f.get(off..off.checked_add(size)?)?);
    let image = cursor_image(&data)?;
    Some(cursor_new(-1, 0, Some(image))).filter(|&h| h != 0)
}

/// The pixels of an icon's masks (ICONINFO): a monochrome cursor has an AND mask over an XOR
/// mask in one bitmap twice its height; a colour one has an AND mask and a colour bitmap.
/// Pixels that would invert the screen are drawn black.
fn icon_image(mask: u32, color: u32) -> Option<Image> {
    let bitmap = |h| gdi32::gobj(h, gdi32::types::OB_BITMAP).filter(|b| b.pixels != 0);
    let m = bitmap(mask).filter(|m| m.bpp == 1)?;
    let cb = match color {
        0 => None,
        c => Some(bitmap(c).filter(|b| b.bpp == 24 || b.bpp == 32)?),
    };
    let (w, h) = (m.w, if cb.is_some() { m.h } else { m.h / 2 });
    if w == 0 || h == 0 || w > 256 || h > 256 || cb.as_ref().is_some_and(|c| c.w < w || c.h < h) {
        return None;
    }
    let mask_bit =
        |x: u32, y: u32| (ld8(m.pixels + y * m.widthbytes + x / 8) >> (7 - x % 8)) & 1 != 0;
    let mut alpha = false;
    if let Some(cb) = cb.as_ref().filter(|c| c.bpp == 32) {
        alpha = (0..h).any(|y| (0..w).any(|x| ld8(cb.pixels + y * cb.widthbytes + x * 4 + 3) != 0));
    }
    let mut argb = vec![0u32; (w * h) as usize];
    for y in 0..h {
        for x in 0..w {
            let and = mask_bit(x, y);
            argb[(y * w + x) as usize] = if let Some(cb) = &cb {
                let p = cb.pixels + y * cb.widthbytes + x * (cb.bpp / 8);
                let a = u32::from(if alpha {
                    ld8(p + 3)
                } else if and {
                    0
                } else {
                    0xff
                });
                if a != 0 {
                    a << 24
                        | u32::from(ld8(p + 2)) << 16
                        | u32::from(ld8(p + 1)) << 8
                        | u32::from(ld8(p))
                } else {
                    0
                }
            } else {
                match (and, mask_bit(x, y + h)) {
                    (true, false) => 0,
                    (false, true) => 0xffff_ffff,
                    _ => 0xff00_0000,
                }
            };
        }
    }
    Some(Image {
        argb,
        w: w as i32,
        h: h as i32,
        hx: 0,
        hy: 0,
    })
}

fn cursor_update() {
    let t = CURSOR_TABLE.get();
    let u = cursor_index(t.current).and_then(|i| t.list[i].as_ref());
    let show = t.count >= 0 && (t.current != 0 || !t.set);
    if show {
        // SAFETY: an image of w * h pixels.
        unsafe {
            match u.and_then(|u| u.image.as_ref()) {
                Some(i) => c::rc_plat_cursor_image(i.argb.as_ptr(), i.w, i.h, i.hx, i.hy),
                None => c::rc_plat_cursor_system(u.map_or(ARROW, |u| u.system)),
            }
        }
    }
    if t.shown != Some(show) {
        // SAFETY: no requirements.
        unsafe { c::rc_plat_cursor_visible(show) };
        t.shown = Some(show);
    }
}

/// `SetCursor` from host code; the cursor set before.
pub fn set_cursor(h: u32) -> u32 {
    let t = CURSOR_TABLE.get();
    let old = std::mem::replace(&mut t.current, h);
    let changed = h != old || !t.set;
    t.set = true;
    if changed {
        cursor_update();
    }
    old
}

// ---- wsprintf ----

/// The conversions Windows has: %c %d %i %u %x %X %s and %%, with the flags '-', '0' and '#',
/// a width, a precision, and 'l' or 'h'; at most 1024 characters. `value` gives the arguments.
fn format(out: u32, f: &[u8], mut value: impl FnMut() -> u32) -> u32 {
    let mut buf = Vec::new();
    let mut i = 0;
    while i < f.len() && buf.len() < 1024 {
        if f[i] != b'%' {
            buf.push(f[i]);
            i += 1;
            continue;
        }
        i += 1;
        if f.get(i) == Some(&b'%') {
            buf.push(b'%');
            i += 1;
            continue;
        }
        let (mut left, mut zero, mut alt) = (false, false, false);
        while let Some(&flag @ (b'-' | b'0' | b'#')) = f.get(i) {
            left |= flag == b'-';
            zero |= flag == b'0';
            alt |= flag == b'#';
            i += 1;
        }
        let number = |i: &mut usize| {
            let mut n = 0usize;
            while let Some(d) = f.get(*i).filter(|d| d.is_ascii_digit()) {
                n = (n * 10 + usize::from(d - b'0')).min(1024);
                *i += 1;
            }
            n
        };
        let width = number(&mut i);
        let precision = (f.get(i) == Some(&b'.')).then(|| {
            i += 1;
            number(&mut i)
        });
        while matches!(f.get(i), Some(b'l' | b'h')) {
            i += 1;
        }
        let conversion = f.get(i).copied().unwrap_or(0);
        i += 1;
        // The sign or base prefix, and the digits or characters.
        let (prefix, mut body): (&str, Vec<u8>) = match conversion {
            b'd' | b'i' => {
                let v = value() as i32;
                (
                    if v < 0 { "-" } else { "" },
                    v.unsigned_abs().to_string().into_bytes(),
                )
            }
            b'u' => ("", value().to_string().into_bytes()),
            b'x' | b'X' => {
                let v = value();
                let (prefix, text) = if conversion == b'x' {
                    ("0x", format!("{v:x}"))
                } else {
                    ("0X", format!("{v:X}"))
                };
                (if alt && v != 0 { prefix } else { "" }, text.into_bytes())
            }
            b'c' => ("", vec![value() as u8]),
            b's' => {
                let v = value();
                let mut s = if v != 0 {
                    cstr(v).unwrap_or_default()
                } else {
                    b"(null)"
                };
                if let Some(p) = precision {
                    s = &s[..s.len().min(p)];
                }
                ("", s.iter().take(1099).copied().collect())
            }
            _ => continue,
        };
        let numeric = matches!(conversion, b'd' | b'i' | b'u' | b'x' | b'X');
        if let Some(p) = precision.filter(|_| numeric) {
            if p == 0 && body == b"0" {
                body.clear();
            }
            while body.len() < p {
                body.insert(0, b'0');
            }
        }
        let pad = width.saturating_sub(prefix.len() + body.len());
        let zeros = zero && !left && numeric && precision.is_none();
        if !left && !zeros {
            buf.resize(buf.len() + pad, b' ');
        }
        buf.extend_from_slice(prefix.as_bytes());
        if zeros {
            buf.resize(buf.len() + pad, b'0');
        }
        buf.extend_from_slice(&body);
        if left {
            buf.resize(buf.len() + pad, b' ');
        }
    }
    // A conversion to nothing: a %c of 0 ends the string, as a C string does.
    buf.truncate(1024);
    let n = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    bytes(out, n + 1)[..n].copy_from_slice(&buf[..n]);
    st8(out + n as u32, 0);
    n as u32
}

// ---- registered messages ----

static REGISTERED: Global<Vec<Vec<u8>>> = Global::new(Vec::new());

// ---- rectangles ----

fn get_rect(p: u32) -> [i32; 4] {
    [0, 4, 8, 12].map(|at| ld32(p + at) as i32)
}

fn put_rect(p: u32, r: [i32; 4]) {
    for (i, v) in r.into_iter().enumerate() {
        st32(p + 4 * i as u32, v as u32);
    }
}

fn is_empty(r: [i32; 4]) -> bool {
    r[2] <= r[0] || r[3] <= r[1]
}

const WS_CAPTION: u32 = 0x00c0_0000;
const WS_THICKFRAME: u32 = 0x0004_0000;
const WS_BORDER: u32 = 0x0080_0000;

/// Window frames: what Windows XP's classic theme adds around a client area.
fn adjust(p: u32, style: u32, menu: u32) {
    let frame = if style & WS_THICKFRAME != 0 {
        4
    } else if style & WS_BORDER != 0 {
        3
    } else {
        0
    };
    let caption = if style & WS_CAPTION == WS_CAPTION {
        19
    } else {
        0
    };
    let menu = if menu != 0 { 20 } else { 0 };
    let [l, t, r, b] = get_rect(p);
    put_rect(
        p,
        [
            l.wrapping_sub(frame),
            t.wrapping_sub(frame + caption + menu),
            r.wrapping_add(frame),
            b.wrapping_add(frame),
        ],
    );
}

stdcall! {
    fn register_class_a(c, p) { register_wndclass(p, 0) }
    fn register_class_ex_a(c, p) { register_wndclass(p + 4, ld32(p + 44)) }
    fn get_class_info_a(c, _instance, name, out) {
        let Some(k) = class_arg(name) else {
            set_last_error(1411); // ERROR_CLASS_DOES_NOT_EXIST
            return 0;
        };
        for (i, v) in class_fields(k).into_iter().enumerate() {
            st32(out + 4 * i as u32, v);
        }
        st32(out + 36, name);
        k.atom
    }
    fn get_class_info_ex_a(c, _instance, name, out) {
        let Some(k) = class_arg(name) else {
            return 0;
        };
        st32(out, 48);
        for (i, v) in class_fields(k).into_iter().enumerate() {
            st32(out + 4 + 4 * i as u32, v);
        }
        st32(out + 40, name);
        st32(out + 44, k.icon_small);
        k.atom
    }
    fn unregister_class(c, name, _instance) {
        match class_arg(name) {
            Some(k) => {
                k.name.clear(); // the slot stays: windows may still point at it
                k.atom = 0;
                1
            }
            None => 0,
        }
    }
    fn load_cursor(c, instance, name) {
        if instance != 0 {
            if let Some(own) = own_cursor(instance, name) {
                return own;
            }
        }
        // A standard cursor, or one of the program's that is not there: the system's.
        let system = if instance == 0 && name < 0x10000 { system_cursor(name) } else { ARROW };
        system_cursor_handle(system)
    }
    fn load_cursor_from_file(c, path) {
        let path = cstr(path);
        let h = path
            .and_then(file::guest_rel)
            .and_then(|rel| file::find_existing(&rel))
            .and_then(|(host, ..)| std::fs::read(host).ok())
            .and_then(|data| cursor_from_file(&data))
            .unwrap_or(0);
        if h == 0 {
            eprintln!(
                "LoadCursorFromFileA(\"{}\"): not a cursor the program can use",
                String::from_utf8_lossy(path.unwrap_or_default())
            );
        }
        h
    }
    // The clipboard is not shared with the host: it cannot be opened and holds nothing.
    fn open_clipboard(c, _window) { 0 }
    fn get_clipboard_data(c, _format) { 0 }
    fn close_clipboard(c) { 1 }
    fn set_cursor_f(c, h) { set_cursor(h) }
    fn show_cursor(c, show) {
        let t = CURSOR_TABLE.get();
        t.count += if show != 0 { 1 } else { -1 };
        let count = t.count;
        cursor_update();
        count as u32
    }
    fn load_icon(c, _instance, _name) { new_icon() }
    fn load_accelerators(c, module, name) {
        let Some((data, size)) = resource(module, 9, name) else {
            return 0;
        };
        let tables = ACCEL_TABLES.get();
        if let Some(i) = tables.iter().position(|t| t.0 == data) {
            return ACCEL_HANDLE + 4 * i as u32;
        }
        if tables.len() == ACCELS {
            return 0;
        }
        let mut n = 0;
        while n * 8 + 8 <= size {
            n += 1;
            if ld16(data + (n - 1) * 8) & 0x80 != 0 {
                break;
            }
        }
        tables.push((data, n));
        ACCEL_HANDLE + 4 * (tables.len() - 1) as u32
    }
    fn create_icon_indirect(c, info) {
        let Some(mut image) = icon_image(ld32(info + 12), ld32(info + 16)) else {
            return cursor_new(ARROW, 0, None);
        };
        (image.hx, image.hy) = if ld32(info) == 0 {
            (ld32(info + 4) as i32, ld32(info + 8) as i32) // a cursor: its own hot spot
        } else {
            (image.w / 2, image.h / 2)
        };
        cursor_new(-1, 0, Some(image))
    }
    fn destroy_cursor(c, h) {
        let t = CURSOR_TABLE.get();
        if let Some(i) = cursor_index(h) {
            if t.list[i].as_ref().is_some_and(|u| u.image.is_some()) {
                t.list[i] = None;
            }
        }
        1
    }
    fn register_window_message(c, name) {
        let name = cstr(name).unwrap_or_default();
        let list = REGISTERED.get();
        let i = list.iter().position(|n| n == name).unwrap_or_else(|| {
            list.push(name.to_vec());
            list.len() - 1
        });
        if i < 32 { 0xc100 + i as u32 } else { 0 }
    }
    // Strings come in blocks of 16, each a length and that many UTF-16 units.
    fn load_string(c, instance, id, buffer, n) {
        let block = resource(instance, 6, (id >> 4) + 1);
        let Some((mut p, _)) = block.filter(|_| n != 0) else {
            if n != 0 {
                st8(buffer, 0);
            }
            return 0;
        };
        for _ in 0..id & 15 {
            p += 2 + 2 * u32::from(ld16(p));
        }
        let len = u32::from(ld16(p)).min(n - 1);
        for i in 0..len {
            let ch = ld16(p + 2 + 2 * i);
            st8(buffer + i, u8::try_from(ch).unwrap_or(b'?'));
        }
        st8(buffer + len, 0);
        len
    }
    fn set_rect(c, r, left, top, right, bottom) {
        put_rect(r, [left as i32, top as i32, right as i32, bottom as i32]);
        1
    }
    fn offset_rect(c, r, dx, dy) {
        let [l, t, rr, b] = get_rect(r);
        let (dx, dy) = (dx as i32, dy as i32);
        put_rect(r, [l.wrapping_add(dx), t.wrapping_add(dy), rr.wrapping_add(dx), b.wrapping_add(dy)]);
        1
    }
    fn adjust_window_rect(c, r, style, menu) {
        adjust(r, style, menu);
        1
    }
    fn adjust_window_rect_ex(c, r, style, menu, _exstyle) {
        adjust(r, style, menu);
        1
    }
    fn set_rect_empty(c, r) {
        put_rect(r, [0; 4]);
        1
    }
    fn copy_rect(c, d, s) {
        if d == 0 || s == 0 {
            return 0;
        }
        put_rect(d, get_rect(s));
        1
    }
    fn is_rect_empty(c, r) { is_empty(get_rect(r)).into() }
    fn equal_rect(c, a, b) { (get_rect(a) == get_rect(b)).into() }
    fn inflate_rect(c, r, dx, dy) {
        let [l, t, rr, b] = get_rect(r);
        let (dx, dy) = (dx as i32, dy as i32);
        put_rect(r, [l.wrapping_sub(dx), t.wrapping_sub(dy), rr.wrapping_add(dx), b.wrapping_add(dy)]);
        1
    }
    // POINT by value.
    fn pt_in_rect(c, r, x, y) {
        let [l, t, rr, b] = get_rect(r);
        let (x, y) = (x as i32, y as i32);
        (x >= l && x < rr && y >= t && y < b).into()
    }
    fn intersect_rect(c, d, a, b) {
        let (a, b) = (get_rect(a), get_rect(b));
        let r = [a[0].max(b[0]), a[1].max(b[1]), a[2].min(b[2]), a[3].min(b[3])];
        if is_empty(a) || is_empty(b) || is_empty(r) {
            put_rect(d, [0; 4]);
            return 0;
        }
        put_rect(d, r);
        1
    }
    fn union_rect(c, d, a, b) {
        let (a, b) = (get_rect(a), get_rect(b));
        let r = match (is_empty(a), is_empty(b)) {
            (true, true) => {
                put_rect(d, [0; 4]);
                return 0;
            }
            (true, false) => b,
            (false, true) => a,
            _ => [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])],
        };
        put_rect(d, r);
        1
    }
}

/// `wsprintfA(buffer, format, ...)`: cdecl, so the caller removes the arguments.
unsafe extern "C" fn wsprintf(cpu: *mut Cpu) {
    let c = &mut *cpu;
    let mut i = 2;
    let n = format(arg(c, 0), cstr(arg(c, 1)).unwrap_or_default(), || {
        i += 1;
        arg(c, i - 1)
    });
    ret(c, n, 0);
}

/// `wvsprintfA(buffer, format, arguments)`.
unsafe extern "C" fn wvsprintf(cpu: *mut Cpu) {
    let c = &mut *cpu;
    let mut va = arg(c, 2);
    let n = format(arg(c, 0), cstr(arg(c, 1)).unwrap_or_default(), || {
        va += 4;
        ld32(va - 4)
    });
    ret(c, n, 3);
}

/// `TranslateAcceleratorA(hwnd, table, msg)`: a key that matches an entry (with the same Shift,
/// Ctrl and Alt) becomes `WM_COMMAND` (high word 1) to `hwnd`.
unsafe extern "C" fn translate_accelerator(cpu: *mut Cpu) {
    let (hwnd, table, msg) = {
        let c = &*cpu;
        (arg(c, 0), arg(c, 1), arg(c, 2))
    };
    let (m, key) = (ld32(msg + 4), ld32(msg + 8));
    let down = m == 0x100 || m == 0x104;
    let character = m == 0x102 || m == 0x106;
    let entries = ACCEL_TABLES
        .get()
        .get((table.wrapping_sub(ACCEL_HANDLE) / 4) as usize)
        .copied();
    let command = entries
        .filter(|_| hwnd != 0 && (down || character))
        .and_then(|(data, n)| {
            let held = |vk| input::key_state(vk) & 0x80 != 0;
            let (shift, ctrl, alt) = (held(0x10), held(0x11), held(0x12));
            (0..n).map(|e| data + e * 8).find(|&at| {
                let flags = ld16(at);
                // FVIRTKEY entries match key downs, the others characters.
                let kind = if flags & 1 != 0 { down } else { character };
                kind && u32::from(ld16(at + 2)) == key & 0xffff
                    && (flags & 1 == 0 || ((flags & 4 != 0) == shift && (flags & 8 != 0) == ctrl))
                    && (flags & 0x10 != 0) == alt
            })
        })
        .map(|at| u32::from(ld16(at + 4)));
    if let Some(command) = command {
        window::send(cpu, hwnd, 0x111, 0x10000 | command, 0);
    }
    ret(&mut *cpu, command.is_some().into(), 3);
}

pub fn register_all() {
    register(
        "USER32.dll",
        &[
            ("RegisterClassA", register_class_a),
            ("RegisterClassExA", register_class_ex_a),
            ("GetClassInfoA", get_class_info_a),
            ("GetClassInfoExA", get_class_info_ex_a),
            ("UnregisterClassA", unregister_class),
            ("LoadCursorA", load_cursor),
            ("LoadCursorFromFileA", load_cursor_from_file),
            ("wsprintfA", wsprintf),
            ("wvsprintfA", wvsprintf),
            ("OpenClipboard", open_clipboard),
            ("GetClipboardData", get_clipboard_data),
            ("CloseClipboard", close_clipboard),
            ("SetCursor", set_cursor_f),
            ("ShowCursor", show_cursor),
            ("LoadIconA", load_icon),
            ("LoadAcceleratorsA", load_accelerators),
            ("TranslateAcceleratorA", translate_accelerator),
            ("CreateIconIndirect", create_icon_indirect),
            ("DestroyCursor", destroy_cursor),
            ("DestroyIcon", destroy_cursor),
            ("RegisterWindowMessageA", register_window_message),
            ("LoadStringA", load_string),
            ("SetRect", set_rect),
            ("OffsetRect", offset_rect),
            ("AdjustWindowRect", adjust_window_rect),
            ("AdjustWindowRectEx", adjust_window_rect_ex),
            ("SetRectEmpty", set_rect_empty),
            ("CopyRect", copy_rect),
            ("IsRectEmpty", is_rect_empty),
            ("EqualRect", equal_rect),
            ("InflateRect", inflate_rect),
            ("PtInRect", pt_in_rect),
            ("IntersectRect", intersect_rect),
            ("UnionRect", union_rect),
        ],
    );
}
