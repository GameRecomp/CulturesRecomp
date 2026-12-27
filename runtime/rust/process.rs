// SPDX-License-Identifier: MIT
//! The process: the executable and the lifted DLLs mapped into guest memory, their imports
//! bound, the main thread's stack, TIB and PEB, and the call of the entry point.
//!
//! An image goes to its preferred base (executables without relocations are never moved) or,
//! for a DLL lifted elsewhere, to that base with its relocations applied.

use crate::cpu::{Cpu, ESP};
use crate::dispatch::{self, FnEntry};
use crate::log::{fatal, trace};
use crate::{fault, hostfs, imports, mem, native, thread, vm};
use std::ffi::{c_char, CStr};
use std::sync::atomic::{AtomicPtr, AtomicU32, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

pub const PROC_DATA: u32 = 0x0001_0000;
const PROC_DATA_SIZE: u32 = 0x0001_0000;
/// The last page of the process data belongs to the game patches' variables.
pub const PATCH_VARS: u32 = 0x0001_f000;
const STACK_LO: u32 = 0x0011_0000;
const STACK_SIZE: u32 = 0x0010_0000;
const TIB_ADDR: u32 = 0x7ffd_e000;
const PEB_ADDR: u32 = 0x7ffd_f000;
/// What the entry point returns to; reaching it ends the process.
const EXIT_RETURN: u32 = 0xefff_fff8;

/// One binary whose lifted C the program contains.
#[repr(C)]
pub struct LiftedBinary {
    pub file: *const c_char,
    /// Where it was lifted: 0 for its preferred base.
    pub base: u32,
    pub table: *const FnEntry,
    pub count: u32,
}

/// What [`run`] runs; `rc_config` of `rc/process.h`.
#[repr(C)]
pub struct Config {
    pub id: *const c_char,
    pub game_dir: *const c_char,
    pub user_dir: *const c_char,
    pub exe: *const c_char,
    pub guest_dir: *const c_char,
    pub args: *const c_char,
    /// Called before the image is loaded: HLE modules and patches register here.
    pub setup: Option<unsafe extern "C" fn()>,
    /// Called once the images are in guest memory, before any of their code runs.
    pub loaded: Option<unsafe extern "C" fn()>,
    /// The lifted C, or null for native code.
    pub lifted: *const LiftedBinary,
    pub nlifted: u32,
}

#[no_mangle]
pub static rc_cfg: AtomicPtr<Config> = AtomicPtr::new(std::ptr::null_mut());

/// `rc_process` of `rc/process.h`.
#[repr(C)]
pub struct ProcessInfo {
    pub image_base: AtomicU32,
    pub image_size: AtomicU32,
    pub entry: AtomicU32,
    pub stack_base: AtomicU32,
    pub stack_limit: AtomicU32,
    pub tib: AtomicU32,
    pub peb: AtomicU32,
    pub cmdline: AtomicU32,
    pub module_path: AtomicU32,
}

#[no_mangle]
pub static rc_proc: ProcessInfo = ProcessInfo {
    image_base: AtomicU32::new(0),
    image_size: AtomicU32::new(0),
    entry: AtomicU32::new(0),
    stack_base: AtomicU32::new(0),
    stack_limit: AtomicU32::new(0),
    tib: AtomicU32::new(0),
    peb: AtomicU32::new(0),
    cmdline: AtomicU32::new(0),
    module_path: AtomicU32::new(0),
};

/// A loaded image; `rc_module` of `rc/process.h`.
#[repr(C)]
pub struct Module {
    pub name: [u8; 64],
    pub base: u32,
    pub size: u32,
    pub entry: u32,
    pub is_dll: i32,
}

/// A module and its exports: (name, ordinal, address).
pub struct Loaded {
    pub module: Module,
    exports: Vec<(Option<Vec<u8>>, u32, u32)>,
}

static MODULES: Mutex<Vec<&'static Loaded>> = Mutex::new(Vec::new());

pub fn modules() -> Vec<&'static Loaded> {
    MODULES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
}

/// A file name without its directory and a `.dll` ending, in lower case.
fn short_name(name: &[u8]) -> Vec<u8> {
    let name = name.rsplit(|&b| b == b'\\').next().unwrap_or(name);
    let mut n = name.to_ascii_lowercase();
    if n.len() > 4 && n.ends_with(b".dll") {
        n.truncate(n.len() - 4);
    }
    n
}

impl Loaded {
    pub fn name(&self) -> &[u8] {
        let n = &self.module.name;
        &n[..n.iter().position(|&b| b == 0).unwrap_or(n.len())]
    }

    /// An export's address, by name or `#ordinal`.
    pub fn export(&self, name: &[u8]) -> Option<u32> {
        if let Some(o) = name.strip_prefix(b"#") {
            let o: u32 = std::str::from_utf8(o).ok()?.parse().ok()?;
            return self.exports.iter().find(|e| e.1 == o).map(|e| e.2);
        }
        self.exports
            .iter()
            .find(|e| e.0.as_deref() == Some(name))
            .map(|e| e.2)
    }
}

/// A loaded module by file name ("binkw32", "BINKW32.DLL").
pub fn find_module(name: &[u8]) -> Option<&'static Loaded> {
    let want = short_name(name);
    modules().into_iter().find(|m| short_name(m.name()) == want)
}

static PROC_NEXT: AtomicU32 = AtomicU32::new(PROC_DATA);

/// A small guest allocation that lives as long as the process.
pub fn alloc(size: u32) -> u32 {
    let size = size.next_multiple_of(16);
    let a = PROC_NEXT.fetch_add(size, Relaxed);
    if a + size > PATCH_VARS {
        fatal("process data area full");
    }
    a
}

pub fn alloc_str(s: &[u8]) -> u32 {
    let a = alloc(s.len() as u32 + 1);
    // SAFETY: the allocation just made.
    unsafe {
        let d = mem::slice(a, s.len() + 1);
        d[..s.len()].copy_from_slice(s);
        d[s.len()] = 0;
    }
    a
}

/// Leave the process (`ExitProcess`).
pub fn exit(code: u32) -> ! {
    crate::profile::finish();
    // SAFETY: flushing every C stream has no requirements.
    #[cfg(all(unix, not(target_family = "wasm")))]
    unsafe {
        libc::fflush(std::ptr::null_mut());
    }
    std::process::exit(code as i32)
}

/// Map the PE image in `file` as module `name`, at `want_base` (0: its preferred base).
fn load_image(name: &[u8], file: &[u8], want_base: u32) -> &'static Loaded {
    let label = String::from_utf8_lossy(name).into_owned();
    let pe = rc_pe::parse(file).unwrap_or_else(|e| fatal(&format!("{label}: {e}")));
    let base = if want_base != 0 {
        want_base
    } else {
        pe.image_base
    };
    let size = pe.size_of_image;
    if vm::alloc(base, size, true) != base {
        fatal(&format!("cannot place {label} at {base:#010x}"));
    }
    // SAFETY: the reservation just committed; nothing runs in it yet.
    let image = unsafe { mem::slice(base, size as usize) };
    let headers = pe
        .sections
        .iter()
        .map(|s| s.raw_offset)
        .filter(|&o| o > 0)
        .min()
        .unwrap_or(0x400) as usize;
    let headers = headers.min(file.len()).min(image.len());
    image[..headers].copy_from_slice(&file[..headers]);
    for s in &pe.sections {
        let n = if s.virtual_size == 0 {
            s.raw_size
        } else {
            s.raw_size.min(s.virtual_size)
        } as usize;
        let (off, rva) = (s.raw_offset as usize, s.virtual_address as usize);
        match (file.get(off..off + n), image.get_mut(rva..rva + n)) {
            (Some(from), Some(to)) => to.copy_from_slice(from),
            _ => fatal(&format!("{label}: section {} out of range", s.name)),
        }
    }
    let delta = base.wrapping_sub(pe.image_base);
    if delta != 0 {
        if pe.relocs.is_empty() {
            fatal(&format!(
                "{label} has no relocations and cannot be loaded at {base:#010x}"
            ));
        }
        for &rva in &pe.relocs {
            if u64::from(rva) + 4 > u64::from(size) {
                fatal(&format!(
                    "{label}: relocation outside the image at {rva:#x}"
                ));
            }
            mem::st32(base + rva, mem::ld32(base + rva).wrapping_add(delta));
        }
    }
    // Bind the imports: a lifted module's export, or a reserved address.
    for dll in &pe.imports {
        let lifted = find_module(dll.dll.as_bytes());
        for f in &dll.functions {
            let func = match &f.name {
                rc_pe::ImportName::Name { name, .. } => name.clone(),
                rc_pe::ImportName::Ordinal(o) => format!("#{o}"),
            };
            let addr = match lifted {
                Some(m) => m.export(func.as_bytes()).unwrap_or_else(|| {
                    fatal(&format!(
                        "{label} imports {}!{func}, which it does not export",
                        dll.dll
                    ))
                }),
                None => imports::address(&dll.dll, &func),
            };
            mem::st32(base + f.iat_rva, addr);
        }
    }
    let mut module = Module {
        name: [0; 64],
        base,
        size,
        entry: if pe.entry_rva != 0 {
            base + pe.entry_rva
        } else {
            0
        },
        is_dll: i32::from(pe.is_dll()),
    };
    let n = name.len().min(63);
    module.name[..n].copy_from_slice(&name[..n]);
    let loaded = Box::leak(Box::new(Loaded {
        module,
        exports: pe
            .exports
            .iter()
            .map(|e| {
                let name = e.name.as_ref().map(|n| n.as_bytes().to_vec());
                (name, e.ordinal, base + e.rva)
            })
            .collect(),
    }));
    MODULES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .push(loaded);
    loaded
}

/// `RC_TRACE=exports`: the exports of the lifted DLLs.
static TRACED: OnceLock<Vec<(u32, String)>> = OnceLock::new();

unsafe extern "C" fn export_hook(c: *mut Cpu, target: u32) {
    let Some(t) = TRACED.get().and_then(|t| t.iter().find(|t| t.0 == target)) else {
        return;
    };
    let sp = (*c).r[ESP];
    let a = |k: u32| mem::ld32(sp + 4 * k);
    eprintln!(
        "[export] {}({:#x}, {:#x}, {:#x}, {:#x}) from {:#010x}",
        t.1,
        a(1),
        a(2),
        a(3),
        a(4),
        a(0)
    );
}

fn trace_exports() {
    TRACED.get_or_init(|| {
        modules()
            .iter()
            .filter(|m| m.module.is_dll != 0)
            .flat_map(|m| &m.exports)
            .filter_map(|e| Some((e.2, String::from_utf8_lossy(e.0.as_ref()?).into_owned())))
            .collect()
    });
    dispatch::set_call_hook(Some(export_hook));
}

unsafe fn c_bytes<'a>(p: *const c_char) -> &'a [u8] {
    if p.is_null() {
        &[]
    } else {
        CStr::from_ptr(p).to_bytes()
    }
}

fn load_file(game_dir: &[u8], name: &[u8], want_base: u32) -> &'static Loaded {
    let label = String::from_utf8_lossy(name).into_owned();
    let path = hostfs::resolve(game_dir, name, false)
        .map(|p| hostfs::path(&p))
        .filter(|p| hostfs::stat(p).is_some())
        .unwrap_or_else(|| {
            fatal(&format!(
                "{label} not found in \"{}\": pass the installed game's directory as the first argument",
                String::from_utf8_lossy(game_dir)
            ))
        });
    let file = hostfs::read(&path)
        .unwrap_or_else(|e| fatal(&format!("cannot read {}: {e}", path.display())));
    load_image(name, &file, want_base)
}

/// Run the program; its exit code.
///
/// # Safety
/// `cfg` and everything it points to live as long as the process.
pub unsafe fn run(cfg: &'static Config) -> i32 {
    rc_cfg.store(std::ptr::from_ref(cfg).cast_mut(), Relaxed);
    // iOS gives a program on a smaller device less address space than that: then the lower half,
    // which holds all the program allocates (as in a browser).
    let reserved = mem::reserve(1 << 32) || (cfg!(target_os = "ios") && mem::reserve(1 << 31));
    if !reserved {
        fatal("cannot reserve the guest address space");
    }
    fault::install();
    crate::profile::start();
    if vm::alloc(PROC_DATA, PROC_DATA_SIZE, true) != PROC_DATA {
        fatal("cannot set up the process data area");
    }
    if let Some(setup) = cfg.setup {
        setup();
    }
    let game_dir = c_bytes(cfg.game_dir);
    let exe_name = c_bytes(cfg.exe);
    let lifted: &[LiftedBinary] = if cfg.lifted.is_null() {
        &[]
    } else {
        std::slice::from_raw_parts(cfg.lifted, cfg.nlifted as usize)
    };
    // The DLLs lifted with the program first, so that the executable's imports from them bind
    // to their code.
    if cfg.lifted.is_null() {
        // "name" loads at the DLL's preferred base, "name@hex" at that base (a DLL the
        // recompiler rebased).
        let load = |m: &[u8]| {
            let mut parts = m.splitn(2, |&b| b == b'@');
            let name = parts.next().unwrap_or_default();
            let base = parts
                .next()
                .and_then(|h| u32::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok())
                .unwrap_or(0);
            load_file(game_dir, name, base);
        };
        for m in native::modules().unwrap_or_default() {
            load(m.to_bytes());
        }
    } else {
        for b in lifted {
            let file = c_bytes(b.file);
            if short_name(file) != short_name(exe_name) {
                load_file(game_dir, file, b.base);
            }
        }
    }
    let exe = &load_file(game_dir, exe_name, 0).module;
    let p = &rc_proc;
    p.image_base.store(exe.base, Relaxed);
    p.image_size.store(exe.size, Relaxed);
    p.entry.store(exe.entry, Relaxed);

    // Process data the API hands out.
    let path = [c_bytes(cfg.guest_dir), b"\\", exe_name].concat();
    p.module_path.store(alloc_str(&path), Relaxed);
    let args = c_bytes(cfg.args);
    let mut cmdline = [&b"\""[..], &path, b"\""].concat();
    if !args.is_empty() {
        cmdline.push(b' ');
        cmdline.extend_from_slice(args);
    }
    p.cmdline.store(alloc_str(&cmdline), Relaxed);

    // The main thread: stack, TIB and PEB.
    if vm::alloc(STACK_LO, STACK_SIZE, true) != STACK_LO
        || vm::alloc(TIB_ADDR & !(vm::GRANULE - 1), vm::GRANULE, true) == 0
    {
        fatal("cannot set up the main thread");
    }
    let top = STACK_LO + STACK_SIZE;
    p.stack_limit.store(STACK_LO, Relaxed);
    p.stack_base.store(top, Relaxed);
    p.tib.store(TIB_ADDR, Relaxed);
    p.peb.store(PEB_ADDR, Relaxed);
    mem::st32(TIB_ADDR, 0xffff_ffff); // no exception handler
    mem::st32(TIB_ADDR + 0x04, top);
    mem::st32(TIB_ADDR + 0x08, STACK_LO);
    mem::st32(TIB_ADDR + 0x18, TIB_ADDR); // self
    mem::st32(TIB_ADDR + 0x20, 1); // process id
    mem::st32(TIB_ADDR + 0x24, 1); // thread id
    mem::st32(TIB_ADDR + 0x30, PEB_ADDR);
    mem::st32(PEB_ADDR + 0x08, exe.base);

    if let Some(loaded) = cfg.loaded {
        loaded();
    }
    if trace(c"imports") {
        imports::set_trace(true);
    }
    if trace(c"exports") {
        trace_exports();
    }
    // The lifted code: a loaded native blob (already in the dispatcher), or the C compiled in.
    if !cfg.lifted.is_null() {
        dispatch::clear_lifted();
        for b in lifted {
            if !dispatch::add_lifted(std::slice::from_raw_parts(b.table, b.count as usize)) {
                fatal("too many lifted binaries");
            }
        }
    }
    let cpu = Box::into_raw(Cpu::new(TIB_ADDR, top - 16));
    thread::init_main(cpu, TIB_ADDR);
    // DllMain(instance, DLL_PROCESS_ATTACH, 0) for each lifted DLL.
    for m in modules() {
        let m_ = &m.module;
        if m_.is_dll != 0
            && m_.entry != 0
            && imports::call_guest(cpu, m_.entry, &[m_.base, 1, 0]) == 0
        {
            fatal(&format!(
                "{} did not initialise",
                String::from_utf8_lossy(m.name())
            ));
        }
    }
    (*cpu).push32(EXIT_RETURN);
    dispatch::dispatch(cpu, exe.entry);
    // The entry point returned: the process ends with its result.
    (*cpu).r[crate::cpu::EAX] as i32
}
