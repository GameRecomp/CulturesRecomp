// SPDX-License-Identifier: MIT
//! The fixed pictures of the games on the Cultures 2 engine (the loading screen, the pictures
//! before the main menu, a text screen) are stretched to the screen, whatever its shape. Where
//! the engine is about to do that (`[binary.patch] points`), the next frame is set to be shown
//! with the picture's own proportions, which undoes the stretch.

use rc_runtime::cpu::{Cpu, ECX, ESP};
use rc_runtime::{dispatch, mem};

/// The calls of the engine's stretch in each build, but for the main menu's background: the
/// menu is laid out for the screen.
const CALLS: [u32; 35] = [
    0x0040_2529,
    0x0040_2533,
    0x0040_2559,
    0x0040_2563,
    0x0040_2576,
    0x0040_258b,
    0x0040_25a6,
    0x0040_25c7,
    0x0040_25f7,
    0x0040_264a,
    0x0040_2656,
    0x0040_2ba7,
    0x0040_2baf,
    0x0040_2bd7,
    0x0040_2bdf,
    0x0040_2c42,
    0x0040_2c72,
    0x0040_2cba,
    0x0040_2cc5,
    0x0040_2d49,
    0x0040_33bd,
    0x0040_33e6,
    0x0040_33ed,
    0x0048_28c9,
    0x0048_28fe,
    0x0048_c89c,
    0x0048_c924,
    0x0048_d0ec,
    0x0048_fac8,
    0x0048_fb0d,
    0x0049_033b,
    0x0049_0e36,
    0x0049_0e94,
    0x0049_1c7f,
    0x0049_1d53,
];

/// Cultures 1 has the same stretch, and uses it for its loading picture (drawn for a 4:3 screen)
/// when a mission's screen has another shape: the routine's start, in GOG (EN, DE) and Gold.
const C1_STRETCH: [u32; 2] = [0x0048_9ba0, 0x0048_ab00];

/// At the routine's start the destination is the argument above the return address.
unsafe extern "C" fn stretch_c1(c: *mut Cpu) {
    let c = &*c;
    let size = |picture: u32| (mem::ld32(picture + 0x10), mem::ld32(picture + 0x14));
    let (from, to) = (size(c.r[ECX]), size(mem::ld32(c.r[ESP] + 4)));
    // A whole screen's picture onto the whole screen of another shape.
    if from.0 >= 640 && from.1 >= 480 && to == rc_platform::frame_size() {
        let shapes = (
            u64::from(from.0) * u64::from(to.1),
            u64::from(to.0) * u64::from(from.1),
        );
        if shapes.0 != shapes.1 {
            rc_platform::picture_next(from.0, from.1);
        }
    }
}

pub fn register_cultures1() {
    for at in C1_STRETCH {
        dispatch::on_point(at, stretch_c1);
    }
}

/// The source picture is `ecx`, the destination the argument on the stack; both have their
/// width and height at +0x10 and +0x14.
unsafe extern "C" fn stretch(c: *mut Cpu) {
    let c = &*c;
    let size = |picture: u32| (mem::ld32(picture + 0x10), mem::ld32(picture + 0x14));
    let (from, to) = (size(c.r[ECX]), size(mem::ld32(c.r[ESP])));
    // Only onto the whole screen.
    if from.0 > 0 && from.1 > 0 && to == rc_platform::frame_size() {
        rc_platform::picture_next(from.0, from.1);
    }
}

pub fn register() {
    for a in CALLS {
        dispatch::on_point(a, stretch);
    }
}
