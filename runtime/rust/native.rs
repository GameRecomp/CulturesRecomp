// SPDX-License-Identifier: MIT
//! Native lifted code: the blobs of `rc-emit-native` (format: its `blob.rs`; the x87 operation
//! codes: its `fpu.rs`) and the runtime functions the code calls through `Cpu::helpers`.
//!
//! In a browser the lifted code is a WebAssembly module from `rc-emit-wasm` instead, which the
//! page instantiates against this program's memory and function table. Its tables are a blob
//! without code: a function's offset is its index, its pointer the slot `table_base + index`.

use crate::cpu::{Cpu, EAX, EBX, ECX, EDI, EDX, ESI};
use crate::dispatch::{self, FnEntry, GuestFn};
use crate::log::fatal;
use crate::{mem, mmx};
use std::ffi::CString;
use std::sync::{Mutex, MutexGuard, OnceLock};

/// A blob mapped into memory.
pub struct Image {
    /// Its functions by guest address.
    pub table: &'static [FnEntry],
    /// The DLLs whose code it holds (`name` or `name@base`), NULL-ended for C.
    pub modules: Vec<CString>,
    pub code: *const u8,
    pub code_size: usize,
}

// SAFETY: `code` is mapped for the life of the program and never written again.
unsafe impl Send for Image {}

/// Trap messages of the IR, by (instruction address, number).
static TRAPS: Mutex<Vec<(u32, u32, String)>> = Mutex::new(Vec::new());

fn traps() -> MutexGuard<'static, Vec<(u32, u32, String)>> {
    TRAPS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

// The helpers, in the order of rc-emit-native's `helper` module.

unsafe extern "C" fn h_dispatch(c: *mut Cpu, target: u32) {
    dispatch::dispatch(c, target);
}

unsafe extern "C" fn h_trap(c: *mut Cpu, addr: u32, kind: u32, arg: u32) {
    let why = match kind {
        0 => traps()
            .iter()
            .find(|t| t.0 == addr && t.1 == arg)
            .map_or_else(|| "a trap".to_string(), |t| t.2.clone()),
        1 => format!("transfer to {arg:#010x}, not a known entry"),
        2 => format!("call to {arg:#010x}, not a known entry"),
        _ => "jump table target outside the table".to_string(),
    };
    dispatch::trap(&mut *c, addr, &why);
}

unsafe extern "C" fn h_cpuid(c: *mut Cpu) {
    let c = &mut *c;
    let [a, b, cx, d] = dispatch::cpuid(c.r[EAX]);
    (c.r[EAX], c.r[EBX], c.r[ECX], c.r[EDX]) = (a, b, cx, d);
}

unsafe extern "C" fn h_rdtsc(c: *mut Cpu) {
    let t = dispatch::rdtsc();
    (*c).r[EAX] = t as u32;
    (*c).r[EDX] = (t >> 32) as u32;
}

unsafe extern "C" fn h_fstsw(c: *mut Cpu) -> u32 {
    u32::from((*c).fstsw())
}

unsafe extern "C" fn h_point(c: *mut Cpu, addr: u32) {
    dispatch::point(c, addr);
}

/// `n` bytes of guest memory as an x87 operand.
unsafe fn operand<'a>(a: u32, n: usize) -> &'a mut [u8] {
    mem::slice(a, n)
}

/// An x87 operand's value.
unsafe fn fsrc(c: &Cpu, code: u32, a: u32) -> f64 {
    let le = |n| {
        let mut b = [0u8; 8];
        b[..n].copy_from_slice(operand(a, n));
        u64::from_le_bytes(b)
    };
    match (code >> 8) & 15 {
        0 => c.st_get(((code >> 12) & 7) as usize),
        1 => f32::from_bits(le(4) as u32).into(),
        2 => f64::from_bits(le(8)),
        3 => crate::x87::f80(operand(a, 10)),
        4 => (le(2) as u16 as i16).into(),
        5 => (le(4) as u32 as i32).into(),
        _ => le(8) as i64 as f64,
    }
}

/// One x87 operation, decoded from the code native code passes.
unsafe extern "C" fn h_fpu(c: *mut Cpu, code: u32, a: u32) {
    let c = &mut *c;
    let sub = (code >> 16) & 15;
    let dst = ((code >> 20) & 7) as usize;
    let pop = (code >> 24) & 3;
    let st = ((code >> 12) & 7) as usize;
    let store = |bytes: &[u8]| operand(a, bytes.len()).copy_from_slice(bytes);
    match code & 0xff {
        0 => {
            let v = fsrc(c, code, a);
            c.fpush(v);
        }
        1 => c.fconst(sub as usize),
        2 => {
            match (code >> 8) & 15 {
                0 => c.st_set(st, c.st_get(0)),
                1 => store(&(c.st_get(0) as f32).to_le_bytes()),
                2 => store(&c.st_get(0).to_le_bytes()),
                3 => crate::x87::st_f80(operand(a, 10), c.st_get(0)),
                4 => store(&(c.fist(16) as u16).to_le_bytes()),
                5 => store(&(c.fist(32) as u32).to_le_bytes()),
                _ => store(&c.fist(64).to_le_bytes()),
            }
            if pop != 0 {
                c.fpop();
            }
        }
        3 => {
            let v = fsrc(c, code, a);
            c.farith(sub, dst, v);
            if pop != 0 {
                c.fpop();
            }
        }
        4 => c.funary(sub as i32),
        5 => c.fbinary(sub as i32),
        6 => {
            let v = fsrc(c, code, a);
            c.fcom(v);
            for _ in 0..pop {
                c.fpop();
            }
        }
        7 => c.fxch(st),
        8 => c.ffree(st),
        9 => c.top = (c.top + 1) & 7,
        10 => c.top = c.top.wrapping_sub(1) & 7,
        11 => c.finit(),
        12 => c.fpu_status &= 0x7f00,
        13 => c.fpu_control = a as u16,
        14 => c.fstenv(operand(a, 28)),
        15 => c.fldenv(operand(a, 28)),
        16 => c.fsave(operand(a, 108)),
        17 => c.frstor(operand(a, 108)),
        _ => fatal(&format!("native code: x87 operation {code:#x}")),
    }
}

/// `rep movs` / `rep stos` in one go, as the CPU's effect: forwards, a block at once unless the
/// destination lies within what is still to be read (which repeats a pattern); else one element
/// after the other.
unsafe extern "C" fn h_string(c: *mut Cpu, code: u32) {
    let c = &mut *c;
    let (size, fill) = (code & 15, code & 16 != 0);
    let count = c.r[ECX];
    let (from, to) = (c.r[ESI], c.r[EDI]);
    let total = u64::from(count) * u64::from(size);
    let inside = |a: u32| u64::from(a) + total <= 1 << 32;
    let overlaps = !fill && to.wrapping_sub(from) != 0 && u64::from(to.wrapping_sub(from)) < total;
    let step = if c.df != 0 { size.wrapping_neg() } else { size };
    if c.df == 0 && inside(to) && (fill || inside(from)) && !overlaps {
        let dest = c.mem.wrapping_add(to as usize);
        if !fill {
            std::ptr::copy(c.mem.wrapping_add(from as usize), dest, total as usize);
        } else {
            let value = c.r[EAX];
            match size {
                1 => std::ptr::write_bytes(dest, value as u8, count as usize),
                2 => (0..count as usize)
                    .for_each(|i| dest.cast::<u16>().add(i).write_unaligned(value as u16)),
                _ => (0..count as usize)
                    .for_each(|i| dest.cast::<u32>().add(i).write_unaligned(value)),
            }
        }
    } else {
        for i in 0..count {
            let offset = step.wrapping_mul(i);
            let source = c.mem.wrapping_add(from.wrapping_add(offset) as usize);
            let dest = c.mem.wrapping_add(to.wrapping_add(offset) as usize);
            let value = if fill {
                c.r[EAX]
            } else {
                match size {
                    1 => u32::from(source.read()),
                    2 => u32::from(source.cast::<u16>().read_unaligned()),
                    _ => source.cast::<u32>().read_unaligned(),
                }
            };
            match size {
                1 => dest.write(value as u8),
                2 => dest.cast::<u16>().write_unaligned(value as u16),
                _ => dest.cast::<u32>().write_unaligned(value),
            }
        }
    }
    let moved = step.wrapping_mul(count);
    if !fill {
        c.r[ESI] = from.wrapping_add(moved);
    }
    c.r[EDI] = to.wrapping_add(moved);
    c.r[ECX] = 0;
}

unsafe extern "C" fn h_mmx(_c: *mut Cpu, op: u32, a: u64, b: u64) -> u64 {
    mmx::apply(op, a, b).unwrap_or_else(|| fatal(&format!("native code: MMX operation {op}")))
}

struct Helpers([*const (); 9]);
// SAFETY: function addresses, never written after they are made.
unsafe impl Send for Helpers {}
unsafe impl Sync for Helpers {}

fn helpers() -> &'static Helpers {
    static HELPERS: OnceLock<Helpers> = OnceLock::new();
    HELPERS.get_or_init(|| {
        Helpers([
            h_dispatch as *const (),
            h_trap as *const (),
            h_cpuid as *const (),
            h_rdtsc as *const (),
            h_fpu as *const (),
            h_fstsw as *const (),
            h_point as *const (),
            h_mmx as *const (),
            h_string as *const (),
        ])
    })
}

/// Give `c` the fields native code needs (every `Cpu`).
pub fn bind(c: &mut Cpu) {
    c.mem = mem::base();
    c.helpers = helpers().0.as_ptr();
}

/// The blob's target id for this build (rc-emit-native's `Target`), and its name.
const TARGET: (u32, Option<&str>) = if cfg!(target_family = "wasm") {
    (5, Some("wasm32"))
} else if cfg!(target_arch = "x86_64") {
    if cfg!(windows) {
        (2, Some("x86_64-windows"))
    } else {
        (1, Some("x86_64-sysv"))
    }
} else if cfg!(target_arch = "aarch64") {
    if cfg!(target_vendor = "apple") {
        (3, Some("arm64-apple"))
    } else {
        (4, Some("arm64-linux"))
    }
} else {
    (0, None)
};

pub fn target() -> Option<&'static str> {
    TARGET.1
}

/// Executable memory holding a copy of `src`.
#[cfg(all(unix, not(target_os = "emscripten")))]
fn map_code(src: &[u8]) -> Option<*const u8> {
    let jit = cfg!(all(target_os = "macos", target_arch = "aarch64"));
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    let (prot, extra) = (
        libc::PROT_READ | libc::PROT_WRITE | libc::PROT_EXEC,
        libc::MAP_JIT,
    );
    #[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
    let (prot, extra) = (libc::PROT_READ | libc::PROT_WRITE, 0);
    // SAFETY: a new anonymous mapping, filled and then made executable.
    unsafe {
        let p = libc::mmap(
            std::ptr::null_mut(),
            src.len(),
            prot,
            libc::MAP_PRIVATE | libc::MAP_ANON | extra,
            -1,
            0,
        );
        if p == libc::MAP_FAILED {
            return None;
        }
        #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
        libc::pthread_jit_write_protect_np(0);
        std::ptr::copy_nonoverlapping(src.as_ptr(), p.cast(), src.len());
        #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
        libc::pthread_jit_write_protect_np(1);
        if !jit && libc::mprotect(p, src.len(), libc::PROT_READ | libc::PROT_EXEC) != 0 {
            return None;
        }
        flush(p.cast(), src.len());
        Some(p.cast_const().cast())
    }
}

#[cfg(all(unix, not(target_os = "emscripten")))]
unsafe fn flush(p: *mut u8, len: usize) {
    #[cfg(target_arch = "aarch64")]
    {
        #[cfg(target_vendor = "apple")]
        extern "C" {
            fn sys_icache_invalidate(p: *mut std::ffi::c_void, len: usize);
        }
        #[cfg(target_vendor = "apple")]
        sys_icache_invalidate(p.cast(), len);
        #[cfg(not(target_vendor = "apple"))]
        flush_lines(p as usize, len);
    }
    let _ = (p, len);
}

/// Make `len` bytes of new code at `start` what the processor fetches: the data cache written
/// back, the instruction cache emptied. Written out here: C compilers call `__clear_cache` of
/// their runtime library for it, which an Android library is not linked with.
#[cfg(all(
    unix,
    target_arch = "aarch64",
    not(target_vendor = "apple"),
    not(target_os = "emscripten")
))]
unsafe fn flush_lines(start: usize, len: usize) {
    use std::arch::asm;
    let kind: u64;
    asm!("mrs {}, ctr_el0", out(reg) kind);
    // The smallest line of each cache, in bytes.
    let data = 4usize << ((kind >> 16) & 0xf);
    let code = 4usize << (kind & 0xf);
    let end = start + len;
    for line in (start & !(data - 1)..end).step_by(data) {
        asm!("dc cvau, {}", in(reg) line);
    }
    asm!("dsb ish");
    for line in (start & !(code - 1)..end).step_by(code) {
        asm!("ic ivau, {}", in(reg) line);
    }
    asm!("dsb ish", "isb");
}

#[cfg(windows)]
fn map_code(src: &[u8]) -> Option<*const u8> {
    use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
    use windows_sys::Win32::System::Memory::{
        VirtualAlloc, VirtualProtect, MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READ, PAGE_READWRITE,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    // SAFETY: a new allocation, filled and then made executable.
    unsafe {
        let p = VirtualAlloc(
            std::ptr::null(),
            src.len(),
            MEM_RESERVE | MEM_COMMIT,
            PAGE_READWRITE,
        );
        if p.is_null() {
            return None;
        }
        std::ptr::copy_nonoverlapping(src.as_ptr(), p.cast(), src.len());
        let mut old = 0;
        if VirtualProtect(p, src.len(), PAGE_EXECUTE_READ, &mut old) == 0 {
            return None;
        }
        FlushInstructionCache(GetCurrentProcess(), p, src.len());
        Some(p.cast_const().cast())
    }
}

#[cfg(target_os = "emscripten")]
fn map_code(_src: &[u8]) -> Option<*const u8> {
    None
}

/// Reading the blob's tables.
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn bytes(&mut self, n: usize) -> Result<&'a [u8], String> {
        let (a, rest) = self
            .0
            .split_at_checked(n)
            .ok_or("native code is damaged (tables)")?;
        self.0 = rest;
        Ok(a)
    }

    fn u32(&mut self) -> Result<u32, String> {
        let b = self.bytes(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn string(&mut self, n: u32) -> Result<String, String> {
        Ok(String::from_utf8_lossy(self.bytes(n as usize)?).into_owned())
    }
}

/// Map a blob; `wasm_table_base` is the first function-table slot of a browser's module.
pub fn open(blob: &[u8], wasm_table_base: u32) -> Result<Image, String> {
    open_with(blob, wasm_table_base, map_code)
}

/// Read a blob; `place` gives its code's address in executable memory.
fn open_with(
    blob: &[u8],
    wasm_table_base: u32,
    place: impl FnOnce(&[u8]) -> Option<*const u8>,
) -> Result<Image, String> {
    if blob.len() < 48 || &blob[..8] != b"RCNATIVE" {
        return Err("not native code from recomp".to_string());
    }
    let mut head = Reader(&blob[8..48]);
    let version = head.u32()?;
    if version != 1 {
        return Err(format!(
            "native code of format {version} (this runtime reads 1)"
        ));
    }
    let target = head.u32()?;
    if target != TARGET.0 {
        return Err(format!(
            "native code for another machine (target {target}, this is {})",
            TARGET.0
        ));
    }
    if head.u32()? as usize != std::mem::offset_of!(Cpu, mem)
        || head.u32()? as usize != std::mem::offset_of!(Cpu, helpers)
    {
        return Err("native code for another runtime version (CPU state layout differs)".into());
    }
    let (nfuncs, ntraps, nmods) = (head.u32()?, head.u32()?, head.u32()?);
    let (code_at, mut code_size) = (head.u32()? as usize, head.u32()? as usize);
    if code_at < 48 || nfuncs == 0 || blob.len() < code_at || blob.len() - code_at < code_size {
        return Err("native code is damaged (sizes)".into());
    }
    let wasm = cfg!(target_family = "wasm");
    let code = if wasm {
        if code_size != 0 {
            return Err("native code is damaged (code in a module's tables)".into());
        }
        code_size = nfuncs as usize;
        std::ptr::null()
    } else {
        place(&blob[code_at..code_at + code_size]).ok_or("cannot map native code executable")?
    };
    let mut r = Reader(&blob[48..code_at]);
    let mut table: Vec<FnEntry> = Vec::new();
    for _ in 0..nfuncs {
        let (addr, off) = (r.u32()?, r.u32()?);
        if off as usize >= code_size || table.last().is_some_and(|l| addr <= l.addr) {
            return Err("native code is damaged (function table)".into());
        }
        let at = if wasm {
            wasm_table_base.wrapping_add(off) as usize
        } else {
            code as usize + off as usize
        };
        // SAFETY: the offset of a function in the mapped code (or its slot in the module's
        // table), compiled as `GuestFn`.
        let f = unsafe { std::mem::transmute::<usize, GuestFn>(at) };
        table.push(FnEntry { addr, f });
    }
    let mut msgs = Vec::new();
    for _ in 0..ntraps {
        let (addr, n, len) = (r.u32()?, r.u32()?, r.u32()?);
        msgs.push((addr, n, r.string(len)?));
    }
    let mut modules = Vec::new();
    for _ in 0..nmods {
        let len = r.u32()?;
        modules.push(CString::new(r.string(len)?).map_err(|_| "native code is damaged (names)")?);
    }
    traps().extend(msgs);
    Ok(Image {
        table: table.leak(),
        modules,
        code,
        code_size,
    })
}

static LOADED: OnceLock<Vec<CString>> = OnceLock::new();

/// Map a blob and make it the program's lifted code.
pub fn load(blob: &[u8], wasm_table_base: u32) -> Result<(), String> {
    if LOADED.get().is_some() {
        return Err("native code is already loaded".into());
    }
    start(open(blob, wasm_table_base)?);
    Ok(())
}

fn start(image: Image) {
    dispatch::clear_lifted();
    dispatch::add_lifted(image.table);
    let _ = LOADED.set(image.modules);
}

/// Make a blob that lies in executable memory already the program's lifted code. iOS runs only
/// what the program was signed with, so there the code is in a section of the program
/// ([`section_blob`]).
///
/// # Safety
/// The blob is in memory that is executable and stays so.
pub unsafe fn load_in_place(blob: &'static [u8]) -> Result<(), String> {
    if LOADED.get().is_some() {
        return Err("native code is already loaded".into());
    }
    start(open_with(blob, 0, |code| Some(code.as_ptr()))?);
    Ok(())
}

/// The blob `name` in the section of a program that rc-convert's `macho` filled (the format is
/// described there); `None` also where it is empty.
pub fn section_blob<'a>(section: &'a [u8], name: &str) -> Option<&'a [u8]> {
    const NAME: usize = 64;
    let mut r = Reader(section);
    if r.bytes(8).ok()? != b"RCCODES\0" {
        return None;
    }
    for _ in 0..r.u32().ok()? {
        let known = r.bytes(NAME).ok()?;
        let (at, len) = (r.u32().ok()? as usize, r.u32().ok()? as usize);
        if known.split(|&b| b == 0).next() == Some(name.as_bytes()) {
            return section.get(at..at.checked_add(len)?);
        }
    }
    None
}

pub fn loaded() -> bool {
    LOADED.get().is_some()
}

/// The DLLs whose code the loaded blob holds.
pub fn modules() -> Option<&'static [CString]> {
    LOADED.get().map(Vec::as_slice)
}

/// The function-table slots of the helpers, which a browser's module imports.
pub fn helper_slots() -> [u32; 9] {
    helpers().0.map(|p| p as usize as u32)
}
