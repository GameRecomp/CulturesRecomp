// SPDX-License-Identifier: MIT
//! What every module uses: `stdcall` functions, guest memory, COM vtables, registration.
//!
//! An HLE function is entered like a `stdcall` function: ESP points at the return address,
//! arguments above it. It leaves setting EAX and popping the return address and arguments.

pub use rc_runtime::cpu::{Cpu, EAX, ESP};
pub use rc_runtime::dispatch::GuestFn;
pub use rc_runtime::log::{fatal, trace};
pub use rc_runtime::mem::{self, cstr, ld16, ld32, ld8, st16, st32, st8};
pub use rc_runtime::vm;
use rc_runtime::{imports, process};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Mutex, MutexGuard};

/// State that only guest threads touch. They run one at a time (cooperative scheduling), so a
/// reference stays good until the next call of guest code; fetch it again after one.
pub struct Global<T>(std::cell::UnsafeCell<T>);

// SAFETY: see above.
unsafe impl<T> Sync for Global<T> {}

impl<T> Global<T> {
    pub const fn new(v: T) -> Self {
        Global(std::cell::UnsafeCell::new(v))
    }

    #[allow(clippy::mut_from_ref)]
    pub fn get(&self) -> &mut T {
        // SAFETY: one guest thread at a time, and callers keep the reference only between calls
        // of guest code.
        unsafe { &mut *self.0.get() }
    }
}

/// Argument `i` of the current call.
pub fn arg(c: &Cpu, i: usize) -> u32 {
    ld32(c.r[ESP].wrapping_add(4 + 4 * i as u32))
}

/// Return `v` from a call with `nargs` arguments.
pub fn ret(c: &mut Cpu, v: u32, nargs: usize) {
    c.r[EAX] = v;
    c.r[ESP] = c.r[ESP].wrapping_add(4 + 4 * nargs as u32);
}

/// Define `stdcall` functions: the parameters after the CPU are the guest's arguments, the
/// body's value is the result. `return` leaves the body, the call is still popped.
macro_rules! stdcall {
    ($($(#[$meta:meta])* $vis:vis fn $name:ident($c:ident $(, $a:ident)*) $body:block)*) => {$(
        $(#[$meta])*
        $vis unsafe extern "C" fn $name(cpu: *mut $crate::api::Cpu) {
            let cpu = &mut *cpu;
            #[allow(unused_mut, unused_variables, unused_assignments)]
            let mut next = 0;
            $(let $a = { next += 1; $crate::api::arg(cpu, next - 1) };)*
            #[allow(unused_variables, clippy::redundant_closure_call)]
            let value: u32 = (|$c: &mut $crate::api::Cpu| -> u32 { $body })(cpu);
            $crate::api::ret(cpu, value, <[&str]>::len(&[$(stringify!($a)),*]));
        }
    )*};
}

/// Make the functions of one DLL available to the program.
pub fn register(dll: &str, defs: &[(&str, GuestFn)]) {
    imports::register(
        defs.iter()
            .map(|&(name, f)| (dll.to_string(), name.to_string(), f)),
    );
}

/// The guest's last-error value (`GetLastError`).
pub fn set_last_error(e: u32) {
    rc_runtime::ffi::rc_last_error.store(e, Relaxed);
}

/// Lock a module's state. Never hold it while guest code runs.
pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The bytes of guest memory at `a`, which only the calling guest thread uses meanwhile.
pub fn bytes<'a>(a: u32, len: usize) -> &'a mut [u8] {
    // SAFETY: the program's buffer of this size; guest threads run one at a time.
    unsafe { mem::slice(a, len) }
}

/// The string at `a` as text (empty for the null pointer), for messages and names.
pub fn text(a: u32) -> String {
    String::from_utf8_lossy(cstr(a).unwrap_or_default()).into_owned()
}

/// Copy a string into guest memory, at most `cap` bytes with the NUL; its length.
pub fn put_str(dst: u32, cap: u32, s: &[u8]) -> u32 {
    if cap == 0 {
        return 0;
    }
    let n = s.len().min(cap as usize - 1);
    let d = bytes(dst, n + 1);
    d[..n].copy_from_slice(&s[..n]);
    d[n] = 0;
    n as u32
}

/// A vtable of reserved import addresses named `interface::method` under the DLL `com`, which
/// [`register`] gives their functions.
pub fn com_vtable(com: &str, interface: &str, methods: &[&str]) -> u32 {
    let t = vm::heap_alloc(0, 4 * methods.len() as u32, false);
    for (i, m) in methods.iter().enumerate() {
        st32(
            t + 4 * i as u32,
            imports::address(com, &format!("{interface}::{m}")),
        );
    }
    t
}

/// The program's configuration: where it is installed, on the host and as it sees it.
fn config() -> Option<&'static process::Config> {
    // SAFETY: set once by the loader to a configuration that lives as long as the process.
    unsafe { process::rc_cfg.load(Relaxed).as_ref() }
}

fn config_string(p: fn(&process::Config) -> *const std::ffi::c_char) -> Option<&'static [u8]> {
    let p = p(config()?);
    // SAFETY: the configuration's strings, NUL-ended.
    (!p.is_null()).then(|| unsafe { std::ffi::CStr::from_ptr(p) }.to_bytes())
}

pub fn game_dir() -> Option<&'static [u8]> {
    config_string(|c| c.game_dir)
}

pub fn user_dir() -> Option<&'static [u8]> {
    config_string(|c| c.user_dir)
}

pub fn guest_dir() -> Option<&'static [u8]> {
    config_string(|c| c.guest_dir)
}

/// The NUL-ended UTF-16 string at `a` as ASCII (at most `cap` characters; others become '_').
pub fn wide(a: u32, cap: usize) -> Vec<u8> {
    if a == 0 {
        return Vec::new();
    }
    (0..cap as u32)
        .map(|i| ld16(a + 2 * i))
        .take_while(|&c| c != 0)
        .map(|c| if c < 0x80 { c as u8 } else { b'_' })
        .collect()
}

/// Make a COM class available to `CoCreateInstance`; `clsid` as "{XXXXXXXX-...}" in capitals.
pub fn register_class(clsid: &std::ffi::CStr, create: crate::host::ComCreate) {
    crate::kernel32::ole32::register_class(clsid.to_bytes(), create);
}

/// Leave the process, as `ExitProcess`.
pub fn rc_exit(code: u32) -> ! {
    process::exit(code)
}
