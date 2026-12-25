// SPDX-License-Identifier: MIT
//! The guest's virtual memory (reservations and commitment in 4 KiB pages, as `VirtualAlloc`
//! sees it) and the guest heap.
//!
//! Reservations go first-fit into the dynamic region. Pages are host-accessible once committed
//! and zeroed when decommitted, so committed memory reads as zero at first, as on Windows.
//!
//! The heap serves small blocks from size classes carved out of 1 MiB chunks, large ones as
//! reservations of their own. It is deterministic: the same calls give the same addresses.
//! Every heap (`HeapCreate`; 0 is the process heap) reuses only its own freed blocks, as
//! Windows' heaps do: a DLL with its own C runtime then never gets a block the program filled
//! and freed. (Northland's music driver reads a field of a new object that its constructor
//! leaves unset when it fails.)

use crate::mem;
use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard};

pub const PAGE: u32 = 0x1000;
pub const GRANULE: u32 = 0x10000;
pub const HEAPS: u32 = 32;

const DYN_LO: u32 = 0x0070_0000;
const DYN_HI: u32 = 0x7f00_0000;
const REGIONS_MAX: usize = 65536;

const CHUNK: u32 = 0x10_0000;
const SMALL_STEP: u32 = 16;
const SMALL_CLASSES: u32 = 64;
const MID_STEP: u32 = 1024;
const LARGE_CLASS: u32 = 127;
const HEADER: u32 = 8;
/// 'HP': marks a live block.
const LIVE: u32 = 0x4850_0000;

struct Vm {
    /// Base → size of every reservation.
    regions: BTreeMap<u32, u32>,
    /// One flag per 4 KiB page.
    committed: Vec<bool>,
    free: Vec<Vec<u32>>,
    chunk_next: u32,
    chunk_end: u32,
}

static VM: Mutex<Vm> = Mutex::new(Vm {
    regions: BTreeMap::new(),
    committed: Vec::new(),
    free: Vec::new(),
    chunk_next: 0,
    chunk_end: 0,
});

fn vm() -> MutexGuard<'static, Vm> {
    VM.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn zero(addr: u32, len: u32) {
    // SAFETY: committed pages (the callers') that only the calling guest thread uses now.
    unsafe { mem::slice(addr, len as usize).fill(0) }
}

fn pages(addr: u32, size: u32) -> std::ops::Range<usize> {
    let end = (u64::from(addr) + u64::from(size)).div_ceil(u64::from(PAGE));
    (addr / PAGE) as usize..end as usize
}

impl Vm {
    fn region(&self, addr: u32) -> Option<(u32, u32)> {
        let (&base, &size) = self.regions.range(..=addr).next_back()?;
        (addr - base < size).then_some((base, size))
    }

    fn alloc(&mut self, addr: u32, size: u32, commit: bool) -> u32 {
        if size == 0 || self.regions.len() == REGIONS_MAX {
            return 0;
        }
        let sz = u64::from(size).next_multiple_of(GRANULE.into());
        if sz > u64::from(DYN_HI - DYN_LO) {
            return 0;
        }
        let base = if addr != 0 {
            let base = addr & !(GRANULE - 1);
            let end = u64::from(base) + sz;
            let overlaps = self.regions.iter().any(|(&b, &s)| {
                u64::from(base) < u64::from(b) + u64::from(s) && u64::from(b) < end
            });
            if end > mem::size() || overlaps {
                return 0;
            }
            base
        } else {
            // First fit between the reservations in the dynamic region.
            let mut cand = u64::from(DYN_LO);
            for (&b, &s) in &self.regions {
                let end = u64::from(b) + u64::from(s);
                if end <= cand {
                    continue;
                }
                if u64::from(b) >= cand + sz {
                    break;
                }
                cand = end.next_multiple_of(GRANULE.into());
            }
            if cand + sz > u64::from(DYN_HI) {
                return 0;
            }
            cand as u32
        };
        self.regions.insert(base, sz as u32);
        if commit && !self.commit(base, size) {
            return 0;
        }
        base
    }

    fn commit(&mut self, addr: u32, size: u32) -> bool {
        let Some((base, rsize)) = self.region(addr) else {
            return false;
        };
        if size == 0 || u64::from(addr) + u64::from(size) > u64::from(base) + u64::from(rsize) {
            return false;
        }
        let range = pages(addr, size);
        if !mem::commit(range.start as u32 * PAGE, range.len() as u32 * PAGE) {
            return false;
        }
        if self.committed.len() < range.end {
            self.committed.resize(range.end, false);
        }
        self.committed[range].fill(true);
        true
    }

    fn decommit(&mut self, addr: u32, size: u32) {
        let range = pages(addr, size);
        let end = range.end.min(self.committed.len());
        for (p, committed) in self
            .committed
            .iter_mut()
            .enumerate()
            .take(end)
            .skip(range.start)
        {
            if std::mem::take(committed) {
                zero(p as u32 * PAGE, PAGE);
            }
        }
    }

    fn release(&mut self, addr: u32) -> bool {
        let Some(size) = self.regions.remove(&addr) else {
            return false;
        };
        self.decommit(addr, size);
        true
    }

    fn committed(&self, addr: u32, size: u32) -> bool {
        if size == 0 {
            return true;
        }
        if u64::from(addr) + u64::from(size) > mem::size() {
            return false;
        }
        let range = pages(addr, size);
        range.end <= self.committed.len() && self.committed[range].iter().all(|&c| c)
    }

    fn live(&self, p: u32) -> bool {
        p >= HEADER && self.committed(p - HEADER, HEADER) && mem::ld32(p - 4) & 0xffff_0000 == LIVE
    }

    fn heap_alloc(&mut self, heap: u32, size: u32, clear: bool) -> u32 {
        let heap = if heap < HEAPS { heap } else { 0 };
        let k = class_of(size);
        let block = if k == LARGE_CLASS {
            match size.checked_add(HEADER) {
                Some(n) => self.alloc(0, n, true),
                None => 0,
            }
        } else {
            let lists = (HEAPS * LARGE_CLASS) as usize;
            self.free.resize_with(lists, Vec::new);
            if let Some(b) = self.free[(heap * LARGE_CLASS + k) as usize].pop() {
                b
            } else {
                let n = class_bytes(k);
                if self.chunk_next + n > self.chunk_end {
                    let c = self.alloc(0, CHUNK, true);
                    if c == 0 {
                        return 0;
                    }
                    self.chunk_next = c;
                    self.chunk_end = c + CHUNK;
                }
                self.chunk_next += n;
                self.chunk_next - n
            }
        };
        if block == 0 {
            return 0;
        }
        mem::st32(block, size);
        mem::st32(block + 4, k | heap << 8 | LIVE);
        if clear {
            zero(block + HEADER, size);
        }
        block + HEADER
    }

    fn heap_free(&mut self, p: u32) {
        if !self.live(p) {
            return;
        }
        let block = p - HEADER;
        let word = mem::ld32(block + 4);
        let (k, heap) = (word & 0xff, (word >> 8) & 0xff);
        mem::st32(block + 4, k); // no longer live
        if k == LARGE_CLASS {
            self.release(block);
        } else {
            self.free[(heap * LARGE_CLASS + k) as usize].push(block);
        }
    }
}

fn class_of(size: u32) -> u32 {
    let total = u64::from(size) + u64::from(HEADER);
    if total <= u64::from(SMALL_STEP * SMALL_CLASSES) {
        (total as u32).div_ceil(SMALL_STEP) - 1
    } else if total <= u64::from(MID_STEP * 64) {
        SMALL_CLASSES + (total as u32).div_ceil(MID_STEP) - 2
    } else {
        LARGE_CLASS
    }
}

fn class_bytes(k: u32) -> u32 {
    if k < SMALL_CLASSES {
        SMALL_STEP * (k + 1)
    } else {
        MID_STEP * (k - SMALL_CLASSES + 2)
    }
}

/// Reserve `size` bytes at `addr` (rounded to 64 KiB), or anywhere in the dynamic region if
/// `addr` is 0, and commit them if asked. The base, or 0.
pub fn alloc(addr: u32, size: u32, commit: bool) -> u32 {
    vm().alloc(addr, size, commit)
}

pub fn commit(addr: u32, size: u32) -> bool {
    vm().commit(addr, size)
}

pub fn decommit(addr: u32, size: u32) {
    vm().decommit(addr, size);
}

/// Release the reservation that starts at `addr`.
pub fn release(addr: u32) -> bool {
    vm().release(addr)
}

pub fn committed(addr: u32, size: u32) -> bool {
    vm().committed(addr, size)
}

/// The base and size of the reservation containing `addr`.
pub fn region(addr: u32) -> Option<(u32, u32)> {
    vm().region(addr)
}

/// [`region`] unless the manager is busy (for the fault report).
pub fn try_region(addr: u32) -> Option<(u32, u32)> {
    VM.try_lock().ok().and_then(|v| v.region(addr))
}

pub fn heap_alloc(heap: u32, size: u32, zero: bool) -> u32 {
    vm().heap_alloc(heap, size, zero)
}

pub fn heap_free(p: u32) {
    vm().heap_free(p);
}

pub fn heap_owns(p: u32) -> bool {
    vm().live(p)
}

/// The size asked for.
pub fn heap_size(p: u32) -> Option<u32> {
    vm().live(p).then(|| mem::ld32(p - HEADER))
}

/// The block at `p` with `size` bytes, moved if need be; 0 if it is no block, or `in_place`
/// and it cannot grow where it is.
pub fn heap_realloc(p: u32, size: u32, clear: bool, in_place: bool) -> u32 {
    let mut vm = vm();
    if !vm.live(p) {
        return 0;
    }
    let old = mem::ld32(p - HEADER);
    let word = mem::ld32(p - 4);
    let k = word & 0xff;
    let cap = if k == LARGE_CLASS {
        vm.region(p).map_or(0, |(_, rsize)| rsize - HEADER)
    } else {
        class_bytes(k) - HEADER
    };
    if size <= cap {
        if k == LARGE_CLASS && size > old {
            vm.commit(p, size);
        }
        if clear && size > old {
            zero(p + old, size - old);
        }
        mem::st32(p - HEADER, size);
        return p;
    }
    if in_place {
        return 0;
    }
    let q = vm.heap_alloc((word >> 8) & 0xff, size, clear);
    if q != 0 {
        // SAFETY: two live blocks, which do not overlap.
        unsafe {
            let n = old.min(size) as usize;
            mem::slice(q, n).copy_from_slice(mem::slice(p, n));
        }
        vm.heap_free(p);
    }
    q
}
