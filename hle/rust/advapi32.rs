// SPDX-License-Identifier: MIT
//! ADVAPI32: the registry, and the user name.
//!
//! The registry is the program's own, kept in `registry.txt` in the user directory: what the
//! game writes is there on the next start, nothing of the host's is visible. A key is a path
//! below a root (`HKLM\Software\...`), compared without case; values are strings, DWORDs or
//! binary. A key that was never created does not exist, as on a clean install.
//!
//! The file is plain text, one line per value: `KEY<TAB>NAME<TAB>TYPE<TAB>HEX`. What the game's
//! installer wrote comes first, from `registry-install.txt` in the game directory (`recomp
//! extract` makes it).

use crate::api::*;
use rc_runtime::hostfs;
use std::io::Write;
use std::sync::{Mutex, MutexGuard};

const OK: u32 = 0;
const FILE_NOT_FOUND: u32 = 2;
const INVALID_HANDLE: u32 = 6;
const NOT_SUPPORTED: u32 = 50;
const MORE_DATA: u32 = 234;
const NO_MORE_ITEMS: u32 = 259;
const CREATED_NEW_KEY: u32 = 1;
const OPENED_EXISTING_KEY: u32 = 2;
const REG_DWORD: u32 = 4;
const REG_SZ: u32 = 1;
const REG_EXPAND_SZ: u32 = 2;

const HANDLES: usize = 64;
const HANDLE_BASE: u32 = 0x00c0_de00;

struct Value {
    /// Index of the key.
    key: usize,
    name: Vec<u8>,
    kind: u32,
    data: Vec<u8>,
}

struct Registry {
    loaded: bool,
    /// An empty path is a deleted key.
    keys: Vec<Vec<u8>>,
    values: Vec<Value>,
    handles: [Option<usize>; HANDLES],
}

static REGISTRY: Mutex<Registry> = Mutex::new(Registry {
    loaded: false,
    keys: Vec::new(),
    values: Vec::new(),
    handles: [None; HANDLES],
});

fn registry() -> MutexGuard<'static, Registry> {
    let mut r = lock(&REGISTRY);
    if !r.loaded {
        r.load();
    }
    r
}

fn show(s: &[u8]) -> std::borrow::Cow<'_, str> {
    String::from_utf8_lossy(s)
}

fn user_file() -> Option<std::path::PathBuf> {
    hostfs::resolve(user_dir()?, b"registry.txt", true).map(|p| hostfs::path(&p))
}

impl Registry {
    fn find_key(&self, path: &[u8]) -> Option<usize> {
        self.keys.iter().position(|k| k.eq_ignore_ascii_case(path))
    }

    /// The key and every key above it.
    fn add_key(&mut self, path: &[u8]) -> usize {
        if let Some(k) = self.find_key(path) {
            return k;
        }
        let (first, last) = (
            path.iter().position(|&b| b == b'\\'),
            path.iter().rposition(|&b| b == b'\\'),
        );
        if let (true, Some(at)) = (first != last, last) {
            self.add_key(&path[..at]);
        }
        self.keys.push(path.to_vec());
        self.keys.len() - 1
    }

    fn find_value(&self, key: usize, name: &[u8]) -> Option<&Value> {
        self.values
            .iter()
            .find(|v| v.key == key && v.name.eq_ignore_ascii_case(name))
    }

    fn set_value(&mut self, key: usize, name: &[u8], kind: u32, data: Vec<u8>) {
        match self
            .values
            .iter_mut()
            .find(|v| v.key == key && v.name.eq_ignore_ascii_case(name))
        {
            Some(v) => {
                v.kind = kind;
                v.data = data;
            }
            None => self.values.push(Value {
                key,
                name: name.to_vec(),
                kind,
                data,
            }),
        }
    }

    /// One registry file. `install`: the installer's entries, whose strings may hold `{app}`,
    /// the installation directory as the program sees it.
    fn load_file(&mut self, path: &std::path::Path, install: bool) {
        let Ok(text) = hostfs::read(path) else {
            return;
        };
        for line in text.split(|&b| b == b'\n') {
            let mut fields = line.splitn(4, |&b| b == b'\t');
            let (Some(k), Some(name), Some(kind), Some(hex)) =
                (fields.next(), fields.next(), fields.next(), fields.next())
            else {
                continue;
            };
            let key = self.add_key(k);
            if name.is_empty() && kind.starts_with(b"-") {
                continue; // an empty key
            }
            let mut data: Vec<u8> = hex
                .chunks(2)
                .map_while(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok())
                .collect();
            let kind = std::str::from_utf8(kind)
                .ok()
                .and_then(|k| k.parse().ok())
                .unwrap_or(0);
            if install && (kind == REG_SZ || kind == REG_EXPAND_SZ) && !data.is_empty() {
                if let Some(dir) = guest_dir() {
                    data = expand_app(&data, dir);
                }
            }
            self.set_value(key, name, kind, data);
        }
    }

    /// The installer's entries, then what the program wrote before.
    fn load(&mut self) {
        self.loaded = true;
        // Cultures 1's CD installer creates this key (and the GOG one fills it). The game reads
        // none of its settings, the system pointer's among them, if it cannot open it.
        self.add_key(b"HKLM\\SOFTWARE\\Funatics\\Cultures");
        if let Some(p) = game_dir().and_then(|d| hostfs::resolve(d, b"registry-install.txt", false))
        {
            self.load_file(&hostfs::path(&p), true);
        }
        if let Some(p) = user_file() {
            self.load_file(&p, false);
        }
    }

    fn save(&self) {
        let Some(path) = user_file() else {
            return;
        };
        let mut out = Vec::new();
        for (k, key) in self.keys.iter().enumerate() {
            if key.is_empty() {
                continue;
            }
            let mut any = false;
            for v in self.values.iter().filter(|v| v.key == k) {
                any = true;
                out.extend_from_slice(key);
                out.push(b'\t');
                out.extend_from_slice(&v.name);
                let _ = write!(out, "\t{}\t", v.kind);
                for b in &v.data {
                    let _ = write!(out, "{b:02x}");
                }
                out.push(b'\n');
            }
            if !any {
                out.extend_from_slice(key);
                out.extend_from_slice(b"\t\t-\t\n");
            }
        }
        if let Err(e) = std::fs::write(&path, out) {
            eprintln!("registry: cannot write {}: {e}", path.display());
        }
    }

    /// The path of `sub` (a guest string or null) below the handle or root `h`.
    fn path_of(&self, h: u32, sub: u32) -> Option<Vec<u8>> {
        let root: &[u8] = match h {
            0x8000_0000 => b"HKCR",
            0x8000_0001 => b"HKCU",
            0x8000_0002 => b"HKLM",
            0x8000_0003 => b"HKU",
            0x8000_0005 => b"HKCC",
            _ => {
                let i = h.checked_sub(HANDLE_BASE)? as usize;
                &self.keys[(*self.handles.get(i)?)?]
            }
        };
        let mut path = root.to_vec();
        if let Some(sub) = cstr(sub).filter(|s| !s.is_empty()) {
            path.push(b'\\');
            path.extend_from_slice(sub);
        }
        while path.last() == Some(&b'\\') {
            path.pop();
        }
        Some(path)
    }

    fn new_handle(&mut self, key: usize) -> u32 {
        match self.handles.iter().position(Option::is_none) {
            Some(i) => {
                self.handles[i] = Some(key);
                HANDLE_BASE + i as u32
            }
            None => 0,
        }
    }

    fn key_of(&self, h: u32) -> Option<usize> {
        self.find_key(&self.path_of(h, 0)?)
    }

    fn open(&mut self, h: u32, sub: u32, result: u32) -> u32 {
        let Some(path) = self.path_of(h, sub) else {
            return INVALID_HANDLE;
        };
        let key = self.find_key(&path);
        if trace(c"registry") {
            let found = if key.is_some() { "ok" } else { "not found" };
            eprintln!("[registry] open {}: {found}", show(&path));
        }
        let Some(key) = key else {
            return FILE_NOT_FOUND;
        };
        st32(result, self.new_handle(key));
        OK
    }

    fn create(&mut self, h: u32, sub: u32, result: u32, disposition: u32) -> u32 {
        let Some(path) = self.path_of(h, sub) else {
            return INVALID_HANDLE;
        };
        let existed = self.find_key(&path).is_some();
        let key = self.add_key(&path);
        if !existed {
            self.save();
        }
        st32(result, self.new_handle(key));
        if disposition != 0 {
            st32(
                disposition,
                if existed {
                    OPENED_EXISTING_KEY
                } else {
                    CREATED_NEW_KEY
                },
            );
        }
        OK
    }

    /// The name of the `index`th key directly below `parent`.
    fn child(&self, parent: usize, index: u32) -> Option<&[u8]> {
        let p = &self.keys[parent];
        self.keys
            .iter()
            .filter(|k| {
                k.len() > p.len() + 1
                    && k[p.len()] == b'\\'
                    && k[..p.len()].eq_ignore_ascii_case(p)
                    && !k[p.len() + 1..].contains(&b'\\')
            })
            .nth(index as usize)
            .map(|k| &k[p.len() + 1..])
    }

    fn enumerate(&self, h: u32, index: u32) -> Result<Vec<u8>, u32> {
        let key = self.key_of(h).ok_or(INVALID_HANDLE)?;
        self.child(key, index)
            .map(<[u8]>::to_vec)
            .ok_or(NO_MORE_ITEMS)
    }
}

/// `{app}` → the installation directory (the data ends with its NUL).
fn expand_app(data: &[u8], dir: &[u8]) -> Vec<u8> {
    let mut s = &data[..data.len() - 1];
    s = &s[..s.iter().position(|&b| b == 0).unwrap_or(s.len())];
    let mut out = Vec::new();
    while let Some(&b) = s.first() {
        if let Some(rest) = s.strip_prefix(b"{app}") {
            out.extend_from_slice(dir);
            s = rest;
        } else {
            out.push(b);
            s = &s[1..];
        }
    }
    out.push(0);
    out
}

/// Answer a value query: its type, its data if it fits, its size.
/// Set a number of the game's once for this user directory, leaving it to the player after
/// that: true the first time, when `value` was stored. `mark` is a value in the key that says
/// it was done, kept with the registry.
pub fn set_once(key: &str, mark: &str, name: &str, value: u32) -> bool {
    let mut r = registry();
    let key = r.add_key(key.as_bytes());
    let done = r
        .values
        .iter()
        .any(|v| v.key == key && v.name.eq_ignore_ascii_case(mark.as_bytes()));
    if !done {
        r.set_value(key, mark.as_bytes(), REG_DWORD, 1u32.to_le_bytes().to_vec());
        r.set_value(
            key,
            name.as_bytes(),
            REG_DWORD,
            value.to_le_bytes().to_vec(),
        );
        r.save();
    }
    !done
}

fn answer(data_in: &[u8], data: u32, size: u32) -> u32 {
    let mut result = OK;
    if size != 0 {
        let capacity = ld32(size);
        if data != 0 && (capacity as usize) < data_in.len() {
            result = MORE_DATA;
        } else if data != 0 {
            bytes(data, data_in.len()).copy_from_slice(data_in);
        }
        st32(size, data_in.len() as u32);
    }
    result
}

stdcall! {
    fn open_key_ex(c, key, sub, _options, _sam, result) { registry().open(key, sub, result) }
    fn create_key_ex(c, key, sub, _reserved, _class, _options, _sam, _security, result, disposition) {
        registry().create(key, sub, result, disposition)
    }
    fn close_key(c, key) {
        if let Some(i) = key.checked_sub(HANDLE_BASE).filter(|&i| (i as usize) < HANDLES) {
            registry().handles[i as usize] = None;
        }
        OK
    }
    fn query_value_ex(c, key, name, _reserved, kind, data, size) {
        let r = registry();
        let Some(k) = r.key_of(key) else {
            return INVALID_HANDLE;
        };
        let name = cstr(name).unwrap_or_default();
        let value = r.find_value(k, name);
        if trace(c"registry") {
            let found = if value.is_some() { "ok" } else { "not found" };
            eprintln!("[registry] query {} \\ {}: {found}", show(&r.keys[k]), show(name));
        }
        let Some(v) = value else {
            return FILE_NOT_FOUND;
        };
        if kind != 0 {
            st32(kind, v.kind);
        }
        answer(&v.data, data, size)
    }
    fn set_value_ex(c, key, name, _reserved, kind, data, size) {
        let mut r = registry();
        let Some(k) = r.key_of(key) else {
            return INVALID_HANDLE;
        };
        let value = if data != 0 { bytes(data, size as usize).to_vec() } else { Vec::new() };
        r.set_value(k, cstr(name).unwrap_or_default(), kind, value);
        r.save();
        OK
    }
    fn delete_value(c, key, name) {
        let mut r = registry();
        let name = cstr(name).unwrap_or_default();
        let at = r.key_of(key).and_then(|k| {
            r.values
                .iter()
                .position(|v| v.key == k && v.name.eq_ignore_ascii_case(name))
        });
        let Some(at) = at else {
            return FILE_NOT_FOUND;
        };
        r.values.swap_remove(at);
        r.save();
        OK
    }
    // The Windows 3.1 calls (MFC's profile and registration code uses them).
    fn open_key(c, key, sub, result) { registry().open(key, sub, result) }
    fn create_key(c, key, sub, result) { registry().create(key, sub, result, 0) }
    // The unnamed value of the subkey, a string.
    fn set_key_value(c, key, sub, _kind, value, _size) {
        let mut r = registry();
        let Some(path) = r.path_of(key, sub) else {
            return INVALID_HANDLE;
        };
        let k = r.add_key(&path);
        let mut data = cstr(value).unwrap_or_default().to_vec();
        data.push(0);
        r.set_value(k, b"", REG_SZ, data);
        r.save();
        OK
    }
    fn query_key_value(c, key, sub, data, size) {
        let r = registry();
        let Some(path) = r.path_of(key, sub) else {
            return INVALID_HANDLE;
        };
        let Some(k) = r.find_key(&path) else {
            return FILE_NOT_FOUND;
        };
        let value = r.find_value(k, b"").map_or(&[0][..], |v| &v.data);
        answer(value, data, size)
    }
    fn enum_key(c, key, index, name, size) {
        match registry().enumerate(key, index) {
            Err(e) => e,
            Ok(n) if n.len() + 1 > size as usize => MORE_DATA,
            Ok(n) => {
                put_str(name, size, &n);
                OK
            }
        }
    }
    fn enum_key_ex(c, key, index, name, size, _reserved, _class, _class_size, _time) {
        match registry().enumerate(key, index) {
            Err(e) => e,
            Ok(n) => {
                let capacity = ld32(size);
                if n.len() + 1 > capacity as usize {
                    return MORE_DATA;
                }
                put_str(name, capacity, &n);
                st32(size, n.len() as u32);
                OK
            }
        }
    }
    // The key, its values and the keys below it (their names are cleared).
    fn delete_key(c, key, sub) {
        let mut r = registry();
        let Some(path) = r.path_of(key, sub) else {
            return INVALID_HANDLE;
        };
        if r.find_key(&path).is_none() {
            return FILE_NOT_FOUND;
        }
        for i in 0..r.keys.len() {
            let k = &r.keys[i];
            let below = k.len() >= path.len()
                && k[..path.len()].eq_ignore_ascii_case(&path)
                && (k.len() == path.len() || k[path.len()] == b'\\');
            if below {
                r.values.retain(|v| v.key != i);
                r.keys[i].clear();
            }
        }
        r.save();
        OK
    }
    // There is no security to copy (MFC copes).
    fn get_file_security(c, _file, _info, _descriptor, _length, _needed) {
        set_last_error(NOT_SUPPORTED);
        0
    }
    fn set_file_security(c, _file, _info, _descriptor) {
        set_last_error(NOT_SUPPORTED);
        0
    }
    fn get_user_name(c, buffer, size) {
        let user = b"Player";
        let need = user.len() as u32 + 1;
        if size == 0 || ld32(size) < need {
            if size != 0 {
                st32(size, need);
            }
            return 0;
        }
        put_str(buffer, need, user);
        st32(size, need);
        1
    }
}

#[no_mangle]
pub extern "C" fn rc_hle_advapi32() {
    register(
        "ADVAPI32.dll",
        &[
            ("RegOpenKeyExA", open_key_ex),
            ("RegCreateKeyExA", create_key_ex),
            ("RegCloseKey", close_key),
            ("RegQueryValueExA", query_value_ex),
            ("RegSetValueExA", set_value_ex),
            ("RegDeleteValueA", delete_value),
            ("GetUserNameA", get_user_name),
            ("RegOpenKeyA", open_key),
            ("RegCreateKeyA", create_key),
            ("RegSetValueA", set_key_value),
            ("RegQueryValueA", query_key_value),
            ("RegEnumKeyA", enum_key),
            ("RegEnumKeyExA", enum_key_ex),
            ("RegDeleteKeyA", delete_key),
            ("GetFileSecurityA", get_file_security),
            ("SetFileSecurityA", set_file_security),
        ],
    );
}
