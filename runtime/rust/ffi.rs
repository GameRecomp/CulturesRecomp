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

/// The start of `rc_proc` (rc/process.h), which the loader fills.
#[repr(C)]
struct ProcessHead {
    image_base: u32,
}

// Only the programs with the loader call `rc_resource`; the difftest's harness has no `rc_proc`.
unsafe fn lookup(module: u32, kind: u32, key: Key, data: *mut u32, size: *mut u32) -> bool {
    extern "C" {
        static rc_proc: ProcessHead;
    }
    let base = rc_proc.image_base;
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
