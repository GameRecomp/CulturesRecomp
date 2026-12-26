// SPDX-License-Identifier: MIT
//! A finger or pen dragged over a mission's map moves the map with it, instead of drawing the
//! selection frame (which holding the finger down first still does).
//!
//! Points (`[binary.patch] points`) in the map's widget and its view: where the widget takes a
//! left press on the map (the drag is then ours, if it is a finger's: `rc_platform::claim`),
//! where it checks a release (not a click after a drag), and where the view reads its camera,
//! which the game's own function for moving it, with its limits, changes first.
//!
//! Cultures 1 has the same three places in its one map widget, which also moves the camera.

use std::sync::{Mutex, PoisonError};

use rc_runtime::cpu::{Cpu, ECX, ESI};
use rc_runtime::{dispatch, imports, mem};

struct Build {
    /// In the widget (`esi`): the left press taken.
    press: u32,
    /// In the widget: the conditional jump that leaves a release alone (on the zero flag).
    release: u32,
    /// In the view (`esi`): before it reads its camera, each frame.
    view: u32,
    /// The view's `move(dx, dy)`.
    mover: u32,
}

const BUILDS: [Build; 5] = [
    // Cultures 2
    Build {
        press: 0x004a_8661,
        release: 0x004a_84a1,
        view: 0x0047_44ea,
        mover: 0x0047_0390,
    },
    // Northland
    Build {
        press: 0x004b_524f,
        release: 0x004b_5069,
        view: 0x0047_d526,
        mover: 0x0047_8b33,
    },
    // 8th Wonder
    Build {
        press: 0x004b_a7cd,
        release: 0x004b_a5f1,
        view: 0x0048_1639,
        mover: 0x0047_c8f5,
    },
    // 8th Wonder, Spanish
    Build {
        press: 0x004b_8c48,
        release: 0x004b_8a62,
        view: 0x0048_04bc,
        mover: 0x0047_b7ed,
    },
    // the Saga (GameSaga.exe)
    Build {
        press: 0x004b_9605,
        release: 0x004b_941f,
        view: 0x0048_0cea,
        mover: 0x0047_c033,
    },
];

/// In the widget: its view, and that the left button is down on it (the frame is drawn).
const WIDGET_VIEW: u32 = 0x30;
const PRESSED: u32 = 0x1f4;
/// In the view: how often the picture is doubled (the wheel's zoom).
const ZOOM: u32 = 0x78;

/// Cultures 1: the same, in its map widget (`esi` at all three).
struct First {
    press: u32,
    release: u32,
    view: u32,
    /// The widget's `scroll(dx, dy)`, which keeps within the map.
    mover: u32,
}

const CULTURES1: [First; 2] = [
    // GOG, English and German
    First {
        press: 0x0040_f7d2,
        release: 0x0040_f7f2,
        view: 0x0040_ee6a,
        mover: 0x0040_f195,
    },
    // the Gold Edition, German
    First {
        press: 0x0040_f846,
        release: 0x0040_f866,
        view: 0x0040_eede,
        mover: 0x0040_f209,
    },
];

/// In Cultures 1's widget: the frame is being drawn.
const FRAME: u32 = 0x1d0;

/// The widget whose press was claimed, and pixels of a zoomed drag not yet a whole map pixel.
static STATE: Mutex<(u32, i32, i32)> = Mutex::new((0, 0, 0));

fn build(eip: u32, of: fn(&Build) -> u32) -> Option<&'static Build> {
    BUILDS.iter().find(|b| of(b) == eip)
}

unsafe extern "C" fn press(c: *mut Cpu) {
    if rc_platform::claim() {
        STATE.lock().unwrap_or_else(PoisonError::into_inner).0 = (*c).r[ESI];
    }
}

unsafe extern "C" fn release(c: *mut Cpu) {
    if rc_platform::dragged() {
        (*c).zf = 1;
    }
}

unsafe extern "C" fn view(c: *mut Cpu) {
    let Some(b) = build((*c).eip, |b| b.view) else {
        return;
    };
    let view = (*c).r[ESI];
    let (dx, dy) = {
        let mut state = STATE.lock().unwrap_or_else(PoisonError::into_inner);
        if rc_platform::claimed() && state.0 != 0 && mem::ld32(state.0 + WIDGET_VIEW) == view {
            mem::st8(state.0 + PRESSED, 0);
        }
        let (x, y) = rc_platform::take_drag();
        if (x, y) == (0, 0) {
            return;
        }
        let zoom = (mem::ld32(view + ZOOM) as i32).clamp(0, 3);
        let (x, y) = (x + state.1, y + state.2);
        (state.1, state.2) = (x % (1 << zoom), y % (1 << zoom));
        (x / (1 << zoom), y / (1 << zoom))
    };
    // The map follows the finger: the camera goes the other way.
    move_by(c, b.mover, view, -dx, -dy);
}

unsafe extern "C" fn view1(c: *mut Cpu) {
    let Some(b) = CULTURES1.iter().find(|b| b.view == (*c).eip) else {
        return;
    };
    let widget = (*c).r[ESI];
    if rc_platform::claimed() && STATE.lock().unwrap_or_else(PoisonError::into_inner).0 == widget {
        mem::st8(widget + FRAME, 0);
    }
    let (x, y) = rc_platform::take_drag();
    if (x, y) != (0, 0) {
        move_by(c, b.mover, widget, -x, -y);
    }
}

/// The game's `move(dx, dy)` at `mover` on `object`, the processor left as it was.
unsafe fn move_by(c: *mut Cpu, mover: u32, object: u32, dx: i32, dy: i32) {
    let saved = c.read();
    (*c).r[ECX] = object;
    imports::call_guest(c, mover, &[dx as u32, dy as u32]);
    c.write(saved);
}

pub fn register_cultures1() {
    for b in &CULTURES1 {
        dispatch::on_point(b.press, press);
        dispatch::on_point(b.release, release);
        dispatch::on_point(b.view, view1);
    }
}

pub fn register() {
    for b in &BUILDS {
        dispatch::on_point(b.press, press);
        dispatch::on_point(b.release, release);
        dispatch::on_point(b.view, view);
    }
}
