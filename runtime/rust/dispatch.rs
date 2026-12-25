// SPDX-License-Identifier: MIT
//! Indirect calls and jumps: patches first, then the sorted tables of the lifted binaries, then
//! the reserved import addresses.

use crate::cpu::{Cpu, ESP};
use crate::log::fatal;
use crate::{clock, imports, mem};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::RwLock;

/// Lifted code and HLE functions alike.
pub type GuestFn = unsafe extern "C" fn(*mut Cpu);

#[repr(C)]
#[derive(Clone, Copy)]
pub struct FnEntry {
    pub addr: u32,
    pub f: GuestFn,
}

const TABLES: usize = 16;
const HOOKS: usize = 32;
/// Every build's points are registered, whichever program runs.
const POINTS: usize = 4096;

struct Registry {
    tables: Vec<&'static [FnEntry]>,
    hooks: Vec<(u32, GuestFn)>,
    points: Vec<(u32, GuestFn)>,
}

static REGISTRY: RwLock<Registry> = RwLock::new(Registry {
    tables: Vec::new(),
    hooks: Vec::new(),
    points: Vec::new(),
});

fn read() -> std::sync::RwLockReadGuard<'static, Registry> {
    REGISTRY
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn write() -> std::sync::RwLockWriteGuard<'static, Registry> {
    REGISTRY
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Called before every indirect transfer (tracing).
pub type CallHook = unsafe extern "C" fn(*mut Cpu, u32);
static CALL_HOOK: AtomicUsize = AtomicUsize::new(0);

pub fn set_call_hook(hook: Option<CallHook>) {
    CALL_HOOK.store(hook.map_or(0, |h| h as usize), Ordering::Relaxed);
}

/// Forget the lifted tables.
pub fn clear_lifted() {
    write().tables.clear();
}

/// Add one lifted binary's table (sorted by address); false if there is no room.
pub fn add_lifted(table: &'static [FnEntry]) -> bool {
    let mut r = write();
    if r.tables.len() == TABLES {
        return false;
    }
    r.tables.push(table);
    true
}

/// Run `wrapper` in place of the lifted function at `addr`; the wrapper registered before.
pub fn hook(addr: u32, wrapper: GuestFn) -> Option<GuestFn> {
    let mut r = write();
    if let Some(h) = r.hooks.iter_mut().find(|h| h.0 == addr) {
        return Some(std::mem::replace(&mut h.1, wrapper));
    }
    if r.hooks.len() == HOOKS {
        fatal("too many patches");
    }
    r.hooks.push((addr, wrapper));
    None
}

/// Run `f` before the instruction at `addr` (the manifest's patch points).
pub fn on_point(addr: u32, f: GuestFn) {
    let mut r = write();
    // Sorted by address, for the search at every point.
    match r.points.binary_search_by_key(&addr, |p| p.0) {
        Ok(i) => r.points[i].1 = f,
        Err(_) if r.points.len() == POINTS => fatal("too many patch points"),
        Err(i) => r.points.insert(i, (addr, f)),
    }
}

/// # Safety
/// `c` is the calling guest thread's CPU.
pub unsafe fn point(c: *mut Cpu, addr: u32) {
    let f = {
        let r = read();
        let found = r.points.binary_search_by_key(&addr, |p| p.0);
        found.ok().map(|i| r.points[i].1)
    };
    if let Some(f) = f {
        (*c).eip = addr; // which point: one function may serve the builds of a game
        f(c);
    }
}

fn in_tables(r: &Registry, addr: u32) -> Option<GuestFn> {
    r.tables.iter().find_map(|t| {
        t.binary_search_by_key(&addr, |e| e.addr)
            .ok()
            .map(|i| t[i].f)
    })
}

/// Every lifted function: its guest address and host code.
pub fn lifted_functions() -> Vec<(u32, GuestFn)> {
    let r = read();
    r.tables
        .iter()
        .flat_map(|t| t.iter().map(|e| (e.addr, e.f)))
        .collect()
}

/// The lifted function at `addr`, not its wrapper.
pub fn lookup_lifted(addr: u32) -> Option<GuestFn> {
    in_tables(&read(), addr)
}

pub fn lookup(addr: u32) -> Option<GuestFn> {
    let r = read();
    r.hooks
        .iter()
        .find(|h| h.0 == addr)
        .map(|h| h.1)
        .or_else(|| in_tables(&r, addr))
}

/// Call the guest function at `target` (lifted code or an import).
///
/// # Safety
/// `c` is the calling guest thread's CPU, set up for a call to `target`.
pub unsafe fn dispatch(c: *mut Cpu, target: u32) {
    let h = CALL_HOOK.load(Ordering::Relaxed);
    if h != 0 {
        // SAFETY: only `set_call_hook` stores here.
        (std::mem::transmute::<usize, CallHook>(h))(c, target);
    }
    if let Some(f) = lookup(target) {
        return f(c);
    }
    match imports::resolve(target) {
        Some(f) => crate::timing::within(crate::timing::Part::Windows, || f(c)),
        None => {
            (*c).eip = target;
            let esp = (*c).r[ESP];
            fatal(&format!(
                "indirect transfer to {target:#010x}, which is not a lifted function (esp {esp:#010x}, return address {:#010x})",
                mem::ld32(esp)
            ));
        }
    }
}

/// Stop: an instruction that cannot continue, or one the lifter does not model.
pub fn trap(c: &mut Cpu, addr: u32, why: &str) -> ! {
    c.eip = addr;
    let r = &c.r;
    fatal(&format!(
        "{why} (at {addr:#010x}; eax {:#x} ecx {:#x} edx {:#x} ebx {:#x} esp {:#x} ebp {:#x} esi {:#x} edi {:#x})",
        r[0], r[1], r[2], r[3], r[4], r[5], r[6], r[7]
    ))
}

/// A fixed CPU: a P6-class Intel processor with FPU, TSC, CX8, CMOV and MMX (a Pentium II),
/// and no SSE. Programs of the time rely on MMX (Cultures 1 draws its players' sprites in
/// 16-bit modes only when CPUID reports it). `[eax, ebx, ecx, edx]` for the leaf in `eax`.
pub fn cpuid(leaf: u32) -> [u32; 4] {
    match leaf {
        // "GenuineIntel"
        0 => [1, 0x756e_6547, 0x6c65_746e, 0x4965_6e69],
        // Family 6, model 8, stepping 3; FPU, TSC, CX8, CMOV, MMX.
        1 => [0x683, 0, 0, 0x0080_8111],
        _ => [0; 4],
    }
}

/// A 1 GHz time-stamp counter.
pub fn rdtsc() -> u64 {
    if clock::is_virtual() {
        // The virtual clock's time, and a step per reading so that it always moves on.
        static READS: AtomicU64 = AtomicU64::new(0);
        let n = READS.fetch_add(1, Ordering::Relaxed) + 1;
        return clock::peek_ms() * 1_000_000 + n % 1_000_000;
    }
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    1_000_000_000
        + START
            .get_or_init(std::time::Instant::now)
            .elapsed()
            .as_nanos() as u64
}
