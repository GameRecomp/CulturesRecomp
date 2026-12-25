// SPDX-License-Identifier: MIT
//! What Windows programs built with MFC use besides the games' set: the lstr* string functions,
//! atoms, resources (`FindResource` and friends), file times, and small queries.

use super::*;
use crate::api::*;
use rc_runtime::process;
use rc_runtime::resource::{find_resource, Key};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::Mutex;

const ATOMS: usize = 512;
const ATOM_BASE: u32 = 0xc000;
const RESOURCES: usize = 1024;
const RESOURCE_BASE: u32 = 0x7e00_0000;

fn string<'a>(p: u32) -> &'a [u8] {
    cstr(p).unwrap_or_default()
}

fn copy(d: u32, s: &[u8]) {
    let s = s.to_vec(); // the source may overlap the target
    let out = bytes(d, s.len() + 1);
    out[..s.len()].copy_from_slice(&s);
    out[s.len()] = 0;
}

fn order(o: std::cmp::Ordering) -> u32 {
    o as i32 as u32
}

/// (name, references) of the atoms.
static ATOM_TABLE: Mutex<Vec<(Vec<u8>, u32)>> = Mutex::new(Vec::new());

/// `#123` as a number.
fn number(s: &[u8]) -> Option<u32> {
    std::str::from_utf8(s.strip_prefix(b"#")?)
        .ok()?
        .parse()
        .ok()
}

/// An atom for `name`: an integer one ("#123" or below 0xc000), or one from the table.
fn atom_find(name: u32, add: bool) -> u32 {
    if name < 0x10000 {
        return name;
    }
    let s = string(name);
    if s.starts_with(b"#") {
        return number(s).unwrap_or(0) & 0xffff;
    }
    let mut atoms = lock(&ATOM_TABLE);
    if let Some(i) = atoms
        .iter()
        .position(|a| a.1 != 0 && a.0.eq_ignore_ascii_case(s))
    {
        atoms[i].1 += u32::from(add);
        return ATOM_BASE + i as u32;
    }
    if !add {
        return 0;
    }
    let new = (s[..s.len().min(255)].to_vec(), 1);
    let i = match atoms.iter().position(|a| a.1 == 0) {
        Some(i) => {
            atoms[i] = new;
            i
        }
        None if atoms.len() < ATOMS => {
            atoms.push(new);
            atoms.len() - 1
        }
        None => return 0,
    };
    ATOM_BASE + i as u32
}

/// (address, size) of the resources `FindResource` found.
static FOUND: Mutex<Vec<(u32, u32)>> = Mutex::new(Vec::new());

fn find(module: u32, name: u32, kind: u32) -> Option<(u32, u32)> {
    let base = process::rc_proc.image_base.load(Relaxed);
    if module != base || base == 0 {
        return None;
    }
    let numbered = |v: u32| {
        if v >= 0x10000 {
            number(string(v)).unwrap_or(v)
        } else {
            v
        }
    };
    let (kind, name) = (numbered(kind), numbered(name));
    if kind >= 0x10000 {
        return None; // named types: not used by these programs
    }
    let key = if name < 0x10000 {
        Key::Id(name)
    } else {
        Key::Name(string(name))
    };
    find_resource(base, kind, key)
}

fn found(handle: u32) -> Option<(u32, u32)> {
    let i = handle.checked_sub(RESOURCE_BASE)? / 4;
    lock(&FOUND).get(i as usize).copied()
}

stdcall! {
    fn lstrcpy(c, d, s) {
        copy(d, string(s));
        d
    }
    fn lstrcpyn(c, d, s, n) {
        if n != 0 {
            let src = string(s);
            copy(d, &src[..src.len().min(n as usize - 1)]);
        }
        d
    }
    fn lstrcat(c, d, s) {
        copy(d + string(d).len() as u32, string(s));
        d
    }
    fn lstrcmp(c, a, b) { order(string(a).cmp(string(b))) }
    fn lstrcmpi(c, a, b) {
        order(string(a).to_ascii_lowercase().cmp(&string(b).to_ascii_lowercase()))
    }
    fn add_atom(c, name) { atom_find(name, true) }
    fn find_atom(c, name) { atom_find(name, false) }
    fn delete_atom(c, atom) {
        let i = (atom & 0xffff).wrapping_sub(ATOM_BASE) as usize;
        if let Some(a) = lock(&ATOM_TABLE).get_mut(i) {
            a.1 = a.1.saturating_sub(1);
        }
        0
    }
    fn get_atom_name(c, atom, buffer, size) {
        let a = atom & 0xffff;
        let name = if a >= ATOM_BASE {
            lock(&ATOM_TABLE)
                .get((a - ATOM_BASE) as usize)
                .filter(|e| e.1 != 0)
                .map(|e| e.0.clone())
        } else {
            (a != 0).then(|| format!("#{a}").into_bytes())
        };
        name.map_or(0, |n| put_str(buffer, size, &n))
    }
    // FindResource gives a handle to a small record of where the resource is; resources are in
    // the mapped image, so they need no loading.
    fn find_resource_a(c, module, name, kind) {
        let Some(at) = find(module, name, kind) else {
            set_last_error(1814); // ERROR_RESOURCE_NAME_NOT_FOUND
            return 0;
        };
        let mut t = lock(&FOUND);
        let i = match t.iter().position(|r| r.0 == at.0) {
            Some(i) => i,
            None if t.len() < RESOURCES => {
                t.push(at);
                t.len() - 1
            }
            None => fatal("kernel32: out of resource handles"),
        };
        RESOURCE_BASE + 4 * i as u32
    }
    fn load_resource(c, _module, h) { found(h).map_or(0, |r| r.0) }
    fn sizeof_resource(c, _module, h) { found(h).map_or(0, |r| r.1) }
    fn lock_resource(c, data) { data }
    fn free_resource(c, _data) { 0 }
    fn set_current_directory(c, path) {
        if !file::set_current_dir(string(path)) {
            set_last_error(ERROR_PATH_NOT_FOUND);
            return 0;
        }
        1
    }
    // Nothing these programs need removed; refused.
    fn remove_directory(c, _path) {
        set_last_error(ERROR_ACCESS_DENIED);
        0
    }
    fn get_short_path_name(c, long, short, size) {
        let s = string(long);
        let length = s.len() as u32;
        if size < length + 1 {
            return length + 1;
        }
        copy(short, s);
        length
    }
    // The clock is UTC.
    fn local_file_time_to_file_time(c, local, utc) {
        let v = bytes(local, 8).to_vec();
        bytes(utc, 8).copy_from_slice(&v);
        1
    }
    // A fixed time (2003-01-01).
    fn get_file_time(c, _file, created, accessed, written) {
        for p in [created, accessed, written] {
            if p != 0 {
                st32(p, 0x5b8e_8000);
                st32(p + 4, 0x01c2_b131);
            }
        }
        1
    }
    fn set_file_time(c, _file, _created, _accessed, _written) { 1 }
    fn lock_file(c, _file, _lo, _hi, _lo2, _hi2) { 1 }
    // The same handle.
    fn duplicate_handle(c, _process, handle, _target_process, target, _access, _inherit, _options) {
        if target != 0 {
            st32(target, handle);
        }
        1
    }
    fn get_process_version(c, _id) { 0x0004_0000 }
    fn get_thread_locale(c) { 0x0409 }
    // There is no win.ini.
    fn get_profile_string(c, _section, _key, default, buffer, size) {
        put_str(buffer, size, string(default))
    }
    // a * b / c rounded, -1 when c is 0.
    fn mul_div(c, a, b, d) {
        let (a, b, d) = (i64::from(a as i32), i64::from(b as i32), i64::from(d as i32));
        if d == 0 {
            return u32::MAX;
        }
        let p = a * b;
        let half = d.abs() / 2;
        let p = if p < 0 { p - half } else { p + half };
        (p / d) as u32
    }
}

pub fn register_all() {
    register(
        "KERNEL32.dll",
        &[
            ("lstrcpyA", lstrcpy),
            ("lstrcpynA", lstrcpyn),
            ("lstrcatA", lstrcat),
            ("lstrcmpA", lstrcmp),
            ("lstrcmpiA", lstrcmpi),
            ("GlobalAddAtomA", add_atom),
            ("GlobalFindAtomA", find_atom),
            ("GlobalDeleteAtom", delete_atom),
            ("GlobalGetAtomNameA", get_atom_name),
            ("AddAtomA", add_atom),
            ("FindAtomA", find_atom),
            ("DeleteAtom", delete_atom),
            ("GetAtomNameA", get_atom_name),
            ("FindResourceA", find_resource_a),
            ("LoadResource", load_resource),
            ("SizeofResource", sizeof_resource),
            ("LockResource", lock_resource),
            ("FreeResource", free_resource),
            ("SetCurrentDirectoryA", set_current_directory),
            ("RemoveDirectoryA", remove_directory),
            ("GetShortPathNameA", get_short_path_name),
            ("LocalFileTimeToFileTime", local_file_time_to_file_time),
            ("GetFileTime", get_file_time),
            ("SetFileTime", set_file_time),
            ("LockFile", lock_file),
            ("UnlockFile", lock_file),
            ("DuplicateHandle", duplicate_handle),
            ("GetProcessVersion", get_process_version),
            ("GetThreadLocale", get_thread_locale),
            ("GetProfileStringA", get_profile_string),
            ("MulDiv", mul_div),
        ],
    );
}
