// SPDX-License-Identifier: MIT
//! Input: SDL's events as frame coordinates and Windows virtual keys. Alt+Enter toggles full
//! screen.
//!
//! The wheel is given in whole notches (a smooth wheel, as on Wayland, in fractions that add up
//! to them). A finger's press is held back until it moves, stays down for a moment or lifts, so
//! that a second finger can still make the two a pinch: the press is then dropped, and the pinch
//! turns the wheel at the point between the fingers.

use crate::state::Global;
use crate::video::{toggle_fullscreen, video};
use crate::{
    Event, EV_FOCUS, EV_KEY, EV_MOUSE_BUTTON, EV_MOUSE_MOVE, EV_QUIT, EV_WHEEL, SRC_MOUSE, SRC_PEN,
    SRC_TOUCH,
};
use sdl3_sys::everything::*;
use std::collections::VecDeque;
use std::ffi::CStr;

/// A finger's press waits this long, or this far (frame pixels), for a second finger; a pinch
/// turns the wheel a notch per this much scale.
const TOUCH_WAIT_MS: u64 = 150;
const TOUCH_SLOP: i32 = 12;
const PINCH_STEP: f32 = 1.25;
const FINGERS: usize = 10;
const QUEUE: usize = 64;
/// A finger that rested this long draws a frame when moved, and right-clicks when lifted.
const LONG_PRESS_MS: u64 = 600;
/// Two fingers dragged this far (window fraction) scroll the map.
const PAN_SLOP: f32 = 0.04;
/// After a drag the map runs on at the fingers' speed and slows down: the time in which that
/// speed falls to 1/e, the speed (frame pixels per ms) below which it stops, and how long
/// before the lift the last move may lie (a finger held still throws nothing).
const GLIDE_TAU_MS: f32 = 325.0;
const GLIDE_STOP: f32 = 0.03;
const GLIDE_FRESH_MS: u64 = 80;
/// The fastest a map glides on (frame pixels per ms): a flick, not a jump across the map.
const GLIDE_MAX: f32 = 3.0;
/// The pointer crosses the frame's height in this many seconds with the stick full over.
const STICK_CROSSING_S: f32 = 1.2;
const DEAD_ZONE: f32 = 0.2;

#[derive(Default)]
struct Pad {
    /// The open gamepad, or null.
    open: usize,
    /// The pointer in frame pixels, and when it last moved.
    pointer: (f32, f32),
    moved_at: u64,
    /// Arrow keys held for the right stick and two-finger scrolling.
    arrows: [bool; 4],
    start: bool,
    back: bool,
}

struct Input {
    /// The fingers down now.
    fingers: Vec<(SDL_FingerID, f32, f32)>,
    /// A finger's press, not yet given.
    held: Option<(Event, u64)>,
    /// A finger's press given, not yet its release.
    pressed: bool,
    /// Until the last finger is up.
    pinching: bool,
    /// Since the last notch.
    pinch_scale: f32,
    /// The pointer, as last seen.
    last: (f32, f32),
    /// Events to give before the next ones from SDL.
    queued: VecDeque<Event>,
    /// The field being typed into, in frame pixels.
    text: Option<(i32, i32, i32, i32)>,
    /// A key that types came since the last text.
    key_typed: bool,
    pad: Option<Pad>,
    /// The drag of the press given, in frame pixels: where it started and was last.
    drag: Drag,
    /// The pen's button is held: its tip draws a frame at once.
    barrel: bool,
    /// Where two fingers started, then where they were last (window fraction).
    pan: Option<(f32, f32)>,
    panning: bool,
    glide: Glide,
    menu_wanted: bool,
}

static INPUT: Global<Input> = Global::new(Input {
    fingers: Vec::new(),
    held: None,
    pressed: false,
    pinching: false,
    pinch_scale: 1.0,
    last: (0.0, 0.0),
    queued: VecDeque::new(),
    text: None,
    key_typed: false,
    pad: None,
    drag: Drag {
        pannable: false,
        claimed: false,
        moved: false,
        from: (0, 0),
        last: (0, 0),
        delta: (0, 0),
    },
    barrel: false,
    pan: None,
    panning: false,
    glide: Glide {
        speed: (0.0, 0.0),
        moved_at: 0,
        running: None,
        rest: (0.0, 0.0),
        scroll: (0, 0),
    },
    menu_wanted: false,
});

fn queue(e: Event) {
    let q = &mut INPUT.get().queued;
    if q.len() < QUEUE {
        q.push_back(e);
    }
}

/// Press and release a key, by its Windows code, as if the user had.
pub fn tap(vk: i32) {
    for down in [1, 0] {
        queue(Event {
            kind: EV_KEY,
            down,
            vk,
            ..Event::default()
        });
    }
}

/// Give the press held back. `pannable`: what follows may move the map instead, if the game
/// finds the press on it ([`claim`]).
fn give_held(pannable: bool) {
    if let Some((press, _)) = INPUT.get().held.take() {
        let at = (press.x, press.y);
        let i = INPUT.get();
        i.pressed = true;
        i.glide.stop();
        i.drag = Drag {
            pannable,
            from: at,
            last: at,
            ..Drag::default()
        };
        queue(press);
    }
}

// ---- dragging the map ----

#[derive(Clone, Copy, Default)]
struct Drag {
    pannable: bool,
    /// The game found the press on its map.
    claimed: bool,
    moved: bool,
    from: (i32, i32),
    last: (i32, i32),
    /// How far the map is to be moved, not yet taken.
    delta: (i32, i32),
}

/// The game found a press on its map: true if it is a finger's or a pen's that drags the map
/// when moved (the game then draws no frame and ignores the release after a move).
pub fn claim() -> bool {
    let d = &mut INPUT.get().drag;
    d.claimed = d.pannable;
    d.claimed
}

/// The finger or pen that drags the map is still down.
pub fn claimed() -> bool {
    let i = INPUT.get();
    i.pressed && i.drag.claimed
}

/// The drag claimed has moved: its release is no click.
pub fn dragged() -> bool {
    let d = &INPUT.get().drag;
    d.claimed && d.moved
}

/// How far the map is to move since the last call, in frame pixels: with a finger or pen that
/// drags it, with two fingers, and gliding on after either has lifted.
pub fn take_drag() -> (i32, i32) {
    // SAFETY: no requirements.
    let now = unsafe { SDL_GetTicks() };
    let i = INPUT.get();
    let (mut x, mut y) = std::mem::take(&mut i.glide.scroll);
    if i.drag.claimed {
        let d = std::mem::take(&mut i.drag.delta);
        (x, y) = (x + d.0, y + d.1);
    }
    let g = i.glide.run(now);
    (x + g.0, y + g.1)
}

/// The speed of a drag, and its running on.
#[derive(Clone, Copy)]
struct Glide {
    /// Frame pixels per ms, smoothed, and when the fingers last moved.
    speed: (f32, f32),
    moved_at: u64,
    /// Gliding since: when it was last taken.
    running: Option<u64>,
    /// Less than a pixel, carried over.
    rest: (f32, f32),
    /// What two fingers moved, not yet taken.
    scroll: (i32, i32),
}

impl Glide {
    fn stop(&mut self) {
        (self.speed, self.running, self.rest) = ((0.0, 0.0), None, (0.0, 0.0));
    }

    fn moved(&mut self, dx: i32, dy: i32, now: u64) {
        let dt = now.saturating_sub(self.moved_at).clamp(8, 100) as f32;
        let keep = if now.saturating_sub(self.moved_at) > GLIDE_FRESH_MS {
            0.0 // a new start
        } else {
            0.5
        };
        self.speed.0 = keep * self.speed.0 + (1.0 - keep) * dx as f32 / dt;
        self.speed.1 = keep * self.speed.1 + (1.0 - keep) * dy as f32 / dt;
        self.moved_at = now;
    }

    fn lifted(&mut self, now: u64) {
        if now.saturating_sub(self.moved_at) <= GLIDE_FRESH_MS {
            self.running = Some(now);
            let over = self.speed.0.hypot(self.speed.1) / GLIDE_MAX;
            if over > 1.0 {
                self.speed = (self.speed.0 / over, self.speed.1 / over);
            }
        } else {
            self.stop();
        }
    }

    /// The way glided since the last call.
    fn run(&mut self, now: u64) -> (i32, i32) {
        let Some(last) = self.running else {
            return (0, 0);
        };
        let dt = now.saturating_sub(last).min(100) as f32;
        let left = (-dt / GLIDE_TAU_MS).exp();
        let way = GLIDE_TAU_MS * (1.0 - left);
        let (x, y) = (
            self.speed.0 * way + self.rest.0,
            self.speed.1 * way + self.rest.1,
        );
        self.rest = (x.fract(), y.fract());
        self.speed = (self.speed.0 * left, self.speed.1 * left);
        self.running = Some(now);
        if self.speed.0.hypot(self.speed.1) < GLIDE_STOP {
            self.stop();
        }
        (x as i32, y as i32)
    }
}

// ---- typing into a field ----

fn text_start() {
    let v = video();
    let Some((x, y, w, h)) = INPUT.get().text else {
        return;
    };
    if v.window.is_null() || v.renderer.is_null() {
        return;
    }
    let (mut x0, mut y0, mut x1, mut y1) = (0.0, 0.0, 0.0, 0.0);
    // SAFETY: our window and renderer.
    unsafe {
        SDL_RenderCoordinatesToWindow(v.renderer, x as f32, y as f32, &mut x0, &mut y0);
        SDL_RenderCoordinatesToWindow(v.renderer, (x + w) as f32, (y + h) as f32, &mut x1, &mut y1);
        let r = SDL_Rect {
            x: x0 as i32,
            y: y0 as i32,
            w: (x1 - x0) as i32,
            h: (y1 - y0) as i32,
        };
        SDL_SetTextInputArea(v.window, &r, 0);
        if !SDL_TextInputActive(v.window) {
            INPUT.get().key_typed = false;
            SDL_StartTextInput(v.window);
        }
    }
}

/// Text can be typed into a field at (x, y, width, height) in frame pixels, or no longer
/// (`None`): a tap on the field opens the system's on-screen keyboard. Typed text comes as keys
/// either way.
pub fn text_input(field: Option<(i32, i32, i32, i32)>) {
    INPUT.get().text = field;
    let v = video();
    if v.window.is_null() {
        return;
    }
    // SAFETY: our window.
    unsafe {
        if SDL_TextInputActive(v.window) {
            match field {
                Some(_) => text_start(),
                None => {
                    SDL_StopTextInput(v.window);
                }
            }
        }
    }
}

/// A press on the field opens the keyboard.
fn text_pressed(x: i32, y: i32) {
    let v = video();
    let Some((fx, fy, w, h)) = INPUT.get().text else {
        return;
    };
    // SAFETY: our window.
    let active = || unsafe { SDL_TextInputActive(v.window) };
    if !v.window.is_null() && !active() && x >= fx && x < fx + w && y >= fy && y < fy + h {
        text_start();
    }
}

// ---- keys ----

/// SDL scancodes to Windows virtual keys and PC scan codes (set 1): (vk, scan, extended).
fn key_codes(s: SDL_Scancode) -> (i32, i32, i32) {
    const LETTERS: [u8; 26] = [
        0x1e, 0x30, 0x2e, 0x20, 0x12, 0x21, 0x22, 0x23, 0x17, 0x24, 0x25, 0x26, 0x32, 0x31, 0x18,
        0x19, 0x10, 0x13, 0x1f, 0x14, 0x16, 0x2f, 0x11, 0x2d, 0x15, 0x2c,
    ];
    const KEYPAD: [u8; 9] = [0x4f, 0x50, 0x51, 0x4b, 0x4c, 0x4d, 0x47, 0x48, 0x49];
    let n = s.0;
    let within = |first: SDL_Scancode, last: SDL_Scancode| {
        (first.0..=last.0)
            .contains(&n)
            .then(|| (n - first.0) as usize)
    };
    if let Some(i) = within(SDL_SCANCODE_A, SDL_SCANCODE_Z) {
        return (i32::from(b'A') + i as i32, LETTERS[i].into(), 0);
    }
    if let Some(i) = within(SDL_SCANCODE_1, SDL_SCANCODE_9) {
        return (i32::from(b'1') + i as i32, 0x02 + i as i32, 0);
    }
    if let Some(i) = within(SDL_SCANCODE_F1, SDL_SCANCODE_F10) {
        return (0x70 + i as i32, 0x3b + i as i32, 0);
    }
    if let Some(i) = within(SDL_SCANCODE_KP_1, SDL_SCANCODE_KP_9) {
        return (0x61 + i as i32, KEYPAD[i].into(), 0);
    }
    match s {
        SDL_SCANCODE_0 => (0x30, 0x0b, 0),
        SDL_SCANCODE_RETURN => (0x0d, 0x1c, 0),
        SDL_SCANCODE_ESCAPE => (0x1b, 0x01, 0),
        SDL_SCANCODE_BACKSPACE => (0x08, 0x0e, 0),
        SDL_SCANCODE_TAB => (0x09, 0x0f, 0),
        SDL_SCANCODE_SPACE => (0x20, 0x39, 0),
        SDL_SCANCODE_MINUS => (0xbd, 0x0c, 0),
        SDL_SCANCODE_EQUALS => (0xbb, 0x0d, 0),
        SDL_SCANCODE_LEFTBRACKET => (0xdb, 0x1a, 0),
        SDL_SCANCODE_RIGHTBRACKET => (0xdd, 0x1b, 0),
        SDL_SCANCODE_BACKSLASH => (0xdc, 0x2b, 0),
        SDL_SCANCODE_SEMICOLON => (0xba, 0x27, 0),
        SDL_SCANCODE_APOSTROPHE => (0xde, 0x28, 0),
        SDL_SCANCODE_GRAVE => (0xc0, 0x29, 0),
        SDL_SCANCODE_COMMA => (0xbc, 0x33, 0),
        SDL_SCANCODE_PERIOD => (0xbe, 0x34, 0),
        SDL_SCANCODE_SLASH => (0xbf, 0x35, 0),
        SDL_SCANCODE_CAPSLOCK => (0x14, 0x3a, 0),
        SDL_SCANCODE_F11 => (0x7a, 0x57, 0),
        SDL_SCANCODE_F12 => (0x7b, 0x58, 0),
        SDL_SCANCODE_PRINTSCREEN => (0x2c, 0x37, 1),
        SDL_SCANCODE_SCROLLLOCK => (0x91, 0x46, 0),
        SDL_SCANCODE_PAUSE => (0x13, 0x45, 0),
        SDL_SCANCODE_INSERT => (0x2d, 0x52, 1),
        SDL_SCANCODE_HOME => (0x24, 0x47, 1),
        SDL_SCANCODE_PAGEUP => (0x21, 0x49, 1),
        SDL_SCANCODE_DELETE => (0x2e, 0x53, 1),
        SDL_SCANCODE_END => (0x23, 0x4f, 1),
        SDL_SCANCODE_PAGEDOWN => (0x22, 0x51, 1),
        SDL_SCANCODE_RIGHT => (0x27, 0x4d, 1),
        SDL_SCANCODE_LEFT => (0x25, 0x4b, 1),
        SDL_SCANCODE_DOWN => (0x28, 0x50, 1),
        SDL_SCANCODE_UP => (0x26, 0x48, 1),
        SDL_SCANCODE_NUMLOCKCLEAR => (0x90, 0x45, 1),
        SDL_SCANCODE_KP_DIVIDE => (0x6f, 0x35, 1),
        SDL_SCANCODE_KP_MULTIPLY => (0x6a, 0x37, 0),
        SDL_SCANCODE_KP_MINUS => (0x6d, 0x4a, 0),
        SDL_SCANCODE_KP_PLUS => (0x6b, 0x4e, 0),
        SDL_SCANCODE_KP_ENTER => (0x0d, 0x1c, 1),
        SDL_SCANCODE_KP_0 => (0x60, 0x52, 0),
        SDL_SCANCODE_KP_PERIOD => (0x6e, 0x53, 0),
        SDL_SCANCODE_LCTRL => (0x11, 0x1d, 0),
        SDL_SCANCODE_RCTRL => (0x11, 0x1d, 1),
        SDL_SCANCODE_LSHIFT => (0x10, 0x2a, 0),
        SDL_SCANCODE_RSHIFT => (0x10, 0x36, 0),
        SDL_SCANCODE_LALT => (0x12, 0x38, 0),
        SDL_SCANCODE_RALT => (0x12, 0x38, 1),
        _ => (0, 0, 0),
    }
}

/// The key of a US keyboard that types `ch`, and whether with Shift.
fn us_key(ch: u8) -> Option<(SDL_Scancode, bool)> {
    let punctuation = [
        (b' ', 0, SDL_SCANCODE_SPACE),
        (b'-', b'_', SDL_SCANCODE_MINUS),
        (b'=', b'+', SDL_SCANCODE_EQUALS),
        (b'[', b'{', SDL_SCANCODE_LEFTBRACKET),
        (b']', b'}', SDL_SCANCODE_RIGHTBRACKET),
        (b'\\', b'|', SDL_SCANCODE_BACKSLASH),
        (b';', b':', SDL_SCANCODE_SEMICOLON),
        (b'\'', b'"', SDL_SCANCODE_APOSTROPHE),
        (b'`', b'~', SDL_SCANCODE_GRAVE),
        (b',', b'<', SDL_SCANCODE_COMMA),
        (b'.', b'>', SDL_SCANCODE_PERIOD),
        (b'/', b'?', SDL_SCANCODE_SLASH),
    ];
    let digit = |d: u8| {
        if d == 0 {
            SDL_SCANCODE_0
        } else {
            SDL_Scancode(SDL_SCANCODE_1.0 + i32::from(d) - 1)
        }
    };
    let letter = |l: u8| SDL_Scancode(SDL_SCANCODE_A.0 + i32::from(l - b'a'));
    if ch.is_ascii_lowercase() {
        return Some((letter(ch), false));
    }
    if ch.is_ascii_uppercase() {
        return Some((letter(ch.to_ascii_lowercase()), true));
    }
    if ch.is_ascii_digit() {
        return Some((digit(ch - b'0'), false));
    }
    if let Some(i) = b")!@#$%^&*(".iter().position(|&s| s == ch) {
        return Some((digit(i as u8), true));
    }
    punctuation
        .into_iter()
        .find(|p| ch == p.0 || (p.1 != 0 && ch == p.1))
        .map(|p| (p.2, ch == p.1))
}

fn queue_key(s: SDL_Scancode, down: bool) {
    let (vk, scancode, extended) = key_codes(s);
    queue(Event {
        kind: EV_KEY,
        down: down.into(),
        vk,
        scancode,
        extended,
        ..Event::default()
    });
}

/// Text typed without keys (an on-screen keyboard's, in a browser): its characters as key
/// presses. Text that keys typed came with them.
fn text_typed(text: &[u8]) {
    if INPUT.get().key_typed {
        INPUT.get().key_typed = false;
        return;
    }
    for (s, shift) in text.iter().filter_map(|&c| us_key(c)) {
        if shift {
            queue_key(SDL_SCANCODE_LSHIFT, true);
        }
        queue_key(s, true);
        queue_key(s, false);
        if shift {
            queue_key(SDL_SCANCODE_LSHIFT, false);
        }
    }
}

// ---- gamepad ----

/// The window's mouse pointer to the frame position (x, y), and the move to the program.
fn point_at(x: f32, y: f32) {
    let v = video();
    let (mut wx, mut wy) = (x, y);
    // SAFETY: our window and renderer.
    unsafe {
        if !v.window.is_null() && !v.renderer.is_null() {
            SDL_RenderCoordinatesToWindow(v.renderer, x, y, &mut wx, &mut wy);
            SDL_WarpMouseInWindow(v.window, wx, wy);
        }
    }
    INPUT.get().last = (x, y);
    queue(Event {
        kind: EV_MOUSE_MOVE,
        x: x as i32,
        y: y as i32,
        ..Event::default()
    });
}

fn mouse_button(button: i32, down: bool) {
    let (x, y) = INPUT.get().last;
    queue(Event {
        kind: EV_MOUSE_BUTTON,
        x: x as i32,
        y: y as i32,
        button,
        down: down.into(),
        ..Event::default()
    });
}

fn wheel(notches: i32) {
    let (x, y) = INPUT.get().last;
    queue(Event {
        kind: EV_WHEEL,
        x: x as i32,
        y: y as i32,
        delta: notches * 120,
        ..Event::default()
    });
}

/// Hold the arrow keys (left, right, up, down) as wanted.
fn arrows(wanted: [bool; 4]) {
    const KEYS: [SDL_Scancode; 4] = [
        SDL_SCANCODE_LEFT,
        SDL_SCANCODE_RIGHT,
        SDL_SCANCODE_UP,
        SDL_SCANCODE_DOWN,
    ];
    let held = INPUT.get().pad.get_or_insert_with(Pad::default).arrows;
    for i in 0..4 {
        if held[i] != wanted[i] {
            queue_key(KEYS[i], wanted[i]);
        }
    }
    INPUT.get().pad.get_or_insert_with(Pad::default).arrows = wanted;
}

fn gamepad_button(button: SDL_GamepadButton, down: bool) {
    let pad = INPUT.get().pad.get_or_insert_with(Pad::default);
    match button {
        SDL_GAMEPAD_BUTTON_START => pad.start = down,
        SDL_GAMEPAD_BUTTON_BACK => pad.back = down,
        _ => {}
    }
    if button == SDL_GAMEPAD_BUTTON_GUIDE && down || pad.start && pad.back && down {
        INPUT.get().menu_wanted = true;
        return;
    }
    if !video().display.gamepad {
        return;
    }
    let key = |s| queue_key(s, down);
    match button {
        SDL_GAMEPAD_BUTTON_SOUTH => mouse_button(1, down),
        SDL_GAMEPAD_BUTTON_EAST => mouse_button(2, down),
        SDL_GAMEPAD_BUTTON_WEST => key(SDL_SCANCODE_SPACE),
        SDL_GAMEPAD_BUTTON_NORTH => key(SDL_SCANCODE_RETURN),
        SDL_GAMEPAD_BUTTON_START => key(SDL_SCANCODE_ESCAPE),
        SDL_GAMEPAD_BUTTON_LEFT_SHOULDER if down => wheel(-1),
        SDL_GAMEPAD_BUTTON_RIGHT_SHOULDER if down => wheel(1),
        SDL_GAMEPAD_BUTTON_DPAD_LEFT => key(SDL_SCANCODE_LEFT),
        SDL_GAMEPAD_BUTTON_DPAD_RIGHT => key(SDL_SCANCODE_RIGHT),
        SDL_GAMEPAD_BUTTON_DPAD_UP => key(SDL_SCANCODE_UP),
        SDL_GAMEPAD_BUTTON_DPAD_DOWN => key(SDL_SCANCODE_DOWN),
        _ => {}
    }
}

/// The sticks: the left one moves the pointer, the right one scrolls.
fn gamepad_sticks(now: u64) {
    let v = video();
    let frame = v.frame;
    let enabled = v.display.gamepad;
    let Some(pad) = INPUT.get().pad.as_mut().filter(|p| p.open != 0 && enabled) else {
        return;
    };
    let gamepad = pad.open as *mut SDL_Gamepad;
    let axis = |a| {
        // SAFETY: an open gamepad.
        let v = f32::from(unsafe { SDL_GetGamepadAxis(gamepad, a) }) / 32767.0;
        if v.abs() < DEAD_ZONE {
            0.0
        } else {
            v
        }
    };
    let (x, y) = (axis(SDL_GAMEPAD_AXIS_LEFTX), axis(SDL_GAMEPAD_AXIS_LEFTY));
    let (rx, ry) = (axis(SDL_GAMEPAD_AXIS_RIGHTX), axis(SDL_GAMEPAD_AXIS_RIGHTY));
    let dt = now.saturating_sub(pad.moved_at).min(100) as f32 / 1000.0;
    pad.moved_at = now;
    let scroll = [rx < -0.5, rx > 0.5, ry < -0.5, ry > 0.5];
    let changed = scroll != pad.arrows;
    let mut to = None;
    if x != 0.0 || y != 0.0 {
        let speed = frame.1 as f32 / STICK_CROSSING_S * dt;
        pad.pointer.0 = (pad.pointer.0 + x * x.abs() * speed).clamp(0.0, frame.0 as f32 - 1.0);
        pad.pointer.1 = (pad.pointer.1 + y * y.abs() * speed).clamp(0.0, frame.1 as f32 - 1.0);
        to = Some(pad.pointer);
    } else {
        pad.pointer = INPUT.get().last;
    }
    if let Some((x, y)) = to {
        point_at(x, y);
    }
    if changed {
        arrows(scroll);
    }
}

// ---- touch: a press held back, pinching and scrolling ----

/// Two fingers dragged move the map with them.
fn two_fingers() {
    let frame = video().frame;
    let gestures = video().display.touch_gestures;
    let i = INPUT.get();
    if i.fingers.len() != 2 || !gestures {
        i.pan = None;
        return;
    }
    let (a, b) = (i.fingers[0], i.fingers[1]);
    let middle = ((a.1 + b.1) / 2.0, (a.2 + b.2) / 2.0);
    let last = *i.pan.get_or_insert(middle);
    let (dx, dy) = (middle.0 - last.0, middle.1 - last.1);
    if !i.panning && dx.abs() <= PAN_SLOP && dy.abs() <= PAN_SLOP {
        return; // a pinch moves the middle a little too
    }
    let (w, h) = (frame.0 as f32, frame.1 as f32);
    let (dx, dy) = ((dx * w).round() as i32, (dy * h).round() as i32);
    i.glide.scroll.0 += dx;
    i.glide.scroll.1 += dy;
    // SAFETY: no requirements.
    i.glide.moved(dx, dy, unsafe { SDL_GetTicks() });
    (i.panning, i.pan) = (true, Some(middle));
}

fn fingers_up() {
    let i = INPUT.get();
    if i.panning {
        // SAFETY: no requirements.
        i.glide.lifted(unsafe { SDL_GetTicks() });
    }
    (i.pinching, i.pan, i.panning) = (false, None, false);
}

fn finger_set(id: SDL_FingerID, x: f32, y: f32, down: bool) {
    let f = &mut INPUT.get().fingers;
    let i = f.iter().position(|f| f.0 == id);
    match (i, down) {
        (Some(i), false) => {
            f.swap_remove(i);
        }
        (Some(i), true) => f[i] = (id, x, y),
        (None, true) if f.len() < FINGERS => f.push((id, x, y)),
        _ => {}
    }
}

/// A second finger: the first one's press, if still held, is no click.
fn start_pinch() {
    let i = INPUT.get();
    i.held = None;
    i.pinching = true;
    i.pinch_scale = 1.0;
}

/// The wheel's notches for a pinch's scale, at the point between the fingers (or the pointer,
/// on a touchpad).
fn pinch_by(scale: f32) {
    if scale <= 0.0 || scale.is_nan() {
        return;
    }
    let i = INPUT.get();
    i.pinch_scale *= scale;
    let (x, y) = match i.fingers[..] {
        [a, b, ..] => ((a.1 + b.1) / 2.0, (a.2 + b.2) / 2.0),
        _ => i.last,
    };
    let beyond = |s: f32| !(1.0 / PINCH_STEP < s && s < PINCH_STEP);
    for _ in 0..4 {
        let s = INPUT.get().pinch_scale;
        if !beyond(s) {
            break;
        }
        queue(Event {
            kind: EV_WHEEL,
            source: SRC_TOUCH,
            x: x as i32,
            y: y as i32,
            delta: if s > 1.0 { 120 } else { -120 },
            ..Event::default()
        });
        INPUT.get().pinch_scale = if s > 1.0 {
            s / PINCH_STEP
        } else {
            s * PINCH_STEP
        };
    }
    if beyond(INPUT.get().pinch_scale) {
        INPUT.get().pinch_scale = 1.0; // more than a few notches at once: the rest is dropped
    }
}

/// What becomes of a pointer event made from a finger or a pen's tip: false if dropped (or
/// kept for later).
fn touch_pointer(e: &Event) -> bool {
    let gestures = video().display.touch_gestures;
    // SAFETY: no requirements.
    let now = unsafe { SDL_GetTicks() };
    if e.kind == EV_MOUSE_BUTTON && e.button == 1 {
        let i = INPUT.get();
        if e.down != 0 {
            if !i.pinching && i.fingers.len() < 2 {
                i.held = Some((*e, now));
                if i.barrel {
                    give_held(false); // a frame at once
                }
            }
            return false;
        }
        match i.held {
            // Rested and lifted: a right click.
            Some((press, at)) if gestures && now - at >= LONG_PRESS_MS => {
                i.held = None;
                for down in [1, 0] {
                    queue(Event {
                        button: 2,
                        down,
                        ..press
                    });
                }
            }
            _ => give_held(false), // a tap: the press, then this release
        }
        let i = INPUT.get();
        if i.pressed {
            i.pressed = false;
            if i.drag.pannable && i.drag.claimed && i.drag.moved {
                i.glide.lifted(now);
            }
            let mut up = *e;
            if i.drag.claimed {
                (up.x, up.y) = i.drag.from;
            }
            queue(up);
        }
        return false;
    }
    if e.kind == EV_MOUSE_MOVE {
        let i = INPUT.get();
        if i.pinching {
            return false;
        }
        // The press and this move after it, both by the queue.
        let pressing = i.held.is_some();
        if let Some((press, at)) = i.held {
            let (dx, dy) = (e.x - press.x, e.y - press.y);
            if dx * dx + dy * dy <= TOUCH_SLOP * TOUCH_SLOP {
                return false; // the pointer stays at the press
            }
            // Moved at once: the map's drag. Moved after resting: a frame.
            give_held(gestures && now - at < LONG_PRESS_MS);
        }
        let i = INPUT.get();
        if i.pressed && i.drag.pannable {
            let d = &mut i.drag;
            let step = (e.x - d.last.0, e.y - d.last.1);
            d.delta.0 += step.0;
            d.delta.1 += step.1;
            d.last = (e.x, e.y);
            d.moved |= (e.x, e.y) != d.from;
            i.glide.moved(step.0, step.1, now);
            if d.claimed {
                return false; // the pointer stays, or the screen's edge would scroll too
            }
        }
        if pressing {
            queue(*e);
            return false;
        }
    }
    true
}

/// A finger of the input script (`RC_INPUT`): pressed (1), moved (2) or lifted (0) at a place
/// in the frame, through the same gestures as a real one.
pub fn script_finger(what: i32, x: i32, y: i32) {
    let e = Event {
        kind: if what == 2 {
            EV_MOUSE_MOVE
        } else {
            EV_MOUSE_BUTTON
        },
        button: i32::from(what != 2),
        down: i32::from(what == 1),
        source: SRC_TOUCH,
        x,
        y,
        ..Event::default()
    };
    INPUT.get().last = (x as f32, y as f32);
    if touch_pointer(&e) {
        queue(e);
    }
}

fn source_of(which: SDL_MouseID) -> i32 {
    if which == SDL_TOUCH_MOUSEID {
        SRC_TOUCH
    } else if which == SDL_PEN_MOUSEID {
        SRC_PEN
    } else {
        SRC_MOUSE
    }
}

/// An SDL event's meaning: `Some(event)`, or `None` to go on (queued events come first).
fn translate(ev: &SDL_Event) -> Option<Event> {
    // SAFETY: each arm reads the union's member its event type names.
    unsafe {
        let mut e = Event::default();
        match SDL_EventType(ev.r#type) {
            SDL_EVENT_FINGER_DOWN | SDL_EVENT_FINGER_MOTION => {
                let t = ev.tfinger;
                if t.touchID == SDL_MOUSE_TOUCHID || t.touchID == SDL_PEN_TOUCHID {
                    return None; // SDL's touches from the mouse and the pen
                }
                if SDL_EventType(ev.r#type) == SDL_EVENT_FINGER_DOWN {
                    INPUT.get().glide.stop();
                }
                finger_set(t.fingerID, t.x, t.y, true);
                two_fingers();
                let i = INPUT.get();
                if SDL_EventType(ev.r#type) == SDL_EVENT_FINGER_DOWN
                    && i.fingers.len() >= 2
                    && !i.pinching
                {
                    start_pinch();
                }
                None
            }
            SDL_EVENT_FINGER_UP | SDL_EVENT_FINGER_CANCELED => {
                let t = ev.tfinger;
                if t.touchID != SDL_MOUSE_TOUCHID && t.touchID != SDL_PEN_TOUCHID {
                    finger_set(t.fingerID, 0.0, 0.0, false);
                    if INPUT.get().fingers.is_empty() {
                        fingers_up();
                    }
                }
                None
            }
            SDL_EVENT_PINCH_BEGIN => {
                start_pinch();
                None
            }
            SDL_EVENT_PINCH_UPDATE => {
                pinch_by(ev.pinch.scale);
                None
            }
            SDL_EVENT_PINCH_END => {
                if INPUT.get().fingers.is_empty() {
                    INPUT.get().pinching = false;
                }
                None
            }
            SDL_EVENT_QUIT | SDL_EVENT_WINDOW_CLOSE_REQUESTED => {
                e.kind = EV_QUIT;
                Some(e)
            }
            SDL_EVENT_MOUSE_MOTION => {
                let m = ev.motion;
                e.kind = EV_MOUSE_MOVE;
                e.source = source_of(m.which);
                (e.x, e.y) = (m.x as i32, m.y as i32);
                INPUT.get().last = (m.x, m.y);
                (e.source == SRC_MOUSE || touch_pointer(&e)).then_some(e)
            }
            SDL_EVENT_MOUSE_BUTTON_DOWN | SDL_EVENT_MOUSE_BUTTON_UP => {
                let b = ev.button;
                e.kind = EV_MOUSE_BUTTON;
                e.source = source_of(b.which);
                (e.x, e.y) = (b.x as i32, b.y as i32);
                e.button = match i32::from(b.button) {
                    SDL_BUTTON_LEFT => 1,
                    SDL_BUTTON_RIGHT => 2,
                    _ => 3,
                };
                e.down = b.down.into();
                if e.source == SRC_PEN && e.button == 2 {
                    INPUT.get().barrel = b.down;
                    return None; // the pen's button: a frame, not a right click
                }
                if b.down && e.source == SRC_MOUSE {
                    let i = INPUT.get();
                    i.drag = Drag::default();
                    i.glide.stop();
                }
                if b.down {
                    text_pressed(e.x, e.y);
                }
                (e.source == SRC_MOUSE || touch_pointer(&e)).then_some(e)
            }
            SDL_EVENT_MOUSE_WHEEL => {
                let w = ev.wheel;
                e.kind = EV_WHEEL;
                e.source = source_of(w.which);
                (e.x, e.y) = (w.mouse_x as i32, w.mouse_y as i32);
                // Whole notches: a smooth wheel (Wayland) sends fractions, which SDL adds up.
                e.delta = w.integer_y * 120;
                (w.integer_y != 0).then_some(e)
            }
            SDL_EVENT_KEY_DOWN | SDL_EVENT_KEY_UP => {
                let k = ev.key;
                if k.scancode == SDL_SCANCODE_F12 {
                    if k.down && !k.repeat {
                        INPUT.get().menu_wanted = true;
                    }
                    return None;
                }
                // The screenshot key; some desktops keep Print Screen for themselves.
                if k.scancode == SDL_SCANCODE_PRINTSCREEN || k.scancode == SDL_SCANCODE_F11 {
                    if k.down && !k.repeat {
                        crate::video::screenshot_png();
                    }
                    return None;
                }
                if !cfg!(target_os = "emscripten")
                    && k.scancode == SDL_SCANCODE_RETURN
                    && k.r#mod & SDL_KMOD_ALT != SDL_KMOD_NONE
                {
                    // Alt+Enter: full screen, or back to the window.
                    if k.down && !k.repeat {
                        toggle_fullscreen();
                    }
                    return None;
                }
                let printable =
                    k.key.0 >= 0x20 && k.key.0 & SDLK_SCANCODE_MASK.0 == 0 && k.key != SDLK_DELETE;
                let modified =
                    k.r#mod & (SDL_KMOD_CTRL | SDL_KMOD_ALT | SDL_KMOD_GUI) != SDL_KMOD_NONE;
                if k.down && printable && !modified {
                    INPUT.get().key_typed = true; // its text follows
                }
                (e.vk, e.scancode, e.extended) = key_codes(k.scancode);
                e.kind = EV_KEY;
                e.down = k.down.into();
                e.repeat = k.repeat.into();
                (e.vk != 0).then_some(e)
            }
            SDL_EVENT_TEXT_INPUT => {
                let text = ev.text.text;
                if !text.is_null() {
                    text_typed(CStr::from_ptr(text).to_bytes());
                }
                None
            }
            SDL_EVENT_GAMEPAD_ADDED => {
                let pad = INPUT.get().pad.get_or_insert_with(Pad::default);
                if pad.open == 0 {
                    pad.open = SDL_OpenGamepad(ev.gdevice.which) as usize;
                }
                None
            }
            SDL_EVENT_GAMEPAD_BUTTON_DOWN | SDL_EVENT_GAMEPAD_BUTTON_UP => {
                gamepad_button(
                    SDL_GamepadButton(i32::from(ev.gbutton.button)),
                    ev.gbutton.down,
                );
                None
            }
            SDL_EVENT_WINDOW_FOCUS_GAINED | SDL_EVENT_WINDOW_FOCUS_LOST => {
                e.kind = EV_FOCUS;
                e.down = (SDL_EventType(ev.r#type) == SDL_EVENT_WINDOW_FOCUS_GAINED).into();
                Some(e)
            }
            _ => None,
        }
    }
}

static MENU_REQUESTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Open the settings menu at the next call for input (a game's own button for it).
pub fn request_menu() {
    MENU_REQUESTED.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// The settings menu over the waiting game; the event it leaves behind.
fn open_menu() -> Option<Event> {
    use crate::menu::{self, Choice};
    match menu::open() {
        Choice::Launcher => {
            crate::host::restart_at_exit();
            Some(Event {
                kind: EV_QUIT,
                ..Event::default()
            })
        }
        Choice::Quit => Some(Event {
            kind: EV_QUIT,
            ..Event::default()
        }),
        _ => None,
    }
}

/// The next input event, if any.
pub fn poll() -> Option<Event> {
    // A press held long enough without a second finger is the game's.
    // SAFETY: no requirements.
    let now = unsafe { SDL_GetTicks() };
    let gestures = video().display.touch_gestures;
    if let Some((_, at)) = INPUT.get().held {
        if !gestures && now - at >= TOUCH_WAIT_MS {
            give_held(false); // held still: the press it was
        }
    }
    gamepad_sticks(now);
    if std::mem::take(&mut INPUT.get().menu_wanted) {
        if let Some(e) = open_menu() {
            return Some(e);
        }
    }
    if MENU_REQUESTED.swap(false, std::sync::atomic::Ordering::Relaxed) {
        if let Some(e) = open_menu() {
            return Some(e);
        }
    }
    if let Some(e) = INPUT.get().queued.pop_front() {
        return Some(e);
    }
    let mut ev = SDL_Event::default();
    // SAFETY: an event to fill; our renderer.
    unsafe {
        while SDL_PollEvent(&mut ev) {
            #[cfg(target_os = "ios")]
            crate::host::background::wait();
            let renderer = video().renderer;
            if !renderer.is_null() {
                SDL_ConvertEventToRenderCoordinates(renderer, &mut ev);
            }
            if let Some(e) = translate(&ev) {
                // Events queued meanwhile wait for the next call.
                return Some(e);
            }
            if let Some(e) = INPUT.get().queued.pop_front() {
                return Some(e);
            }
        }
    }
    None
}

#[cfg(test)]
#[path = "input_tests.rs"]
mod tests;
