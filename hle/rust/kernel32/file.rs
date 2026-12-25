// SPDX-License-Identifier: MIT
//! Files, directories and searches, on a virtual file system.
//!
//! Guest paths are made absolute against the current directory (the guest installation
//! directory) and must lie under the guest installation directory. Underneath it, files are
//! looked up without regard to case in the user directory (what the game wrote) first and then
//! in the game directory (read only). Writing a file that exists only in the game directory
//! copies it to the user directory first.

use super::*;
use crate::api::*;
use rc_runtime::hostfs;
use std::ffi::{c_char, CStr};
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};

const GENERIC_WRITE: u32 = 0x4000_0000;
const CREATE_NEW: u32 = 1;
const CREATE_ALWAYS: u32 = 2;
const OPEN_EXISTING: u32 = 3;
const OPEN_ALWAYS: u32 = 4;
const TRUNCATE_EXISTING: u32 = 5;
const ATTRIBUTE_DIRECTORY: u32 = 0x10;
const ATTRIBUTE_ARCHIVE: u32 = 0x20;
const FILE_MAP_WRITE: u32 = 2;
const MAX_PATH: usize = 1024;
const HANDLES: usize = 256;
const HANDLE_BASE: u32 = 0x1000;
const VIEWS: usize = 64;

// ---- paths ----

/// The current directory: the installation directory until the program changes it.
static CWD: Mutex<Vec<u8>> = Mutex::new(Vec::new());

fn current_dir() -> Vec<u8> {
    let cwd = lock(&CWD);
    if cwd.is_empty() {
        guest_dir().unwrap_or_default().to_vec()
    } else {
        cwd.clone()
    }
}

/// The components of an absolute guest path, "." and ".." resolved.
fn split(path: &[u8]) -> Vec<&[u8]> {
    let mut parts: Vec<&[u8]> = Vec::new();
    for p in path
        .split(|&b| b == b'\\' || b == b'/')
        .filter(|p| !p.is_empty())
    {
        match p {
            b"." => {}
            b".." => {
                if parts.len() > 1 {
                    parts.pop();
                }
            }
            p => parts.push(p),
        }
    }
    parts
}

/// A guest path made absolute, `\`-separated (`C:\` for a drive's root).
fn absolute(input: &[u8]) -> Vec<u8> {
    let base = current_dir();
    let whole = if input.get(1) == Some(&b':') {
        input.to_vec()
    } else if matches!(input.first(), Some(b'\\' | b'/')) {
        [&base[..base.len().min(1)], b":", input].concat()
    } else {
        [&base, &b"\\"[..], input].concat()
    };
    let parts = split(&whole);
    let mut out = parts.join(&b'\\');
    if parts.len() == 1 {
        out.push(b'\\');
    }
    out
}

/// The path below the guest installation directory, `/`-separated; `None` if the guest path
/// lies elsewhere.
pub(crate) fn guest_rel(input: &[u8]) -> Option<Vec<u8>> {
    let abs = absolute(input);
    let parts = split(&abs);
    let root = split(guest_dir()?);
    let inside = parts.len() >= root.len()
        && root
            .iter()
            .zip(&parts)
            .all(|(r, p)| r.eq_ignore_ascii_case(p));
    inside.then(|| parts[root.len()..].join(&b'/'))
}

fn resolve(dir: Option<&[u8]>, rel: &[u8], create: bool) -> Option<PathBuf> {
    hostfs::resolve(dir?, rel, create).map(|p| hostfs::path(&p))
}

/// Where the user directory has (or would have) `rel`.
pub fn user_path(rel: &[u8], create: bool) -> Option<PathBuf> {
    resolve(user_dir(), rel, create)
}

/// Where an existing file is (the user directory first), whether it is a directory, its size.
pub(crate) fn find_existing(rel: &[u8]) -> Option<(PathBuf, bool, u64)> {
    [user_dir(), game_dir()].into_iter().find_map(|d| {
        let p = resolve(d, rel, false)?;
        let (is_dir, size) = hostfs::stat(&p)?;
        Some((p, is_dir, size))
    })
}

/// The host file behind a guest path.
pub fn guest_file(path: &[u8]) -> Option<(PathBuf, bool, u64)> {
    find_existing(&guest_rel(path)?)
}

/// `SetCurrentDirectoryA`'s work: an existing directory inside the installation directory.
pub fn set_current_dir(path: &[u8]) -> bool {
    let mut abs = absolute(path);
    if !guest_file(&abs).is_some_and(|(_, is_dir, _)| is_dir) {
        return false;
    }
    if abs.len() > 3 && abs.ends_with(b"\\") {
        abs.pop();
    }
    *lock(&CWD) = abs;
    true
}

// ---- handles ----

struct Entry {
    name: Vec<u8>,
    is_dir: bool,
    size: u64,
}

struct Open {
    file: BufReader<File>,
}

impl Open {
    fn new(f: File) -> Open {
        Open {
            file: BufReader::with_capacity(8192, f),
        }
    }

    fn position(&mut self) -> u64 {
        self.file.stream_position().unwrap_or(0)
    }

    fn len(&self) -> u64 {
        self.file.get_ref().metadata().map_or(0, |m| m.len())
    }

    /// In a browser the page first fetches what the read needs from its storage.
    fn prefetch(&mut self, _n: usize) {
        #[cfg(target_os = "emscripten")]
        {
            use std::os::fd::AsRawFd;
            extern "C" {
                fn rc_web_prefetch(fd: i32, pos: u32, len: u32);
            }
            let pos = self.position() as u32;
            // SAFETY: the file's own descriptor.
            unsafe {
                rc_web_prefetch(self.file.get_ref().as_raw_fd(), pos, (_n + 8192) as u32);
            }
        }
    }

    /// Read until `into` is full or the file ends, as `fread` does.
    fn read(&mut self, into: &mut [u8]) -> usize {
        self.prefetch(into.len());
        let mut n = 0;
        while n < into.len() {
            match self.file.read(&mut into[n..]) {
                Ok(0) | Err(_) => break,
                Ok(k) => n += k,
            }
        }
        n
    }

    fn write(&mut self, data: &[u8]) -> bool {
        // The buffer holds what was read ahead: give it up before writing.
        if !self.file.buffer().is_empty() {
            let pos = self.position();
            if self.file.seek(SeekFrom::Start(pos)).is_err() {
                return false;
            }
        }
        self.file.consume(0);
        self.file.get_mut().write_all(data).is_ok()
    }

    fn seek(&mut self, to: SeekFrom) -> Option<u64> {
        match to {
            SeekFrom::Current(0) => Some(self.position()),
            SeekFrom::Current(d) => {
                let target = self.position().checked_add_signed(d)?;
                self.file.seek_relative(d).ok()?;
                Some(target)
            }
            to => self.file.seek(to).ok(),
        }
    }

    /// Read at `offset`, the position unchanged.
    fn read_at(&mut self, offset: u64, into: &mut [u8]) -> usize {
        let at = self.position();
        let n = if self.seek(SeekFrom::Start(offset)).is_some() {
            self.read(into)
        } else {
            0
        };
        self.seek(SeekFrom::Start(at));
        n
    }
}

enum Handle {
    Std(usize),
    File(Open),
    Find {
        list: Vec<Entry>,
        next: usize,
    },
    /// The file handle it maps.
    Mapping(u32),
}

struct View {
    addr: u32,
    size: u32,
    offset: u32,
    file: u32,
    write: bool,
}

struct Table {
    /// Index 0 stays empty.
    handles: Vec<Option<Handle>>,
    std: [u32; 3],
    views: Vec<View>,
    temp_counter: u32,
}

static TABLE: Mutex<Table> = Mutex::new(Table {
    handles: Vec::new(),
    std: [0; 3],
    views: Vec::new(),
    temp_counter: 0x1000,
});

fn table() -> MutexGuard<'static, Table> {
    lock(&TABLE)
}

fn index(h: u32) -> usize {
    match h.checked_sub(HANDLE_BASE) {
        Some(off) if off % 4 == 0 => (off / 4) as usize,
        _ => 0,
    }
}

impl Table {
    fn new_handle(&mut self, v: Handle) -> u32 {
        if self.handles.is_empty() {
            self.handles.push(None);
        }
        let i = match self.handles.iter().skip(1).position(Option::is_none) {
            Some(i) => i + 1,
            None if self.handles.len() < HANDLES => {
                self.handles.push(None);
                self.handles.len() - 1
            }
            None => fatal("out of file handles"),
        };
        self.handles[i] = Some(v);
        HANDLE_BASE + 4 * i as u32
    }

    fn get(&mut self, h: u32) -> Option<&mut Handle> {
        self.handles.get_mut(index(h))?.as_mut()
    }

    fn file(&mut self, h: u32) -> Option<&mut Open> {
        match self.get(h) {
            Some(Handle::File(f)) => Some(f),
            _ => None,
        }
    }

    fn close(&mut self, h: u32) {
        if let Some(slot) = self.handles.get_mut(index(h)) {
            *slot = None;
        }
    }
}

/// The user directory lives in the browser's storage: save it soon.
pub fn saved() {
    #[cfg(target_os = "emscripten")]
    {
        extern "C" {
            fn rc_web_saved();
        }
        // SAFETY: the player's function, without requirements.
        unsafe { rc_web_saved() };
    }
}

/// A whole game or user file.
pub fn read_file(path: &std::path::Path) -> Option<Vec<u8>> {
    let mut f = Open::new(File::open(path).ok()?);
    let mut data = vec![0; usize::try_from(f.len()).ok()?];
    let n = f.read(&mut data);
    (n == data.len()).then_some(data)
}

fn copy_file(from: &std::path::Path, to: &std::path::Path) -> bool {
    let ok = read_file(from).is_some_and(|d| std::fs::write(to, d).is_ok());
    saved();
    ok
}

/// The first bytes of a guest file, by guest path or (without one) by an open file handle.
pub fn read_head(path: Option<&[u8]>, h: u32, into: &mut [u8]) -> Option<usize> {
    match path {
        Some(p) => {
            let (host, ..) = guest_file(p)?;
            Some(Open::new(File::open(host).ok()?).read(into))
        }
        None => Some(table().file(h)?.read_at(0, into)),
    }
}

// ---- searches ----

fn wild(p: &[u8], s: &[u8]) -> bool {
    match p.first() {
        None => s.is_empty(),
        Some(b'*') => {
            let rest = &p[p.iter().position(|&b| b != b'*').unwrap_or(p.len())..];
            // "*.*" also matches names without a dot.
            rest.is_empty() || rest == b".*" || (0..=s.len()).any(|i| wild(rest, &s[i..]))
        }
        Some(&c) => s
            .first()
            .is_some_and(|d| (c == b'?' || c.eq_ignore_ascii_case(d)) && wild(&p[1..], &s[1..])),
    }
}

fn collect(list: &mut Vec<Entry>, pattern: &[u8], dir: Option<PathBuf>) {
    let Some(entries) = dir.and_then(|d| hostfs::list(&d)) else {
        return;
    };
    for (name, is_dir, size) in entries {
        let name = name.into_encoded_bytes();
        // The user directory's copy came first.
        if wild(pattern, &name) && !list.iter().any(|e| e.name.eq_ignore_ascii_case(&name)) {
            list.push(Entry { name, is_dir, size });
        }
    }
}

fn fill_find_data(p: u32, e: &Entry) {
    bytes(p, 320).fill(0);
    st32(
        p,
        if e.is_dir {
            ATTRIBUTE_DIRECTORY
        } else {
            ATTRIBUTE_ARCHIVE
        },
    );
    // A fixed time keeps runs reproducible: 2002-07-19 00:00 UTC.
    for t in [4, 12, 20] {
        st32(p + t, 0x5a6b_8000);
        st32(p + t + 4, 0x01c2_2ee1);
    }
    st32(p + 28, (e.size >> 32) as u32);
    st32(p + 32, e.size as u32);
    put_str(p + 44, 260, &e.name);
}

fn upper_drive(path: u32) -> u8 {
    cstr(path)
        .and_then(|p| p.first().copied())
        .unwrap_or_else(|| guest_dir().and_then(|d| d.first().copied()).unwrap_or(b'C'))
        .to_ascii_uppercase()
}

fn game_drive() -> u8 {
    guest_dir().and_then(|d| d.first().copied()).unwrap_or(b'C')
}

fn fail(error: u32, result: u32) -> u32 {
    set_last_error(error);
    result
}

fn create_file(name: u32, access: u32, disposition: u32) -> u32 {
    let name = cstr(name).unwrap_or_default();
    let shown = String::from_utf8_lossy(name);
    let Some(rel) = guest_rel(name) else {
        return fail(ERROR_PATH_NOT_FOUND, INVALID_HANDLE);
    };
    let found = find_existing(&rel);
    let exists = found.is_some();
    if found.as_ref().is_some_and(|f| f.1) {
        return fail(ERROR_ACCESS_DENIED, INVALID_HANDLE);
    }
    if !exists && (disposition == OPEN_EXISTING || disposition == TRUNCATE_EXISTING) {
        if trace(c"files") {
            eprintln!("[file] open \"{shown}\": not found");
        }
        return fail(ERROR_FILE_NOT_FOUND, INVALID_HANDLE);
    }
    if exists && disposition == CREATE_NEW {
        return fail(ERROR_FILE_EXISTS, INVALID_HANDLE);
    }
    let mut host = found.map(|f| f.0).unwrap_or_default();
    let mut options = OpenOptions::new();
    options.read(true);
    if access & GENERIC_WRITE != 0 {
        let Some(target) = user_path(&rel, true) else {
            return fail(ERROR_PATH_NOT_FOUND, INVALID_HANDLE);
        };
        let truncate = disposition == CREATE_ALWAYS || disposition == TRUNCATE_EXISTING || !exists;
        if exists && !truncate && host != target && !copy_file(&host, &target) {
            return fail(ERROR_ACCESS_DENIED, INVALID_HANDLE);
        }
        host = target;
        options.write(true).create(truncate).truncate(truncate);
    }
    let file = options.open(&host);
    if trace(c"files") {
        let result = match &file {
            Ok(_) => host.display().to_string(),
            Err(_) => "failed".to_string(),
        };
        let mode = if access & GENERIC_WRITE != 0 {
            "write"
        } else {
            "read"
        };
        eprintln!("[file] open \"{shown}\" ({mode}) -> {result}");
    }
    let Ok(file) = file else {
        return fail(ERROR_ACCESS_DENIED, INVALID_HANDLE);
    };
    let h = table().new_handle(Handle::File(Open::new(file)));
    let existed = exists && (disposition == OPEN_ALWAYS || disposition == CREATE_ALWAYS);
    set_last_error(if existed {
        ERROR_ALREADY_EXISTS
    } else {
        ERROR_SUCCESS
    });
    h
}

stdcall! {
    fn get_std_handle(c, which) {
        let i = 0xffff_fff6u32.wrapping_sub(which) as usize; // -10, -11, -12
        if i > 2 {
            return INVALID_HANDLE;
        }
        let mut t = table();
        if t.std[i] == 0 {
            t.std[i] = t.new_handle(Handle::Std(i));
        }
        t.std[i]
    }
    fn set_std_handle(c, _which, _h) { 1 }
    fn set_handle_count(c, n) { n }
    fn get_file_type(c, h) {
        match table().get(h) {
            Some(Handle::Std(_)) => 2, // FILE_TYPE_CHAR
            Some(Handle::File(_)) => 1,
            _ => 0,
        }
    }
    fn create_file_a(c, name, access, _share, _security, disposition, _flags, _template) {
        create_file(name, access, disposition)
    }
    fn read_file_a(c, h, buffer, n, done, _overlapped) {
        let mut t = table();
        let std = matches!(t.get(h), Some(Handle::Std(_)));
        let Some(f) = t.file(h) else {
            if done != 0 {
                st32(done, 0);
            }
            return fail(ERROR_INVALID_HANDLE, std.into());
        };
        let read = f.read(bytes(buffer, n as usize));
        if done != 0 {
            st32(done, read as u32);
        }
        1
    }
    fn write_file(c, h, buffer, n, done, _overlapped) {
        let data = bytes(buffer, n as usize);
        let ok = match table().get(h) {
            Some(Handle::File(f)) => {
                let ok = f.write(data);
                saved();
                ok
            }
            Some(Handle::Std(2)) => std::io::stderr().write_all(data).is_ok(),
            Some(Handle::Std(_)) => std::io::stdout().write_all(data).is_ok(),
            _ => return fail(ERROR_INVALID_HANDLE, 0),
        };
        if done != 0 {
            st32(done, if ok { n } else { 0 });
        }
        ok.into()
    }
    fn set_file_pointer(c, h, distance, high, method) {
        let mut t = table();
        let Some(f) = t.file(h).filter(|_| method <= 2) else {
            return fail(ERROR_INVALID_HANDLE, u32::MAX);
        };
        if high != 0 {
            st32(high, 0);
        }
        let d = i64::from(distance as i32);
        let to = match method {
            0 => u64::try_from(d).ok().and_then(|to| {
                let at = f.position();
                f.seek(SeekFrom::Current(to as i64 - at as i64))
            }),
            1 => f.seek(SeekFrom::Current(d)),
            _ => f.seek(SeekFrom::End(d)),
        };
        match to {
            Some(p) => p as u32,
            None => fail(131 /* ERROR_NEGATIVE_SEEK */, u32::MAX),
        }
    }
    fn set_end_of_file(c, h) {
        let mut t = table();
        let Some(f) = t.file(h) else {
            return 0;
        };
        let pos = f.position();
        let ok = f.file.get_ref().set_len(pos).is_ok() && f.seek(SeekFrom::Start(pos)).is_some();
        saved();
        ok.into()
    }
    fn flush_file_buffers(c, h) {
        table().file(h).is_none_or(|f| f.file.get_mut().flush().is_ok()).into()
    }
    // Events and other pseudo handles close too.
    fn close_handle(c, h) {
        let mut t = table();
        match t.get(h) {
            Some(Handle::File(_)) => {
                t.close(h);
                saved();
            }
            Some(Handle::Mapping(_)) => t.close(h),
            _ => {}
        }
        1
    }
    fn get_file_attributes(c, name) {
        match guest_file(cstr(name).unwrap_or_default()) {
            Some((_, true, _)) => ATTRIBUTE_DIRECTORY,
            Some(_) => ATTRIBUTE_ARCHIVE,
            None => fail(ERROR_FILE_NOT_FOUND, u32::MAX),
        }
    }
    fn find_first_file(c, pattern, data) {
        let Some(rel) = guest_rel(cstr(pattern).unwrap_or_default()) else {
            return fail(ERROR_PATH_NOT_FOUND, INVALID_HANDLE);
        };
        let (dir, pattern) = match rel.iter().rposition(|&b| b == b'/') {
            Some(i) => (&rel[..i], &rel[i + 1..]),
            None => (&rel[..0], &rel[..]),
        };
        let mut list = Vec::new();
        for root in [user_dir(), game_dir()] {
            collect(&mut list, pattern, resolve(root, dir, false));
        }
        if list.is_empty() {
            return fail(ERROR_FILE_NOT_FOUND, INVALID_HANDLE);
        }
        // Host directory order is arbitrary; sorted is reproducible.
        list.sort_by(|a, b| a.name.cmp(&b.name));
        fill_find_data(data, &list[0]);
        table().new_handle(Handle::Find { list, next: 1 })
    }
    fn find_next_file(c, h, data) {
        if let Some(Handle::Find { list, next }) = table().get(h) {
            if let Some(e) = list.get(*next) {
                fill_find_data(data, e);
                *next += 1;
                return 1;
            }
        }
        fail(ERROR_NO_MORE_FILES, 0)
    }
    fn find_close(c, h) {
        let mut t = table();
        let found = matches!(t.get(h), Some(Handle::Find { .. }));
        if found {
            t.close(h);
        }
        found.into()
    }
    fn copy_file_a(c, from, to, fail_if_exists) {
        let source = guest_file(cstr(from).unwrap_or_default());
        let target = guest_rel(cstr(to).unwrap_or_default());
        let (Some((source, ..)), Some(target)) = (source, target) else {
            return fail(ERROR_FILE_NOT_FOUND, 0);
        };
        if fail_if_exists != 0 && find_existing(&target).is_some() {
            return fail(ERROR_FILE_EXISTS, 0);
        }
        if !user_path(&target, true).is_some_and(|t| copy_file(&source, &t)) {
            return fail(ERROR_ACCESS_DENIED, 0);
        }
        1
    }
    // DRIVE_FIXED, DRIVE_NO_ROOT_DIR
    fn get_drive_type(c, root) {
        if upper_drive(root) == game_drive() { 3 } else { 1 }
    }
    // The installation's drive, a hard disk with NTFS.
    fn get_volume_information(c, root, name, name_size, serial, max_component, flags, fs, fs_size) {
        if upper_drive(root) != game_drive() {
            return fail(21 /* ERROR_NOT_READY */, 0);
        }
        if name != 0 && name_size != 0 {
            put_str(name, name_size, b"SYSTEM");
        }
        for (p, v) in [(serial, 0x1c0d_e001), (max_component, 255), (flags, 7)] {
            if p != 0 {
                st32(p, v);
            }
        }
        if fs != 0 && fs_size != 0 {
            put_str(fs, fs_size, b"NTFS");
        }
        1
    }
    // 2 GiB free of 4, the most the old API reports.
    fn get_disk_free_space(c, _root, sectors, sector_bytes, free, total) {
        for (p, v) in [(sectors, 8), (sector_bytes, 512), (free, 0x80000), (total, 0x100000)] {
            if p != 0 {
                st32(p, v);
            }
        }
        1
    }
    fn get_file_information_by_handle(c, h, info) {
        let mut t = table();
        let Some(f) = t.file(h) else {
            return fail(ERROR_INVALID_HANDLE, 0);
        };
        let size = f.len();
        bytes(info, 52).fill(0);
        st32(info, 0x80); // FILE_ATTRIBUTE_NORMAL
        st32(info + 28, 0x1c0d_e001);
        st32(info + 36, size as u32);
        st32(info + 40, 1);
        st32(info + 48, h);
        1
    }
    // No pipes: the CRT asks this of standard handles that are not consoles.
    fn peek_named_pipe(c, _h, _buffer, _size, _read, _available, _left) {
        fail(ERROR_INVALID_HANDLE, 0)
    }
    fn get_current_directory(c, n, buffer) {
        let dir = current_dir();
        if (n as usize) < dir.len() + 1 {
            return dir.len() as u32 + 1;
        }
        put_str(buffer, n, &dir)
    }
    fn get_full_path_name(c, name, n, buffer, part) {
        let out = absolute(cstr(name).unwrap_or_default());
        if (n as usize) < out.len() + 1 {
            return out.len() as u32 + 1;
        }
        put_str(buffer, n, &out);
        if part != 0 {
            let file = out
                .iter()
                .rposition(|&b| b == b'\\')
                .filter(|&i| i + 1 < out.len());
            st32(part, file.map_or(0, |i| buffer + i as u32 + 1));
        }
        out.len() as u32
    }
    fn get_file_size(c, h, high) {
        let mut t = table();
        let Some(f) = t.file(h) else {
            return fail(ERROR_INVALID_HANDLE, u32::MAX);
        };
        if high != 0 {
            st32(high, 0);
        }
        f.len() as u32
    }
    // Only what the game wrote can be deleted (the user directory's copy).
    fn delete_file(c, name) {
        let host = guest_rel(cstr(name).unwrap_or_default())
            .and_then(|rel| user_path(&rel, false))
            .filter(|p| hostfs::stat(p).is_some_and(|s| !s.0));
        let Some(host) = host else {
            return fail(ERROR_FILE_NOT_FOUND, 0);
        };
        if std::fs::remove_file(host).is_err() {
            return fail(ERROR_ACCESS_DENIED, 0);
        }
        saved();
        1
    }
    // Within the user directory a rename; a file of the installation is copied.
    fn move_file(c, from, to) {
        let from_rel = guest_rel(cstr(from).unwrap_or_default());
        let to_rel = guest_rel(cstr(to).unwrap_or_default());
        let (Some(from_rel), Some(to_rel)) = (from_rel, to_rel) else {
            return fail(ERROR_FILE_NOT_FOUND, 0);
        };
        let Some((source, false, _)) = find_existing(&from_rel) else {
            return fail(ERROR_FILE_NOT_FOUND, 0);
        };
        if user_path(&to_rel, false).is_some_and(|p| hostfs::stat(&p).is_some()) {
            return fail(ERROR_FILE_EXISTS, 0);
        }
        let Some(target) = user_path(&to_rel, true) else {
            return fail(ERROR_PATH_NOT_FOUND, 0);
        };
        let mine = user_path(&from_rel, false).is_some_and(|p| p == source);
        let ok = if mine {
            std::fs::rename(&source, &target).is_ok()
        } else {
            copy_file(&source, &target)
        };
        if !ok {
            return fail(ERROR_ACCESS_DENIED, 0);
        }
        saved();
        1
    }
    // dir\PREFxxxx.TMP; with unique 0 a new name, created empty.
    fn get_temp_file_name(c, dir, prefix, unique, out) {
        let dir = cstr(dir).unwrap_or_default();
        let prefix = cstr(prefix).unwrap_or_default();
        let prefix = &prefix[..prefix.len().min(3)];
        let separator: &[u8] = if dir.is_empty() || dir.ends_with(b"\\") { b"" } else { b"\\" };
        let mut name = Vec::new();
        for _ in 0..0x10000 {
            let n = if unique != 0 {
                unique & 0xffff
            } else {
                let mut t = table();
                t.temp_counter = t.temp_counter.wrapping_add(1);
                t.temp_counter.wrapping_sub(1) & 0xffff
            };
            name = [dir, separator, prefix, format!("{n:04X}.TMP").as_bytes()].concat();
            if unique != 0 {
                break;
            }
            let Some(rel) = guest_rel(&name) else {
                break;
            };
            if find_existing(&rel).is_some() {
                continue;
            }
            if let Some(host) = user_path(&rel, true) {
                let _ = File::create(host);
            }
            break;
        }
        put_str(out, 260, &name);
        if unique != 0 { unique } else { 1 }
    }
    fn create_directory(c, name, _security) {
        let Some(rel) = guest_rel(cstr(name).unwrap_or_default()) else {
            return fail(ERROR_PATH_NOT_FOUND, 0);
        };
        if find_existing(&rel).is_some() {
            return fail(ERROR_ALREADY_EXISTS, 0);
        }
        if !user_path(&rel, true).is_some_and(|p| std::fs::create_dir(p).is_ok()) {
            return fail(ERROR_PATH_NOT_FOUND, 0);
        }
        saved();
        1
    }
    // File mappings: a view is a copy of the file in guest memory, written back when it is
    // unmapped if it may be written.
    fn create_file_mapping(c, file, _security, _protect, _high, _low, _name) {
        let mut t = table();
        if t.file(file).is_none() {
            return fail(ERROR_INVALID_HANDLE, 0);
        }
        set_last_error(ERROR_SUCCESS);
        t.new_handle(Handle::Mapping(file))
    }
    fn map_view_of_file(c, mapping, access, _offset_high, offset, n) {
        let mut t = table();
        let Some(&mut Handle::Mapping(file)) = t.get(mapping) else {
            return fail(ERROR_INVALID_HANDLE, 0);
        };
        let room = t.views.len() < VIEWS;
        let Some(f) = t.file(file) else {
            return fail(ERROR_INVALID_HANDLE, 0);
        };
        let n = if n != 0 { n } else { f.len().saturating_sub(offset.into()) as u32 };
        let addr = if room && n != 0 { vm::heap_alloc(0, n, true) } else { 0 };
        if addr == 0 {
            return fail(ERROR_NOT_ENOUGH_MEMORY, 0);
        }
        f.read_at(offset.into(), bytes(addr, n as usize));
        t.views.push(View { addr, size: n, offset, file, write: access & FILE_MAP_WRITE != 0 });
        addr
    }
    fn unmap_view_of_file(c, addr) {
        let mut t = table();
        let Some(i) = t.views.iter().position(|v| v.addr == addr) else {
            return 0;
        };
        let v = t.views.swap_remove(i);
        if let Some(f) = t.file(v.file).filter(|_| v.write) {
            let at = f.position();
            f.seek(SeekFrom::Start(v.offset.into()));
            f.write(bytes(addr, v.size as usize));
            f.seek(SeekFrom::Start(at));
            saved();
        }
        vm::heap_free(addr);
        1
    }
}

pub fn register_all() {
    register(
        "KERNEL32.dll",
        &[
            ("GetFileSize", get_file_size),
            ("DeleteFileA", delete_file),
            ("CreateDirectoryA", create_directory),
            ("CreateFileMappingA", create_file_mapping),
            ("MapViewOfFile", map_view_of_file),
            ("UnmapViewOfFile", unmap_view_of_file),
            ("GetStdHandle", get_std_handle),
            ("SetStdHandle", set_std_handle),
            ("SetHandleCount", set_handle_count),
            ("GetFileType", get_file_type),
            ("CreateFileA", create_file_a),
            ("ReadFile", read_file_a),
            ("WriteFile", write_file),
            ("SetFilePointer", set_file_pointer),
            ("SetEndOfFile", set_end_of_file),
            ("FlushFileBuffers", flush_file_buffers),
            ("CloseHandle", close_handle),
            ("GetFileAttributesA", get_file_attributes),
            ("FindFirstFileA", find_first_file),
            ("FindNextFileA", find_next_file),
            ("FindClose", find_close),
            ("CopyFileA", copy_file_a),
            ("GetDriveTypeA", get_drive_type),
            ("GetVolumeInformationA", get_volume_information),
            ("MoveFileA", move_file),
            ("GetTempFileNameA", get_temp_file_name),
            ("GetDiskFreeSpaceA", get_disk_free_space),
            ("GetFileInformationByHandle", get_file_information_by_handle),
            ("PeekNamedPipe", peek_named_pipe),
            ("GetCurrentDirectoryA", get_current_directory),
            ("GetFullPathNameA", get_full_path_name),
        ],
    );
}

// ---- for the modules still in C (k32.h) ----

unsafe fn put_c(out: *mut c_char, cap: usize, s: &[u8]) -> bool {
    if s.len() >= cap {
        return false;
    }
    std::ptr::copy_nonoverlapping(s.as_ptr().cast(), out, s.len());
    *out.add(s.len()) = 0;
    true
}

/// # Safety
/// `input` is null or a string, `rel` has room for `cap` bytes.
#[no_mangle]
pub unsafe extern "C" fn rc_k32_guest_rel(
    input: *const c_char,
    rel: *mut c_char,
    cap: usize,
) -> bool {
    !input.is_null()
        && guest_rel(CStr::from_ptr(input).to_bytes()).is_some_and(|r| put_c(rel, cap, &r))
}

/// # Safety
/// `rel` is a string, `host` has room for 1024 bytes, the others are null or valid.
#[no_mangle]
pub unsafe extern "C" fn rc_k32_find_existing(
    rel: *const c_char,
    host: *mut c_char,
    is_dir: *mut bool,
    size: *mut u64,
) -> bool {
    let Some((path, dir, n)) = find_existing(CStr::from_ptr(rel).to_bytes()) else {
        return false;
    };
    if !is_dir.is_null() {
        *is_dir = dir;
    }
    if !size.is_null() {
        *size = n;
    }
    put_c(host, MAX_PATH, &path.into_os_string().into_encoded_bytes())
}

/// # Safety
/// `path` is null or a string, `buf` has room for `n` bytes.
#[no_mangle]
pub unsafe extern "C" fn rc_vfs_read_head(
    path: *const c_char,
    h: u32,
    buf: *mut u8,
    n: u32,
) -> std::ffi::c_long {
    let path = (!path.is_null()).then(|| CStr::from_ptr(path).to_bytes());
    read_head(path, h, std::slice::from_raw_parts_mut(buf, n as usize))
        .map_or(-1, |r| r as std::ffi::c_long)
}
