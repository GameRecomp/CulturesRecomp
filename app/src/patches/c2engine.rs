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
//!
//! While it runs, the engine can change the size itself (its own list of resolutions, which the
//! settings replace): it notes the size wanted and a function of its main loop applies it,
//! laying the map's interface out anew. A point at that function notes the settings' size there
//! once it has stayed different from the game's for a moment, so the game follows the window,
//! the screen or the page. A change is checked against the modes DirectDraw listed at the
//! start, which a window pulled to any size is not among: a point there lets every size pass
//! (the DirectDraw replacement can show all of them).

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, PoisonError};

use rc_runtime::cpu::{Cpu, EAX, EBP, ECX};
use rc_runtime::{clock, dispatch, mem};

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

/// The function that applies a pending size, in each build.
const APPLY: [u32; 3] = [0x0040_195e, 0x0040_1963, 0x0040_1967];
/// In the application object (`ecx` there): the size and depth in use, those wanted, and that
/// there is a change.
const CURRENT: u32 = 0xc;
const WANTED: u32 = 0x1c;
const PENDING: u32 = 0x18;
/// The application's states (its first word) in which its change of resolution lays the
/// interface out anew: a mission. In the others, the main menu (8) among them, the change would
/// leave the menu without its buttons; its picture is scaled until a mission starts.
const LAID_OUT: [u32; 2] = [11, 12];
/// A window being resized has to rest this long.
const SETTLE_MS: u64 = 300;

/// The size last seen to differ, and since when.
static SEEN: Mutex<Option<((i32, i32), u64)>> = Mutex::new(None);

/// The application's states: the splash screens and films of the start, and the main menu.
const SPLASH: u32 = 5;
const MENU: u32 = 8;

/// With the intro skipped: press Escape at the start's screens until the menu is reached.
/// (Where the game knows `game_pre_stuff_skip` it gets there by itself; Cultures 2 waits.)
fn past_the_start(state: u32) {
    static STARTED: AtomicBool = AtomicBool::new(false);
    static PRESSED: AtomicU64 = AtomicU64::new(0);
    if STARTED.load(Relaxed) || !rc_platform::display_get().skip_intro {
        return;
    }
    let now = clock::peek_ms();
    if state == MENU {
        STARTED.store(true, Relaxed);
    } else if state == SPLASH && now.saturating_sub(PRESSED.load(Relaxed)) >= 500 {
        PRESSED.store(now, Relaxed);
        rc_platform::tap_key(0x1b);
    }
}

unsafe extern "C" fn follow(c: *mut Cpu) {
    let app = (*c).r[ECX];
    past_the_start(mem::ld32(app));
    super::fields::tick();
    let used = (mem::ld32(app + CURRENT), mem::ld32(app + CURRENT + 4));
    let wanted = rc_platform::game_size().filter(|&(w, h)| {
        // Nothing to follow before the game has a size of its own.
        LAID_OUT.contains(&mem::ld32(app)) && used.0 != 0 && (w as u32, h as u32) != used
    });
    let mut seen = SEEN.lock().unwrap_or_else(PoisonError::into_inner);
    let now = clock::peek_ms();
    match (wanted, *seen) {
        (Some(size), Some((before, since))) if size == before => {
            if now.saturating_sub(since) >= SETTLE_MS {
                mem::st32(app + WANTED, size.0 as u32);
                mem::st32(app + WANTED + 4, size.1 as u32);
                mem::st32(app + WANTED + 8, mem::ld32(app + CURRENT + 8));
                mem::st8(app + PENDING, 1);
                eprintln!("resolution: {}x{}", size.0, size.1);
                *seen = None;
            }
        }
        (wanted, _) => *seen = wanted.map(|size| (size, now)),
    }
}

/// Where the engine has asked whether it listed a size (`al`), in each build.
const LISTED: [u32; 12] = [
    0x0046_c68c,
    0x0046_c6f6,
    0x0047_4e27,
    0x0047_4e96,
    0x0047_5677,
    0x0047_7abb,
    0x0047_7b3c,
    0x0047_838f,
    0x0047_8be2,
    0x0047_8c31,
    0x0047_9a46,
    0x0047_9b03,
];

unsafe extern "C" fn listed(c: *mut Cpu) {
    if rc_platform::game_size().is_some() {
        (*c).r[EAX] |= 1;
    }
}

pub fn resolution() {
    for a in LISTED {
        dispatch::on_point(a, listed);
    }
    for a in APPLY {
        dispatch::on_point(a, follow);
    }
    for b in BUILDS {
        dispatch::on_point(b.0, screen_size);
    }
}
