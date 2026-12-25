// SPDX-License-Identifier: MIT
//! Guest memory: the 32-bit address space of the program, one reserved region of the host's.
//! A guest address is an offset from its base. 64-bit hosts reserve address space only and
//! commit pages as the loader and the guest heap need them.
//!
//! Under Emscripten the region is the lower 2 GiB of the guest's addresses, taken from the top
//! of the WebAssembly memory with `sbrk`.

use std::sync::atomic::{AtomicPtr, AtomicU64, Ordering};

/// The base and the reserved size, as `rc/mem.h` reads them.
#[no_mangle]
pub static rc_mem_base: AtomicPtr<u8> = AtomicPtr::new(std::ptr::null_mut());
#[no_mangle]
pub static rc_mem_size: AtomicU64 = AtomicU64::new(0);

#[inline]
pub fn base() -> *mut u8 {
    rc_mem_base.load(Ordering::Relaxed)
}

pub fn size() -> u64 {
    rc_mem_size.load(Ordering::Relaxed)
}

/// The `len` bytes of guest memory at `addr`, to read or write.
///
/// # Safety
/// They must be committed, and nothing else may access them while the slice lives.
pub unsafe fn slice<'a>(addr: u32, len: usize) -> &'a mut [u8] {
    debug_assert!(u64::from(addr) + len as u64 <= size());
    std::slice::from_raw_parts_mut(base().add(addr as usize), len)
}

#[inline]
pub fn ld8(a: u32) -> u8 {
    // SAFETY: as `ld16`.
    unsafe { base().add(a as usize).read() }
}

#[inline]
pub fn st8(a: u32, v: u8) {
    // SAFETY: as `ld16`.
    unsafe { base().add(a as usize).write(v) }
}

#[inline]
pub fn st16(a: u32, v: u16) {
    // SAFETY: as `ld16`.
    unsafe { base().add(a as usize).cast::<u16>().write_unaligned(v) }
}

/// The NUL-ended string at `a`, without the NUL; `None` for the null pointer. It borrows guest
/// memory: copy it before the guest runs again.
pub fn cstr<'a>(a: u32) -> Option<&'a [u8]> {
    if a == 0 {
        return None;
    }
    // SAFETY: the program's strings end in a NUL inside its memory.
    Some(unsafe { std::ffi::CStr::from_ptr(base().add(a as usize).cast()) }.to_bytes())
}

#[inline]
pub fn ld16(a: u32) -> u16 {
    // SAFETY: guest memory the caller's addresses lie in; a page not committed faults, as on
    // the original system.
    unsafe { base().add(a as usize).cast::<u16>().read_unaligned() }
}

#[inline]
pub fn ld32(a: u32) -> u32 {
    // SAFETY: as `ld16`.
    unsafe { base().add(a as usize).cast::<u32>().read_unaligned() }
}

#[inline]
pub fn st32(a: u32, v: u32) {
    // SAFETY: as `ld16`.
    unsafe { base().add(a as usize).cast::<u32>().write_unaligned(v) }
}

/// Reserve `size` bytes of guest address space, not yet usable.
pub fn reserve(size: u64) -> bool {
    if !base().is_null() || size == 0 || size > 1 << 32 {
        return false;
    }
    let Some((p, size)) = host::reserve(size) else {
        return false;
    };
    rc_mem_base.store(p, Ordering::Relaxed);
    rc_mem_size.store(size, Ordering::Relaxed);
    true
}

/// Make `[addr, addr + len)` readable and writable, zero-filled.
pub fn commit(addr: u32, len: u32) -> bool {
    if base().is_null() {
        return false;
    }
    if len == 0 {
        return true;
    }
    let page = host::page_size();
    let start = u64::from(addr) / page * page;
    let end = (u64::from(addr) + u64::from(len)).div_ceil(page) * page;
    end <= size() && host::commit(start, end - start)
}

/// Give everything back.
pub fn release() {
    let p = rc_mem_base.swap(std::ptr::null_mut(), Ordering::Relaxed);
    let size = rc_mem_size.swap(0, Ordering::Relaxed);
    if !p.is_null() {
        host::release(p, size);
    }
}

#[cfg(all(unix, not(target_os = "emscripten")))]
mod host {
    pub fn page_size() -> u64 {
        // SAFETY: no requirements.
        let p = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
        u64::try_from(p).ok().filter(|&p| p > 0).unwrap_or(4096)
    }

    pub fn reserve(size: u64) -> Option<(*mut u8, u64)> {
        let len = usize::try_from(size).ok()?;
        // SAFETY: a new anonymous mapping where the system chooses.
        let p = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                len,
                libc::PROT_NONE,
                libc::MAP_PRIVATE | libc::MAP_ANON | libc::MAP_NORESERVE,
                -1,
                0,
            )
        };
        (p != libc::MAP_FAILED).then_some((p.cast(), size))
    }

    pub fn commit(start: u64, len: u64) -> bool {
        // SAFETY: whole pages inside the reservation (the caller checks).
        unsafe {
            libc::mprotect(
                super::base().add(start as usize).cast(),
                len as usize,
                libc::PROT_READ | libc::PROT_WRITE,
            ) == 0
        }
    }

    pub fn release(p: *mut u8, size: u64) {
        // SAFETY: the mapping `reserve` made.
        unsafe { libc::munmap(p.cast(), size as usize) };
    }
}

#[cfg(windows)]
mod host {
    use windows_sys::Win32::System::Memory::{
        VirtualAlloc, VirtualFree, MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_NOACCESS,
        PAGE_READWRITE,
    };
    use windows_sys::Win32::System::SystemInformation::{GetSystemInfo, SYSTEM_INFO};

    pub fn page_size() -> u64 {
        // SAFETY: the structure is filled by the call.
        unsafe {
            let mut si: SYSTEM_INFO = std::mem::zeroed();
            GetSystemInfo(&mut si);
            u64::from(si.dwPageSize)
        }
    }

    pub fn reserve(size: u64) -> Option<(*mut u8, u64)> {
        let len = usize::try_from(size).ok()?;
        // SAFETY: a new reservation where the system chooses.
        let p = unsafe { VirtualAlloc(std::ptr::null(), len, MEM_RESERVE, PAGE_NOACCESS) };
        (!p.is_null()).then_some((p.cast(), size))
    }

    pub fn commit(start: u64, len: u64) -> bool {
        // SAFETY: pages inside the reservation (the caller checks).
        unsafe {
            !VirtualAlloc(
                super::base().add(start as usize).cast(),
                len as usize,
                MEM_COMMIT,
                PAGE_READWRITE,
            )
            .is_null()
        }
    }

    pub fn release(p: *mut u8, _size: u64) {
        // SAFETY: the reservation `reserve` made.
        unsafe { VirtualFree(p.cast(), 0, MEM_RELEASE) };
    }
}

#[cfg(target_os = "emscripten")]
mod host {
    pub fn page_size() -> u64 {
        1
    }

    pub fn reserve(size: u64) -> Option<(*mut u8, u64)> {
        let size = size.min(0x8000_0000);
        // SAFETY: sbrk only grows the program's memory; nothing else uses what it returns.
        unsafe {
            // Aligned to 64 KiB, in pieces: sbrk takes a signed size.
            let at = libc::sbrk(0) as usize;
            let pad = (0x10000 - (at & 0xffff)) & 0xffff;
            if pad != 0 && libc::sbrk(pad as isize) as isize == -1 {
                return None;
            }
            let p = libc::sbrk(0);
            let mut got = 0u64;
            while got < size {
                let piece = (size - got).min(1 << 30);
                if libc::sbrk(piece as isize) as isize == -1 {
                    return None;
                }
                got += piece;
            }
            Some((p.cast(), size))
        }
    }

    pub fn commit(_start: u64, _len: u64) -> bool {
        true
    }

    /// Taken for the life of the program.
    pub fn release(_p: *mut u8, _size: u64) {}
}
