// SPDX-License-Identifier: MIT
//! Heaps and virtual memory, on the runtime's guest allocator. Every `HeapCreate` gets a heap of
//! its own, which reuses only its own freed blocks, as on Windows: the C runtimes of the program
//! and of each DLL do not get each other's freed (and filled) blocks. Handles the program did
//! not create (the process heap) use heap 0.

use super::*;
use crate::api::*;
use std::collections::HashSet;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard, OnceLock};

const HEAP_ZERO_MEMORY: u32 = 0x08;
const HEAP_REALLOC_IN_PLACE_ONLY: u32 = 0x10;
const MEM_COMMIT: u32 = 0x1000;
const MEM_RESERVE: u32 = 0x2000;
const MEM_DECOMMIT: u32 = 0x4000;
const MEM_RELEASE: u32 = 0x8000;
const GMEM_ZEROINIT: u32 = 0x40;
/// Handles, never dereferenced by the game: `HEAP_HANDLES + 0x10 * index`.
const HEAP_HANDLES: u32 = 0x0050_0000;

static HEAPS_MADE: AtomicU32 = AtomicU32::new(0);

/// The runtime's heap for a handle (the last one serves every heap after them).
fn heap_of(handle: u32) -> u32 {
    let made = HEAPS_MADE.load(Relaxed);
    if handle <= HEAP_HANDLES || handle > HEAP_HANDLES + 0x10 * made || handle & 0xf != 0 {
        return 0;
    }
    ((handle - HEAP_HANDLES) / 0x10).min(vm::HEAPS - 1)
}

// Global and local memory. Windows has movable blocks with handles that are locked into
// pointers; here every block is fixed and its handle is its address. The blocks handed out are
// kept in a set, so freeing anything else (a handle of another kind) does no harm.

fn blocks() -> MutexGuard<'static, HashSet<u32>> {
    static BLOCKS: OnceLock<Mutex<HashSet<u32>>> = OnceLock::new();
    lock(BLOCKS.get_or_init(Mutex::default))
}

fn result(p: u32) -> u32 {
    if p == 0 {
        set_last_error(ERROR_NOT_ENOUGH_MEMORY);
    }
    p
}

stdcall! {
    fn heap_create(c, _options, _initial, _maximum) {
        HEAP_HANDLES + 0x10 * (HEAPS_MADE.fetch_add(1, Relaxed) + 1)
    }
    fn heap_destroy(c, _heap) { 1 }
    fn heap_alloc(c, heap, flags, size) {
        result(vm::heap_alloc(heap_of(heap), size, flags & HEAP_ZERO_MEMORY != 0))
    }
    fn heap_free(c, _heap, _flags, p) {
        if p != 0 && !vm::heap_owns(p) {
            set_last_error(ERROR_INVALID_PARAMETER);
            return 0;
        }
        vm::heap_free(p);
        1
    }
    fn heap_realloc(c, _heap, flags, p, size) {
        result(vm::heap_realloc(
            p,
            size,
            flags & HEAP_ZERO_MEMORY != 0,
            flags & HEAP_REALLOC_IN_PLACE_ONLY != 0,
        ))
    }
    fn heap_size(c, _heap, _flags, p) { vm::heap_size(p).unwrap_or(u32::MAX) }
    fn virtual_alloc(c, addr, size, kind, _protect) {
        if kind & MEM_RESERVE != 0 || vm::region(addr).is_none() {
            if addr != 0 && kind & MEM_RESERVE == 0 {
                set_last_error(487); // ERROR_INVALID_ADDRESS
                return 0;
            }
            return result(vm::alloc(addr, size, kind & MEM_COMMIT != 0));
        }
        // Commit inside an existing reservation.
        let start = addr & !(vm::PAGE - 1);
        if !vm::commit(start, addr.wrapping_add(size).wrapping_sub(start)) {
            set_last_error(ERROR_INVALID_PARAMETER);
            return 0;
        }
        start
    }
    fn virtual_free(c, addr, size, kind) {
        let ok = if kind & MEM_RELEASE != 0 {
            vm::release(addr)
        } else if kind & MEM_DECOMMIT != 0 {
            vm::decommit(addr, size);
            true
        } else {
            false
        };
        if !ok {
            set_last_error(ERROR_INVALID_PARAMETER);
        }
        ok.into()
    }
    // A 2001 machine with plenty: 512 MiB of RAM, 1 GiB of page file.
    fn global_memory_status(c, p) {
        let values = [32, 25, 512 << 20, 384 << 20, 1024 << 20, 900 << 20, 2047 << 20, 1900 << 20];
        for (i, v) in values.into_iter().enumerate() {
            st32(p + 4 * i as u32, v);
        }
        0
    }
    fn is_bad_write_ptr(c, p, n) { (!vm::committed(p, n)).into() }
    fn is_bad_read_ptr(c, p, n) { (n != 0 && !vm::committed(p, n)).into() }
    fn is_bad_code_ptr(c, p) { (!vm::committed(p, 1)).into() }

    fn global_alloc(c, flags, size) {
        let p = vm::heap_alloc(0, size.max(1), flags & GMEM_ZEROINIT != 0);
        if p != 0 {
            blocks().insert(p);
        }
        p
    }
    fn global_realloc(c, p, size, flags) {
        let mut b = blocks();
        if !b.contains(&p) {
            return 0;
        }
        let q = vm::heap_realloc(p, size.max(1), flags & GMEM_ZEROINIT != 0, false);
        if q != 0 && q != p {
            b.remove(&p);
            b.insert(q);
        }
        q
    }
    // Not ours: as a failed free.
    fn global_free(c, p) {
        if !blocks().remove(&p) {
            return p;
        }
        vm::heap_free(p);
        0
    }
    fn global_lock(c, p) { p }
    fn global_unlock(c, _p) { 0 }
    fn global_handle(c, p) { p }
    fn global_flags(c, _p) { 0 }
    fn global_size(c, p) {
        if blocks().contains(&p) { vm::heap_size(p).unwrap_or(0) } else { 0 }
    }
}

pub fn register_all() {
    for prefix in ["Global", "Local"] {
        for (name, f) in [
            ("Alloc", global_alloc as GuestFn),
            ("ReAlloc", global_realloc),
            ("Free", global_free),
            ("Lock", global_lock),
            ("Unlock", global_unlock),
            ("Handle", global_handle),
            ("Flags", global_flags),
            ("Size", global_size),
        ] {
            register("KERNEL32.dll", &[(&format!("{prefix}{name}"), f)]);
        }
    }
    register(
        "KERNEL32.dll",
        &[
            ("IsBadReadPtr", is_bad_read_ptr),
            ("IsBadCodePtr", is_bad_code_ptr),
            ("HeapCreate", heap_create),
            ("HeapDestroy", heap_destroy),
            ("HeapAlloc", heap_alloc),
            ("HeapFree", heap_free),
            ("HeapReAlloc", heap_realloc),
            ("HeapSize", heap_size),
            ("VirtualAlloc", virtual_alloc),
            ("VirtualFree", virtual_free),
            ("GlobalMemoryStatus", global_memory_status),
            ("IsBadWritePtr", is_bad_write_ptr),
        ],
    );
}
