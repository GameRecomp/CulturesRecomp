// SPDX-License-Identifier: MIT
//! The resolution of the settings (the window's or the screen's size, divided by `game_scale`,
//! or a size of the player's choosing) for the games on the Cultures 2 engine.
//!
//! The engine takes its screen size from game.ini (`gfx_screen_width`, `gfx_screen_height`;
//! 800 x 600 when they are missing) in its start-up function and lays out its menus and the game
//! screen for any size, widescreen too. The function keeps the two values in locals and uses them
//! from the instruction after the depth's: the point there (`[binary.patch] points`) puts the
//! chosen size into those locals. DirectDraw lists the size among its modes (hle/ddraw), so the
//! engine's check of the mode passes.

use rc_runtime::cpu::{Cpu, EBP};
use rc_runtime::{dispatch, mem};

/// The point in each build, and where the width and the height are (ebp-relative).
const BUILDS: [(u32, i32, i32); 4] = [
    (0x0040_1259, -0x38, -0x34), // Cultures2.exe (GOG EN, DE)
    (0x0040_1261, -0x3c, -0x38), // Northland Game.exe (GOG EN, ES)
    (0x0040_1255, -0x38, -0x34), // 8th Wonder Game.exe (GOG EN, DE); the Saga's Game.exe
    (0x0040_125d, -0x3c, -0x38), // 8th Wonder Game.exe (GOG ES); the Saga's GameSaga.exe
];

unsafe extern "C" fn screen_size(c: *mut Cpu) {
    let c = &*c;
    let Some((w, h)) = rc_platform::game_size() else {
        return; // resolution = off: game.ini's
    };
    if let Some(&(_, width, height)) = BUILDS.iter().find(|b| b.0 == c.eip) {
        let ebp = c.r[EBP];
        mem::st32(ebp.wrapping_add_signed(width), w as u32);
        mem::st32(ebp.wrapping_add_signed(height), h as u32);
        eprintln!("resolution: {w}x{h}");
    }
}

pub fn resolution() {
    for b in BUILDS {
        dispatch::on_point(b.0, screen_size);
    }
}
