// SPDX-License-Identifier: MIT
//! Runs test cases as translated code: the counterpart of `tools/difftest/ref32.rs`. The
//! programs come in a bundle named on the command line (a u32 count, then per program a u32 size
//! and its blob): native code, or, built with Emscripten and run by Node, WebAssembly modules,
//! instantiated against the harness's memory and function table as the web shell does. Input
//! and output are as described in `tools/difftest/case.rs`.

use std::io::{Read, Write};

use rc_runtime::cpu::Cpu;
use rc_runtime::dispatch::{self, FnEntry};
use rc_runtime::{mem, native};

#[path = "../../../../tools/difftest/case.rs"]
mod case;
use case::{CaseIn, CaseOut, CODE, CODE_MAX, WINDOW, WINDOW_SIZE};

#[cfg(not(target_os = "emscripten"))]
fn open(blob: &[u8]) -> Result<native::Image, String> {
    native::open(blob, 0)
}

#[cfg(target_os = "emscripten")]
fn open(blob: &[u8]) -> Result<native::Image, String> {
    extern "C" {
        fn rc_test_instantiate(
            bytes: *const u8,
            len: usize,
            helpers: *const u32,
            tables: *mut *const u8,
            tables_len: *mut usize,
        ) -> u32;
    }
    let helpers = native::helper_slots();
    let (mut tables, mut len) = (std::ptr::null(), 0);
    // SAFETY: the library's function (library_harness.js), which fills both.
    let (base, tables) = unsafe {
        let base = rc_test_instantiate(
            blob.as_ptr(),
            blob.len(),
            helpers.as_ptr(),
            &mut tables,
            &mut len,
        );
        (base, std::slice::from_raw_parts(tables, len))
    };
    native::open(tables, base)
}

struct Program {
    table: &'static [FnEntry],
    entry: usize,
}

fn u32_from(input: &mut impl Read) -> std::io::Result<u32> {
    let mut b = [0; 4];
    input.read_exact(&mut b)?;
    Ok(u32::from_le_bytes(b))
}

fn load(path: &str) -> Result<Vec<Program>, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
    let mut at = &bytes[..];
    let short = |_| format!("{path}: cut short");
    let count = u32_from(&mut at).map_err(short)?;
    (0..count)
        .map(|k| {
            let n = u32_from(&mut at).map_err(short)? as usize;
            let blob = at.get(..n).ok_or_else(|| format!("{path}: cut short"))?;
            at = &at[n..];
            let image = open(blob).map_err(|e| format!("program {k}: {e}"))?;
            let entry = image
                .table
                .iter()
                .position(|f| f.addr == CODE)
                .ok_or_else(|| format!("program {k} has no entry"))?;
            Ok(Program {
                table: image.table,
                entry,
            })
        })
        .collect()
}

/// A case or a result as its bytes.
///
/// # Safety
/// `T` is `repr(C)` without padding, any bytes of which are a `T`.
unsafe fn bytes<T>(of: &mut T) -> &mut [u8] {
    std::slice::from_raw_parts_mut((of as *mut T).cast(), size_of::<T>())
}

fn eflags(c: &Cpu) -> u32 {
    let flags = [
        (c.cf, 0),
        (c.pf, 2),
        (c.af, 4),
        (c.zf, 6),
        (c.sf, 7),
        (c.df, 10),
        (c.of, 11),
    ];
    // Bit 1 is always set, and IF, as user mode reads it.
    flags
        .iter()
        .fold(0x202, |f, &(v, bit)| f | u32::from(v) << bit)
}

fn set_eflags(c: &mut Cpu, f: u32) {
    let bit = |n: u32| (f >> n & 1) as u8;
    (c.cf, c.pf, c.af, c.zf) = (bit(0), bit(2), bit(4), bit(6));
    (c.sf, c.df, c.of) = (bit(7), bit(10), bit(11));
}

fn run() -> Result<(), String> {
    let path = std::env::args().nth(1).ok_or("harness BUNDLE")?;
    let programs = load(&path)?;
    let ready = mem::reserve(1 << 32)
        && mem::commit(CODE, CODE_MAX as u32)
        && mem::commit(WINDOW, WINDOW_SIZE as u32);
    if !ready {
        return Err("cannot set up guest memory".into());
    }
    let mut input = std::io::stdin().lock();
    let mut output = std::io::BufWriter::new(std::io::stdout().lock());
    let io = |e: std::io::Error| e.to_string();
    let count = u32_from(&mut input).map_err(io)?;
    // SAFETY: plain numbers and bytes.
    let (mut case, mut result): (Box<CaseIn>, Box<CaseOut>) =
        unsafe { (Box::new(std::mem::zeroed()), Box::new(std::mem::zeroed())) };
    for _ in 0..count {
        // SAFETY: both are `repr(C)` of numbers and bytes.
        input.read_exact(unsafe { bytes(&mut *case) }).map_err(io)?;
        let program = programs
            .get(case.program as usize)
            .ok_or("no such program")?;
        let memory = mem::base();
        // SAFETY: both ranges are committed.
        unsafe {
            std::ptr::copy_nonoverlapping(
                case.code.as_ptr(),
                memory.add(CODE as usize),
                case.code.len(),
            );
            std::ptr::copy_nonoverlapping(
                case.window.as_ptr(),
                memory.add(WINDOW as usize),
                WINDOW_SIZE,
            );
        }
        // SAFETY: a CPU of zeros, its pointers set by `bind`.
        let mut cpu: Cpu = unsafe { std::mem::zeroed() };
        native::bind(&mut cpu);
        cpu.r = case.regs;
        set_eflags(&mut cpu, case.eflags);
        dispatch::clear_lifted();
        dispatch::add_lifted(program.table);
        // SAFETY: the program's entry, on a bound CPU and its memory.
        unsafe { (program.table[program.entry].f)(&mut cpu) };
        result.regs = cpu.r;
        result.eflags = eflags(&cpu);
        // SAFETY: the committed window.
        unsafe {
            std::ptr::copy_nonoverlapping(
                memory.add(WINDOW as usize),
                result.window.as_mut_ptr(),
                WINDOW_SIZE,
            );
        }
        // SAFETY: as above.
        output
            .write_all(unsafe { bytes(&mut *result) })
            .map_err(io)?;
    }
    output.flush().map_err(io)
}

fn main() -> std::process::ExitCode {
    match run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("harness: {e}");
            std::process::ExitCode::from(2)
        }
    }
}
