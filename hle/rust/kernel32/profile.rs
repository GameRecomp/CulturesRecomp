// SPDX-License-Identifier: MIT
//! Initialisation files (`GetPrivateProfile*`, `WritePrivateProfile*`), on the virtual file
//! system.
//!
//! A file name without a directory is taken relative to the current directory (the game's
//! installation), where Windows would look in its own directory: these games keep their .ini
//! beside the executable. Reading finds the user directory's copy first, then the game's;
//! writing changes the user directory's copy, made from the game's if there is none.
//!
//! As on Windows: section and key names compare without regard to case, values lose the blanks
//! around them and one pair of enclosing quotes, a missing value gives the default with its
//! trailing blanks removed, and a null section (or key) lists the section names (or the
//! section's keys), each ending in a zero and the list in another.

use super::file;
use crate::api::*;
use rc_runtime::hostfs;

fn read_ini(path: u32) -> Option<Vec<u8>> {
    let (host, is_dir, _) = file::guest_file(cstr(path)?)?;
    let mut data = (!is_dir).then(|| hostfs::read(&host).ok()).flatten()?;
    if let Some(n) = data.iter().position(|&b| b == 0) {
        data.truncate(n);
    }
    Some(data)
}

fn trim(mut s: &[u8]) -> &[u8] {
    let blank = |b: &u8| matches!(b, b' ' | b'\t' | b'\r' | b'\n');
    while s.first().is_some_and(blank) {
        s = &s[1..];
    }
    while s.last().is_some_and(blank) {
        s = &s[..s.len() - 1];
    }
    s
}

/// The lines of a file, each with its newline.
fn lines(text: &[u8]) -> impl Iterator<Item = &[u8]> {
    text.split_inclusive(|&b| b == b'\n')
}

/// A section header's name, if the line is one.
fn section(line: &[u8]) -> Option<&[u8]> {
    let rest = trim(line).strip_prefix(b"[")?;
    let end = rest.iter().position(|&b| b == b']')?;
    Some(trim(&rest[..end]))
}

/// A key's line: its name and value.
fn entry(line: &[u8]) -> Option<(&[u8], &[u8])> {
    let l = trim(line);
    if l.is_empty() || l[0] == b';' || l[0] == b'[' {
        return None;
    }
    let Some(eq) = l.iter().position(|&b| b == b'=') else {
        return Some((l, &l[l.len()..]));
    };
    let mut value = trim(&l[eq + 1..]);
    if value.len() >= 2 && matches!(value[0], b'"' | b'\'') && value[value.len() - 1] == value[0] {
        value = &value[1..value.len() - 1];
    }
    Some((trim(&l[..eq]), value))
}

/// The value of `key` in `section`.
fn lookup<'a>(text: &'a [u8], wanted: &[u8], key: &[u8]) -> Option<&'a [u8]> {
    let mut inside = false;
    for line in lines(text) {
        if let Some(name) = section(line) {
            inside = name.eq_ignore_ascii_case(wanted);
        } else if let Some((k, v)) = entry(line).filter(|_| inside) {
            if k.eq_ignore_ascii_case(key) {
                return Some(v);
            }
        }
    }
    None
}

/// Copy into the guest's buffer as `GetPrivateProfileString` does: truncated, NUL-terminated;
/// the characters copied.
fn put(buffer: u32, size: u32, s: &[u8]) -> u32 {
    if buffer == 0 {
        return 0;
    }
    put_str(buffer, size, s)
}

/// A list of names, each NUL-terminated, the list ending in another NUL; as much as fits. The
/// length without the final NUL (size - 2 when it did not all fit).
fn put_list(buffer: u32, size: u32, names: &[&[u8]]) -> u32 {
    if size < 2 {
        return 0;
    }
    let mut out: Vec<u8> = names
        .iter()
        .flat_map(|n| n.iter().copied().chain([0]))
        .collect();
    let full = out.len() + 1 > size as usize;
    if full {
        out.truncate(size as usize - 2);
        out.push(0);
    }
    let length = out.len();
    if out.is_empty() {
        out.push(0);
    }
    out.push(0);
    bytes(buffer, out.len()).copy_from_slice(&out);
    if full {
        size - 2
    } else {
        length as u32
    }
}

fn get_string(app: u32, key: u32, default: u32, buffer: u32, size: u32, path: u32) -> u32 {
    let text = read_ini(path).unwrap_or_default();
    let (app, key) = (cstr(app), cstr(key));
    match (app, key) {
        (Some(app), Some(key)) => {
            let found = lookup(&text, app, key);
            let fallback = cstr(default).unwrap_or_default();
            let blanks = fallback
                .iter()
                .rev()
                .take_while(|&&b| b == b' ' || b == b'\t')
                .count();
            put(
                buffer,
                size,
                found.unwrap_or(&fallback[..fallback.len() - blanks]),
            )
        }
        (None, _) => {
            let names: Vec<&[u8]> = lines(&text).filter_map(section).collect();
            put_list(buffer, size, &names)
        }
        (Some(app), None) => {
            let mut inside = false;
            let mut keys = Vec::new();
            for line in lines(&text) {
                if let Some(name) = section(line) {
                    inside = name.eq_ignore_ascii_case(app);
                } else if let Some((k, _)) = entry(line).filter(|_| inside) {
                    keys.push(k);
                }
            }
            put_list(buffer, size, &keys)
        }
    }
}

/// The leading decimal digits (a sign too); no digits give 0.
fn leading_number(v: &[u8]) -> u32 {
    let v = trim(v);
    let (negative, digits) = match v.first() {
        Some(b'-') => (true, &v[1..]),
        Some(b'+') => (false, &v[1..]),
        _ => (false, v),
    };
    let n = digits
        .iter()
        .take_while(|b| b.is_ascii_digit())
        .fold(0u32, |n, &d| {
            n.wrapping_mul(10).wrapping_add(u32::from(d - b'0'))
        });
    if negative {
        n.wrapping_neg()
    } else {
        n
    }
}

/// The file with `key` of `app` set to `value` (no value: the key goes; no key: the section).
fn changed(text: &[u8], app: &[u8], key: Option<&[u8]>, value: Option<&[u8]>) -> Vec<u8> {
    let line_of = |k: &[u8], v: &[u8]| [k, b"=", v, b"\r\n"].concat();
    let mut out: Vec<u8> = Vec::new();
    let (mut inside, mut found, mut done) = (false, false, false);
    // Where a new key goes: at the end of its section.
    let mut section_end = None;
    for line in lines(text) {
        if let Some(name) = section(line) {
            if inside && !done {
                section_end = Some(out.len());
            }
            inside = name.eq_ignore_ascii_case(app);
            found |= inside;
            if inside && key.is_none() {
                continue;
            }
        } else if inside {
            let Some(key) = key else {
                continue;
            };
            if !done && entry(line).is_some_and(|(k, _)| k.eq_ignore_ascii_case(key)) {
                done = true;
                if let Some(v) = value {
                    out.extend(line_of(key, v));
                }
                continue;
            }
        }
        out.extend_from_slice(line);
    }
    if let (Some(key), Some(value), false) = (key, value, done) {
        let newline: &[u8] = if out.is_empty() || out.ends_with(b"\n") {
            b""
        } else {
            b"\r\n"
        };
        let add = if !found {
            [newline, b"[", app, b"]\r\n", &line_of(key, value)].concat()
        } else if section_end.is_none() {
            [newline, &line_of(key, value)].concat()
        } else {
            line_of(key, value)
        };
        let at = section_end.unwrap_or(out.len());
        out.splice(at..at, add);
    }
    out
}

stdcall! {
    fn get_private_profile_string(c, app, key, default, buffer, size, path) {
        get_string(app, key, default, buffer, size, path)
    }
    fn get_private_profile_int(c, app, key, default, path) {
        let text = read_ini(path);
        match (&text, cstr(app), cstr(key)) {
            (Some(t), Some(app), Some(key)) => lookup(t, app, key).map_or(default, leading_number),
            _ => default,
        }
    }
    fn write_private_profile_string(c, app, key, value, path) {
        if app == 0 || path == 0 {
            return u32::from(app == 0); // null section: flush the cache
        }
        let (app, key, value) = (cstr(app).unwrap_or_default(), cstr(key), cstr(value));
        let Some(rel) = file::guest_rel(cstr(path).unwrap_or_default()) else {
            return 0;
        };
        let out = changed(&read_ini(path).unwrap_or_default(), app, key, value);
        let ok = file::user_path(&rel, true).is_some_and(|p| std::fs::write(p, out).is_ok());
        file::saved();
        if trace(c"files") {
            let show = |s: &[u8]| String::from_utf8_lossy(s).into_owned();
            eprintln!(
                "[file] profile [{}] {}={} in \"{}\": {}",
                show(app),
                key.map_or_else(|| "(section)".to_string(), show),
                value.map_or_else(|| "(none)".to_string(), show),
                show(&rel),
                if ok { "written" } else { "failed" }
            );
        }
        ok.into()
    }
}

pub fn register_all() {
    register(
        "KERNEL32.dll",
        &[
            ("GetPrivateProfileStringA", get_private_profile_string),
            ("GetPrivateProfileIntA", get_private_profile_int),
            ("WritePrivateProfileStringA", write_private_profile_string),
        ],
    );
}

#[cfg(test)]
mod tests {
    use super::changed;

    #[test]
    fn keys_go_to_the_end_of_their_section() {
        let ini = b"[a]\r\nx=1\r\n[b]\r\ny=2\r\n";
        assert_eq!(
            changed(ini, b"A", Some(b"z"), Some(b"3")),
            b"[a]\r\nx=1\r\nz=3\r\n[b]\r\ny=2\r\n"
        );
        assert_eq!(changed(ini, b"a", None, None), b"[b]\r\ny=2\r\n");
        assert_eq!(
            changed(b"", b"a", Some(b"x"), Some(b"1")),
            b"[a]\r\nx=1\r\n"
        );
    }
}
