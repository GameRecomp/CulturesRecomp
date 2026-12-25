// SPDX-License-Identifier: MIT
//! A sampling profiler for development, where the system's own (`perf`) may not be used:
//! `RC_PROFILE=FILE` samples the instruction pointer every millisecond of processor time and
//! writes the samples, the guest functions' host addresses and the memory map to FILE when the
//! program ends. `tools/profile-report FILE` names them. x86-64 Linux only.

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
mod host {
    use std::io::Write;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};
    use std::sync::OnceLock;

    /// Samples kept: an hour and more at a thousand a second.
    const SAMPLES: usize = 1 << 22;

    static FILE: OnceLock<PathBuf> = OnceLock::new();
    static BUFFER: OnceLock<Box<[AtomicU64]>> = OnceLock::new();
    static TAKEN: AtomicUsize = AtomicUsize::new(0);

    extern "C" fn sample(_: i32, _: *mut libc::siginfo_t, context: *mut libc::c_void) {
        // SAFETY: the kernel's context of the interrupted thread.
        let ip = unsafe {
            (*context.cast::<libc::ucontext_t>()).uc_mcontext.gregs[libc::REG_RIP as usize]
        };
        if let Some(b) = BUFFER.get() {
            if let Some(slot) = b.get(TAKEN.fetch_add(1, Relaxed)) {
                slot.store(ip as u64, Relaxed);
            }
        }
    }

    pub fn start() {
        let Some(file) = std::env::var_os("RC_PROFILE").filter(|f| !f.is_empty()) else {
            return;
        };
        let _ = FILE.set(file.into());
        let _ = BUFFER.set((0..SAMPLES).map(|_| AtomicU64::new(0)).collect());
        // SAFETY: a handler that only stores into the buffer, and the process's profile timer.
        unsafe {
            let mut action: libc::sigaction = std::mem::zeroed();
            action.sa_sigaction = sample as *const () as usize;
            action.sa_flags = libc::SA_SIGINFO | libc::SA_RESTART;
            libc::sigaction(libc::SIGPROF, &action, std::ptr::null_mut());
            let every = libc::timeval {
                tv_sec: 0,
                tv_usec: 1000,
            };
            let timer = libc::itimerval {
                it_interval: every,
                it_value: every,
            };
            libc::setitimer(libc::ITIMER_PROF, &timer, std::ptr::null_mut());
        }
    }

    pub fn finish() {
        let (Some(file), Some(buffer)) = (FILE.get(), BUFFER.get()) else {
            return;
        };
        // No samples of the writing.
        // SAFETY: the process's profile timer, stopped.
        unsafe {
            let none: libc::itimerval = std::mem::zeroed();
            libc::setitimer(libc::ITIMER_PROF, &none, std::ptr::null_mut());
        }
        let write = || -> std::io::Result<()> {
            let mut out = std::io::BufWriter::new(std::fs::File::create(file)?);
            for s in buffer.iter().take(TAKEN.load(Relaxed)) {
                writeln!(out, "S {:x}", s.load(Relaxed))?;
            }
            for (addr, f) in crate::dispatch::lifted_functions() {
                writeln!(out, "F {:x} {addr:08x}", f as usize)?;
            }
            for line in std::fs::read_to_string("/proc/self/maps")?.lines() {
                writeln!(out, "M {line}")?;
            }
            out.flush()
        };
        if let Err(e) = write() {
            eprintln!("RC_PROFILE: {e}");
        }
    }
}

#[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
mod host {
    pub fn start() {}
    pub fn finish() {}
}

pub use host::{finish, start};
