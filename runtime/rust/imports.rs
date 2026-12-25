// SPDX-License-Identifier: MIT
//! Imported functions: every one gets a reserved guest address, so the program's `call [IAT]`
//! and its vtable calls on COM objects land in the dispatcher, which runs the HLE function
//! registered for that DLL and name, or stops with the import's name.

use crate::cpu::{Cpu, EAX, ESP};
use crate::dispatch::{dispatch, GuestFn};
use crate::log::fatal;
use crate::mem;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard};

pub const BASE: u32 = 0xf000_0000;
const STRIDE: u32 = 16;
const MAX: usize = 4096;
/// Where a guest function called from the host returns to; it is never executed.
const CALLBACK_RETURN: u32 = 0xefff_fff0;

struct Slot {
    dll: String,
    name: String,
    f: Option<GuestFn>,
}

struct Imports {
    /// HLE functions by (DLL without `.dll`, lower case; name).
    defs: Vec<(String, String, GuestFn)>,
    slots: Vec<Slot>,
}

static IMPORTS: Mutex<Imports> = Mutex::new(Imports {
    defs: Vec::new(),
    slots: Vec::new(),
});
static TRACE: AtomicBool = AtomicBool::new(false);
/// The import being called, for the generic stubs.
static CURRENT: AtomicUsize = AtomicUsize::new(0);

fn imports() -> MutexGuard<'static, Imports> {
    IMPORTS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// "kernel32" and "KERNEL32.dll" are the same DLL.
fn dll_key(dll: &str) -> String {
    let mut d = dll.to_ascii_lowercase();
    if d.ends_with(".dll") {
        d.truncate(d.len() - 4);
    }
    d
}

impl Imports {
    fn find(&self, dll: &str, name: &str) -> Option<GuestFn> {
        let key = dll_key(dll);
        self.defs
            .iter()
            .find(|d| d.1 == name && d.0 == key)
            .map(|d| d.2)
    }
}

/// Make functions available to the loader and to `GetProcAddress`.
pub fn register(defs: impl IntoIterator<Item = (String, String, GuestFn)>) {
    let mut i = imports();
    i.defs.extend(
        defs.into_iter()
            .map(|(dll, name, f)| (dll_key(&dll), name, f)),
    );
    // Slots handed out before this registration may now have a function.
    for k in 0..i.slots.len() {
        if i.slots[k].f.is_none() {
            i.slots[k].f = i.find(&i.slots[k].dll, &i.slots[k].name);
        }
    }
}

/// The reserved address for `dll!name`, allocating one if needed.
pub fn address(dll: &str, name: &str) -> u32 {
    let mut i = imports();
    let key = dll_key(dll);
    let k = match i
        .slots
        .iter()
        .position(|s| s.name == name && dll_key(&s.dll) == key)
    {
        Some(k) => k,
        None => {
            if i.slots.len() == MAX {
                fatal("too many imports");
            }
            let f = i.find(dll, name);
            i.slots.push(Slot {
                dll: dll.to_string(),
                name: name.to_string(),
                f,
            });
            i.slots.len() - 1
        }
    };
    BASE + STRIDE * k as u32
}

pub fn implemented(dll: &str, name: &str) -> bool {
    imports().find(dll, name).is_some()
}

fn slot_of(i: &Imports, addr: u32) -> Option<usize> {
    let off = addr.checked_sub(BASE)?;
    let k = (off / STRIDE) as usize;
    (off % STRIDE == 0 && k < i.slots.len()).then_some(k)
}

/// Whether `addr` is a reserved import address.
pub fn is_address(addr: u32) -> bool {
    slot_of(&imports(), addr).is_some()
}

pub fn set_trace(on: bool) {
    TRACE.store(on, Ordering::Relaxed);
}

/// `RC_STOP_AT=DLL!name`: end the run, successfully, at the first call of an import (scripted
/// runs use it as their goal).
fn stop_check(s: &Slot) {
    static STOP: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    let stop = STOP.get_or_init(|| std::env::var("RC_STOP_AT").ok());
    if let Some((dll, name)) = stop.as_deref().and_then(|s| s.split_once('!')) {
        if name == s.name && dll_key(dll) == dll_key(&s.dll) {
            eprintln!("reached {}!{}", s.dll, s.name);
            crate::process::exit(0);
        }
    }
}

/// What the dispatcher runs for `addr`; `None` if it is no import address.
pub fn resolve(addr: u32) -> Option<GuestFn> {
    let i = imports();
    let k = slot_of(&i, addr)?;
    CURRENT.store(k, Ordering::Relaxed);
    stop_check(&i.slots[k]);
    Some(match i.slots[k].f {
        None => unimplemented,
        Some(_) if TRACE.load(Ordering::Relaxed) => traced,
        Some(f) => f,
    })
}

unsafe extern "C" fn unimplemented(c: *mut Cpu) {
    let (dll, name) = {
        let i = imports();
        let s = &i.slots[CURRENT.load(Ordering::Relaxed)];
        (s.dll.clone(), s.name.clone())
    };
    fatal(&format!(
        "unimplemented import {dll}!{name}, called from {:#010x}",
        mem::ld32((*c).r[ESP])
    ));
}

unsafe extern "C" fn traced(c: *mut Cpu) {
    let (dll, name, f) = {
        let i = imports();
        let s = &i.slots[CURRENT.load(Ordering::Relaxed)];
        (s.dll.clone(), s.name.clone(), s.f)
    };
    let sp = (*c).r[ESP];
    let a = |k: u32| mem::ld32(sp + 4 * k);
    eprintln!(
        "[import] {dll}!{name}({:#x}, {:#x}, {:#x}, {:#x}) from {:#010x}",
        a(1),
        a(2),
        a(3),
        a(4),
        a(0)
    );
    if let Some(f) = f {
        f(c);
    }
    eprintln!("[import]   = {:#x}", (*c).r[EAX]);
}

/// Call a guest stdcall function from the host: push the arguments, call, and return EAX.
///
/// # Safety
/// `c` is the calling guest thread's CPU and `f` a guest function taking `args`.
pub unsafe fn call_guest(c: *mut Cpu, f: u32, args: &[u32]) -> u32 {
    for &a in args.iter().rev() {
        (*c).push32(a);
    }
    (*c).push32(CALLBACK_RETURN);
    crate::timing::within(crate::timing::Part::Game, || dispatch(c, f));
    (*c).r[EAX]
}
