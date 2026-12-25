// SPDX-License-Identifier: MIT
//! Guest memory, the heap, x87, the dispatch tables and guest threads. One test: they share the
//! one guest address space.

use crate::cpu::{Cpu, EAX, ESP};
use crate::dispatch::{self, FnEntry};
use crate::{mem, thread, vm, x87};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

fn memory() {
    assert!(mem::reserve(64 << 20));
    assert!(!mem::reserve(4096)); // only one region
    assert!(mem::commit(0x0040_0000, 0x2000));
    assert!(!mem::commit(0x03ff_f000, 0x2000)); // past the end
    assert_eq!(mem::ld32(0x0040_0000), 0);
    mem::st32(0x0040_0001, 0x1122_3344); // unaligned
    assert_eq!(mem::ld8(0x0040_0001), 0x44);
    assert_eq!(mem::ld16(0x0040_0003), 0x1122);
    assert_eq!(mem::ld32(0x0040_0001), 0x1122_3344);
    mem::release();
    assert!(mem::base().is_null());
}

fn allocations() {
    assert!(mem::reserve(1 << 32));
    // Reservations: fixed, anywhere, overlapping, released.
    assert_eq!(vm::alloc(0x0040_0000, 0x1234, true), 0x0040_0000);
    assert_eq!(vm::alloc(0x0040_0000, 0x1000, false), 0); // taken
    let a = vm::alloc(0, 0x20000, false);
    assert!(a >= 0x0070_0000 && a % 0x10000 == 0);
    assert!(!vm::committed(a, 1));
    assert!(vm::commit(a + 0x1000, 0x2000));
    assert!(vm::committed(a + 0x1000, 0x2000));
    assert!(!vm::committed(a, 0x2000));
    mem::st32(a + 0x1000, 0xfeed_face);
    vm::decommit(a + 0x1000, 0x1000);
    assert!(vm::commit(a + 0x1000, 0x1000));
    assert_eq!(mem::ld32(a + 0x1000), 0); // recommitted memory is zero
    let b = vm::alloc(0, 0x10000, true);
    assert_eq!(b, a + 0x20000);
    assert!(vm::release(a));
    assert_eq!(vm::alloc(0, 0x10000, false), a); // first fit reuses the gap

    // The heap.
    let p = vm::heap_alloc(0, 10, true);
    assert!(p % 8 == 0 && vm::heap_size(p) == Some(10));
    assert_eq!(mem::ld32(p), 0);
    let q = vm::heap_alloc(0, 10, false);
    assert_ne!(q, p);
    vm::heap_free(p);
    assert_eq!(vm::heap_alloc(0, 12, false), p); // same class: reused
    assert!(vm::heap_owns(q) && !vm::heap_owns(q + 4));
    mem::st32(q, 0x1122_3344);
    let r = vm::heap_realloc(q, 5000, true, false);
    assert!(r != 0 && mem::ld32(r) == 0x1122_3344 && vm::heap_size(r) == Some(5000));
    assert_eq!(mem::ld32(r + 4996), 0);
    assert!(!vm::heap_owns(q));
    let big = vm::heap_alloc(0, 1 << 20, true);
    assert_eq!(vm::heap_size(big), Some(1 << 20));
    assert_eq!(vm::heap_realloc(big, 2 << 20, false, true), 0); // cannot grow in place
    vm::heap_free(big);
    assert!(!vm::heap_owns(big));

    // Heaps reuse only their own blocks, and a block stays in its heap.
    let h1 = vm::heap_alloc(1, 400, false);
    mem::st32(h1 + 0x100, 0xeded_eded);
    vm::heap_free(h1);
    let h2 = vm::heap_alloc(2, 400, false);
    assert_ne!(h2, h1);
    assert_eq!(mem::ld32(h2 + 0x100), 0);
    assert_eq!(vm::heap_alloc(1, 400, false), h1);
    let moved = vm::heap_realloc(h2, 3000, false, false);
    assert!(moved != 0 && moved != h2);
    assert_eq!(vm::heap_alloc(2, 400, false), h2); // freed into heap 2
    vm::heap_free(moved);
    assert_ne!(vm::heap_alloc(1, 3000, false), moved);
    assert_eq!(vm::heap_alloc(2, 3000, false), moved); // realloc kept heap 2
    assert_ne!(vm::heap_alloc(vm::HEAPS + 5, 16, false), 0); // unknown heap: heap 0
}

fn floating_point() {
    let mut cpu = Cpu::new(0, 0);
    let c = &mut *cpu;
    c.finit();
    assert_eq!((c.fpu_control, c.fpu_tag), (0x037f, 0xffff));
    // 80-bit round trips of exact doubles, and two known encodings.
    let mut buf = [0u8; 10];
    for v in [0.0f64, -0.0, 1.0, -2.5, 3.0e-300, 1.0e300, 123_456_789.125] {
        x87::st_f80(&mut buf, v);
        assert_eq!(x87::f80(&buf).to_bits(), v.to_bits());
    }
    x87::st_f80(&mut buf, 1.0);
    assert_eq!(
        (buf[7], u16::from_le_bytes([buf[8], buf[9]])),
        (0x80, 0x3fff)
    );
    x87::st_f80(&mut buf, f64::NEG_INFINITY);
    assert_eq!(u16::from_le_bytes([buf[8], buf[9]]), 0xffff);

    c.fpush(2.0);
    c.fpush(3.0);
    assert_eq!(c.top, 6);
    assert_eq!((c.st_get(0), c.st_get(1)), (3.0, 2.0));
    assert_eq!((c.fpu_tag >> 12) & 0xf, 0);
    assert_eq!(c.fstsw() & 0x3800, 6 << 11);

    // Conversions to integers by rounding mode, and the indefinite.
    for (control, value, want) in [
        (0x027f, 2.5, 2u32),
        (0x067f, -2.5, -3i32 as u32),
        (0x0a7f, -2.5, -2i32 as u32),
    ] {
        c.fpu_control = control;
        c.st_set(0, value);
        assert_eq!(c.fist(32) as u32, want);
    }
    c.fpu_control = 0x0e7f; // truncate
    c.st_set(0, 40000.0);
    assert_eq!((c.fist(16), c.fist(32)), (0x8000, 40000));
    c.st_set(0, f64::NAN);
    assert_eq!(c.fist(64), 0x8000_0000_0000_0000);

    // Single precision rounds results.
    c.fpu_control = 0x007f;
    c.st_set(0, 1.0);
    c.farith(4, 0, 3.0);
    assert_eq!(c.st_get(0), f64::from(1.0f32 / 3.0));

    // Comparisons set C3 C2 C0 (bits 14, 10, 8).
    c.st_set(0, 1.0);
    for (b, flags) in [(2.0, 0x0100), (1.0, 0x4000), (f64::NAN, 0x4500)] {
        c.fcom(b);
        assert_eq!(c.fpu_status & 0x4500, flags);
    }
}

const STEPS: u32 = 4;
static STEP: [AtomicU32; 2] = [AtomicU32::new(0), AtomicU32::new(0)];
static ID: [AtomicU32; 2] = [AtomicU32::new(0), AtomicU32::new(0)];
static TIB: [AtomicU32; 2] = [AtomicU32::new(0), AtomicU32::new(0)];
static OWN_STACK: AtomicU32 = AtomicU32::new(0);

/// A guest function: `worker(n)` records STEPS steps, sleeping n ms between them, and returns
/// 100 + n.
unsafe extern "C" fn worker(cpu: *mut Cpu) {
    let c = &mut *cpu;
    let n = mem::ld32(c.r[ESP] + 4);
    let k = (n - 1) as usize;
    ID[k].store(thread::id(), Relaxed);
    TIB[k].store(thread::tib(), Relaxed);
    let sp = c.r[ESP];
    if sp >= mem::ld32(thread::tib() + 8) && sp < mem::ld32(thread::tib() + 4) {
        OWN_STACK.fetch_add(1, Relaxed);
    }
    for _ in 0..STEPS {
        STEP[k].fetch_add(1, Relaxed);
        thread::sleep(n);
    }
    c.r[EAX] = 100 + n;
    c.r[ESP] += 8; // ret 4
}

fn threads() {
    static TABLE: [FnEntry; 1] = [FnEntry {
        addr: 0x0040_1000,
        f: worker,
    }];
    dispatch::clear_lifted();
    assert!(dispatch::add_lifted(&TABLE));
    assert!(dispatch::lookup(0x0040_1000).is_some() && dispatch::lookup(0x0040_1008).is_none());

    let main_cpu = Box::leak(Cpu::new(0, 0));
    let main_tib = vm::alloc(0, vm::GRANULE, true);
    thread::init_main(main_cpu, main_tib);
    assert_eq!(thread::id(), 1);
    let (h1, id1) = thread::create(0x0040_1000, 1, 0).expect("a thread");
    let (h2, id2) = thread::create(0x0040_1000, 2, 0).expect("a thread");
    assert!(h1 != h2 && (id1, id2) == (2, 3));
    // Nothing runs before the main thread gives way.
    assert_eq!(STEP[0].load(Relaxed) + STEP[1].load(Relaxed), 0);
    let ended = |h| thread::query(h).expect("a handle");
    for _ in 0..1000 {
        if ended(h1).0 && ended(h2).0 {
            break;
        }
        thread::sleep(1);
        assert_eq!(thread::id(), 1);
    }
    assert_eq!((ended(h1), ended(h2)), ((true, 101), (true, 102)));
    assert_eq!(
        (STEP[0].load(Relaxed), STEP[1].load(Relaxed)),
        (STEPS, STEPS)
    );
    assert_eq!(OWN_STACK.load(Relaxed), 2);
    assert_eq!((ID[0].load(Relaxed), ID[1].load(Relaxed)), (id1, id2));
    let tibs = [TIB[0].load(Relaxed), TIB[1].load(Relaxed)];
    assert!(tibs[0] != tibs[1] && !tibs.contains(&main_tib));
    assert_eq!(thread::tib(), main_tib);
    assert!(thread::query(0x1234).is_none());
}

#[test]
fn runtime() {
    memory();
    allocations();
    floating_point();
    threads();
}
