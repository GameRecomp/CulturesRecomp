// SPDX-License-Identifier: MIT
//! Windows: a table of windows in a tree (children are placed in their parent's client area),
//! z-order, text, messages sent to them, creating, showing, moving and destroying, and the
//! calls that ask about them. Frames, painting and `DefWindowProc` are in `paint.rs`.

use super::controls::Scroll;
use super::resources::{self, class, find_class};
use super::{input, paint, *};
use crate::api::*;
use crate::gdi32::types::Rect;
use crate::host;
use rc_runtime::{imports, thread};

pub const WINDOWS: usize = 4096;
const HWND_BASE: u32 = 0x0001_0010;
const EXTRA: usize = 256;
const PROPS: usize = 8;

#[derive(Clone, PartialEq)]
pub enum PropKey {
    Atom(u32),
    Name(Vec<u8>),
}

pub struct Window {
    /// Tells a window from a later one with the same handle.
    pub serial: u64,
    /// A game's screen: no frame, DirectDraw shows it.
    pub game: bool,
    /// The thread that made it: its messages are handled there.
    pub thread: u32,
    pub wndproc: u32,
    pub style: u32,
    pub exstyle: u32,
    pub parent: u32,
    pub owner: u32,
    pub menu: u32,
    pub id: u32,
    pub instance: u32,
    pub userdata: u32,
    pub class: usize,
    /// In the parent's client coordinates (top-level: the screen).
    pub rect: Rect,
    /// The client area, relative to the window's top-left.
    pub crect: Rect,
    /// Larger: above its siblings.
    pub z: i64,
    pub text: Vec<u8>,
    /// What needs painting, client coordinates.
    pub upd: Rect,
    pub erase: bool,
    pub nc_dirty: bool,
    pub redraw_off: bool,
    /// What a built-in control keeps per window.
    pub data: Option<Box<dyn std::any::Any>>,
    pub font: u32,
    pub props: Vec<(PropKey, u32)>,
    pub sb: [Scroll; 2],
    pub extra: [u8; EXTRA],
}

pub struct Windows {
    list: Vec<Option<Box<Window>>>,
    serial: u64,
    pub main: u32,
    pub focus: u32,
    pub capture: u32,
    pub active: u32,
    z_top: i64,
    z_bottom: i64,
    /// Changes with every move, resize, show, hide, restacking, creation and destruction:
    /// window DCs a program keeps recompute their origin and visible region when it has.
    pub vis_gen: u32,
}

static TABLE: Global<Windows> = Global::new(Windows {
    list: Vec::new(),
    serial: 0,
    main: 0,
    focus: 0,
    capture: 0,
    active: 0,
    z_top: 1,
    z_bottom: 0,
    vis_gen: 1,
});

pub fn state() -> &'static mut Windows {
    TABLE.get()
}

fn index(hwnd: u32) -> Option<usize> {
    let off = hwnd.checked_sub(HWND_BASE)?;
    (off % 4 == 0 && ((off / 4) as usize) < WINDOWS).then_some((off / 4) as usize)
}

/// The window of a handle. Fetch it again after calling guest code.
pub fn get(hwnd: u32) -> Option<&'static mut Window> {
    let i = index(hwnd)?;
    TABLE.get().list.get_mut(i)?.as_deref_mut()
}

/// Whether the window of this serial number is still there.
pub fn alive(hwnd: u32, serial: u64) -> bool {
    get(hwnd).is_some_and(|w| w.serial == serial)
}

pub fn exists(hwnd: u32) -> bool {
    get(hwnd).is_some()
}

/// All windows, in handle order.
pub fn handles() -> Vec<u32> {
    (0..state().list.len())
        .filter(|&i| state().list[i].is_some())
        .map(|i| HWND_BASE + 4 * i as u32)
        .collect()
}

pub fn style(hwnd: u32) -> u32 {
    get(hwnd).map_or(0, |w| w.style)
}

pub fn parent_of(hwnd: u32) -> u32 {
    get(hwnd)
        .filter(|w| w.style & WS_CHILD != 0)
        .map_or(0, |w| w.parent)
}

pub fn owner_of(hwnd: u32) -> u32 {
    get(hwnd)
        .filter(|w| w.style & WS_CHILD == 0)
        .map_or(0, |w| w.owner)
}

pub fn id_of(hwnd: u32) -> u32 {
    get(hwnd).map_or(0, |w| w.id)
}

/// A top-level window's menu bar.
pub fn menu_of(hwnd: u32) -> u32 {
    get(hwnd)
        .filter(|w| w.style & WS_CHILD == 0)
        .map_or(0, |w| w.menu)
}

pub fn text_of(hwnd: u32) -> Vec<u8> {
    get(hwnd).map_or_else(Vec::new, |w| w.text.clone())
}

pub fn set_text(hwnd: u32, text: &[u8]) {
    if let Some(w) = get(hwnd) {
        w.text = text.to_vec();
    }
}

pub fn class_name_of(hwnd: u32) -> Vec<u8> {
    get(hwnd)
        .and_then(|w| class(w.class))
        .map_or_else(Vec::new, |k| k.name.clone())
}

/// The window's top-left on the screen.
fn screen_origin(w: &Window) -> (i32, i32) {
    let (ox, oy) = if w.style & WS_CHILD != 0 && exists(w.parent) {
        client_origin(w.parent)
    } else {
        (0, 0)
    };
    (ox + w.rect.l, oy + w.rect.t)
}

/// The client area's top-left on the screen.
pub fn client_origin(hwnd: u32) -> (i32, i32) {
    get(hwnd).map_or((0, 0), |w| {
        let (x, y) = screen_origin(w);
        (x + w.crect.l, y + w.crect.t)
    })
}

/// The client area: (0, 0, width, height).
pub fn client_rect(hwnd: u32) -> Rect {
    get(hwnd).map_or(Rect::default(), |w| {
        Rect::new(
            0,
            0,
            (w.crect.r - w.crect.l).max(0),
            (w.crect.b - w.crect.t).max(0),
        )
    })
}

/// A window's area on the screen: the whole window or its client area.
pub fn screen_area(w: &Window, whole: bool) -> Rect {
    let (x, y) = screen_origin(w);
    if whole {
        Rect::new(x, y, x + w.rect.r - w.rect.l, y + w.rect.b - w.rect.t)
    } else {
        w.crect.offset(x, y)
    }
}

/// The window rectangle on the screen.
pub fn screen_rect(hwnd: u32) -> Rect {
    get(hwnd).map_or(Rect::default(), |w| screen_area(w, true))
}

/// It and all its parents.
pub fn visible(hwnd: u32) -> bool {
    let mut h = hwnd;
    loop {
        let Some(w) = get(h) else {
            return h != hwnd;
        };
        if w.style & WS_VISIBLE == 0 {
            return false;
        }
        if w.style & WS_CHILD == 0 {
            return true;
        }
        h = w.parent;
    }
}

pub fn enabled(hwnd: u32) -> bool {
    get(hwnd).is_some_and(|w| w.style & WS_DISABLED == 0)
}

pub fn top_level(hwnd: u32) -> u32 {
    let mut h = hwnd;
    while let Some(w) = get(h) {
        if w.style & WS_CHILD == 0 || !exists(w.parent) {
            return h;
        }
        h = w.parent;
    }
    0
}

/// Children of `parent` (0: the top-level windows) in z-order from the top.
pub fn siblings(parent: u32) -> Vec<u32> {
    let mut list: Vec<(i64, u32)> = state()
        .list
        .iter()
        .enumerate()
        .filter_map(|(i, w)| {
            let w = w.as_ref()?;
            let child = w.style & WS_CHILD != 0;
            let wanted = if parent != 0 {
                child && w.parent == parent
            } else {
                !child
            };
            wanted.then_some((w.z, HWND_BASE + 4 * i as u32))
        })
        .collect();
    list.sort_by_key(|w| std::cmp::Reverse(w.0));
    list.into_iter().map(|w| w.1).collect()
}

pub fn first_child(hwnd: u32) -> u32 {
    siblings(hwnd).first().copied().unwrap_or(0)
}

pub fn next_sibling(hwnd: u32) -> u32 {
    let Some(w) = get(hwnd) else {
        return 0;
    };
    let list = siblings(if w.style & WS_CHILD != 0 { w.parent } else { 0 });
    let at = list.iter().position(|&h| h == hwnd);
    at.and_then(|i| list.get(i + 1)).copied().unwrap_or(0)
}

/// To the top of its siblings. A top-level window takes the windows it owns with it: they are
/// always above their owner.
pub fn raise(w: &mut Window) {
    let t = state();
    t.z_top += 1;
    w.z = t.z_top;
    t.vis_gen += 1;
    if w.style & WS_CHILD == 0 {
        let this: *const Window = w;
        let handle = t
            .list
            .iter()
            .position(|o| o.as_ref().is_some_and(|o| std::ptr::eq(&**o, this)))
            .map(|i| HWND_BASE + 4 * i as u32);
        if let Some(handle) = handle {
            raise_owned(handle);
        }
    }
}

/// The windows `owner` owns, above it, in the order they had among themselves; and theirs.
fn raise_owned(owner: u32) {
    let mut owned: Vec<u32> = siblings(0)
        .into_iter()
        .filter(|&h| h != owner && get(h).is_some_and(|w| w.owner == owner))
        .collect();
    owned.reverse();
    for h in owned {
        let t = state();
        t.z_top += 1;
        let z = t.z_top;
        if let Some(w) = get(h) {
            w.z = z;
        }
        raise_owned(h);
    }
}

fn lower(w: &mut Window) {
    let t = state();
    t.z_bottom -= 1;
    w.z = t.z_bottom;
    t.vis_gen += 1;
}

pub fn changed() {
    state().vis_gen += 1;
}

// ---- messages ----
//
// A message sent to a window of another thread is handled by that thread, as Windows does (MFC
// keeps its window objects per thread): it waits here until that thread reads its messages.

struct Sent {
    hwnd: u32,
    msg: u32,
    wp: u32,
    lp: u32,
    result: u32,
    thread: u32,
    done: bool,
    taken: bool,
}

const SENT: usize = 64;
static SENTS: Global<[Option<Sent>; SENT]> = Global::new([const { None }; SENT]);

pub fn thread_of(hwnd: u32) -> u32 {
    get(hwnd).map_or(0, |w| w.thread)
}

/// Handle the messages other threads sent to this thread's windows.
pub unsafe fn process_sent(c: *mut Cpu) {
    let me = thread::id();
    for i in 0..SENT {
        let Some(s) = SENTS.get()[i]
            .as_mut()
            .filter(|s| !s.taken && s.thread == me)
        else {
            continue;
        };
        s.taken = true;
        let (hwnd, msg, wp, lp) = (s.hwnd, s.msg, s.wp, s.lp);
        let proc = get(hwnd).map_or(0, |w| w.wndproc);
        let result = if proc != 0 {
            call_proc(c, proc, hwnd, msg, wp, lp)
        } else {
            0
        };
        if let Some(s) = SENTS.get()[i].as_mut() {
            (s.result, s.done) = (result, true);
        }
    }
}

/// Send a message now: the window procedure is called.
pub unsafe fn send(c: *mut Cpu, hwnd: u32, msg: u32, wp: u32, lp: u32) -> u32 {
    let Some(w) = get(hwnd).filter(|w| w.wndproc != 0) else {
        return 0;
    };
    let owner = w.thread;
    if owner != 0 && owner != thread::id() {
        let slot = SENTS.get().iter().position(Option::is_none);
        if let Some(slot) = slot {
            SENTS.get()[slot] = Some(Sent {
                hwnd,
                msg,
                wp,
                lp,
                result: 0,
                thread: owner,
                done: false,
                taken: false,
            });
            let done = || SENTS.get()[slot].as_ref().is_some_and(|s| s.done);
            let mut spins = 0;
            while !done() && exists(hwnd) && spins < 20000 {
                process_sent(c); // sends to this thread meanwhile
                thread::sleep(1); // the other thread may be waiting for time to pass
                spins += 1;
            }
            if let Some(s) = SENTS.get()[slot].take() {
                if s.done {
                    return s.result;
                }
                if s.taken {
                    return 0;
                }
                eprintln!("user32: thread {owner} did not take message {msg:#x} for {hwnd:#x}; handled here");
            }
        }
    }
    match get(hwnd) {
        Some(w) => {
            let proc = w.wndproc;
            call_proc(c, proc, hwnd, msg, wp, lp)
        }
        None => 0,
    }
}

unsafe fn call_proc(c: *mut Cpu, proc: u32, hwnd: u32, msg: u32, wp: u32, lp: u32) -> u32 {
    let (what, values) = rc_runtime::fault::noted();
    rc_runtime::fault::note(c"window message".as_ptr(), [hwnd, msg, wp, lp]);
    let r = imports::call_guest(c, proc, &[hwnd, msg, wp, lp]);
    rc_runtime::fault::note(what, values);
    r
}

// ---- creating and destroying ----

/// The rest of `CreateWindowExA`'s arguments; `class_arg` and `title_arg` are the guest's
/// values, which the CREATESTRUCT passes on.
pub struct Create<'a> {
    pub exstyle: u32,
    pub class_arg: u32,
    pub class_name: &'a [u8],
    pub title_arg: u32,
    pub title: &'a [u8],
    pub style: u32,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub parent: u32,
    pub menu: u32,
    pub instance: u32,
    pub param: u32,
}

unsafe fn create_window(c: *mut Cpu, a: Create) -> u32 {
    let Some(k) = find_class(a.class_name) else {
        eprintln!(
            "CreateWindowExA: no window class \"{}\"",
            String::from_utf8_lossy(a.class_name)
        );
        set_last_error(1407); // ERROR_CANNOT_FIND_WND_CLASS
        return 0;
    };
    let t = state();
    let i = t
        .list
        .iter()
        .position(Option::is_none)
        .unwrap_or(t.list.len());
    if i == WINDOWS {
        eprintln!("CreateWindowExA: out of windows");
        return 0;
    }
    if i == t.list.len() {
        t.list.push(None);
    }
    t.serial += 1;
    let serial = t.serial;
    let child = a.style & WS_CHILD != 0;
    let mut w = Box::new(Window {
        serial,
        game: false,
        thread: thread::id(),
        wndproc: class(k).map_or(0, |k| k.wndproc),
        style: a.style & !WS_VISIBLE,
        exstyle: a.exstyle,
        parent: 0,
        owner: 0,
        menu: 0,
        id: 0,
        instance: a.instance,
        userdata: 0,
        class: k,
        rect: Rect::default(),
        crect: Rect::default(),
        z: 0,
        text: a.title.to_vec(),
        upd: Rect::default(),
        erase: false,
        nc_dirty: false,
        redraw_off: false,
        data: None,
        font: 0,
        props: Vec::new(),
        sb: Default::default(),
        extra: [0; EXTRA],
    });
    if child {
        (w.parent, w.id) = (a.parent, a.menu);
        lower(&mut w); // below its siblings: tab order is creation order
    } else {
        // A top-level window's owner is the top-level window of what was passed.
        w.owner = if a.parent != 0 {
            top_level(a.parent)
        } else {
            0
        };
        (w.parent, w.menu) = (w.owner, a.menu);
        raise(&mut w);
    }
    let (dw, dh) = paint::desktop_size();
    let (mut x, mut y, mut wd, mut ht) = (a.x, a.y, a.w, a.h);
    if x == CW_USEDEFAULT {
        x = if child { 0 } else { 24 * (i as i32 % 8) };
        y = x;
    }
    if wd == CW_USEDEFAULT {
        (wd, ht) = if child {
            (0, 0)
        } else {
            (dw * 3 / 4, dh * 3 / 4)
        };
    }
    w.rect = Rect::new(x, y, x.wrapping_add(wd), y.wrapping_add(ht));
    changed();
    state().list[i] = Some(w);
    let hwnd = HWND_BASE + 4 * i as u32;
    if !child && state().main == 0 {
        state().main = hwnd;
        paint::set_title(a.title);
    }
    if !paint::uses_ddraw() {
        paint::desktop_start(); // a program that draws its windows with GDI
    }

    // CREATESTRUCTA, as the CBT hook, WM_NCCREATE and WM_CREATE see it.
    let (cs, cbt) = (vm::heap_alloc(0, 48, true), vm::heap_alloc(0, 8, true));
    let fields = [
        a.param,
        a.instance,
        a.menu,
        a.parent,
        ht as u32,
        wd as u32,
        y as u32,
        x as u32,
        a.style,
        a.title_arg,
        a.class_arg,
        a.exstyle,
    ];
    for (n, v) in fields.into_iter().enumerate() {
        st32(cs + 4 * n as u32, v);
    }
    st32(cbt, cs);
    let veto = input::call_hooks(c, 5, 3, hwnd, cbt); // WH_CBT, HCBT_CREATEWND
    let ok = if veto.is_some_and(|v| v != 0) {
        0
    } else {
        send(c, hwnd, WM_NCCREATE, 0, cs)
    };
    let mut created = u32::MAX;
    if ok != 0 && alive(hwnd, serial) {
        // The size the window was given, which the CBT hook or WM_NCCREATE may have changed.
        let v = |at| ld32(cs + at) as i32;
        if let Some(w) = get(hwnd) {
            w.rect = Rect::new(
                v(28),
                v(24),
                v(28).wrapping_add(v(20)),
                v(24).wrapping_add(v(16)),
            );
        }
        changed();
        calc_client(c, hwnd);
        created = send(c, hwnd, WM_CREATE, 0, cs);
    }
    vm::heap_free(cs);
    vm::heap_free(cbt);
    if created == u32::MAX || !alive(hwnd, serial) {
        if alive(hwnd, serial) {
            send(c, hwnd, WM_NCDESTROY, 0, 0);
            remove(hwnd);
        }
        if state().main == hwnd {
            state().main = 0;
        }
        return 0;
    }
    let Some(w) = get(hwnd) else {
        return 0;
    };
    let (rect, crect, id) = (w.rect, w.crect, w.id);
    send(
        c,
        hwnd,
        WM_SIZE,
        0,
        mkpoint(crect.r - crect.l, crect.b - crect.t),
    );
    send(
        c,
        hwnd,
        WM_MOVE,
        0,
        mkpoint(rect.l + crect.l, rect.t + crect.t),
    );
    // WS_EX_NOPARENTNOTIFY 4
    if child && a.exstyle & 4 == 0 && exists(a.parent) {
        send(c, a.parent, WM_PARENTNOTIFY, WM_CREATE | (id << 16), hwnd);
    }
    if a.style & WS_VISIBLE != 0 && alive(hwnd, serial) {
        show(c, hwnd, if a.style & WS_MAXIMIZE != 0 { 3 } else { 5 });
    }
    if alive(hwnd, serial) {
        hwnd
    } else {
        0
    }
}

fn remove(hwnd: u32) {
    if let Some(i) = index(hwnd) {
        state().list[i] = None;
        changed();
    }
}

/// `CreateWindowExA` from host code; class and text are host strings.
#[allow(clippy::too_many_arguments)] // CreateWindowExA's
pub unsafe fn create(
    c: *mut Cpu,
    exstyle: u32,
    class_name: &[u8],
    text: &[u8],
    style: u32,
    rect: (i32, i32, i32, i32),
    parent: u32,
    menu: u32,
    instance: u32,
) -> u32 {
    let guest = |s: &[u8]| {
        let p = vm::heap_alloc(0, s.len() as u32 + 1, true);
        bytes(p, s.len()).copy_from_slice(s);
        p
    };
    let (class_arg, title_arg) = (guest(class_name), guest(text));
    let (x, y, w, h) = rect;
    let r = create_window(
        c,
        Create {
            exstyle,
            class_arg,
            class_name,
            title_arg,
            title: text,
            style,
            x,
            y,
            w,
            h,
            parent,
            menu,
            instance,
            param: 0,
        },
    );
    vm::heap_free(class_arg);
    vm::heap_free(title_arg);
    r
}

unsafe fn destroy_tree(c: *mut Cpu, hwnd: u32, send_destroy: bool) {
    let Some(serial) = get(hwnd).map(|w| w.serial) else {
        return;
    };
    if send_destroy {
        send(c, hwnd, WM_DESTROY, 0, 0);
    }
    for child in siblings(hwnd) {
        destroy_tree(c, child, true);
    }
    if !alive(hwnd, serial) {
        return;
    }
    send(c, hwnd, WM_NCDESTROY, 0, 0);
    if !alive(hwnd, serial) {
        return;
    }
    let t = state();
    for h in [&mut t.focus, &mut t.capture, &mut t.active] {
        if *h == hwnd {
            *h = 0;
        }
    }
    input::forget(hwnd);
    remove(hwnd);
    if hwnd == state().main {
        state().main = 0;
        if !paint::desktop_on() {
            // SAFETY: no requirements.
            host::show(false);
        }
    }
}

pub unsafe fn destroy(c: *mut Cpu, hwnd: u32) {
    let Some(serial) = get(hwnd).map(|w| w.serial) else {
        return;
    };
    // WH_CBT, HCBT_DESTROYWND
    if input::call_hooks(c, 5, 4, hwnd, 0).is_some_and(|v| v != 0) {
        return;
    }
    let Some(top) = get(hwnd).map(|w| w.style & WS_CHILD == 0) else {
        return;
    };
    if top {
        for h in handles() {
            // owned windows go first
            if owner_of(h) == hwnd {
                destroy(c, h);
            }
        }
    }
    if !alive(hwnd, serial) {
        return;
    }
    let Some(w) = get(hwnd) else {
        return;
    };
    let was_visible = w.style & WS_VISIBLE != 0;
    let parent = if w.style & WS_CHILD != 0 { w.parent } else { 0 };
    let (id, owner, exstyle) = (w.id, w.owner, w.exstyle);
    if parent != 0 && exstyle & 4 == 0 && exists(parent) {
        send(c, parent, WM_PARENTNOTIFY, WM_DESTROY | (id << 16), hwnd);
    }
    if !alive(hwnd, serial) {
        return;
    }
    if let Some(w) = get(hwnd) {
        w.style &= !WS_VISIBLE;
    }
    changed();
    destroy_tree(c, hwnd, true);
    if was_visible {
        if parent != 0 && exists(parent) {
            paint::invalidate(parent, None, true);
        } else {
            paint::invalidate_all();
        }
    }
    if top && state().active == 0 {
        // the owner, or the topmost window left, becomes active
        let shown = |h| get(h).is_some_and(|w| w.style & WS_VISIBLE != 0);
        let next = Some(owner)
            .filter(|&o| o != 0 && shown(o))
            .or_else(|| siblings(0).into_iter().find(|&h| shown(h) && enabled(h)));
        if let Some(next) = next {
            activate(c, next);
        }
    }
}

// ---- showing, activation, focus ----

pub fn active() -> u32 {
    state().active
}
pub fn focus() -> u32 {
    state().focus
}
pub fn capture() -> u32 {
    state().capture
}
pub fn set_capture(hwnd: u32) {
    state().capture = hwnd;
}
pub fn main_window() -> u32 {
    state().main
}

pub unsafe fn set_focus(c: *mut Cpu, hwnd: u32) -> u32 {
    let old = state().focus;
    if hwnd == old || (hwnd != 0 && !exists(hwnd)) {
        return old;
    }
    // WH_CBT, HCBT_SETFOCUS
    if input::call_hooks(c, 5, 9, hwnd, old).is_some_and(|v| v != 0) {
        return 0;
    }
    if hwnd != 0 {
        let top = top_level(hwnd);
        if top != state().active {
            activate(c, top);
            if state().focus == hwnd {
                return old;
            }
        }
    }
    let old = state().focus;
    state().focus = hwnd;
    if old != 0 && exists(old) {
        send(c, old, WM_KILLFOCUS, hwnd, 0);
    }
    if hwnd != 0 && state().focus == hwnd && exists(hwnd) {
        send(c, hwnd, WM_SETFOCUS, old, 0);
    }
    old
}

pub unsafe fn activate(c: *mut Cpu, hwnd: u32) {
    let hwnd = top_level(hwnd);
    let Some(w) = get(hwnd) else {
        return;
    };
    let serial = w.serial;
    if hwnd == state().active {
        if !w.game && w.z != state().z_top {
            raise(w);
            paint::invalidate_frame(hwnd);
        }
        return;
    }
    // WH_CBT, HCBT_ACTIVATE
    if input::call_hooks(c, 5, 5, hwnd, 0).is_some_and(|v| v != 0) {
        return;
    }
    let old = state().active;
    if old != 0 && exists(old) {
        send(c, old, WM_NCACTIVATE, 0, 0);
        send(c, old, WM_ACTIVATE, 0, hwnd);
        if let Some(o) = get(old) {
            o.nc_dirty = true;
        }
    } else {
        send(c, hwnd, WM_ACTIVATEAPP, 1, 0);
    }
    if !alive(hwnd, serial) {
        return;
    }
    state().active = hwnd;
    if let Some(w) = get(hwnd) {
        raise(w);
    }
    send(c, hwnd, WM_NCACTIVATE, 1, 0);
    send(c, hwnd, WM_ACTIVATE, 1, old);
    if alive(hwnd, serial) {
        paint::invalidate_frame(hwnd);
    }
}

/// `ShowWindow`'s work.
pub unsafe fn show(c: *mut Cpu, hwnd: u32, cmd: u32) {
    let Some(w) = get(hwnd) else {
        return;
    };
    let serial = w.serial;
    let (was, show) = (w.style & WS_VISIBLE != 0, cmd != 0);
    let top = w.style & WS_CHILD == 0;
    let framed =
        w.style & (WS_CAPTION | WS_THICKFRAME | WS_BORDER | WS_DLGFRAME) != 0 || w.owner != 0;
    let game = w.game;
    if show && top && !game && !paint::ddraw_primary() && (framed || paint::desktop_on()) {
        paint::desktop_start();
    }
    if show && top && !game && (cmd == 3 || get(hwnd).is_some_and(|w| pinned(w))) {
        // SW_SHOWMAXIMIZED, or the main window, which is never anything else
        let (dw, dh) = paint::desktop_size();
        if let Some(w) = get(hwnd) {
            w.style |= WS_MAXIMIZE;
        }
        move_window(c, hwnd, Rect::new(0, 0, dw, dh), false);
    }
    if show && !was {
        send(c, hwnd, WM_SHOWWINDOW, 1, 0);
        if !alive(hwnd, serial) {
            return;
        }
        let Some(w) = get(hwnd) else {
            return;
        };
        w.style |= WS_VISIBLE;
        changed();
        if hwnd == state().main && !paint::desktop_on() {
            // SAFETY: no requirements.
            host::window(w.rect.r - w.rect.l, w.rect.b - w.rect.t);
            host::show(true);
        }
        paint::invalidate_frame(hwnd);
        if top && ![4, 7, 8].contains(&cmd) {
            activate(c, hwnd);
            if state().focus == 0 || top_level(state().focus) != hwnd {
                set_focus(c, hwnd);
            }
        }
        if let Some(w) = get(hwnd).filter(|w| w.game || !paint::desktop_on()) {
            // a game's window: as before the desktop existed
            let (rect, crect) = (w.rect, w.crect);
            send(
                c,
                hwnd,
                WM_SIZE,
                0,
                mkpoint(crect.r - crect.l, crect.b - crect.t),
            );
            send(c, hwnd, WM_MOVE, 0, mkpoint(rect.l, rect.t));
        }
    } else if !show && was {
        send(c, hwnd, WM_SHOWWINDOW, 0, 0);
        if !alive(hwnd, serial) {
            return;
        }
        let Some(w) = get(hwnd) else {
            return;
        };
        w.style &= !WS_VISIBLE;
        let (parent, owner) = (w.parent, w.owner);
        changed();
        if top {
            paint::invalidate_all();
            if hwnd == state().main && !paint::desktop_on() {
                // SAFETY: no requirements.
                host::show(false);
            }
            if state().active == hwnd {
                state().active = 0;
                if owner != 0 && style(owner) & WS_VISIBLE != 0 {
                    activate(c, owner);
                }
            }
        } else if exists(parent) {
            paint::invalidate(parent, None, true);
        }
        let mut f = state().focus;
        while f != 0 {
            if f == hwnd {
                state().focus = parent_of(hwnd);
                break;
            }
            f = parent_of(f);
        }
    }
}

pub unsafe fn enable(c: *mut Cpu, hwnd: u32, enable: bool) {
    let Some(w) = get(hwnd).filter(|w| (w.style & WS_DISABLED == 0) != enable) else {
        return;
    };
    let serial = w.serial;
    w.style = if enable {
        w.style & !WS_DISABLED
    } else {
        w.style | WS_DISABLED
    };
    if !enable && state().focus == hwnd {
        set_focus(c, 0);
    }
    send(c, hwnd, WM_ENABLE, enable.into(), 0);
    if alive(hwnd, serial) {
        paint::invalidate_frame(hwnd);
    }
}

// ---- positions ----

/// The client area after a change of the window rectangle: `WM_NCCALCSIZE`.
unsafe fn calc_client(c: *mut Cpu, hwnd: u32) {
    let Some(w) = get(hwnd) else {
        return;
    };
    let p = vm::heap_alloc(0, 16, false);
    put_rect(p, w.rect);
    if w.wndproc != 0 {
        send(c, hwnd, WM_NCCALCSIZE, 0, p);
    } else {
        put_rect(p, paint::default_client(hwnd, w.rect));
    }
    let r = get_rect(p);
    vm::heap_free(p);
    if let Some(w) = get(hwnd) {
        w.crect = r.offset(-w.rect.l, -w.rect.t);
    }
}

/// The desktop changed its size from `old` to `new`: windows that filled it, or were maximized,
/// fill the new one; others stay where they are, within it.
pub unsafe fn desktop_resized(c: *mut Cpu, old: (i32, i32), new: (i32, i32)) {
    changed();
    for h in siblings(0) {
        let Some(w) = get(h) else {
            continue;
        };
        let r = w.rect;
        let filled = w.style & WS_MAXIMIZE != 0 || (r.l, r.t, r.r, r.b) == (0, 0, old.0, old.1);
        if filled && !w.game {
            set_pos(c, h, 0, 0, 0, new.0, new.1, SWP_NOZORDER | SWP_NOACTIVATE);
        } else if r.l > new.0 - 40 || r.t > new.1 - 40 {
            let (x, y) = (
                r.l.min(new.0 - (r.r - r.l)).max(0),
                r.t.min(new.1 - (r.b - r.t)).max(0),
            );
            let flags = SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
            set_pos(c, h, 0, x, y, 0, 0, flags);
        }
    }
    paint::invalidate_all();
}

/// The program's main window on our desktop (an editor's): a framed, sizable window that no
/// other owns. It fills the desktop, which is the whole of our window: it is not moved, sized or
/// restored.
fn pinned(w: &Window) -> bool {
    !w.game
        && w.style & WS_CHILD == 0
        && w.owner == 0
        && w.style & WS_CAPTION == WS_CAPTION
        && w.style & WS_THICKFRAME != 0
        && !paint::ddraw_primary()
}

/// Where a window asked to be at `to` goes.
fn placed(hwnd: u32, to: Rect) -> Rect {
    if !get(hwnd).is_some_and(|w| pinned(w)) || !paint::desktop_on() {
        return to;
    }
    let (w, h) = paint::desktop_size();
    Rect::new(0, 0, w, h)
}

/// `SetWindowPos`'s work: `WM_WINDOWPOSCHANGING`, the new rectangle, `WM_NCCALCSIZE`,
/// `WM_WINDOWPOSCHANGED`.
#[allow(clippy::too_many_arguments)] // SetWindowPos's
pub unsafe fn set_pos(
    c: *mut Cpu,
    hwnd: u32,
    after: u32,
    x: i32,
    y: i32,
    cx: i32,
    cy: i32,
    flags: u32,
) {
    let Some(w) = get(hwnd) else {
        return;
    };
    let serial = w.serial;
    let wp = vm::heap_alloc(0, 28, true);
    let fields = [
        hwnd,
        after,
        if flags & SWP_NOMOVE != 0 { w.rect.l } else { x } as u32,
        if flags & SWP_NOMOVE != 0 { w.rect.t } else { y } as u32,
        if flags & SWP_NOSIZE != 0 {
            w.rect.r - w.rect.l
        } else {
            cx
        } as u32,
        if flags & SWP_NOSIZE != 0 {
            w.rect.b - w.rect.t
        } else {
            cy
        } as u32,
        flags,
    ];
    for (n, v) in fields.into_iter().enumerate() {
        st32(wp + 4 * n as u32, v);
    }
    let change =
        flags & SWP_NOMOVE == 0 || flags & SWP_NOSIZE == 0 || flags & SWP_FRAMECHANGED != 0;
    if change || flags & SWP_NOZORDER == 0 {
        send(c, hwnd, WM_WINDOWPOSCHANGING, 0, wp);
    }
    if !alive(hwnd, serial) {
        vm::heap_free(wp);
        return;
    }
    let flags = ld32(wp + 24);
    let old = screen_rect(hwnd);
    let Some(w) = get(hwnd) else {
        return;
    };
    let old_client = w.crect;
    if flags & SWP_NOMOVE == 0 || flags & SWP_NOSIZE == 0 {
        let v = |at| ld32(wp + at) as i32;
        let (nx, ny, nw, nh) = (v(8), v(12), v(16), v(20));
        let to = Rect::new(
            nx,
            ny,
            nx.wrapping_add(nw.max(0)),
            ny.wrapping_add(nh.max(0)),
        );
        let to = placed(hwnd, to);
        if let Some(w) = get(hwnd) {
            w.rect = to;
        }
        changed();
    }
    if change {
        calc_client(c, hwnd);
    }
    if flags & SWP_NOZORDER == 0 {
        let below = get(after).map(|a| a.z);
        if let Some(w) = get(hwnd) {
            match (after, below) {
                (0 | u32::MAX, _) => raise(w), // HWND_TOP, HWND_TOPMOST
                (1, _) => lower(w),            // HWND_BOTTOM
                (_, Some(z)) => {
                    w.z = z - 1;
                    changed();
                }
                _ => {}
            }
        }
    }
    if change || flags & SWP_NOZORDER == 0 {
        send(c, hwnd, WM_WINDOWPOSCHANGED, 0, wp);
    }
    vm::heap_free(wp);
    if !alive(hwnd, serial) {
        return;
    }
    if flags & SWP_SHOWWINDOW != 0 {
        show(c, hwnd, if flags & SWP_NOACTIVATE != 0 { 8 } else { 5 });
    } else if flags & SWP_HIDEWINDOW != 0 {
        show(c, hwnd, 0);
    }
    if !alive(hwnd, serial) || !(change || flags & SWP_NOZORDER == 0) {
        return;
    }
    let Some(w) = get(hwnd).filter(|w| w.style & WS_VISIBLE != 0) else {
        return;
    };
    let moved = old != screen_area(w, true) || old_client != w.crect;
    if w.style & WS_CHILD != 0 {
        let parent = w.parent;
        if moved && exists(parent) {
            let (px, py) = client_origin(parent);
            paint::invalidate(parent, Some(old.offset(-px, -py)), true);
        }
        if moved || flags & SWP_FRAMECHANGED != 0 || flags & SWP_NOZORDER == 0 {
            paint::invalidate_frame(hwnd);
        }
    } else if moved {
        paint::invalidate_all();
    } else {
        paint::invalidate_frame(hwnd);
    }
}

/// The frame changed (style, menu, scroll bars): the client area is computed again.
pub unsafe fn frame_changed(c: *mut Cpu, hwnd: u32) {
    set_pos(
        c,
        hwnd,
        0,
        0,
        0,
        0,
        0,
        SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
    );
}

pub unsafe fn move_window(c: *mut Cpu, hwnd: u32, to: Rect, repaint: bool) {
    let flags = SWP_NOZORDER | SWP_NOACTIVATE | if repaint { 0 } else { SWP_NOREDRAW };
    set_pos(c, hwnd, 0, to.l, to.t, to.r - to.l, to.b - to.t, flags);
}

/// Make a window cover a screen of this size (a display mode change).
pub fn resize_to_screen(hwnd: u32, width: i32, height: i32) {
    let Some(w) = get(hwnd) else {
        return;
    };
    w.game = true; // the window is the game's screen
    w.rect = Rect::new(0, 0, width, height);
    w.crect = w.rect;
    changed();
    if hwnd == state().main {
        // SAFETY: no requirements.
        host::window(width, height);
    }
}

// ---- hit testing ----

fn contains(r: Rect, x: i32, y: i32) -> bool {
    x >= r.l && x < r.r && y >= r.t && y < r.b
}

fn child_at(parent: u32, x: i32, y: i32) -> u32 {
    for h in siblings(parent) {
        let Some(w) = get(h) else {
            continue;
        };
        if w.style & WS_VISIBLE == 0 || !contains(screen_area(w, true), x, y) {
            continue;
        }
        if w.style & WS_DISABLED != 0 {
            return 0;
        }
        if contains(screen_area(w, false), x, y) {
            let k = child_at(h, x, y);
            if k != 0 {
                return k;
            }
        }
        return h;
    }
    0
}

/// The window at a screen point (enabled and visible ones).
pub fn from_point(x: i32, y: i32) -> u32 {
    for h in siblings(0) {
        let Some(w) = get(h) else {
            continue;
        };
        if w.style & WS_VISIBLE == 0 || !contains(screen_area(w, true), x, y) {
            continue;
        }
        if contains(screen_area(w, false), x, y) {
            let k = child_at(h, x, y);
            if k != 0 {
                return k;
            }
        }
        return h;
    }
    0
}

// ---- long values, properties ----

fn long_slot(w: &mut Window, index: i32) -> Option<&mut u32> {
    Some(match index {
        -4 => &mut w.wndproc,
        -6 => &mut w.instance,
        -8 => &mut w.parent,
        -12 => &mut w.id,
        -16 => &mut w.style,
        -20 => &mut w.exstyle,
        -21 => &mut w.userdata,
        _ => return None,
    })
}

fn extra_at<const N: usize>(w: &mut Window, index: i32) -> Option<&mut [u8; N]> {
    let at = usize::try_from(index).ok()?;
    w.extra.get_mut(at..at.checked_add(N)?)?.try_into().ok()
}

fn read_long(w: &mut Window, index: i32) -> Option<u32> {
    if let Some(&mut v) = long_slot(w, index) {
        return Some(v);
    }
    extra_at::<4>(w, index).map(|b| u32::from_le_bytes(*b))
}

/// `GetWindowLongA` from host code.
pub fn long(hwnd: u32, index: i32) -> u32 {
    get(hwnd).and_then(|w| read_long(w, index)).unwrap_or(0)
}

/// Set extra bytes from host code.
pub fn set_long(hwnd: u32, index: i32, v: u32) {
    if let Some(b) = get(hwnd).and_then(|w| extra_at::<4>(w, index)) {
        *b = v.to_le_bytes();
    }
}

/// GetClassLongA's indices: GCL_MENUNAME -8, HBRBACKGROUND -10, HCURSOR -12, HICON -14,
/// HMODULE -16, CBWNDEXTRA -18, CBCLSEXTRA -20, WNDPROC -24, STYLE -26, ATOM -32, HICONSM -34.
fn class_long(k: &mut resources::Class, index: i32) -> Option<&mut u32> {
    Some(match index {
        -8 => &mut k.menu_name,
        -10 => &mut k.background,
        -12 => &mut k.cursor,
        -14 => &mut k.icon,
        -16 => &mut k.instance,
        -18 => &mut k.wnd_extra,
        -20 => &mut k.cls_extra,
        -24 => &mut k.wndproc,
        -26 => &mut k.style,
        -32 => &mut k.atom,
        -34 => &mut k.icon_small,
        _ => return None,
    })
}

fn class_data(k: &mut resources::Class, index: i32) -> Option<&mut [u8; 4]> {
    let at = usize::try_from(index).ok()?;
    k.data.get_mut(at..at.checked_add(4)?)?.try_into().ok()
}

/// A property key: an atom (below 0x10000) or a name.
fn prop_key(key: u32) -> PropKey {
    if key < 0x10000 {
        PropKey::Atom(key)
    } else {
        PropKey::Name(
            cstr(key)
                .unwrap_or_default()
                .iter()
                .take(39)
                .copied()
                .collect(),
        )
    }
}

unsafe fn enum_children(c: *mut Cpu, parent: u32, callback: u32, param: u32) -> bool {
    for h in siblings(parent) {
        if !exists(h) {
            continue;
        }
        if imports::call_guest(c, callback, &[h, param]) == 0
            || !enum_children(c, h, callback, param)
        {
            return false;
        }
    }
    true
}

/// The handle a program passes, with the desktop as 0.
pub fn desktop_as_null(hwnd: u32) -> u32 {
    if hwnd == DESKTOP_HWND {
        0
    } else {
        hwnd
    }
}

stdcall! {
    fn create_window_ex(cpu, exstyle, class_arg, title, style, x, y, w, h, parent, menu, instance, param) {
        let class_name = resources::class_name(class_arg);
        create_window(cpu, Create {
            exstyle,
            class_arg,
            class_name: &class_name,
            title_arg: title,
            title: cstr(title).unwrap_or_default(),
            style,
            x: x as i32,
            y: y as i32,
            w: w as i32,
            h: h as i32,
            parent,
            menu,
            instance,
            param,
        })
    }
    fn destroy_window(cpu, hwnd) {
        if !exists(hwnd) {
            return 0;
        }
        destroy(cpu, hwnd);
        1
    }
    fn show_window(cpu, hwnd, cmd) {
        let Some(w) = get(hwnd) else {
            return 0;
        };
        let was = w.style & WS_VISIBLE != 0;
        show(cpu, hwnd, if cmd == 10 { 5 } else { cmd });
        was.into()
    }
    fn show_owned_popups(cpu, owner, on) {
        for h in handles() {
            if get(h).is_some_and(|w| w.style & WS_CHILD == 0 && w.owner == owner) {
                show(cpu, h, if on != 0 { 8 } else { 0 });
            }
        }
        1
    }
    fn enable_window(cpu, hwnd, on) {
        let was_disabled = style(hwnd) & WS_DISABLED != 0;
        enable(cpu, hwnd, on != 0);
        was_disabled.into()
    }
    fn is_window(cpu, hwnd) { exists(hwnd).into() }
    fn is_window_visible(cpu, hwnd) { visible(hwnd).into() }
    fn is_window_enabled(cpu, hwnd) { enabled(hwnd).into() }
    fn is_zoomed(cpu, hwnd) { (style(hwnd) & WS_MAXIMIZE != 0).into() }
    fn is_iconic(cpu, _hwnd) { 0 }
    fn set_focus_f(cpu, hwnd) { set_focus(cpu, hwnd) }
    fn get_focus(cpu) { state().focus }
    fn get_active_window(cpu) { state().active }
    fn set_active_window(cpu, hwnd) {
        let old = state().active;
        activate(cpu, hwnd);
        old
    }
    fn get_foreground_window(cpu) {
        let t = state();
        if t.active != 0 { t.active } else { t.main }
    }
    fn set_foreground_window(cpu, hwnd) {
        activate(cpu, hwnd);
        1
    }
    fn bring_window_to_top(cpu, hwnd) {
        let Some(w) = get(hwnd) else {
            return 0;
        };
        raise(w);
        paint::invalidate_frame(hwnd);
        1
    }
    fn get_capture(cpu) { state().capture }
    fn set_capture_f(cpu, hwnd) { std::mem::replace(&mut state().capture, hwnd) }
    fn release_capture(cpu) {
        state().capture = 0;
        1
    }
    fn get_last_active_popup(cpu, owner) {
        let active = state().active;
        if get(active).is_some_and(|w| w.owner == owner) { active } else { owner }
    }
    fn get_parent(cpu, hwnd) {
        get(hwnd).map_or(0, |w| if w.style & WS_CHILD != 0 { w.parent } else { w.owner })
    }
    fn set_parent(cpu, hwnd, parent) {
        let Some(w) = get(hwnd) else {
            return 0;
        };
        let old = w.parent;
        w.parent = desktop_as_null(parent);
        if w.style & WS_CHILD != 0 {
            lower(w);
        } else {
            raise(w);
        }
        paint::invalidate_all();
        old
    }
    // GW_HWNDFIRST 0, LAST 1, NEXT 2, PREV 3, OWNER 4, CHILD 5.
    fn get_window(cpu, hwnd, cmd) {
        let Some(w) = get(hwnd) else {
            return 0;
        };
        match cmd {
            5 => return first_child(hwnd),
            4 => return if w.style & WS_CHILD != 0 { 0 } else { w.owner },
            _ => {}
        }
        let list = siblings(if w.style & WS_CHILD != 0 { w.parent } else { 0 });
        let Some(at) = list.iter().position(|&h| h == hwnd) else {
            return 0;
        };
        let found = match cmd {
            0 => list.first(),
            1 => list.last(),
            2 => list.get(at + 1),
            3 => at.checked_sub(1).and_then(|i| list.get(i)),
            _ => None,
        };
        found.copied().unwrap_or(0)
    }
    fn get_top_window(cpu, hwnd) { first_child(desktop_as_null(hwnd)) }
    fn get_desktop_window(cpu) { DESKTOP_HWND }
    fn is_child(cpu, parent, hwnd) {
        let mut h = parent_of(hwnd);
        while h != 0 && h != parent {
            h = parent_of(h);
        }
        (h != 0).into()
    }
    fn get_dlg_ctrl_id(cpu, hwnd) { id_of(hwnd) }
    fn get_class_name(cpu, hwnd, buffer, n) {
        if !exists(hwnd) {
            return 0;
        }
        put_str(buffer, n, &class_name_of(hwnd))
    }
    fn find_window(cpu, class_arg, title) {
        let name = (class_arg >= 0x10000).then(|| cstr(class_arg)).flatten();
        let title = cstr(title);
        handles()
            .into_iter()
            .find(|&h| {
                style(h) & WS_CHILD == 0
                    && name.is_none_or(|n| class_name_of(h) == n)
                    && title.is_none_or(|t| text_of(h) == t)
            })
            .unwrap_or(0)
    }
    fn enum_child_windows(cpu, parent, callback, param) {
        enum_children(cpu, parent, callback, param);
        1
    }
    fn enum_windows(cpu, callback, param) {
        for h in siblings(0) {
            if exists(h) && imports::call_guest(cpu, callback, &[h, param]) == 0 {
                break;
            }
        }
        1
    }
    fn set_window_text(cpu, hwnd, text) {
        if !exists(hwnd) {
            return 0;
        }
        send(cpu, hwnd, WM_SETTEXT, 0, text);
        1
    }
    fn get_window_text(cpu, hwnd, buffer, n) {
        if !exists(hwnd) || n == 0 {
            return 0;
        }
        send(cpu, hwnd, WM_GETTEXT, n, buffer)
    }
    fn get_window_text_length(cpu, hwnd) {
        if exists(hwnd) { send(cpu, hwnd, WM_GETTEXTLENGTH, 0, 0) } else { 0 }
    }
    fn get_client_rect(cpu, hwnd, r) {
        if !exists(hwnd) {
            return 0;
        }
        put_rect(r, client_rect(hwnd));
        1
    }
    fn get_window_rect(cpu, hwnd, r) {
        if hwnd == DESKTOP_HWND {
            let (w, h) = paint::desktop_size();
            put_rect(r, Rect::new(0, 0, w, h));
            return 1;
        }
        if !exists(hwnd) {
            return 0;
        }
        put_rect(r, screen_rect(hwnd));
        1
    }
    fn client_to_screen(cpu, hwnd, p) {
        let (x, y) = client_origin(hwnd);
        st32(p, ld32(p).wrapping_add(x as u32));
        st32(p + 4, ld32(p + 4).wrapping_add(y as u32));
        1
    }
    fn screen_to_client(cpu, hwnd, p) {
        let (x, y) = client_origin(hwnd);
        st32(p, ld32(p).wrapping_sub(x as u32));
        st32(p + 4, ld32(p + 4).wrapping_sub(y as u32));
        1
    }
    // The offset in the low and high word of the result.
    fn map_window_points(cpu, from, to, points, n) {
        let ((fx, fy), (tx, ty)) = (client_origin(from), client_origin(to));
        let (dx, dy) = (fx - tx, fy - ty);
        for i in 0..n {
            let p = points + 8 * i;
            st32(p, ld32(p).wrapping_add(dx as u32));
            st32(p + 4, ld32(p + 4).wrapping_add(dy as u32));
        }
        mkpoint(dx, dy)
    }
    fn set_window_pos(cpu, hwnd, after, x, y, cx, cy, flags) {
        if !exists(hwnd) {
            return 0;
        }
        set_pos(cpu, hwnd, after, x as i32, y as i32, cx as i32, cy as i32, flags);
        1
    }
    fn move_window_f(cpu, hwnd, x, y, w, h, repaint) {
        if !exists(hwnd) {
            return 0;
        }
        let (x, y) = (x as i32, y as i32);
        let to = Rect::new(x, y, x.wrapping_add(w as i32), y.wrapping_add(h as i32));
        move_window(cpu, hwnd, to, repaint != 0);
        1
    }
    // Deferred positions are applied as they come; the handle is only a token.
    fn begin_defer_window_pos(cpu, _n) { 0x00de_fe00 }
    fn defer_window_pos(cpu, token, hwnd, after, x, y, cx, cy, flags) {
        set_pos(cpu, hwnd, after, x as i32, y as i32, cx as i32, cy as i32, flags);
        token
    }
    fn end_defer_window_pos(cpu, _token) { 1 }
    // WINDOWPLACEMENT: length, flags, showCmd, min, max (POINTs), normal (RECT).
    fn get_window_placement(cpu, hwnd, p) {
        let Some(w) = get(hwnd) else {
            return 0;
        };
        st32(p + 4, 0);
        let shown = if w.style & WS_MAXIMIZE != 0 {
            3
        } else {
            u32::from(w.style & WS_VISIBLE != 0)
        };
        st32(p + 8, shown);
        put_rect(p + 12, Rect::new(-1, -1, -1, -1));
        put_rect(p + 28, w.rect);
        1
    }
    fn set_window_placement(cpu, hwnd, p) {
        if !exists(hwnd) {
            return 0;
        }
        move_window(cpu, hwnd, get_rect(p + 28), true);
        let cmd = ld32(p + 8);
        if cmd != 0 {
            show(cpu, hwnd, cmd);
        }
        1
    }
    fn window_from_point(cpu, x, y) { from_point(x as i32, y as i32) }
    // Client coordinates; the parent itself if no child.
    fn child_window_from_point(cpu, parent, x, y) {
        let Some(w) = get(parent) else {
            return 0;
        };
        let (ox, oy) = client_origin(parent);
        let (x, y) = (x as i32 + ox, y as i32 + oy);
        if !contains(screen_area(w, false), x, y) {
            return 0;
        }
        siblings(parent)
            .into_iter()
            .find(|&h| contains(screen_rect(h), x, y))
            .unwrap_or(parent)
    }
    fn get_window_long(cpu, hwnd, index) {
        let Some(w) = get(hwnd) else {
            return 0;
        };
        read_long(w, index as i32).unwrap_or_else(|| {
            set_last_error(1413); // ERROR_INVALID_INDEX
            0
        })
    }
    fn set_window_long(cpu, hwnd, index, v) {
        let index = index as i32;
        let Some(w) = get(hwnd) else {
            return 0;
        };
        if let Some(slot) = long_slot(w, index) {
            let old = std::mem::replace(slot, v);
            if index == -16 || index == -20 {
                w.nc_dirty = true;
            }
            return old;
        }
        extra_at::<4>(w, index).map_or(0, |b| u32::from_le_bytes(std::mem::replace(b, v.to_le_bytes())))
    }
    fn get_window_word(cpu, hwnd, index) {
        get(hwnd)
            .and_then(|w| extra_at::<2>(w, index as i32))
            .map_or(0, |b| u16::from_le_bytes(*b).into())
    }
    fn set_window_word(cpu, hwnd, index, v) {
        get(hwnd).and_then(|w| extra_at::<2>(w, index as i32)).map_or(0, |b| {
            u16::from_le_bytes(std::mem::replace(b, (v as u16).to_le_bytes())).into()
        })
    }
    fn get_class_long(cpu, hwnd, index) {
        let Some(k) = get(hwnd).and_then(|w| class(w.class)) else {
            return 0;
        };
        let index = index as i32;
        match class_long(k, index) {
            Some(&mut v) => v,
            None => class_data(k, index).map_or(0, |b| u32::from_le_bytes(*b)),
        }
    }
    fn set_class_long(cpu, hwnd, index, v) {
        let Some(k) = get(hwnd).and_then(|w| class(w.class)) else {
            return 0;
        };
        let index = index as i32;
        if let Some(slot) = class_long(k, index) {
            return std::mem::replace(slot, v);
        }
        class_data(k, index).map_or(0, |b| u32::from_le_bytes(std::mem::replace(b, v.to_le_bytes())))
    }
    fn set_prop(cpu, hwnd, key, value) {
        let Some(w) = get(hwnd) else {
            return 0;
        };
        let key = prop_key(key);
        match w.props.iter().position(|p| p.0 == key) {
            Some(i) => w.props[i].1 = value,
            None if w.props.len() < PROPS => w.props.push((key, value)),
            None => return 0,
        }
        1
    }
    fn get_prop(cpu, hwnd, key) {
        let key = prop_key(key);
        get(hwnd).and_then(|w| w.props.iter().find(|p| p.0 == key)).map_or(0, |p| p.1)
    }
    fn remove_prop(cpu, hwnd, key) {
        let key = prop_key(key);
        let Some(w) = get(hwnd) else {
            return 0;
        };
        match w.props.iter().position(|p| p.0 == key) {
            Some(i) => w.props.remove(i).1,
            None => 0,
        }
    }
    fn call_window_proc(cpu, proc, hwnd, msg, wp, lp) {
        if proc != 0 { imports::call_guest(cpu, proc, &[hwnd, msg, wp, lp]) } else { 0 }
    }
    fn set_menu(cpu, hwnd, menu) {
        let Some(w) = get(hwnd).filter(|w| w.style & WS_CHILD == 0) else {
            return 0;
        };
        w.menu = menu;
        frame_changed(cpu, hwnd);
        1
    }
    fn get_menu(cpu, hwnd) { menu_of(hwnd) }
    fn draw_menu_bar(cpu, hwnd) {
        if let Some(w) = get(hwnd) {
            w.nc_dirty = true;
        }
        1
    }
}

pub fn register_all() {
    register(
        "USER32.dll",
        &[
            ("CreateWindowExA", create_window_ex),
            ("DestroyWindow", destroy_window),
            ("ShowWindow", show_window),
            ("ShowOwnedPopups", show_owned_popups),
            ("EnableWindow", enable_window),
            ("IsWindow", is_window),
            ("IsWindowVisible", is_window_visible),
            ("IsWindowEnabled", is_window_enabled),
            ("IsIconic", is_iconic),
            ("IsZoomed", is_zoomed),
            ("IsWindowUnicode", is_iconic),
            ("SetFocus", set_focus_f),
            ("GetFocus", get_focus),
            ("GetActiveWindow", get_active_window),
            ("SetActiveWindow", set_active_window),
            ("GetForegroundWindow", get_foreground_window),
            ("SetForegroundWindow", set_foreground_window),
            ("BringWindowToTop", bring_window_to_top),
            ("GetCapture", get_capture),
            ("SetCapture", set_capture_f),
            ("ReleaseCapture", release_capture),
            ("GetLastActivePopup", get_last_active_popup),
            ("GetParent", get_parent),
            ("SetParent", set_parent),
            ("GetWindow", get_window),
            ("GetTopWindow", get_top_window),
            ("GetDesktopWindow", get_desktop_window),
            ("IsChild", is_child),
            ("GetDlgCtrlID", get_dlg_ctrl_id),
            ("GetClassNameA", get_class_name),
            ("FindWindowA", find_window),
            ("EnumChildWindows", enum_child_windows),
            ("EnumWindows", enum_windows),
            ("SetWindowTextA", set_window_text),
            ("GetWindowTextA", get_window_text),
            ("GetWindowTextLengthA", get_window_text_length),
            ("GetClientRect", get_client_rect),
            ("GetWindowRect", get_window_rect),
            ("ClientToScreen", client_to_screen),
            ("ScreenToClient", screen_to_client),
            ("MapWindowPoints", map_window_points),
            ("SetWindowPos", set_window_pos),
            ("MoveWindow", move_window_f),
            ("BeginDeferWindowPos", begin_defer_window_pos),
            ("DeferWindowPos", defer_window_pos),
            ("EndDeferWindowPos", end_defer_window_pos),
            ("GetWindowPlacement", get_window_placement),
            ("SetWindowPlacement", set_window_placement),
            ("WindowFromPoint", window_from_point),
            ("ChildWindowFromPoint", child_window_from_point),
            ("GetWindowLongA", get_window_long),
            ("SetWindowLongA", set_window_long),
            ("GetWindowWord", get_window_word),
            ("SetWindowWord", set_window_word),
            ("GetClassLongA", get_class_long),
            ("SetClassLongA", set_class_long),
            ("SetPropA", set_prop),
            ("GetPropA", get_prop),
            ("RemovePropA", remove_prop),
            ("CallWindowProcA", call_window_proc),
            ("SetMenu", set_menu),
            ("GetMenu", get_menu),
            ("DrawMenuBar", draw_menu_bar),
        ],
    );
}
