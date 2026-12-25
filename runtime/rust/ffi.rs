// SPDX-License-Identifier: MIT
//! The C interface of the runtime: what the difftest's harness (`tools/difftest/`) and the
//! browser's player (`runtime/web/library_rc.js`) call.
//!
//! Pointers come from callers that pass what `tools/difftest/rt.h` asks for: that is the safety
//! contract of every function here.
#![allow(clippy::missing_safety_doc)]

use crate::cpu::Cpu;
use crate::dispatch::{self, FnEntry};
use crate::{mem, native};
use std::ffi::{c_char, CString};

/// The thread's last-error value.
pub static LAST_ERROR: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

#[no_mangle]
pub extern "C" fn rc_mem_reserve(size: u64) -> bool {
    mem::reserve(size)
}

#[no_mangle]
pub extern "C" fn rc_mem_commit(addr: u32, len: u32) -> bool {
    mem::commit(addr, len)
}

/// Replace the lifted programs with one table (sorted by address).
#[no_mangle]
pub unsafe extern "C" fn rc_set_lifted(table: *const FnEntry, count: u32) {
    dispatch::clear_lifted();
    if !table.is_null() {
        dispatch::add_lifted(std::slice::from_raw_parts(table, count as usize));
    }
}

/// `rc_native_image` of the harness.
#[repr(C)]
pub struct NativeImage {
    table: *const FnEntry,
    count: u32,
    modules: *const *const c_char,
    code: *const u8,
    code_size: usize,
}

unsafe fn open(
    blob: &[u8],
    table_base: u32,
    img: *mut NativeImage,
    err: *mut c_char,
    errn: usize,
) -> bool {
    match native::open(blob, table_base) {
        Ok(i) => {
            let mut modules: Vec<*const c_char> = i
                .modules
                .iter()
                .map(|m: &CString| m.clone().into_raw().cast_const())
                .collect();
            modules.push(std::ptr::null());
            img.write(NativeImage {
                table: i.table.as_ptr(),
                count: i.table.len() as u32,
                modules: modules.leak().as_ptr(),
                code: i.code,
                code_size: i.code_size,
            });
            true
        }
        Err(e) => {
            if errn != 0 {
                let n = e.len().min(errn - 1);
                std::ptr::copy_nonoverlapping(e.as_ptr().cast(), err, n);
                *err.add(n) = 0;
            }
            false
        }
    }
}

#[no_mangle]
pub unsafe extern "C" fn rc_native_open(
    blob: *const u8,
    size: usize,
    img: *mut NativeImage,
    err: *mut c_char,
    errn: usize,
) -> bool {
    open(std::slice::from_raw_parts(blob, size), 0, img, err, errn)
}

#[no_mangle]
pub unsafe extern "C" fn rc_native_bind(c: *mut Cpu) {
    native::bind(&mut *c);
}

#[cfg(target_os = "emscripten")]
mod wasm {
    use super::*;

    /// A module's tables, its functions from slot `table_base` of the function table.
    #[no_mangle]
    pub unsafe extern "C" fn rc_wasm_open(
        tables: *const u8,
        size: usize,
        table_base: u32,
        img: *mut NativeImage,
        err: *mut c_char,
        errn: usize,
    ) -> bool {
        let tables = std::slice::from_raw_parts(tables, size);
        open(tables, table_base, img, err, errn)
    }

    #[no_mangle]
    pub extern "C" fn rc_wasm_helpers() -> *const u32 {
        static SLOTS: std::sync::OnceLock<[u32; 9]> = std::sync::OnceLock::new();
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
