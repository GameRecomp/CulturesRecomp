// SPDX-License-Identifier: MIT
//! The message queue and input. Host input becomes the messages Windows would post (mouse,
//! keys, activation); key state is kept for `GetKeyboardState` and `ToAscii`, with a US keyboard
//! layout.
//!
//! In a game (shown through DirectDraw) input goes straight to the main window (or the window
//! with the capture, or the focus for keys). On our desktop, input is turned into messages when
//! the program reads them: the window under the pointer is found and asked (`WM_NCHITTEST`,
//! `WM_SETCURSOR`, `WM_MOUSEACTIVATE`), which needs a guest CPU. Timers, hooks, carets and the
//! modal loops (dialogs, menus, dragging) are here too.

use super::{dialog, paint, resources, window, *};
use crate::api::*;
use crate::host::{
    self, Event, EV_FOCUS, EV_KEY, EV_MOUSE_BUTTON, EV_MOUSE_MOVE, EV_QUIT, EV_WHEEL,
};
use rc_runtime::{clock, imports, thread};
use std::collections::VecDeque;

const QUEUE: usize = 1024;
const TIMERS: usize = 128;
const RAW: usize = 256;
const INJECTED: usize = 64;
const HOOK_SLOTS: usize = 32;
/// A message whose window is gone.
const DROPPED: u32 = u32::MAX;

#[derive(Clone, Copy)]
struct Msg {
    hwnd: u32,
    message: u32,
    wparam: u32,
    lparam: u32,
    time: u32,
    x: i32,
    y: i32,
    /// Whose queue it is in (the window's thread).
    thread: u32,
}

struct Timer {
    hwnd: u32,
    id: u32,
    elapse: u32,
    proc: u32,
    thread: u32,
    due: u64,
}

/// A hook belongs to a thread (0: all of them) and sees only that thread's events.
struct Hook {
    kind: i32,
    proc: u32,
    handle: u32,
    thread: u32,
}

struct Caret {
    x: i32,
    y: i32,
}

struct Input {
    queue: VecDeque<Msg>,
    mouse_x: i32,
    mouse_y: i32,
    /// While a button is held, where the program put the pointer and where the mouse was then.
    anchor: Option<((i32, i32), (i32, i32))>,
    keys: [u8; 256],
    last_time: u32,
    last_pos: u32,
    quit_requested: bool,
    /// Events injected by a script, delivered before the host's.
    injected: VecDeque<Event>,
    /// Input on our desktop waits here until the program reads its messages.
    raw: VecDeque<Event>,
    observers: Vec<unsafe extern "C" fn(*const Event)>,
    pump_hooks: Vec<unsafe extern "C" fn(*mut Cpu)>,
    last_source: i32,
    /// time, window, message and position of the last button press.
    last_down: (u32, u32, u32, i32, i32),
    timers: Vec<Option<Timer>>,
    next_timer: u32,
    /// Newest first.
    hooks: Vec<Hook>,
    next_hook: u32,
    caret: Caret,
}

static INPUT: Global<Option<Input>> = Global::new(None);

fn state() -> &'static mut Input {
    INPUT.get().get_or_insert_with(|| Input {
        queue: VecDeque::new(),
        mouse_x: 0,
        mouse_y: 0,
        anchor: None,
        keys: [0; 256],
        last_time: 0,
        last_pos: 0,
        quit_requested: false,
        injected: VecDeque::new(),
        raw: VecDeque::new(),
        observers: Vec::new(),
        pump_hooks: Vec::new(),
        last_source: 0,
        last_down: (0, 0, 0, 0, 0),
        timers: Vec::new(),
        next_timer: 0x7f00,
        hooks: Vec::new(),
        next_hook: 0x00ab_0000,
        caret: Caret { x: 0, y: 0 },
    })
}

fn now() -> u32 {
    clock::peek_ms() as u32
}

pub fn key_state(vk: u32) -> u8 {
    state().keys[(vk & 0xff) as usize]
}

/// Where the mouse is, in frame (screen) coordinates.
pub fn mouse() -> (i32, i32) {
    (state().mouse_x, state().mouse_y)
}

/// Who else sees the input as the program gets it (DirectInput).
pub fn add_observer(f: unsafe extern "C" fn(*const Event)) {
    state().observers.push(f);
}

/// Run `f` whenever the program looks for messages.
pub fn add_pump_hook(f: unsafe extern "C" fn(*mut Cpu)) {
    state().pump_hooks.push(f);
}

/// Deliver an input event as if the host had sent it (scripted input).
pub fn inject(e: Event) {
    let s = state();
    if s.injected.len() < INJECTED {
        s.injected.push_back(e);
    }
}

pub fn post(hwnd: u32, message: u32, wparam: u32, lparam: u32) {
    let owner = window::thread_of(hwnd);
    let owner = if hwnd != 0 && owner != 0 {
        owner
    } else {
        thread::id()
    };
    let s = state();
    if s.queue.len() >= QUEUE {
        return; // full: Windows drops too
    }
    let m = Msg {
        hwnd,
        message,
        wparam,
        lparam,
        time: now(),
        x: s.mouse_x,
        y: s.mouse_y,
        thread: owner,
    };
    // Mouse moves coalesce, as Windows' do.
    match s.queue.back_mut() {
        Some(last) if message == WM_MOUSEMOVE && last.message == message && last.hwnd == hwnd => {
            *last = m
        }
        _ => s.queue.push_back(m),
    }
}

/// The next message to be read: what `TranslateMessage` generates.
fn post_front(hwnd: u32, message: u32, wparam: u32, lparam: u32) {
    let s = state();
    if s.queue.len() >= QUEUE {
        return;
    }
    s.queue.push_front(Msg {
        hwnd,
        message,
        wparam,
        lparam,
        time: now(),
        x: s.mouse_x,
        y: s.mouse_y,
        thread: thread::id(),
    });
}

fn mk_flags() -> u32 {
    let k = &state().keys;
    [
        (0x01, 0x01),
        (0x02, 0x02),
        (0x10, 0x04),
        (0x11, 0x08),
        (0x04, 0x10),
    ]
    .into_iter()
    .filter(|&(vk, _)| k[vk] & 0x80 != 0)
    .fold(0, |f, (_, bit)| f | bit)
}

/// Whether a mouse button (left, right, middle) is down.
fn buttons_held() -> bool {
    let k = &state().keys;
    [0x01, 0x02, 0x04]
        .iter()
        .any(|&vk: &usize| k[vk] & 0x80 != 0)
}

fn next_event() -> Option<Event> {
    if let Some(e) = state().injected.pop_front() {
        return Some(e);
    }
    let e = host::poll()?;
    // SAFETY: an event of the platform.
    unsafe { crate::frames::rc_record_event(&e) };
    Some(e)
}

/// The key state after a button event.
fn button(e: &Event) {
    let vk = [0, 0x01, 0x02, 0x04][(e.button & 3) as usize];
    state().keys[vk] = if e.down != 0 { 0x80 } else { 0 };
}

/// Key state and the key messages' lParam; the message to send and it.
fn key_event(e: &Event) -> (u32, u32) {
    let s = state();
    let k = &mut s.keys[(e.vk & 0xff) as usize];
    if e.down != 0 && *k & 0x80 == 0 {
        *k ^= 1; // toggle state, as Caps Lock shows it
    }
    let was_down = *k & 0x80 != 0;
    *k = (*k & 1) | if e.down != 0 { 0x80 } else { 0 };
    let alt = s.keys[0x12] & 0x80 != 0;
    let lp = 1
        | ((e.scancode as u32 & 0xff) << 16)
        | ((e.extended as u32) << 24)
        | u32::from(alt) << 29
        | u32::from(was_down) << 30
        | u32::from(e.down == 0) << 31;
    let message = match (alt || e.vk == 0x12 || e.vk == 0x79, e.down != 0) {
        (true, true) => WM_SYSKEYDOWN,
        (true, false) => WM_SYSKEYUP,
        (false, true) => WM_KEYDOWN,
        (false, false) => WM_KEYUP,
    };
    (message, lp)
}

fn quit() {
    if !state().quit_requested {
        state().quit_requested = true;
        post(window::main_window(), WM_CLOSE, 0, 0);
    }
}

fn button_message(b: i32, down: bool) -> u32 {
    // WM_LBUTTONDOWN 0x201, RBUTTON 0x204, MBUTTON 0x207; up is +1.
    (WM_LBUTTONDOWN as i32 + 3 * (b - 1) + i32::from(!down)) as u32
}

fn deliver(ev: &Event) {
    for f in state().observers.clone() {
        // SAFETY: an event of the platform's layout.
        unsafe { f(ev) };
    }
    let mut e = *ev;
    if paint::desktop_active() {
        let s = state();
        if s.raw.len() < RAW {
            s.raw.push_back(e);
        }
        return;
    }
    let main = window::main_window();
    let to = match window::capture() {
        0 => main,
        cap => cap,
    };
    if to == 0 {
        return;
    }
    if matches!(e.kind, EV_MOUSE_MOVE | EV_MOUSE_BUTTON | EV_WHEEL) {
        // On the screen, as Windows keeps the cursor: the window can be larger than the game's
        // frame (bars beside it), and a drag goes on outside the window.
        let (mut w, mut h) = (0, 0);
        // SAFETY: two integers to fill.
        crate::ddraw::rc_ddraw_mode(&mut w, &mut h);
        if w != 0 && h != 0 {
            e.x = e.x.clamp(0, w as i32 - 1);
            e.y = e.y.clamp(0, h as i32 - 1);
        }
    }
    match e.kind {
        EV_QUIT => quit(),
        EV_MOUSE_MOVE => {
            (state().mouse_x, state().mouse_y) = (e.x, e.y);
            post(to, WM_MOUSEMOVE, mk_flags(), mkpoint(e.x, e.y));
        }
        EV_MOUSE_BUTTON => {
            (state().mouse_x, state().mouse_y) = (e.x, e.y);
            button(&e);
            post(
                to,
                button_message(e.button, e.down != 0),
                mk_flags(),
                mkpoint(e.x, e.y),
            );
        }
        EV_WHEEL => {
            let wp = ((e.delta as u32 & 0xffff) << 16) | mk_flags();
            post(to, WM_MOUSEWHEEL, wp, mkpoint(e.x, e.y));
        }
        EV_KEY => {
            let (message, lp) = key_event(&e);
            let f = window::focus();
            post(if f != 0 { f } else { main }, message, e.vk as u32, lp);
        }
        EV_FOCUS => post(main, WM_ACTIVATEAPP, e.down as u32, 1),
        _ => {}
    }
}

/// Deliver host events (input, window changes) into the message queue.
pub fn pump_events() {
    while let Some(e) = next_event() {
        if matches!(e.kind, EV_MOUSE_MOVE | EV_MOUSE_BUTTON | EV_WHEEL) {
            state().last_source = e.source;
        }
        deliver(&e);
    }
}

/// The window that gets the mouse at (x, y) on the desktop and its hit test: windows that answer
/// HTTRANSPARENT hand on to the window below (here: the parent).
unsafe fn mouse_target(c: *mut Cpu, x: i32, y: i32) -> (u32, u32) {
    let capture = window::capture();
    if capture != 0 {
        return (capture, HTCLIENT);
    }
    let mut h = window::from_point(x, y);
    while h != 0 {
        let hit = window::send(c, h, WM_NCHITTEST, 0, mkpoint(x, y));
        if hit != HTTRANSPARENT {
            return (h, hit);
        }
        h = window::parent_of(h);
    }
    (0, 0)
}

/// Desktop input into messages (needs the guest for the questions asked on the way).
unsafe fn route_raw(c: *mut Cpu) {
    while let Some(e) = state().raw.pop_front() {
        match e.kind {
            EV_QUIT => quit(),
            EV_MOUSE_MOVE | EV_MOUSE_BUTTON => route_pointer(c, &e),
            EV_WHEEL => {
                let f = match window::focus() {
                    0 => window::active(),
                    f => f,
                };
                if f != 0 {
                    let wp = ((e.delta as u32 & 0xffff) << 16) | mk_flags();
                    post(f, WM_MOUSEWHEEL, wp, mkpoint(e.x, e.y));
                }
            }
            EV_KEY => {
                let (message, lp) = key_event(&e);
                let f = match window::focus() {
                    0 => window::active(),
                    f => f,
                };
                if f != 0 {
                    post(f, message, e.vk as u32, lp);
                }
            }
            _ => {}
        }
    }
}

unsafe fn route_pointer(c: *mut Cpu, e: &Event) {
    (state().mouse_x, state().mouse_y) = (e.x, e.y);
    let is_button = e.kind == EV_MOUSE_BUTTON;
    if is_button {
        button(e);
    }
    let (h, hit) = mouse_target(c, e.x, e.y);
    if h == 0 {
        return;
    }
    let down = is_button && e.down != 0;
    let base = if is_button {
        button_message(e.button, e.down != 0)
    } else {
        WM_MOUSEMOVE
    };
    let top = window::top_level(h);
    if window::capture() == 0 && !window::enabled(top) {
        return; // a window disabled for a modal dialog
    }
    window::send(c, h, WM_SETCURSOR, h, hit | (base << 16));
    if !window::exists(h) {
        return;
    }
    if down && top != window::active() {
        let r = window::send(c, h, WM_MOUSEACTIVATE, top, hit | (base << 16));
        if r == 1 || r == 2 {
            window::activate(c, top);
        }
        if r == 2 || r == 4 || !window::exists(h) {
            return; // ...ANDEAT
        }
    }
    let client = hit == HTCLIENT || window::capture() == h;
    let mut message = base;
    if down {
        let time = now();
        let double_clicks = window::get(h)
            .and_then(|w| resources::class(w.class))
            .is_some_and(|k| k.style & CS_DBLCLKS != 0);
        let (last_time, last_window, last_message, lx, ly) = state().last_down;
        let (dx, dy) = (e.x - lx, e.y - ly);
        let double = h == last_window
            && base == last_message
            && time.wrapping_sub(last_time) < 500
            && dx * dx + dy * dy <= 16
            && (!client || double_clicks);
        if double {
            message = base + 2; // WM_xBUTTONDBLCLK
        }
        state().last_down = (if double { 0 } else { time }, h, base, e.x, e.y);
    }
    if client {
        let (ox, oy) = window::client_origin(h);
        post(h, message, mk_flags(), mkpoint(e.x - ox, e.y - oy));
    } else {
        post(
            h,
            message - WM_MOUSEMOVE + WM_NCMOUSEMOVE,
            hit,
            mkpoint(e.x, e.y),
        );
    }
}

/// Remove a destroyed window's timers and messages.
pub fn forget(hwnd: u32) {
    let s = state();
    for t in &mut s.timers {
        if t.as_ref().is_some_and(|t| t.hwnd == hwnd) {
            *t = None;
        }
    }
    for m in &mut s.queue {
        if m.hwnd == hwnd {
            (m.message, m.hwnd) = (DROPPED, 0);
        }
    }
    if s.last_down.1 == hwnd {
        s.last_down.1 = 0;
    }
}

// ---- hooks ----

/// The hooks of `kind` for this thread from position `from` on: the result of the first (it
/// calls the next with `CallNextHookEx`).
unsafe fn call_from(
    c: *mut Cpu,
    from: usize,
    kind: i32,
    code: u32,
    wp: u32,
    lp: u32,
) -> Option<u32> {
    let me = thread::id();
    let proc = state()
        .hooks
        .iter()
        .skip(from)
        .find(|h| h.kind == kind && (h.thread == 0 || h.thread == me))?
        .proc;
    Some(imports::call_guest(c, proc, &[code, wp, lp]))
}

/// Call the hook chain of a kind (WH_CBT 5, ...): the result of the first hook, if there is one.
pub unsafe fn call_hooks(c: *mut Cpu, kind: i32, code: u32, wp: u32, lp: u32) -> Option<u32> {
    call_from(c, 0, kind, code, wp, lp)
}

// ---- reading messages ----

fn fill_msg(out: u32, m: &Msg) {
    let fields = [
        m.hwnd, m.message, m.wparam, m.lparam, m.time, m.x as u32, m.y as u32,
    ];
    for (i, v) in fields.into_iter().enumerate() {
        st32(out + 4 * i as u32, v);
    }
    state().last_time = m.time;
    state().last_pos = mkpoint(m.x, m.y);
}

fn for_window(msg_hwnd: u32, hwnd: u32) -> bool {
    match hwnd {
        0 => true,
        u32::MAX => msg_hwnd == 0,
        _ => {
            let mut h = msg_hwnd;
            while h != 0 && h != hwnd {
                h = window::parent_of(h);
            }
            h != 0
        }
    }
}

/// A message that is not in the queue (`WM_PAINT`, `WM_TIMER`).
fn made(hwnd: u32, message: u32, wparam: u32, lparam: u32) -> Msg {
    let (x, y) = mouse();
    Msg {
        hwnd,
        message,
        wparam,
        lparam,
        time: now(),
        x,
        y,
        thread: thread::id(),
    }
}

/// The next message into `out` (MSG*), false if none; `remove` takes it.
pub unsafe fn peek(c: *mut Cpu, out: u32, hwnd: u32, lo: u32, hi: u32, remove: bool) -> bool {
    pump_events();
    for f in state().pump_hooks.clone() {
        f(c);
    }
    thread::yield_now();
    window::process_sent(c);
    if paint::desktop_active() {
        route_raw(c);
    }
    let any = lo == 0 && hi == 0;
    let wanted = |m: u32| any || (m >= lo && m <= hi);
    let me = thread::id();
    let mut i = 0;
    while i < state().queue.len() {
        let m = state().queue[i];
        if m.thread != me || !for_window(m.hwnd, hwnd) || !wanted(m.message) {
            i += 1;
            continue;
        }
        if remove {
            state().queue.remove(i);
        } else {
            i += 1;
        }
        if m.message == DROPPED {
            continue; // its window is gone
        }
        fill_msg(out, &m);
        if remove {
            call_hooks(c, 3, 0, 1, out); // WH_GETMESSAGE
        }
        return true;
    }
    // An empty queue: WM_PAINT for a window that needs it (frames are painted on the way).
    if wanted(WM_PAINT) {
        let p = paint::paint_next(c, if hwnd == u32::MAX { 0 } else { hwnd });
        if p != 0 {
            fill_msg(out, &made(p, WM_PAINT, 0, 0));
            return true;
        }
    }
    // Then timers that are due.
    if wanted(WM_TIMER) {
        let time = clock::peek_ms();
        let due = state()
            .timers
            .iter_mut()
            .flatten()
            .find(|t| time >= t.due && t.thread == me && for_window(t.hwnd, hwnd));
        if let Some(t) = due {
            if remove {
                t.due = time + u64::from(t.elapse);
            }
            let m = made(t.hwnd, WM_TIMER, t.id, t.proc);
            fill_msg(out, &m);
            return true;
        }
    }
    paint::follow(c);
    paint::present(false);
    thread::poll();
    false
}

// ---- translating and dispatching ----

/// US layout: the character a key gives, without and with shift.
fn key_char(vk: u32, shift: bool, caps: bool) -> Option<u8> {
    let pick = |plain: u8, shifted: u8| if shift { shifted } else { plain };
    Some(match vk {
        0x41..=0x5a => {
            if shift ^ caps {
                vk as u8
            } else {
                vk as u8 + 32
            }
        }
        0x30..=0x39 => pick(vk as u8, b")!@#$%^&*("[(vk - 0x30) as usize]),
        0x60..=0x69 => b'0' + (vk - 0x60) as u8,
        0x20 => b' ',
        0x0d => b'\r',
        0x08 => 8,
        0x09 => b'\t',
        0x1b => 27,
        0x6a => b'*',
        0x6b => b'+',
        0x6d => b'-',
        0x6e => b'.',
        0x6f => b'/',
        0xba => pick(b';', b':'),
        0xbb => pick(b'=', b'+'),
        0xbc => pick(b',', b'<'),
        0xbd => pick(b'-', b'_'),
        0xbe => pick(b'.', b'>'),
        0xbf => pick(b'/', b'?'),
        0xc0 => pick(b'`', b'~'),
        0xdb => pick(b'[', b'{'),
        0xdc => pick(b'\\', b'|'),
        0xdd => pick(b']', b'}'),
        0xde => pick(b'\'', b'"'),
        _ => return None,
    })
}

/// `TranslateMessage`'s work on a MSG: whether it made a character.
pub fn translate(p: u32) -> bool {
    let (m, vk) = (ld32(p + 4), ld32(p + 8));
    if m != WM_KEYDOWN && m != WM_SYSKEYDOWN {
        return false;
    }
    let ch = key_char(vk, key_state(0x10) & 0x80 != 0, key_state(0x14) & 1 != 0);
    let Some(ch) = ch.filter(|_| key_state(0x11) & 0x80 == 0) else {
        return false;
    };
    let message = if m == WM_KEYDOWN { WM_CHAR } else { WM_SYSCHAR };
    post_front(ld32(p), message, ch.into(), ld32(p + 12));
    true
}

/// Run a modal loop: messages are read and dispatched (with `IsDialogMessage` for `dialog`)
/// until `done`.
pub unsafe fn modal_loop(c: *mut Cpu, dialog_hwnd: u32, done: impl Fn() -> bool) {
    let m = vm::heap_alloc(0, 28, false);
    while !done() {
        if !peek(c, m, 0, 0, 0, true) {
            thread::sleep(1);
            continue;
        }
        let message = ld32(m + 4);
        if message == WM_QUIT {
            post_front(0, WM_QUIT, ld32(m + 8), 0); // for the program's own loop
            break;
        }
        // WH_MSGFILTER
        if call_hooks(c, -1, if dialog_hwnd != 0 { 0 } else { 2 }, 0, m).is_some_and(|r| r != 0) {
            continue;
        }
        if dialog_hwnd != 0 && dialog::is_dialog_message(c, dialog_hwnd, m) {
            continue;
        }
        let (hwnd, wp, lp) = (ld32(m), ld32(m + 8), ld32(m + 12));
        translate(m);
        if message == WM_TIMER && lp != 0 {
            imports::call_guest(c, lp, &[hwnd, WM_TIMER, wp, now()]);
        } else if window::exists(hwnd) {
            window::send(c, hwnd, message, wp, lp);
        }
    }
    vm::heap_free(m);
}

/// Follow the mouse while a button is held (dragging, menus, scroll bars): the next position;
/// false when the button is released. The desktop is presented meanwhile.
pub unsafe fn track(c: *mut Cpu, x: &mut i32, y: &mut i32) -> bool {
    loop {
        pump_events();
        while let Some(e) = state().raw.pop_front() {
            if e.kind == EV_MOUSE_MOVE || e.kind == EV_MOUSE_BUTTON {
                if e.kind == EV_MOUSE_BUTTON {
                    button(&e);
                }
                (state().mouse_x, state().mouse_y) = (e.x, e.y);
                (*x, *y) = (e.x, e.y);
                if e.kind == EV_MOUSE_MOVE {
                    return true;
                }
                if e.down == 0 {
                    return false;
                }
            }
            if e.kind == EV_KEY && e.vk == 0x1b && e.down != 0 {
                return false;
            }
            if e.kind == EV_QUIT {
                unread(e);
                return false;
            }
        }
        if key_state(0x01) & 0x80 == 0 && key_state(0x02) & 0x80 == 0 {
            return false;
        }
        paint::follow(c);
        paint::paint_all(c);
        paint::present(false);
        thread::sleep(1);
    }
}

/// The next input event for a menu or other modal tracking (raw, on the desktop).
pub fn next_raw() -> Option<Event> {
    pump_events();
    let e = state().raw.pop_front()?;
    if e.kind == EV_MOUSE_MOVE || e.kind == EV_MOUSE_BUTTON {
        (state().mouse_x, state().mouse_y) = (e.x, e.y);
        if e.kind == EV_MOUSE_BUTTON {
            button(&e);
        }
    } else if e.kind == EV_KEY {
        key_event(&e);
    }
    Some(e)
}

/// An event a tracking loop does not want after all goes back.
pub fn unread(e: Event) {
    state().raw.push_front(e);
}

stdcall! {
    fn peek_message(cpu, out, hwnd, lo, hi, flags) { peek(cpu, out, hwnd, lo, hi, flags & 1 != 0).into() }
    // Waits for a message; 0 for WM_QUIT.
    fn get_message(cpu, out, hwnd, lo, hi) {
        while !peek(cpu, out, hwnd, lo, hi, true) {
            thread::sleep(1);
        }
        u32::from(ld32(out + 4) != WM_QUIT)
    }
    fn wait_message(cpu) {
        let tmp = vm::heap_alloc(0, 28, false);
        while !peek(cpu, tmp, 0, 0, 0, false) {
            thread::sleep(1);
        }
        vm::heap_free(tmp);
        1
    }
    fn get_message_time(cpu) { state().last_time }
    fn get_message_pos(cpu) { state().last_pos }
    fn translate_message(cpu, m) { translate(m).into() }
    fn dispatch_message(cpu, p) {
        let (hwnd, m) = (ld32(p), ld32(p + 4));
        if m == WM_TIMER && ld32(p + 12) != 0 {
            return imports::call_guest(cpu, ld32(p + 12), &[hwnd, WM_TIMER, ld32(p + 8), now()]);
        }
        let mut r = 0;
        if window::exists(hwnd) {
            r = window::send(cpu, hwnd, m, ld32(p + 8), ld32(p + 12));
            if m == WM_PAINT && window::exists(hwnd) {
                paint::validate(hwnd); // a program that does not validate gets no second WM_PAINT
            }
        }
        if trace(c"messages") && m != WM_MOUSEMOVE {
            eprintln!("[msg] {m:#06x} to {hwnd:#x} wp {:#x} lp {:#x} -> {r:#x}", ld32(p + 8), ld32(p + 12));
        }
        r
    }
    fn send_message(cpu, hwnd, msg, wp, lp) {
        if hwnd == 0xffff {
            // HWND_BROADCAST: the top-level windows
            let mut h = window::first_child(0);
            while h != 0 {
                window::send(cpu, h, msg, wp, lp);
                h = window::next_sibling(h);
            }
            return 0;
        }
        window::send(cpu, hwnd, msg, wp, lp)
    }
    fn post_message(cpu, hwnd, msg, wp, lp) {
        // A game is answered with its main window, as it always has been.
        let to = if hwnd == 0 && !paint::desktop_active() { window::main_window() } else { hwnd };
        post(to, msg, wp, lp);
        1
    }
    fn post_thread_message(cpu, id, message, wparam, lparam) {
        if state().queue.len() < QUEUE {
            let mut m = made(0, message, wparam, lparam);
            m.thread = id;
            state().queue.push_back(m);
        }
        1
    }
    fn post_quit_message(cpu, code) {
        post(0, WM_QUIT, code, 0);
        0
    }
    fn in_send_message(cpu) { 0 }
    // What is waiting (HIWORD) and new (LOWORD); roughly.
    fn get_queue_status(cpu, _flags) {
        pump_events();
        let waiting = !state().queue.is_empty() || !state().raw.is_empty();
        let s = if waiting { 0x04ff } else { 0 };
        (s << 16) | s
    }
    fn set_timer(cpu, hwnd, id, elapse, proc) {
        let elapse = elapse.max(1);
        let same = |t: &Option<Timer>| {
            hwnd != 0 && t.as_ref().is_some_and(|t| t.hwnd == hwnd && t.id == id)
        };
        let s = state();
        let slot = s.timers.iter().position(same).or_else(|| s.timers.iter().position(Option::is_none));
        let slot = match slot {
            Some(i) => i,
            None if s.timers.len() < TIMERS => {
                s.timers.push(None);
                s.timers.len() - 1
            }
            None => return 0,
        };
        let id = if hwnd == 0 {
            s.next_timer += 1;
            s.next_timer
        } else {
            id
        };
        let owner = window::thread_of(hwnd);
        state().timers[slot] = Some(Timer {
            hwnd,
            id,
            elapse,
            proc,
            thread: if hwnd != 0 && owner != 0 { owner } else { thread::id() },
            due: clock::peek_ms() + u64::from(elapse),
        });
        if id != 0 { id } else { 1 }
    }
    fn kill_timer(cpu, hwnd, id) {
        let found = state()
            .timers
            .iter_mut()
            .find(|t| t.as_ref().is_some_and(|t| t.hwnd == hwnd && t.id == id));
        match found {
            Some(t) => {
                *t = None;
                1
            }
            None => 0,
        }
    }
    fn set_windows_hook(cpu, kind, proc, _module, thread_id) {
        let s = state();
        if s.hooks.len() == HOOK_SLOTS {
            return 0;
        }
        s.next_hook += 1;
        let handle = s.next_hook;
        s.hooks.insert(0, Hook { kind: kind as i32, proc, handle, thread: thread_id });
        handle
    }
    fn unhook_windows_hook(cpu, handle) {
        let s = state();
        match s.hooks.iter().position(|h| h.handle == handle) {
            Some(i) => {
                s.hooks.remove(i);
                1
            }
            None => 0,
        }
    }
    fn call_next_hook(cpu, handle, code, wp, lp) {
        let found = state().hooks.iter().enumerate().find(|(_, h)| h.handle == handle);
        match found.map(|(i, h)| (i, h.kind)) {
            Some((i, kind)) => call_from(cpu, i + 1, kind, code, wp, lp).unwrap_or(0),
            None => 0,
        }
    }
    fn get_keyboard_state(cpu, out) {
        bytes(out, 256).copy_from_slice(&state().keys);
        1
    }
    fn to_ascii(cpu, vk, _scan, keys, out, _flags) {
        let (shift, caps) = (ld8(keys + 0x10) & 0x80 != 0, ld8(keys + 0x14) & 1 != 0);
        let ch = key_char(vk, shift, caps).filter(|_| ld8(keys + 0x11) & 0x80 == 0);
        match ch {
            Some(ch) => {
                st16(out, ch.into());
                1
            }
            None => 0,
        }
    }
    fn get_async_key_state(cpu, vk) {
        pump_events();
        if key_state(vk) & 0x80 != 0 { 0x8000 } else { 0 }
    }
    // The key's state as of the last message: down (high bit) and toggled (low bit).
    fn get_key_state(cpu, vk) {
        let k = key_state(vk);
        (if k & 0x80 != 0 { 0xff80 } else { 0 }) | u32::from(k & 1)
    }
    fn get_cursor_pos(cpu, out) {
        let held = buttons_held();
        let s = state();
        if !held {
            s.anchor = None;
        }
        let (x, y) = match s.anchor {
            Some((put, from)) => (put.0 + s.mouse_x - from.0, put.1 + s.mouse_y - from.1),
            None => (s.mouse_x, s.mouse_y),
        };
        st32(out, x as u32);
        st32(out + 4, y as u32);
        1
    }
    // The pointer goes where the program puts it, as far as the program sees it.
    // The real pointer stays where it is (a browser cannot move it). A program that drags by
    // putting the pointer back again and again, and takes the distance from there as the motion,
    // therefore gets only the motion since it last did so, for as long as a button is held.
    fn set_cursor_pos(cpu, x, y) {
        let held = buttons_held();
        let s = state();
        let put = (x as i32, y as i32);
        if held {
            s.anchor = Some((put, (s.mouse_x, s.mouse_y)));
        } else {
            s.anchor = None;
            (s.mouse_x, s.mouse_y) = put;
        }
        1
    }
    // The platform keeps the pointer in the window anyway.
    fn clip_cursor(cpu, _rect) { 1 }
    // Carets: only their position is kept; the controls that have one draw it.
    fn create_caret(cpu, _hwnd, _bitmap, _w, _h) { 1 }
    fn destroy_caret(cpu) { 1 }
    fn show_caret(cpu, _hwnd) { 1 }
    fn set_caret_pos(cpu, x, y) {
        state().caret = Caret { x: x as i32, y: y as i32 };
        1
    }
    fn get_caret_pos(cpu, out) {
        st32(out, state().caret.x as u32);
        st32(out + 4, state().caret.y as u32);
        1
    }
    fn get_caret_blink_time(cpu) { 530 }
}

pub fn register_all() {
    register(
        "USER32.dll",
        &[
            ("PeekMessageA", peek_message),
            ("GetMessageA", get_message),
            ("WaitMessage", wait_message),
            ("GetMessageTime", get_message_time),
            ("GetMessagePos", get_message_pos),
            ("TranslateMessage", translate_message),
            ("DispatchMessageA", dispatch_message),
            ("SendMessageA", send_message),
            ("PostMessageA", post_message),
            ("PostThreadMessageA", post_thread_message),
            ("PostQuitMessage", post_quit_message),
            ("InSendMessage", in_send_message),
            ("GetQueueStatus", get_queue_status),
            ("SetTimer", set_timer),
            ("KillTimer", kill_timer),
            ("SetWindowsHookExA", set_windows_hook),
            ("UnhookWindowsHookEx", unhook_windows_hook),
            ("CallNextHookEx", call_next_hook),
            ("GetKeyboardState", get_keyboard_state),
            ("ToAscii", to_ascii),
            ("GetAsyncKeyState", get_async_key_state),
            ("GetKeyState", get_key_state),
            ("GetCursorPos", get_cursor_pos),
            ("SetCursorPos", set_cursor_pos),
            ("ClipCursor", clip_cursor),
            ("CreateCaret", create_caret),
            ("DestroyCaret", destroy_caret),
            ("ShowCaret", show_caret),
            ("HideCaret", show_caret),
            ("SetCaretPos", set_caret_pos),
            ("GetCaretPos", get_caret_pos),
            ("GetCaretBlinkTime", get_caret_blink_time),
        ],
    );
}
