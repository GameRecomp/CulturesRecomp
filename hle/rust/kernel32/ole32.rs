// SPDX-License-Identifier: MIT
//! ole32: COM with the classes HLE modules register ([`register_class`]). `CoInitialize` and
//! `CoUninitialize` succeed; `CoCreateInstance` of any other class finds none (what a program
//! sees on a PC without the component) and logs which class was asked for.

use crate::api::*;
use crate::host::ComCreate;
use rc_runtime::clock;
use std::ffi::{c_char, CStr};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::Mutex;

const E_NOINTERFACE: u32 = 0x8000_4002;
const REGDB_E_CLASSNOTREG: u32 = 0x8004_0154;

static CLASSES: Mutex<Vec<(Vec<u8>, ComCreate)>> = Mutex::new(Vec::new());

/// A class `CoCreateInstance` can make; `clsid` as "{XXXXXXXX-...}" in capitals.
pub fn register_class(clsid: &[u8], create: ComCreate) {
    lock(&CLASSES).push((clsid.to_vec(), create));
}

/// # Safety
/// `clsid` is a string.
#[no_mangle]
pub unsafe extern "C" fn rc_com_register(clsid: *const c_char, create: ComCreate) {
    register_class(CStr::from_ptr(clsid).to_bytes(), create);
}

fn guid(p: u32) -> String {
    let b = |i| ld8(p + i);
    let tail: String = (10..16).map(|i| format!("{:02X}", b(i))).collect();
    format!(
        "{{{:08X}-{:04X}-{:04X}-{:02X}{:02X}-{tail}}}",
        ld32(p),
        ld16(p + 4),
        ld16(p + 6),
        b(8),
        b(9)
    )
}

stdcall! {
    fn co_initialize(c, _reserved) { 0 }
    fn co_uninitialize(c) { 0 }
    fn co_create_instance(cpu, clsid, _outer, _context, iid, out) {
        let wanted = guid(clsid);
        let create = lock(&CLASSES).iter().find(|k| k.0 == wanted.as_bytes()).map(|k| k.1);
        if let Some(create) = create {
            let object = create(cpu, iid);
            if out != 0 {
                st32(out, object);
            }
            return if object != 0 { 0 } else { E_NOINTERFACE };
        }
        eprintln!("ole32: no class {wanted} (interface {})", guid(iid));
        if out != 0 {
            st32(out, 0);
        }
        REGDB_E_CLASSNOTREG
    }
    // A version-4 GUID from a counter mixed with the clock (unique within a run and across
    // runs, which is all programs use it for).
    fn co_create_guid(c, out) {
        static N: AtomicU64 = AtomicU64::new(0);
        let n = N.fetch_add(1, Relaxed) + 1;
        let time = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let mut t = clock::ticks_ms()
            .wrapping_mul(0x9e37_79b9_7f4a_7c15)
            .wrapping_add(n.wrapping_mul(0xbf58_476d_1ce4_e5b9))
            .wrapping_add(time);
        for i in 0..16 {
            t ^= t >> 31;
            t = t.wrapping_mul(0x94d0_49bb_1331_11eb);
            st8(out + i, (t >> 56) as u8);
        }
        st8(out + 7, (ld8(out + 7) & 0x0f) | 0x40);
        st8(out + 8, (ld8(out + 8) & 0x3f) | 0x80);
        0
    }
}

pub fn register_all() {
    register(
        "ole32.dll",
        &[
            ("CoCreateGuid", co_create_guid),
            ("CoInitialize", co_initialize),
            ("CoUninitialize", co_uninitialize),
            ("CoCreateInstance", co_create_instance),
        ],
    );
}
