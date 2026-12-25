// SPDX-License-Identifier: MIT
//! Faults of the original games that the program corrects (docs/ORIGINAL-BUGS.md), on every
//! build of the Cultures 2 engine. Most are a few bytes of the code, replaced before it is
//! translated (`[binary.patch] code` in the manifests, which also name the bytes expected). Two
//! need values only the running game has, and are points.
//!
//! The faults and the fixes are those of Basssiiie's cultures-saga-patches (with Siguza,
//! Mikulus and Tyrannica), found again in each build.

use std::sync::OnceLock;

use rc_runtime::cpu::{Cpu, ESI, ESP};
use rc_runtime::{dispatch, mem, vm};

/// Per build: where a particle's place is about to be looked up in the map, the map's width
/// (the height follows it), and where the game's host sets up the tick of its command buffer.
const BUILDS: [(u32, u32, u32); 5] = [
    (0x00478d87, 0x00508bb0, 0x004cc182), // Cultures 2
    (0x0048258f, 0x0050b150, 0x004daba9), // Northland
    (0x00486917, 0x00511570, 0x004e1175), // 8th Wonder
    (0x004856c9, 0x0050f560, 0x004df01d), // 8th Wonder, Spanish
    (0x00485ef7, 0x00511738, 0x004e097b), // the Saga (GameSaga.exe)
];

/// A place inside every map, for a particle that has left it.
fn inside() -> u32 {
    static AT: OnceLock<u32> = OnceLock::new();
    *AT.get_or_init(|| vm::heap_alloc(0, 4, true))
}

/// The argument on the stack points at x and y (16 bits each). The game looks up the map there
/// without asking whether it is on it, and reads whatever that gives.
unsafe extern "C" fn particle(c: *mut Cpu) {
    let c = &*c;
    let Some(&(_, width, _)) = BUILDS.iter().find(|b| b.0 == c.eip) else {
        return;
    };
    let place = mem::ld32(c.r[ESP]);
    let (x, y) = (mem::ld16(place) as i16, mem::ld16(place + 2) as i16);
    let (w, h) = (mem::ld16(width) as i16, mem::ld16(width + 2) as i16);
    if x < 0 || y < 0 || x >= w || y >= h {
        mem::st32(c.r[ESP], inside());
    }
}

/// The command buffer (`esi`) starts at tick 0, while what the other players send during the
/// set-up is for tick 1 and is thrown away: the host then has no control.
unsafe extern "C" fn host(c: *mut Cpu) {
    mem::st32((*c).r[ESI] + 0xc, 1);
}

pub fn register() {
    for (at_particle, _, at_host) in BUILDS {
        dispatch::on_point(at_particle, particle);
        dispatch::on_point(at_host, host);
    }
}
