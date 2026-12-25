// SPDX-License-Identifier: MIT
//! The C interface of the ported modules (`runtime/include/rc/`), for the C code still there.
//! It goes away with that code.
//!
//! Pointers come from C callers that pass what the headers ask for: that is the safety
//! contract of every function here.
#![allow(clippy::missing_safety_doc)]

use crate::cpu::Cpu;
use crate::resource::{find_resource, Key};
use crate::{clock, mem, vm, x87};
use std::ffi::{c_char, CStr};

#[no_mangle]
pub unsafe extern "C" fn rc_sha256_hex(data: *const u8, n: usize, out: *mut c_char) {
    let data = if n == 0 {
        &[]
    } else {
        std::slice::from_raw_parts(data, n)
    };
    let hex = crate::sha256_hex(data);
    std::ptr::copy_nonoverlapping(hex.as_ptr().cast(), out, 64);
    *out.add(64) = 0;
}

#[no_mangle]
pub extern "C" fn rc_ticks_ms() -> u64 {
    clock::ticks_ms()
}

#[no_mangle]
pub extern "C" fn rc_ticks_peek_ms() -> u64 {
    clock::peek_ms()
}

#[no_mangle]
pub extern "C" fn rc_sleep_ms(ms: u32) {
    clock::sleep_ms(ms);
}

#[no_mangle]
pub extern "C" fn rc_clock_virtual() -> bool {
    clock::is_virtual()
}

#[no_mangle]
pub extern "C" fn rc_mem_reserve(size: u64) -> bool {
    mem::reserve(size)
}

#[no_mangle]
pub extern "C" fn rc_mem_commit(addr: u32, len: u32) -> bool {
    mem::commit(addr, len)
}

#[no_mangle]
pub extern "C" fn rc_mem_release() {
    mem::release();
}

#[no_mangle]
pub extern "C" fn rc_vm_alloc(addr: u32, size: u32, commit: bool) -> u32 {
    vm::alloc(addr, size, commit)
}

#[no_mangle]
pub extern "C" fn rc_vm_commit(addr: u32, size: u32) -> bool {
    vm::commit(addr, size)
}

#[no_mangle]
pub extern "C" fn rc_vm_decommit(addr: u32, size: u32) -> bool {
    vm::decommit(addr, size);
    true
}

#[no_mangle]
pub extern "C" fn rc_vm_release(addr: u32) -> bool {
    vm::release(addr)
}

#[no_mangle]
pub extern "C" fn rc_vm_committed(addr: u32, size: u32) -> bool {
    vm::committed(addr, size)
}

#[no_mangle]
pub unsafe extern "C" fn rc_vm_region(addr: u32, base: *mut u32, size: *mut u32) -> bool {
    let Some((b, s)) = vm::region(addr) else {
        return false;
    };
    *base = b;
    *size = s;
    true
}

#[no_mangle]
pub extern "C" fn rc_heap_alloc(size: u32, zero: bool) -> u32 {
    vm::heap_alloc(0, size, zero)
}

#[no_mangle]
pub extern "C" fn rc_heap_alloc_in(heap: u32, size: u32, zero: bool) -> u32 {
    vm::heap_alloc(heap, size, zero)
}

#[no_mangle]
pub extern "C" fn rc_heap_free(p: u32) {
    vm::heap_free(p);
}

#[no_mangle]
pub extern "C" fn rc_heap_size(p: u32) -> u32 {
    vm::heap_size(p).unwrap_or(u32::MAX)
}

#[no_mangle]
pub extern "C" fn rc_heap_realloc(p: u32, size: u32, zero: bool, in_place: bool) -> u32 {
    vm::heap_realloc(p, size, zero, in_place)
}

#[no_mangle]
pub extern "C" fn rc_heap_owns(p: u32) -> bool {
    vm::heap_owns(p)
}

unsafe fn lookup(module: u32, kind: u32, key: Key, data: *mut u32, size: *mut u32) -> bool {
    let base = crate::process::rc_proc
        .image_base
        .load(std::sync::atomic::Ordering::Relaxed);
    if module != base || base == 0 {
        return false;
    }
    let Some((d, s)) = find_resource(base, kind, key) else {
        return false;
    };
    *data = d;
    *size = s;
    true
}

#[no_mangle]
pub unsafe extern "C" fn rc_resource(
    module: u32,
    kind: u32,
    id: u32,
    data: *mut u32,
    size: *mut u32,
) -> bool {
    let key = if id == u32::MAX {
        Key::First
    } else {
        Key::Id(id)
    };
    lookup(module, kind, key, data, size)
}

#[no_mangle]
pub unsafe extern "C" fn rc_resource_named(
    module: u32,
    kind: u32,
    name: *const c_char,
    data: *mut u32,
    size: *mut u32,
) -> bool {
    let name = CStr::from_ptr(name).to_bytes();
    lookup(module, kind, Key::Name(name), data, size)
}

#[no_mangle]
pub unsafe extern "C" fn rc_f80(m: *const u8, a: u32) -> f64 {
    x87::f80(std::slice::from_raw_parts(m.add(a as usize), 10))
}

#[no_mangle]
pub unsafe extern "C" fn rc_st_f80(m: *mut u8, a: u32, v: f64) {
    x87::st_f80(std::slice::from_raw_parts_mut(m.add(a as usize), 10), v);
}

#[no_mangle]
pub unsafe extern "C" fn rc_funary(c: *mut Cpu, op: i32) {
    (*c).funary(op);
}

#[no_mangle]
pub unsafe extern "C" fn rc_fbinary(c: *mut Cpu, op: i32) {
    (*c).fbinary(op);
}

#[no_mangle]
pub unsafe extern "C" fn rc_fconst(c: *mut Cpu, k: i32) {
    (*c).fconst(k as usize);
}

#[no_mangle]
pub unsafe extern "C" fn rc_finit(c: *mut Cpu) {
    (*c).finit();
}

#[no_mangle]
pub unsafe extern "C" fn rc_fstenv(c: *mut Cpu, m: *mut u8, a: u32) {
    (*c).fstenv(std::slice::from_raw_parts_mut(m.add(a as usize), 28));
}

#[no_mangle]
pub unsafe extern "C" fn rc_fldenv(c: *mut Cpu, m: *const u8, a: u32) {
    (*c).fldenv(std::slice::from_raw_parts(m.add(a as usize), 28));
}

#[no_mangle]
pub unsafe extern "C" fn rc_fsave(c: *mut Cpu, m: *mut u8, a: u32) {
    (*c).fsave(std::slice::from_raw_parts_mut(m.add(a as usize), 108));
}

#[no_mangle]
pub unsafe extern "C" fn rc_frstor(c: *mut Cpu, m: *const u8, a: u32) {
    (*c).frstor(std::slice::from_raw_parts(m.add(a as usize), 108));
}

// ---- dispatch, imports, native code, threads, files, faults, the process ----

use crate::dispatch::{self, CallHook, FnEntry, GuestFn};
use crate::{fault, hostfs, imports, native, process, thread};

#[no_mangle]
pub unsafe extern "C" fn rc_set_lifted(table: *const FnEntry, count: u32) {
    dispatch::clear_lifted();
    rc_add_lifted(table, count);
}

#[no_mangle]
pub unsafe extern "C" fn rc_add_lifted(table: *const FnEntry, count: u32) -> bool {
    let table = if table.is_null() {
        &[]
    } else {
        std::slice::from_raw_parts(table, count as usize)
    };
    dispatch::add_lifted(table)
}

#[no_mangle]
pub extern "C" fn rc_set_call_hook(hook: Option<CallHook>) {
    dispatch::set_call_hook(hook);
}

#[no_mangle]
pub extern "C" fn rc_hook(addr: u32, wrapper: GuestFn) -> Option<GuestFn> {
    dispatch::hook(addr, wrapper)
}

#[no_mangle]
pub extern "C" fn rc_on_point(addr: u32, f: GuestFn) {
    dispatch::on_point(addr, f);
}

#[no_mangle]
pub unsafe extern "C" fn rc_point(c: *mut Cpu, addr: u32) {
    dispatch::point(c, addr);
}

#[no_mangle]
pub extern "C" fn rc_lookup(addr: u32) -> Option<GuestFn> {
    dispatch::lookup(addr)
}

#[no_mangle]
pub extern "C" fn rc_lookup_lifted(addr: u32) -> Option<GuestFn> {
    dispatch::lookup_lifted(addr)
}

#[no_mangle]
pub unsafe extern "C" fn rc_dispatch(c: *mut Cpu, target: u32) {
    dispatch::dispatch(c, target);
}

#[no_mangle]
pub unsafe extern "C" fn rc_trap(c: *mut Cpu, addr: u32, why: *const c_char) {
    dispatch::trap(&mut *c, addr, &CStr::from_ptr(why).to_string_lossy());
}

#[no_mangle]
pub unsafe extern "C" fn rc_cpuid(a: *mut u32, b: *mut u32, c: *mut u32, d: *mut u32) {
    [*a, *b, *c, *d] = dispatch::cpuid(*a);
}

#[no_mangle]
pub unsafe extern "C" fn rc_rdtsc(a: *mut u32, d: *mut u32) {
    let t = dispatch::rdtsc();
    *a = t as u32;
    *d = (t >> 32) as u32;
}

/// The thread's last-error value (`rc/hle.h`).
#[no_mangle]
pub static rc_last_error: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// `rc_import_def` of `rc/hle.h`.
#[repr(C)]
pub struct ImportDef {
    dll: *const c_char,
    name: *const c_char,
    f: GuestFn,
}

unsafe fn text(p: *const c_char) -> String {
    CStr::from_ptr(p).to_string_lossy().into_owned()
}

#[no_mangle]
pub unsafe extern "C" fn rc_register_imports(defs: *const ImportDef, count: u32) {
    let defs = std::slice::from_raw_parts(defs, count as usize);
    imports::register(defs.iter().map(|d| (text(d.dll), text(d.name), d.f)));
}

#[no_mangle]
pub unsafe extern "C" fn rc_import_address(dll: *const c_char, name: *const c_char) -> u32 {
    imports::address(&text(dll), &text(name))
}

#[no_mangle]
pub unsafe extern "C" fn rc_import_implemented(dll: *const c_char, name: *const c_char) -> bool {
    imports::implemented(&text(dll), &text(name))
}

#[no_mangle]
pub extern "C" fn rc_is_import_address(addr: u32) -> bool {
    imports::is_address(addr)
}

#[no_mangle]
pub extern "C" fn rc_set_import_trace(on: bool) {
    imports::set_trace(on);
}

#[no_mangle]
pub unsafe extern "C" fn rc_put_str(dst: u32, cap: u32, s: *const c_char) -> u32 {
    if cap == 0 {
        return 0;
    }
    let s = CStr::from_ptr(s).to_bytes();
    let n = s.len().min(cap as usize - 1);
    let d = mem::slice(dst, n + 1);
    d[..n].copy_from_slice(&s[..n]);
    d[n] = 0;
    n as u32
}

#[no_mangle]
pub unsafe extern "C" fn rc_call_guest(c: *mut Cpu, f: u32, nargs: u32, args: *const u32) -> u32 {
    let args = if nargs == 0 {
        &[]
    } else {
        std::slice::from_raw_parts(args, nargs as usize)
    };
    imports::call_guest(c, f, args)
}

/// `rc_native_image` of `rc/native.h`.
#[repr(C)]
pub struct NativeImage {
    table: *const FnEntry,
    count: u32,
    modules: *const *const c_char,
    code: *const u8,
    code_size: usize,
}

unsafe fn put_error(err: *mut c_char, errn: usize, message: &str) {
    if errn != 0 {
        let n = message.len().min(errn - 1);
        std::ptr::copy_nonoverlapping(message.as_ptr().cast(), err, n);
        *err.add(n) = 0;
    }
}

fn module_pointers(modules: &[std::ffi::CString]) -> *const *const c_char {
    let mut p: Vec<*const c_char> = modules
        .iter()
        .map(|m| m.clone().into_raw().cast_const())
        .collect();
    p.push(std::ptr::null());
    p.leak().as_ptr()
}

#[no_mangle]
pub unsafe extern "C" fn rc_native_open(
    blob: *const u8,
    size: usize,
    img: *mut NativeImage,
    err: *mut c_char,
    errn: usize,
) -> bool {
    match native::open(std::slice::from_raw_parts(blob, size), 0) {
        Ok(i) => {
            img.write(NativeImage {
                table: i.table.as_ptr(),
                count: i.table.len() as u32,
                modules: module_pointers(&i.modules),
                code: i.code,
                code_size: i.code_size,
            });
            true
        }
        Err(e) => {
            put_error(err, errn, &e);
            false
        }
    }
}

#[no_mangle]
pub unsafe extern "C" fn rc_native_load(
    blob: *const u8,
    size: usize,
    err: *mut c_char,
    errn: usize,
) -> bool {
    native::load(std::slice::from_raw_parts(blob, size), 0)
        .map_err(|e| put_error(err, errn, &e))
        .is_ok()
}

#[no_mangle]
pub extern "C" fn rc_native_loaded() -> bool {
    native::loaded()
}

#[no_mangle]
pub extern "C" fn rc_native_target() -> *const c_char {
    match native::target() {
        Some("x86_64-sysv") => c"x86_64-sysv".as_ptr(),
        Some("x86_64-windows") => c"x86_64-windows".as_ptr(),
        Some("arm64-apple") => c"arm64-apple".as_ptr(),
        Some("arm64-linux") => c"arm64-linux".as_ptr(),
        Some("wasm32") => c"wasm32".as_ptr(),
        _ => std::ptr::null(),
    }
}

#[no_mangle]
pub unsafe extern "C" fn rc_native_bind(c: *mut Cpu) {
    native::bind(&mut *c);
}

#[cfg(target_os = "emscripten")]
mod wasm {
    use super::*;

    #[no_mangle]
    pub extern "C" fn rc_wasm_helpers() -> *const u32 {
        static SLOTS: std::sync::OnceLock<[u32; 8]> = std::sync::OnceLock::new();
        SLOTS.get_or_init(native::helper_slots).as_ptr()
    }

    #[no_mangle]
    pub unsafe extern "C" fn rc_wasm_register(
        tables: *const u8,
        size: u32,
        table_base: u32,
    ) -> i32 {
        let tables = std::slice::from_raw_parts(tables, size as usize);
        match native::load(tables, table_base) {
            Ok(()) => 1,
            Err(e) => {
                eprintln!("game code: {e}");
                0
            }
        }
    }

    extern "C" {
        fn emscripten_get_now() -> f64;
        fn rc_web_yield();
    }

    /// Give the browser its turn if 16 ms have passed since the last time.
    #[no_mangle]
    pub extern "C" fn rc_web_poll() {
        static LAST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        // SAFETY: the player's functions, without requirements.
        unsafe {
            let last = f64::from_bits(LAST.load(std::sync::atomic::Ordering::Relaxed));
            if emscripten_get_now() - last >= 16.0 {
                rc_web_yield();
                let now = emscripten_get_now();
                LAST.store(now.to_bits(), std::sync::atomic::Ordering::Relaxed);
            }
        }
    }
}

#[no_mangle]
pub extern "C" fn rc_thread_init_main(c: *mut Cpu, tib: u32) {
    thread::init_main(c, tib);
}

#[no_mangle]
pub unsafe extern "C" fn rc_thread_create(start: u32, param: u32, stack: u32, id: *mut u32) -> u32 {
    let Some((handle, tid)) = thread::create(start, param, stack) else {
        return 0;
    };
    if !id.is_null() {
        *id = tid;
    }
    handle
}

#[no_mangle]
pub extern "C" fn rc_thread_yield() {
    thread::yield_now();
}

#[no_mangle]
pub extern "C" fn rc_thread_sleep(ms: u32) {
    thread::sleep(ms);
}

#[no_mangle]
pub extern "C" fn rc_thread_poll() {
    thread::poll();
}

#[no_mangle]
pub extern "C" fn rc_thread_work() {
    thread::work();
}

#[no_mangle]
pub extern "C" fn rc_thread_exit(code: u32) {
    thread::exit(code);
}

#[no_mangle]
pub extern "C" fn rc_thread_id() -> u32 {
    thread::id()
}

#[no_mangle]
pub extern "C" fn rc_thread_tib() -> u32 {
    thread::tib()
}

#[no_mangle]
pub extern "C" fn rc_thread_suspend(handle: u32, delta: i32) -> i32 {
    thread::suspend(handle, delta).map_or(-1, |n| n as i32)
}

#[no_mangle]
pub unsafe extern "C" fn rc_thread_handle(handle: u32, ended: *mut bool, code: *mut u32) -> bool {
    let Some((done, exit_code)) = thread::query(handle) else {
        return false;
    };
    if !ended.is_null() {
        *ended = done;
    }
    if !code.is_null() {
        *code = exit_code;
    }
    true
}

#[no_mangle]
pub unsafe extern "C" fn rc_host_resolve(
    root: *const c_char,
    rel: *const c_char,
    create: bool,
    out: *mut c_char,
) -> bool {
    const MAX: usize = 1024;
    let root = CStr::from_ptr(root).to_bytes();
    let rel = CStr::from_ptr(rel).to_bytes();
    let found = hostfs::resolve(root, rel, create).filter(|p| p.len() < MAX);
    let Some(p) = found else {
        return false;
    };
    std::ptr::copy_nonoverlapping(p.as_ptr().cast(), out, p.len());
    *out.add(p.len()) = 0;
    true
}

unsafe fn host_path(p: *const c_char) -> std::path::PathBuf {
    hostfs::path(CStr::from_ptr(p).to_bytes())
}

#[no_mangle]
pub unsafe extern "C" fn rc_host_exists(
    path: *const c_char,
    is_dir: *mut bool,
    size: *mut u64,
) -> bool {
    let Some((d, s)) = hostfs::stat(&host_path(path)) else {
        return false;
    };
    if !is_dir.is_null() {
        *is_dir = d;
    }
    if !size.is_null() {
        *size = s;
    }
    true
}

#[no_mangle]
pub unsafe extern "C" fn rc_host_mkdir(path: *const c_char) -> bool {
    std::fs::create_dir(host_path(path)).is_ok()
}

pub type DirFn = unsafe extern "C" fn(*mut std::ffi::c_void, *const c_char, bool, u64);

#[no_mangle]
pub unsafe extern "C" fn rc_host_list(
    dir: *const c_char,
    f: DirFn,
    ctx: *mut std::ffi::c_void,
) -> bool {
    let Some(entries) = hostfs::list(&host_path(dir)) else {
        return false;
    };
    for (name, is_dir, size) in entries {
        if let Ok(name) = std::ffi::CString::new(name.into_encoded_bytes()) {
            f(ctx, name.as_ptr(), is_dir, size);
        }
    }
    true
}

#[no_mangle]
pub unsafe extern "C" fn rc_host_fread(
    buf: *mut libc::c_void,
    n: usize,
    f: *mut libc::FILE,
) -> usize {
    if n == 0 {
        return 0;
    }
    // stdio reads ahead by up to its buffer's size beyond the request.
    #[cfg(target_os = "emscripten")]
    {
        extern "C" {
            fn rc_web_prefetch(fd: i32, pos: u32, len: u32);
        }
        let pos = libc::ftell(f);
        if pos >= 0 {
            rc_web_prefetch(
                libc::fileno(f),
                pos as u32,
                (n + libc::BUFSIZ as usize) as u32,
            );
        }
    }
    libc::fread(buf, 1, n, f)
}

/// A whole file in a buffer of the C heap, which the caller frees.
#[no_mangle]
pub unsafe extern "C" fn rc_host_read(path: *const c_char, size: *mut u32) -> *mut u8 {
    let f = libc::fopen(path, c"rb".as_ptr());
    if f.is_null() {
        return std::ptr::null_mut();
    }
    let mut buf = std::ptr::null_mut::<u8>();
    if libc::fseek(f, 0, libc::SEEK_END) == 0 {
        let n = libc::ftell(f);
        if n >= 0 && libc::fseek(f, 0, libc::SEEK_SET) == 0 {
            buf = libc::malloc(n as usize + 1).cast();
            if !buf.is_null() && rc_host_fread(buf.cast(), n as usize, f) != n as usize {
                libc::free(buf.cast());
                buf = std::ptr::null_mut();
            }
            if !buf.is_null() {
                *size = n as u32;
            }
        }
    }
    libc::fclose(f);
    buf
}

#[no_mangle]
pub extern "C" fn rc_fault_install() {
    fault::install();
}

#[no_mangle]
pub extern "C" fn rc_fault_note(what: *const c_char, a: u32, b: u32, c: u32, d: u32) {
    fault::note(what, [a, b, c, d]);
}

#[no_mangle]
pub unsafe extern "C" fn rc_fault_note_get(v: *mut [u32; 4]) -> *const c_char {
    let (what, values) = fault::noted();
    *v = values;
    what
}

#[no_mangle]
pub unsafe extern "C" fn rc_fault_note_set(what: *const c_char, v: *const [u32; 4]) {
    fault::note(what, *v);
}

#[no_mangle]
pub extern "C" fn rc_proc_alloc(size: u32) -> u32 {
    process::alloc(size)
}

#[no_mangle]
pub unsafe extern "C" fn rc_proc_str(s: *const c_char) -> u32 {
    process::alloc_str(CStr::from_ptr(s).to_bytes())
}

#[no_mangle]
pub extern "C" fn rc_exit(code: u32) {
    process::exit(code);
}

#[no_mangle]
pub unsafe extern "C" fn rc_module_find(name: *const c_char) -> *const process::Module {
    process::find_module(CStr::from_ptr(name).to_bytes()).map_or(std::ptr::null(), |m| &m.module)
}

#[no_mangle]
pub extern "C" fn rc_module_at(base: u32) -> *const process::Module {
    process::modules()
        .into_iter()
        .find(|m| m.module.base == base)
        .map_or(std::ptr::null(), |m| &m.module)
}

#[no_mangle]
pub unsafe extern "C" fn rc_module_export(m: *const process::Module, name: *const c_char) -> u32 {
    let name = CStr::from_ptr(name).to_bytes();
    process::modules()
        .into_iter()
        .find(|x| std::ptr::eq(&x.module, m))
        .and_then(|x| x.export(name))
        .unwrap_or(0)
}

#[no_mangle]
pub unsafe extern "C" fn rc_run(cfg: *const process::Config) -> i32 {
    process::run(&*cfg)
}
