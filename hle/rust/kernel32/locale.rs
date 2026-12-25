// SPDX-License-Identifier: MIT
//! Code pages, character types, string mapping and comparison, and locale information, for one
//! locale: English (United States), code page 1252, as the C runtime of the time asks for it.

use super::*;
use crate::api::*;
use rc_runtime::{imports, process};

const LOCALE_EN_US: u32 = 0x0409;
const LCMAP_LOWERCASE: u32 = 0x100;
const LCMAP_UPPERCASE: u32 = 0x200;
const CMP_MAX: u32 = 4096;

/// Code page 1252: 0x80..0x9f differ from Latin-1.
const CP1252_HIGH: [u16; 32] = [
    0x20ac, 0x0081, 0x201a, 0x0192, 0x201e, 0x2026, 0x2020, 0x2021, 0x02c6, 0x2030, 0x0160, 0x2039,
    0x0152, 0x008d, 0x017d, 0x008f, 0x0090, 0x2018, 0x2019, 0x201c, 0x201d, 0x2022, 0x2013, 0x2014,
    0x02dc, 0x2122, 0x0161, 0x203a, 0x0153, 0x009d, 0x017e, 0x0178,
];

fn to_wide(b: u8) -> u16 {
    if (0x80..0xa0).contains(&b) {
        CP1252_HIGH[usize::from(b - 0x80)]
    } else {
        b.into()
    }
}

fn from_wide(w: u16) -> Option<u8> {
    if w < 0x80 || (0xa0..=0xff).contains(&w) {
        return Some(w as u8);
    }
    CP1252_HIGH
        .iter()
        .position(|&h| h == w)
        .map(|i| 0x80 + i as u8)
}

// Latin-1 letters: 0xc0..0xde upper (but 0xd7), 0xdf..0xff lower (but 0xf7).
fn is_upper(c: u16) -> bool {
    matches!(c, 0x41..=0x5a) || (matches!(c, 0xc0..=0xde) && c != 0xd7)
}
fn is_lower(c: u16) -> bool {
    matches!(c, 0x61..=0x7a) || (matches!(c, 0xdf..=0xff) && c != 0xf7)
}
fn lower(c: u16) -> u16 {
    if is_upper(c) {
        c + 32
    } else {
        c
    }
}
fn upper(c: u16) -> u16 {
    if is_lower(c) && c != 0xdf && c != 0xff {
        c - 32
    } else {
        c
    }
}

/// `CT_CTYPE1` flags.
fn ctype1(c: u16) -> u16 {
    let digit = matches!(c, 0x30..=0x39);
    let mut f = 0;
    if is_upper(c) {
        f |= 0x0001 | 0x0100;
    }
    if is_lower(c) {
        f |= 0x0002 | 0x0100;
    }
    if digit {
        f |= 0x0004;
    }
    if c == 0x20 || (9..=13).contains(&c) || c == 0xa0 {
        f |= 0x0008;
    }
    if c == 0x20 || c == 9 || c == 0xa0 {
        f |= 0x0040;
    }
    if c < 0x20 || c == 0x7f || (0x80..0xa0).contains(&c) {
        f |= 0x0020;
    }
    if (c > 0x20 && c < 0x7f && f & 0x0104 == 0)
        || (c > 0xa0 && c <= 0xbf)
        || c == 0xd7
        || c == 0xf7
    {
        f |= 0x0010;
    }
    if digit || matches!(c, 0x41..=0x46 | 0x61..=0x66) {
        f |= 0x0080;
    }
    f
}

fn locale_info(kind: u32) -> Option<&'static str> {
    Some(match kind & 0xffff {
        0x0001 => "0409",
        0x0002 => "English (United States)",
        0x0003 => "ENU",
        0x0005 => "1",
        0x0006 => "United States",
        0x0007 => "USA",
        0x000b => "437",
        0x000c => ",",
        0x000e => ".",
        0x000f => ",",
        0x0010 | 0x0018 => "3;0",
        0x0014 => "$",
        0x0016 => ".",
        0x0017 => ",",
        0x001d => "/",
        0x001e => ":",
        0x001f => "M/d/yyyy",
        0x0028 => "AM",
        0x0029 => "PM",
        0x1001 => "English",
        0x1002 => "United States",
        0x1004 => "1252",
        _ => return None,
    })
}

/// Length of a counted string: -1 means NUL-terminated, counting the NUL.
fn count_a(s: u32, n: u32) -> u32 {
    if n == u32::MAX {
        cstr(s).map_or(0, <[u8]>::len) as u32 + 1
    } else {
        n
    }
}

fn wide_length(s: u32) -> u32 {
    (0..).take_while(|&k| ld16(s + 2 * k) != 0).count() as u32
}

fn count_w(s: u32, n: u32) -> u32 {
    if n == u32::MAX {
        wide_length(s) + 1
    } else {
        n
    }
}

/// A counted string without its terminating NUL, for comparison.
fn load_a(s: u32, n: u32) -> Vec<u16> {
    let n = if n == u32::MAX { count_a(s, n) - 1 } else { n };
    (0..n.min(CMP_MAX)).map(|i| to_wide(ld8(s + i))).collect()
}

fn load_w(s: u32, n: u32) -> Vec<u16> {
    let n = if n == u32::MAX { wide_length(s) } else { n };
    (0..n.min(CMP_MAX)).map(|i| ld16(s + 2 * i)).collect()
}

/// `CSTR_LESS_THAN` (1), `CSTR_EQUAL` (2), `CSTR_GREATER_THAN` (3).
fn compare(flags: u32, a: &[u16], b: &[u16]) -> u32 {
    let fold = |c: &u16| if flags & 1 != 0 { lower(*c) } else { *c }; // NORM_IGNORECASE
    match a.iter().map(fold).cmp(b.iter().map(fold)) {
        std::cmp::Ordering::Less => 1,
        std::cmp::Ordering::Equal => 2,
        std::cmp::Ordering::Greater => 3,
    }
}

fn map_char(flags: u32, c: u16) -> u16 {
    if flags & LCMAP_LOWERCASE != 0 {
        lower(c)
    } else if flags & LCMAP_UPPERCASE != 0 {
        upper(c)
    } else {
        c
    }
}

/// The information asked for, as characters of `size` bytes each.
fn info(kind: u32, buffer: u32, n: u32, wide: bool) -> u32 {
    let Some(v) = locale_info(kind) else {
        set_last_error(ERROR_INVALID_PARAMETER);
        return 0;
    };
    let length = v.len() as u32 + 1;
    if n == 0 {
        return length;
    }
    if n < length {
        set_last_error(ERROR_INSUFFICIENT_BUFFER);
        return 0;
    }
    if wide {
        for (i, b) in v.bytes().chain([0]).enumerate() {
            st16(buffer + 2 * i as u32, to_wide(b));
        }
    } else {
        put_str(buffer, n, v.as_bytes());
    }
    length
}

stdcall! {
    fn get_acp(c) { 1252 }
    fn get_oemcp(c) { 437 }
    fn is_valid_code_page(c, cp) { matches!(cp, 1252 | 437 | 850).into() }
    fn get_cp_info(c, _cp, info) {
        bytes(info, 18).fill(0);
        st32(info, 1); // MaxCharSize
        st8(info + 4, b'?'); // DefaultChar
        1
    }
    fn get_user_default_lcid(c) { LOCALE_EN_US }
    fn is_valid_locale(c, locale, _flags) { (locale == LOCALE_EN_US).into() }
    fn enum_system_locales(cpu, callback, _flags) {
        let name = process::alloc_str(b"00000409");
        imports::call_guest(cpu, callback, &[name]);
        1
    }
    fn get_locale_info_a(c, _locale, kind, buffer, n) { info(kind, buffer, n, false) }
    fn get_locale_info_w(c, _locale, kind, buffer, n) { info(kind, buffer, n, true) }
    fn get_string_type_a(c, _locale, kind, s, n, out) {
        let n = count_a(s, n);
        for i in 0..n {
            st16(out + 2 * i, if kind == 1 { ctype1(ld8(s + i).into()) } else { 0 });
        }
        1
    }
    fn get_string_type_w(c, kind, s, n, out) {
        for i in 0..count_w(s, n) {
            let ch = ld16(s + 2 * i);
            st16(out + 2 * i, if kind == 1 && ch <= 0xff { ctype1(ch) } else { 0 });
        }
        1
    }
    fn lc_map_string_a(c, _locale, flags, s, n, d, dn) {
        let n = count_a(s, n);
        if dn == 0 {
            return n;
        }
        if dn < n {
            set_last_error(ERROR_INSUFFICIENT_BUFFER);
            return 0;
        }
        for i in 0..n {
            let ch = map_char(flags, ld8(s + i).into());
            st8(d + i, u8::try_from(ch).unwrap_or(b'?'));
        }
        n
    }
    fn lc_map_string_w(c, _locale, flags, s, n, d, dn) {
        let n = count_w(s, n);
        if dn == 0 {
            return n;
        }
        if dn < n {
            set_last_error(ERROR_INSUFFICIENT_BUFFER);
            return 0;
        }
        for i in 0..n {
            st16(d + 2 * i, map_char(flags, ld16(s + 2 * i)));
        }
        n
    }
    fn compare_string_a(c, _locale, flags, a, na, b, nb) {
        compare(flags, &load_a(a, na), &load_a(b, nb))
    }
    fn compare_string_w(c, _locale, flags, a, na, b, nb) {
        compare(flags, &load_w(a, na), &load_w(b, nb))
    }
    fn multi_byte_to_wide_char(c, _cp, _flags, s, n, d, dn) {
        let n = count_a(s, n);
        if dn == 0 {
            return n;
        }
        // A buffer too small fails, but as on Windows only after it was filled: programs that
        // pass the length without the terminator into a zeroed buffer rely on that (Northland).
        for i in 0..n.min(dn) {
            st16(d + 2 * i, to_wide(ld8(s + i)));
        }
        if dn < n {
            set_last_error(ERROR_INSUFFICIENT_BUFFER);
            return 0;
        }
        n
    }
    fn wide_char_to_multi_byte(c, _cp, _flags, s, n, d, dn, _default, used) {
        let n = count_w(s, n);
        if dn == 0 {
            return n;
        }
        let mut defaulted = 0;
        for i in 0..n.min(dn) {
            let b = from_wide(ld16(s + 2 * i)).unwrap_or_else(|| {
                defaulted = 1;
                b'?'
            });
            st8(d + i, b);
        }
        if used != 0 {
            st32(used, defaulted);
        }
        if dn < n {
            // filled first, as MultiByteToWideChar
            set_last_error(ERROR_INSUFFICIENT_BUFFER);
            return 0;
        }
        n
    }
}

pub fn register_all() {
    register(
        "KERNEL32.dll",
        &[
            ("GetACP", get_acp),
            ("GetOEMCP", get_oemcp),
            ("IsValidCodePage", is_valid_code_page),
            ("GetCPInfo", get_cp_info),
            ("GetUserDefaultLCID", get_user_default_lcid),
            ("GetUserDefaultLangID", get_user_default_lcid),
            ("IsValidLocale", is_valid_locale),
            ("EnumSystemLocalesA", enum_system_locales),
            ("GetLocaleInfoA", get_locale_info_a),
            ("GetLocaleInfoW", get_locale_info_w),
            ("GetStringTypeA", get_string_type_a),
            ("GetStringTypeExA", get_string_type_a), // the same arguments
            ("GetStringTypeW", get_string_type_w),
            ("LCMapStringA", lc_map_string_a),
            ("LCMapStringW", lc_map_string_w),
            ("CompareStringA", compare_string_a),
            ("CompareStringW", compare_string_w),
            ("MultiByteToWideChar", multi_byte_to_wide_char),
            ("WideCharToMultiByte", wide_char_to_multi_byte),
        ],
    );
}
