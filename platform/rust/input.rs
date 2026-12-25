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
});

fn queue(e: Event) {
    let q = &mut INPUT.get().queued;
    if q.len() < QUEUE {
        q.push_back(e);
    }
}

fn give_held() {
    if let Some((press, _)) = INPUT.get().held.take() {
        INPUT.get().pressed = true;
        queue(press);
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

/// Text is being typed into a field at (x, y, width, height) in frame pixels, or no longer
/// (`None`): the host may show its on-screen keyboard. A keyboard the user put away comes back
/// when the field is tapped. Typed text comes as keys either way.
pub fn text_input(field: Option<(i32, i32, i32, i32)>) {
    INPUT.get().text = field;
    if field.is_some() {
        text_start();
        return;
    }
    let v = video();
    // SAFETY: our window.
    unsafe {
        if !v.window.is_null() && SDL_TextInputActive(v.window) {
            SDL_StopTextInput(v.window);
        }
    }
}

/// A press on the field brings back a keyboard the user put away.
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

// ---- touch: a press held back, and pinching ----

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

/// What becomes of a pointer event made from a finger: false if dropped (or kept for later).
fn touch_pointer(e: &Event) -> bool {
    if e.kind == EV_MOUSE_BUTTON && e.button == 1 {
        let i = INPUT.get();
        if e.down != 0 {
            if !i.pinching && i.fingers.len() < 2 {
                // SAFETY: no requirements.
                i.held = Some((*e, unsafe { SDL_GetTicks() }));
            }
            return false;
        }
        give_held(); // a tap: the press, then this release
        if INPUT.get().pressed {
            INPUT.get().pressed = false;
            queue(*e);
        }
        return false;
    }
    if e.kind == EV_MOUSE_MOVE {
        let i = INPUT.get();
        if i.pinching {
            return false;
        }
        if let Some((press, _)) = i.held {
            let (dx, dy) = (e.x - press.x, e.y - press.y);
            if dx * dx + dy * dy > TOUCH_SLOP * TOUCH_SLOP {
                give_held();
                queue(*e);
            }
            return false; // the pointer stays at the press
        }
    }
    true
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
                if t.touchID == SDL_MOUSE_TOUCHID {
                    return None; // SDL's touches from the mouse
                }
                finger_set(t.fingerID, t.x, t.y, true);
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
                if t.touchID != SDL_MOUSE_TOUCHID {
                    finger_set(t.fingerID, 0.0, 0.0, false);
                    if INPUT.get().fingers.is_empty() {
                        INPUT.get().pinching = false;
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
                (e.source != SRC_TOUCH || touch_pointer(&e)).then_some(e)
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
                if b.down {
                    text_pressed(e.x, e.y);
                }
                (e.source != SRC_TOUCH || touch_pointer(&e)).then_some(e)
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
            SDL_EVENT_WINDOW_FOCUS_GAINED | SDL_EVENT_WINDOW_FOCUS_LOST => {
                e.kind = EV_FOCUS;
                e.down = (SDL_EventType(ev.r#type) == SDL_EVENT_WINDOW_FOCUS_GAINED).into();
                Some(e)
            }
            _ => None,
        }
    }
}

/// The next input event, if any.
pub fn poll() -> Option<Event> {
    // A press held long enough without a second finger is the game's.
    // SAFETY: no requirements.
    let now = unsafe { SDL_GetTicks() };
    if INPUT.get().held.is_some_and(|h| now - h.1 >= TOUCH_WAIT_MS) {
        give_held();
    }
    if let Some(e) = INPUT.get().queued.pop_front() {
        return Some(e);
    }
    let mut ev = SDL_Event::default();
    // SAFETY: an event to fill; our renderer.
    unsafe {
        while SDL_PollEvent(&mut ev) {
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
