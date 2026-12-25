// SPDX-License-Identifier: MIT
//! VERSION.dll: a file's version resource, read from the file itself (on the virtual file
//! system), and lookups in it.
//!
//! `GetFileVersionInfo` gives the `RT_VERSION` resource as it is in the file: a tree of
//! `VS_VERSIONINFO` nodes { WORD length, WORD value length, WORD type (1 text), WCHAR key[],
//! padding, value, padding, children }. `VerQueryValue` walks it by a path of keys: `\` is the
//! root's `VS_FIXEDFILEINFO`, `\VarFileInfo\Translation` a list of language and code page
//! pairs, and `\StringFileInfo\<lang><cp>\<name>` a text, given as the code page's bytes in
//! memory of its own (the resource holds UTF-16).

use super::file;
use crate::api::*;
use rc_runtime::hostfs;

const RT_VERSION: u32 = 16;

fn u16_at(b: &[u8], at: usize) -> u32 {
    b.get(at..at + 2)
        .map_or(0, |s| u16::from_le_bytes([s[0], s[1]]).into())
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    b.get(at..at + 4)
        .map_or(0, |s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

/// The version resource of a PE file.
fn find_version(b: &[u8]) -> Option<&[u8]> {
    if b.len() < 0x40 || &b[..2] != b"MZ" {
        return None;
    }
    let pe = u32_at(b, 0x3c) as usize;
    if u32_at(b, pe) != 0x4550 {
        return None;
    }
    let sections = u16_at(b, pe + 6) as usize;
    let table = pe + 24 + u16_at(b, pe + 20) as usize;
    let offset = |rva: u32| {
        (0..sections).map(|i| table + 40 * i).find_map(|s| {
            let (va, vsize) = (u32_at(b, s + 12), u32_at(b, s + 8));
            let (rsize, raw) = (u32_at(b, s + 16), u32_at(b, s + 20));
            (rva >= va && rva - va < vsize.max(rsize)).then(|| (rva - va + raw) as usize)
        })
    };
    let rsrc = u32_at(b, pe + 24 + 112); // data directory 2 (PE32)
    let root = offset(rsrc).filter(|_| rsrc != 0)?;
    // Three levels: type, name, language; the first entry of the last two.
    let mut dir = root;
    for level in 0..3 {
        let entries = (u16_at(b, dir + 12) + u16_at(b, dir + 14)) as usize;
        let found = (0..entries)
            .map(|i| dir + 16 + 8 * i)
            .find(|&e| level != 0 || u32_at(b, e) == RT_VERSION)?;
        let v = u32_at(b, found + 4);
        if v & 0x8000_0000 != 0 {
            dir = root + (v & 0x7fff_ffff) as usize;
        } else {
            let data = root + v as usize;
            let (rva, size) = (u32_at(b, data), u32_at(b, data + 4) as usize);
            let at = offset(rva)?;
            return b.get(at..at.checked_add(size)?);
        }
    }
    None
}

/// The version resource of a guest file.
fn version_of(path: u32) -> Option<Vec<u8>> {
    let (host, ..) = file::guest_file(cstr(path)?)?;
    let data = hostfs::read(&host).ok()?;
    find_version(&data).map(<[u8]>::to_vec)
}

/// A node of the tree at a guest address.
struct Node {
    length: u32,
    value_length: u32,
    kind: u16,
    key: Vec<u8>,
    value: u32,
    children: u32,
    end: u32,
}

fn align4(a: u32) -> u32 {
    a.wrapping_add(3) & !3
}

fn read_node(p: u32) -> Node {
    let length = u32::from(ld16(p));
    let value_length = u32::from(ld16(p + 2));
    let kind = ld16(p + 4);
    let mut k = p + 6;
    let mut key = Vec::new();
    loop {
        let ch = ld16(k);
        if ch == 0 {
            break;
        }
        if key.len() < 63 {
            key.push(if ch < 0x80 { ch as u8 } else { b'?' });
        }
        k += 2;
    }
    let value = align4(k + 2);
    let value_bytes = if kind == 1 {
        value_length * 2
    } else {
        value_length
    };
    Node {
        length,
        value_length,
        kind,
        key,
        value,
        children: align4(value + value_bytes),
        end: p + length,
    }
}

fn child(parent: &Node, name: &[u8]) -> Option<Node> {
    let mut at = parent.children;
    while at + 6 <= parent.end {
        let n = read_node(at);
        if n.length == 0 {
            break;
        }
        if n.key.eq_ignore_ascii_case(name) {
            return Some(n);
        }
        at = align4(at + n.length);
    }
    None
}

stdcall! {
    fn get_file_version_info_size(c, path, handle) {
        let version = version_of(path);
        if handle != 0 {
            st32(handle, 0);
        }
        if trace(c"files") {
            let found = if version.is_some() { "has a version" } else { "none" };
            eprintln!("[version] {}: {found}", text(path));
        }
        match version {
            Some(v) => v.len() as u32,
            None => {
                set_last_error(1813); // ERROR_RESOURCE_TYPE_NOT_FOUND
                0
            }
        }
    }
    fn get_file_version_info(c, path, _handle, length, out) {
        match version_of(path) {
            Some(v) => {
                let n = v.len().min(length as usize);
                bytes(out, n).copy_from_slice(&v[..n]);
                1
            }
            None => 0,
        }
    }
    fn ver_query_value(c, block, path, out, out_length) {
        let mut node = read_node(block);
        for name in cstr(path).unwrap_or_default().split(|&b| b == b'\\').filter(|n| !n.is_empty()) {
            match child(&node, name) {
                Some(n) => node = n,
                None => return 0,
            }
        }
        if node.value_length == 0 {
            return 0;
        }
        let (mut value, length) = (node.value, node.value_length);
        if node.kind == 1 {
            // A text: in the ANSI code page, kept in memory of its own.
            let a = vm::heap_alloc(0, length + 1, true);
            if a == 0 {
                return 0;
            }
            for i in 0..length {
                st8(a + i, u8::try_from(ld16(value + 2 * i)).unwrap_or(b'?'));
            }
            value = a;
        }
        if out != 0 {
            st32(out, value);
        }
        if out_length != 0 {
            st32(out_length, length);
        }
        1
    }
}

pub fn register_all() {
    register(
        "VERSION.dll",
        &[
            ("GetFileVersionInfoSizeA", get_file_version_info_size),
            ("GetFileVersionInfoA", get_file_version_info),
            ("VerQueryValueA", ver_query_value),
        ],
    );
}
