// SPDX-License-Identifier: MIT
//! A crash in guest memory, reported: the guest address that was not accessible, what kind of
//! place it is, and what the program was doing ([`note`]). The handler only speaks; the crash
//! then goes on as it would have, so a debugger or a core dump still sees it.

#[cfg(not(target_os = "emscripten"))]
use crate::{mem, vm};
use std::ffi::c_char;
use std::sync::atomic::{AtomicPtr, AtomicU32, Ordering::Relaxed};

static WHAT: AtomicPtr<c_char> = AtomicPtr::new(std::ptr::null_mut());
static VALUES: [AtomicU32; 4] = [const { AtomicU32::new(0) }; 4];

/// Note what the program is doing; `what` is a static C string (or null).
pub fn note(what: *const c_char, v: [u32; 4]) {
    WHAT.store(what.cast_mut(), Relaxed);
    for (slot, v) in VALUES.iter().zip(v) {
        slot.store(v, Relaxed);
    }
}

pub fn noted() -> (*const c_char, [u32; 4]) {
    (
        WHAT.load(Relaxed),
        [0, 1, 2, 3].map(|i| VALUES[i].load(Relaxed)),
    )
}

/// Report `host` if it is in guest memory. (The program is crashing: the little allocation
/// here may at worst deadlock a process that would die anyway.)
#[cfg(not(target_os = "emscripten"))]
fn report(host: usize, write: bool) {
    let base = mem::base() as usize;
    if base == 0 || host < base || (host - base) as u64 >= mem::size() {
        return;
    }
    let g = (host - base) as u32;
    let region = vm::try_region(g);
    // Freed memory stays readable (as zeros), so this is memory that was never in use.
    let kind = match (g < 0x10000, region) {
        (true, _) => "a null pointer's page",
        (_, Some(_)) => "reserved, never committed",
        _ => "outside every reservation (a garbage pointer)",
    };
    let access = if write { "writing" } else { "reading" };
    eprintln!("guest fault: {access} guest address {g:#010x}: {kind}");
    if let Some((b, s)) = region {
        eprintln!("  in the reservation {b:#010x}, {s:#x} bytes");
    }
    let (what, v) = noted();
    if !what.is_null() {
        // SAFETY: `note` takes static strings.
        let what = unsafe { std::ffi::CStr::from_ptr(what) }.to_string_lossy();
        eprintln!(
            "  while: {what} {:#x} {:#x} {:#x} {:#x}",
            v[0], v[1], v[2], v[3]
        );
    }
}

#[cfg(all(unix, not(target_os = "emscripten")))]
pub fn install() {
    unsafe extern "C" fn on_fault(
        _sig: libc::c_int,
        si: *mut libc::siginfo_t,
        _uc: *mut libc::c_void,
    ) {
        // SA_RESETHAND has put the default back: returning runs the faulting access again,
        // which now ends the program as before.
        report((*si).si_addr() as usize, false);
    }
    // SAFETY: a handler with the signature SA_SIGINFO asks for.
    unsafe {
        let mut sa: libc::sigaction = std::mem::zeroed();
        sa.sa_sigaction = on_fault as *const () as usize;
        sa.sa_flags = libc::SA_SIGINFO | libc::SA_RESETHAND;
        libc::sigemptyset(&mut sa.sa_mask);
        libc::sigaction(libc::SIGSEGV, &sa, std::ptr::null_mut());
        libc::sigaction(libc::SIGBUS, &sa, std::ptr::null_mut());
    }
}

#[cfg(windows)]
pub fn install() {
    use windows_sys::Win32::System::Diagnostics::Debug::{
        AddVectoredExceptionHandler, EXCEPTION_CONTINUE_SEARCH, EXCEPTION_POINTERS,
    };
    unsafe extern "system" fn on_exception(e: *mut EXCEPTION_POINTERS) -> i32 {
        static REPORTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        let r = &*(*e).ExceptionRecord;
        if r.ExceptionCode as u32 == 0xc000_0005
            && r.NumberParameters >= 2
            && !REPORTED.swap(true, Relaxed)
        {
            report(r.ExceptionInformation[1], r.ExceptionInformation[0] == 1);
        }
        EXCEPTION_CONTINUE_SEARCH
    }
    // SAFETY: the handler has the signature asked for.
    unsafe { AddVectoredExceptionHandler(0, Some(on_exception)) };
}

#[cfg(target_os = "emscripten")]
pub fn install() {}
