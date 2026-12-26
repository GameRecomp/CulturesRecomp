// SPDX-License-Identifier: MIT
//! The desktop, painting (an update rectangle per window, painted parents first), device
//! contexts of windows, frames (border, caption, menu bar, scroll bars around the client area),
//! `DefWindowProc` and the system's measures.
//!
//! Two ways a program is shown: a game shows itself through DirectDraw (its window has no
//! frame, window DCs draw nowhere); any other program draws its windows with GDI onto our
//! desktop: 32-bit pixels in guest memory, `RC_DESKTOP=WxH` (default 1024x768).

use super::window::{self, client_origin, client_rect, get, screen_area, siblings, Window};
use super::{controls, draw, input, menu, resources, *};
use crate::api::*;
use crate::gdi32::types::{Dc, Pixels, Rect, Rgn, OB_FONT, OB_REGION};
use crate::gdi32::{self, gobj};
use crate::host;
use rc_runtime::{clock, thread};

struct Desktop {
    /// Guest pixels, 32 bits, w x h.
    fb: u32,
    w: i32,
    h: i32,
    on: bool,
    /// The background is to be painted.
    background: bool,
    last_present: u64,
    frames: u32,
    uses_ddraw: Option<bool>,
    caption_font: u32,
    /// A size the desktop is to take once it has been wanted for a moment, and since when; and
    /// that the change is under way (it sends messages, which paint).
    wanted: (i32, i32),
    since: u64,
    resizing: bool,
}

static DESKTOP: Global<Desktop> = Global::new(Desktop {
    fb: 0,
    w: 0,
    h: 0,
    on: false,
    background: false,
    last_present: 0,
    frames: 0,
    uses_ddraw: None,
    caption_font: 0,
    wanted: (0, 0),
    since: 0,
    resizing: false,
});

pub fn ddraw_primary() -> bool {
    crate::ddraw::rc_ddraw_has_primary()
}

/// Whether the desktop was started (a program that draws with GDI).
pub fn desktop_on() -> bool {
    DESKTOP.get().on
}

/// Whether windows are shown on our own desktop: then its pixels are what the platform shows.
pub fn desktop_active() -> bool {
    desktop_on() && !ddraw_primary()
}

/// The desktop's size: `RC_DESKTOP=WxH`, else the resolution of the settings (the window's or
/// the screen's size, divided by the factor chosen), as a game's screen.
pub fn desktop_size() -> (i32, i32) {
    let d = DESKTOP.get();
    if d.w == 0 {
        (d.w, d.h) = fixed_size().unwrap_or_else(followed_size);
    }
    (d.w, d.h)
}

fn fixed_size() -> Option<(i32, i32)> {
    let asked = std::env::var("RC_DESKTOP").ok()?;
    let (w, h) = asked.split_once('x')?;
    let size = (w.parse().ok()?, h.parse().ok()?);
    ((640..=4096).contains(&size.0) && (480..=4096).contains(&size.1)).then_some(size)
}

fn followed_size() -> (i32, i32) {
    let (w, h) = rc_platform::game_size().unwrap_or((1024, 768));
    (w.clamp(640, 4096), h.clamp(480, 4096))
}

/// How long a new size has to rest (a window being dragged).
const SETTLE_MS: u64 = 300;

/// Give the desktop the size the settings and the window now ask for.
///
/// # Safety
/// `c` is the calling thread's processor: the program's windows are sent their new sizes.
pub unsafe fn follow(c: *mut Cpu) {
    if !desktop_active() || DESKTOP.get().resizing || fixed_size().is_some() {
        return;
    }
    let want = followed_size();
    let now = clock::peek_ms();
    let d = DESKTOP.get();
    if want == (d.w, d.h) {
        d.wanted = want;
        return;
    }
    if d.wanted != want {
        (d.wanted, d.since) = (want, now);
        return;
    }
    if now - d.since < SETTLE_MS {
        return;
    }
    let fb = vm::heap_alloc(0, (want.0 * want.1 * 4) as u32, true);
    if fb == 0 {
        return;
    }
    let old = (d.w, d.h);
    vm::heap_free(d.fb);
    (d.fb, d.w, d.h, d.background, d.resizing) = (fb, want.0, want.1, true, true);
    host::window(want.0, want.1);
    window::desktop_resized(c, old, want);
    DESKTOP.get().resizing = false;
}

pub fn set_title(title: &[u8]) {
    host::title(&String::from_utf8_lossy(title));
}

/// Whether the program imports DirectDraw (a game, shown through it), from the executable's
/// import table (mapped at 0x400000, as every executable here is).
pub fn uses_ddraw() -> bool {
    *DESKTOP.get().uses_ddraw.get_or_insert_with(|| {
        const BASE: u32 = 0x0040_0000;
        if !vm::committed(BASE, 0x40) || ld16(BASE) != 0x5a4d {
            return true;
        }
        let pe = BASE + ld32(BASE + 0x3c);
        let dir = ld32(pe + 24 + 96 + 8);
        if dir == 0 {
            return false;
        }
        (BASE + dir..)
            .step_by(20)
            .take_while(|&d| ld32(d + 12) != 0)
            .any(|d| {
                cstr(BASE + ld32(d + 12)).is_some_and(|n| n.eq_ignore_ascii_case(b"ddraw.dll"))
            })
    })
}

/// A program whose windows are not shown through DirectDraw: start the desktop.
pub fn desktop_start() {
    if desktop_on() || ddraw_primary() {
        return;
    }
    let (w, h) = desktop_size();
    let d = DESKTOP.get();
    d.fb = vm::heap_alloc(0, (w * h * 4) as u32, true);
    d.on = true;
    d.background = true;
    host::window(w, h);
    host::show(true);
}

/// Present the desktop if it is time (and count the frame).
pub fn present(force: bool) {
    if !desktop_active() {
        return;
    }
    let now = clock::peek_ms();
    let d = DESKTOP.get();
    if !force && now.wrapping_sub(d.last_present) < 16 {
        return;
    }
    d.last_present = now;
    d.frames += 1;
    let (fb, w, h, frame) = (d.fb, d.w, d.h, d.frames);
    let pixels = bytes(fb, (w * h * 4) as usize).as_ptr().cast::<u32>();
    // SAFETY: w * h pixels, the pitch in pixels.
    unsafe { host::present(pixels, w, h, w) };
    crate::frames::rc_present_hook(frame);
}

// ---- device contexts ----

/// Where a window may draw on the screen: its area within every parent's client area, without
/// the top-level windows above its own, its children (`WS_CLIPCHILDREN`) and the siblings above
/// it (`WS_CLIPSIBLINGS`).
fn visible_region(hwnd: u32, whole: bool) -> Rgn {
    let Some(w) = get(hwnd) else {
        return Rgn::EMPTY;
    };
    let mut g = Rgn::from(screen_area(w, whole));
    if !whole && w.style & WS_CLIPCHILDREN != 0 {
        for h in siblings(hwnd) {
            if let Some(k) = get(h).filter(|k| k.style & WS_VISIBLE != 0) {
                g.cut_rect(screen_area(k, true));
            }
        }
    }
    let mut h = hwnd;
    while let Some(k) = get(h) {
        let child = k.style & WS_CHILD != 0;
        let parent = if child { k.parent } else { 0 };
        if !child || k.style & WS_CLIPSIBLINGS != 0 {
            for s in siblings(parent).into_iter().take_while(|&s| s != h) {
                if let Some(s) = get(s).filter(|s| s.style & WS_VISIBLE != 0) {
                    g.cut_rect(screen_area(s, true));
                }
            }
        }
        match get(parent) {
            Some(p) if child => g.and_rect(screen_area(p, false)),
            _ => break,
        }
        h = parent;
    }
    let (w, h) = desktop_size();
    g.and_rect(Rect::new(0, 0, w, h));
    g
}

/// A window DC's origin and visible region, as the windows are now.
fn refresh(d: &mut Dc) {
    d.vis_gen = window::state().vis_gen;
    let Some(w) = get(d.hwnd) else {
        d.vis = Rgn::EMPTY;
        return;
    };
    let whole = d.vis_kind == 2;
    let a = screen_area(w, whole);
    (d.org_x, d.org_y) = (a.l, a.t);
    d.vis = if window::visible(d.hwnd) {
        visible_region(d.hwnd, whole)
    } else {
        Rgn::EMPTY
    };
}

pub fn refresh_if_stale(d: &mut Dc) {
    if d.vis_gen != window::state().vis_gen {
        refresh(d);
    }
}

/// Window DCs of a game are stand-ins (its drawing is DirectDraw's).
const DC_BASE: u32 = 0x0100_0000;

/// A DC on the client area (or the whole window), clipped to what is visible; release it.
pub fn window_dc(hwnd: u32, whole: bool) -> u32 {
    if !desktop_active() {
        return DC_BASE + (hwnd & 0xffff);
    }
    let hdc = gdi32::new_dc();
    let desktop = DESKTOP.get();
    let (w, h) = (desktop.w, desktop.h);
    let Some(d) = gdi32::dc(hdc) else {
        return hdc;
    };
    d.target = Pixels {
        pixels: desktop.fb,
        w: w as u32,
        h: h as u32,
        pitch: w as u32 * 4,
        bpp: 32,
        rmask: 0xff0000,
        gmask: 0xff00,
        bmask: 0xff,
    };
    d.hwnd = if hwnd != 0 { hwnd } else { u32::MAX };
    match get(hwnd) {
        Some(win) => {
            d.vis_kind = if whole { 2 } else { 1 };
            d.font = win.font;
            refresh(d);
        }
        None => d.vis = Rgn::from(Rect::new(0, 0, w, h)),
    }
    hdc
}

pub fn release_dc(hdc: u32) {
    if gdi32::dc(hdc).is_some_and(|d| d.hwnd != 0) {
        gdi32::free_dc(hdc);
    }
}

// ---- painting ----

pub fn invalidate(hwnd: u32, r: Option<Rect>, erase: bool) {
    let c = client_rect(hwnd);
    let add = r.map_or(c, |r| r.and(c));
    let Some(w) = get(hwnd) else {
        return;
    };
    if !add.is_empty() {
        let u = &mut w.upd;
        *u = if u.is_empty() {
            add
        } else {
            Rect::new(
                u.l.min(add.l),
                u.t.min(add.t),
                u.r.max(add.r),
                u.b.max(add.b),
            )
        };
        w.erase |= erase;
    }
    // Children over the area paint again after the parent.
    let (ox, oy) = client_origin(hwnd);
    let area = add.offset(ox, oy);
    for h in siblings(hwnd) {
        let Some(k) = get(h).filter(|k| k.style & WS_VISIBLE != 0) else {
            continue;
        };
        let x = screen_area(k, true).and(area);
        if !x.is_empty() {
            k.nc_dirty = true;
            let (cx, cy) = client_origin(h);
            invalidate(h, Some(x.offset(-cx, -cy)), true);
        }
    }
}

pub fn invalidate_frame(hwnd: u32) {
    if let Some(w) = get(hwnd) {
        w.nc_dirty = true;
        invalidate(hwnd, None, true);
    }
}

pub fn invalidate_all() {
    DESKTOP.get().background = true;
    for h in window::handles() {
        if window::style(h) & WS_CHILD == 0 {
            invalidate_frame(h);
        }
    }
}

fn wants_paint(w: &Window) -> bool {
    w.nc_dirty || !w.upd.is_empty()
}

/// The first window (parents first, lower z first) that needs painting.
fn due_in(parent: u32) -> u32 {
    let me = thread::id();
    for h in siblings(parent).into_iter().rev() {
        let Some(w) = get(h).filter(|w| w.style & WS_VISIBLE != 0 && !w.redraw_off) else {
            continue;
        };
        if wants_paint(w) && w.thread == me {
            return h;
        }
        let k = due_in(h);
        if k != 0 {
            return k;
        }
    }
    0
}

/// The next window to get `WM_PAINT` (0: none), restricted to `hwnd` and its children if given.
pub fn paint_due(hwnd: u32) -> u32 {
    if hwnd == 0 {
        return due_in(0);
    }
    // Nothing is painted in a window that is not shown (with all its parents).
    let Some(w) = get(hwnd).filter(|_| window::visible(hwnd)) else {
        return 0;
    };
    if wants_paint(w) && w.thread == thread::id() {
        hwnd
    } else {
        due_in(hwnd)
    }
}

fn paint_desktop_background() {
    let active = desktop_active();
    let d = DESKTOP.get();
    if !d.background || !active {
        return;
    }
    d.background = false;
    // The classic desktop's blue.
    bytes(d.fb, (d.w * d.h * 4) as usize)
        .as_chunks_mut::<4>()
        .0
        .fill(0x3a_6ea5u32.to_le_bytes());
}

/// Paint what is due within `hwnd` (0: everything): frames now; client areas with `WM_PAINT`
/// sent now (`send_paint`) or handed back for the message queue to post (returns the window).
unsafe fn paint_some(c: *mut Cpu, hwnd: u32, send_paint: bool) -> u32 {
    for _ in 0..4096 {
        let h = paint_due(hwnd);
        let Some(w) = get(h) else {
            return 0;
        };
        let serial = w.serial;
        // The frame of a window that needs it: sent now, before its WM_PAINT.
        paint_desktop_background();
        if std::mem::take(&mut w.nc_dirty) {
            window::send(c, h, WM_NCPAINT, 1, 0);
        }
        if !window::alive(h, serial) || get(h).is_none_or(|w| w.upd.is_empty()) {
            continue;
        }
        if !send_paint {
            return h;
        }
        window::send(c, h, WM_PAINT, 0, 0);
        if let Some(w) = get(h).filter(|w| w.serial == serial) {
            w.upd = Rect::default(); // not validated: as DefWindowProc would
        }
    }
    0
}

pub unsafe fn paint_all(c: *mut Cpu) {
    paint_some(c, 0, true);
}

/// Paint what is invalid now (`UpdateWindow`).
pub unsafe fn update(c: *mut Cpu, hwnd: u32) {
    paint_some(c, hwnd, true);
}

/// Paint frames that are due; the next window whose client needs `WM_PAINT` (0: none).
pub unsafe fn paint_next(c: *mut Cpu, hwnd: u32) -> u32 {
    paint_some(c, hwnd, false)
}

pub fn validate(hwnd: u32) {
    if let Some(w) = get(hwnd) {
        w.upd = Rect::default();
        w.erase = false;
    }
}

// ---- frames ----

fn border_of(w: &Window) -> i32 {
    if w.game {
        0
    } else if w.style & WS_THICKFRAME != 0 {
        4
    } else if w.style & WS_DLGFRAME != 0 || w.exstyle & WS_EX_DLGMODALFRAME != 0 {
        3
    } else {
        i32::from(w.style & WS_BORDER != 0)
    }
}

fn caption_of(w: &Window) -> i32 {
    if w.game || w.style & WS_CAPTION != WS_CAPTION {
        0
    } else if w.exstyle & WS_EX_TOOLWINDOW != 0 {
        16
    } else {
        19
    }
}

fn menu_height(hwnd: u32, w: &Window) -> i32 {
    if w.style & WS_CHILD == 0 && w.menu != 0 {
        menu::bar_height(hwnd)
    } else {
        0
    }
}

/// The client area within the window rectangle `r`, as `DefWindowProc` computes it.
pub fn default_client(hwnd: u32, mut r: Rect) -> Rect {
    let Some(w) = get(hwnd) else {
        return r;
    };
    let b = border_of(w);
    r.l += b;
    r.t += b + caption_of(w);
    r.r -= b;
    r.b -= b;
    if !w.game {
        r.t += menu_height(hwnd, w);
        let e = if w.exstyle & WS_EX_CLIENTEDGE != 0 {
            2
        } else {
            i32::from(w.exstyle & WS_EX_STATICEDGE != 0)
        };
        r = Rect::new(r.l + e, r.t + e, r.r - e, r.b - e);
        if w.style & WS_VSCROLL != 0 {
            r.r -= 16;
        }
        if w.style & WS_HSCROLL != 0 {
            r.b -= 16;
        }
    }
    r.r = r.r.max(r.l);
    r.b = r.b.max(r.t);
    r
}

/// The parts of a window's frame, in screen coordinates.
#[derive(Default, Clone, Copy)]
struct Parts {
    window: Rect,
    caption: Rect,
    close: Rect,
    menu: Rect,
    vscroll: Rect,
    hscroll: Rect,
    client: Rect,
}

fn parts_of(hwnd: u32) -> Parts {
    let mut p = Parts::default();
    let Some(w) = get(hwnd) else {
        return p;
    };
    let r = screen_area(w, true);
    p.window = r;
    p.client = screen_area(w, false);
    let (b, cap) = (border_of(w), caption_of(w));
    if cap != 0 {
        p.caption = Rect::new(r.l + b, r.t + b, r.r - b, r.t + b + cap - 1);
        if w.style & WS_SYSMENU != 0 {
            let s = cap - 5;
            let c = p.caption;
            p.close = Rect::new(c.r - s - 4, c.t + 2, c.r - 2, c.t + 2 + s);
        }
    }
    let mh = menu_height(hwnd, w);
    if mh != 0 {
        p.menu = Rect::new(r.l + b, r.t + b + cap, r.r - b, r.t + b + cap + mh);
    }
    if w.style & WS_VSCROLL != 0 {
        p.vscroll = Rect::new(p.client.r, p.client.t, p.client.r + 16, p.client.b);
    }
    if w.style & WS_HSCROLL != 0 {
        p.hscroll = Rect::new(p.client.l, p.client.b, p.client.r, p.client.b + 16);
    }
    p
}

fn caption_font() -> u32 {
    let d = DESKTOP.get();
    if d.caption_font == 0 {
        d.caption_font = gdi32::new_object(OB_FONT);
        if let Some(o) = gobj(d.caption_font, OB_FONT) {
            o.face[..13].copy_from_slice(b"MS Sans Serif");
            (o.height, o.weight, o.stock) = (-11, 700, true);
        }
    }
    d.caption_font
}

fn nc_paint(hwnd: u32) {
    let Some(w) = get(hwnd).filter(|w| !w.game && desktop_active()) else {
        return;
    };
    let (style, exstyle, border, sb) = (w.style, w.exstyle, border_of(w), w.sb);
    let text = w.text.clone();
    let hdc = window_dc(hwnd, true);
    let Some(d) = gdi32::dc(hdc) else {
        return;
    };
    let p = parts_of(hwnd);
    let local = |r: Rect| r.offset(-p.window.l, -p.window.t);
    let whole = local(p.window);
    let face = draw::sys_color(15);
    let frame = |d: &Dc, r: Rect, t: i32, color| {
        d.fill(Rect::new(r.l, r.t, r.r, r.t + t), color);
        d.fill(Rect::new(r.l, r.b - t, r.r, r.b), color);
        d.fill(Rect::new(r.l, r.t, r.l + t, r.b), color);
        d.fill(Rect::new(r.r - t, r.t, r.r, r.b), color);
    };
    if border >= 3 {
        frame(d, whole, border, face);
        draw::edge(d, whole, 0x5, 0xf); // EDGE_RAISED
    } else if border == 1 {
        frame(d, whole, 1, draw::sys_color(6));
    }
    if !p.caption.is_empty() {
        let active = window::top_level(hwnd) == window::active();
        let cap = local(p.caption);
        d.fill(cap, draw::sys_color(if active { 2 } else { 3 }));
        d.fill(Rect::new(cap.l, cap.b, cap.r, cap.b + 1), face);
        let old_font = d.font;
        d.font = caption_font();
        d.text_color = draw::sys_color(if active { 9 } else { 19 });
        d.bk_mode = 1;
        let mut tr = Rect::new(cap.l + 4, cap.t, cap.r - 24, cap.b);
        draw::text(d, &text, &mut tr, 0x24 | 0x8000); // VCENTER SINGLELINE END_ELLIPSIS
        d.font = old_font;
        if !p.close.is_empty() {
            let cl = local(p.close);
            d.fill(cl, face);
            draw::edge(d, cl, 0x5, 0xf);
            let s = cl.b - cl.t - 7;
            let (x0, y0) = (cl.l + (cl.r - cl.l - s) / 2, cl.t + 3);
            let black = d.pixel(0);
            for k in 0..=s {
                for x in [x0 + k, x0 + k + 1, x0 + s - k, x0 + s - k + 1] {
                    d.plot(x, y0 + k, black);
                }
            }
        }
    }
    if !p.menu.is_empty() {
        menu::draw_bar(d, hwnd, local(p.menu));
    }
    let client = local(p.client);
    let mut e = client;
    if style & WS_VSCROLL != 0 {
        e.r += 16;
    }
    if style & WS_HSCROLL != 0 {
        e.b += 16;
    }
    if exstyle & WS_EX_CLIENTEDGE != 0 {
        draw::edge(d, Rect::new(e.l - 2, e.t - 2, e.r + 2, e.b + 2), 0xa, 0xf); // EDGE_SUNKEN
    } else if exstyle & WS_EX_STATICEDGE != 0 {
        draw::edge(d, Rect::new(e.l - 1, e.t - 1, e.r + 1, e.b + 1), 0x2, 0xf); // BDR_SUNKENOUTER
    }
    let usable = style & WS_DISABLED == 0;
    if !p.vscroll.is_empty() {
        controls::draw_scroll(d, local(p.vscroll), true, &sb[1], usable);
    }
    if !p.hscroll.is_empty() {
        controls::draw_scroll(d, local(p.hscroll), false, &sb[0], usable);
    }
    if !p.vscroll.is_empty() && !p.hscroll.is_empty() {
        d.fill(
            Rect::new(client.r, client.b, client.r + 16, client.b + 16),
            face,
        );
    }
    release_dc(hdc);
}

fn nc_hit(hwnd: u32, x: i32, y: i32) -> u32 {
    let p = parts_of(hwnd);
    let has = |r: Rect| x >= r.l && x < r.r && y >= r.t && y < r.b;
    if !has(p.window) {
        return HTNOWHERE;
    }
    [
        (p.client, HTCLIENT),
        (p.close, HTCLOSE),
        (p.caption, HTCAPTION),
        (p.menu, HTMENU),
        (p.vscroll, HTVSCROLL),
        (p.hscroll, HTHSCROLL),
    ]
    .into_iter()
    .find(|&(r, _)| has(r))
    .map_or(HTBORDER, |h| h.1)
}

/// Dragging a window by its caption.
unsafe fn move_loop(c: *mut Cpu, hwnd: u32, x0: i32, y0: i32) {
    let Some(w) = get(hwnd) else {
        return;
    };
    let (start, serial) = (w.rect, w.serial);
    let (mut x, mut y) = (x0, y0);
    while input::track(c, &mut x, &mut y) {
        if !window::alive(hwnd, serial) {
            return;
        }
        window::move_window(c, hwnd, start.offset(x - x0, y - y0), true);
        paint_all(c);
        present(false);
    }
}

fn low(v: u32) -> i32 {
    i32::from(v as u16 as i16)
}

fn high(v: u32) -> i32 {
    i32::from((v >> 16) as u16 as i16)
}

/// Run the menu bar of the window's top-level window, if it has one.
unsafe fn menu_key(c: *mut Cpu, hwnd: u32, key: u32) {
    let top = window::top_level(hwnd);
    if window::menu_of(top) != 0 {
        menu::bar_track(c, top, -1, -1, key);
    }
}

pub unsafe fn def_window_proc(c: *mut Cpu, hwnd: u32, msg: u32, wp: u32, lp: u32) -> u32 {
    let serial = get(hwnd).map(|w| w.serial);
    let alive = move || serial.is_some_and(|s| window::alive(hwnd, s));
    match msg {
        WM_NCCREATE => {
            if alive() && lp != 0 && ld32(lp + 36) >= 0x10000 {
                window::set_text(hwnd, cstr(ld32(lp + 36)).unwrap_or_default());
            }
            1
        }
        WM_NCCALCSIZE => {
            if alive() && lp != 0 {
                put_rect(lp, default_client(hwnd, get_rect(lp)));
            }
            0
        }
        WM_NCPAINT => {
            nc_paint(hwnd);
            0
        }
        WM_NCACTIVATE => {
            if let Some(w) = get(hwnd) {
                w.nc_dirty = true;
            }
            1
        }
        WM_NCHITTEST => {
            if alive() {
                nc_hit(hwnd, low(lp), high(lp))
            } else {
                HTNOWHERE
            }
        }
        WM_NCLBUTTONDOWN => {
            if !alive() {
                return 0;
            }
            let (x, y) = (low(lp), high(lp));
            window::activate(c, hwnd);
            let Some(w) = get(hwnd).filter(|_| alive()) else {
                return 0;
            };
            if wp == HTCAPTION && w.style & (WS_MAXIMIZE | WS_CHILD) == 0 {
                move_loop(c, hwnd, x, y);
            } else if wp == HTCLOSE {
                input::post(hwnd, WM_SYSCOMMAND, 0xf060, lp); // SC_CLOSE
            } else if wp == HTMENU {
                menu::bar_track(c, hwnd, x, y, 0);
            } else if wp == HTVSCROLL || wp == HTHSCROLL {
                let p = parts_of(hwnd);
                let v = wp == HTVSCROLL;
                let r = if v { p.vscroll } else { p.hscroll };
                let scroll = move || get(hwnd).map(|w| &mut w.sb[usize::from(v)]);
                controls::track_scroll(c, hwnd, 0, r, v, &scroll, x, y);
            }
            0
        }
        WM_SYSCOMMAND => {
            if wp & 0xfff0 == 0xf060 {
                input::post(hwnd, WM_CLOSE, 0, 0); // SC_CLOSE
            } else if wp & 0xfff0 == 0xf100 {
                menu_key(c, hwnd, lp); // SC_KEYMENU
            }
            0
        }
        WM_SYSKEYDOWN => {
            if wp == 0x73 && lp & (1 << 29) != 0 {
                input::post(window::top_level(hwnd), WM_SYSCOMMAND, 0xf060, 0); // Alt+F4
            }
            0
        }
        WM_SYSKEYUP => {
            if wp == 0x12 || wp == 0x79 {
                menu_key(c, hwnd, 0); // Alt or F10 alone: the menu bar
            }
            0
        }
        WM_SYSCHAR => {
            if lp & (1 << 29) != 0 {
                menu_key(c, hwnd, wp); // Alt+letter: that menu
            }
            0
        }
        WM_CLOSE => {
            window::destroy(c, hwnd);
            0
        }
        WM_ERASEBKGND => {
            let color = get(hwnd)
                .and_then(|w| resources::class(w.class))
                .and_then(|k| draw::brush_color(k.background));
            match (color, gdi32::dc(wp)) {
                (Some(color), Some(d)) => {
                    d.fill(client_rect(hwnd), color);
                    1
                }
                _ => 0,
            }
        }
        WM_PAINT => {
            if get(hwnd).is_some_and(|w| w.erase) {
                let hdc = window_dc(hwnd, false);
                window::send(c, hwnd, WM_ERASEBKGND, hdc, 0);
                release_dc(hdc);
            }
            if alive() {
                validate(hwnd);
            }
            0
        }
        WM_SETTEXT => {
            window::set_text(hwnd, cstr(lp).unwrap_or_default());
            if let Some(w) = get(hwnd) {
                if caption_of(w) != 0 {
                    w.nc_dirty = true;
                }
            }
            if hwnd == window::main_window() {
                set_title(&window::text_of(hwnd));
            }
            1
        }
        WM_GETTEXT => {
            if wp != 0 {
                put_str(lp, wp, &window::text_of(hwnd))
            } else {
                0
            }
        }
        WM_GETTEXTLENGTH => window::text_of(hwnd).len() as u32,
        WM_SETCURSOR => {
            let (hit, parent) = (lp & 0xffff, window::parent_of(hwnd));
            if parent != 0 && window::send(c, parent, WM_SETCURSOR, wp, lp) != 0 {
                return 1;
            }
            let cursor = get(hwnd)
                .and_then(|w| resources::class(w.class))
                .map_or(0, |k| k.cursor);
            if hit == HTCLIENT && cursor != 0 {
                resources::set_cursor(cursor);
                return 1;
            }
            resources::set_cursor(resources::arrow_cursor());
            u32::from(hit != HTCLIENT)
        }
        WM_MOUSEACTIVATE => {
            let parent = window::parent_of(hwnd);
            let r = if parent != 0 {
                window::send(c, parent, WM_MOUSEACTIVATE, wp, lp)
            } else {
                0
            };
            r.max(1) // MA_ACTIVATE
        }
        WM_ACTIVATE => {
            if wp & 0xffff != 0 && get(hwnd).is_some_and(|w| w.style & WS_MINIMIZE == 0) {
                let focus = window::focus();
                if focus == 0 || window::top_level(focus) != hwnd {
                    window::set_focus(c, hwnd);
                }
            }
            0
        }
        WM_WINDOWPOSCHANGED => {
            if let Some(w) = get(hwnd).filter(|_| lp != 0) {
                let flags = ld32(lp + 24);
                if flags & SWP_NOMOVE == 0 || flags & SWP_FRAMECHANGED != 0 {
                    let at = mkpoint(w.rect.l + w.crect.l, w.rect.t + w.crect.t);
                    window::send(c, hwnd, WM_MOVE, 0, at);
                }
                if let Some(w) = get(hwnd).filter(|_| alive()) {
                    if flags & SWP_NOSIZE == 0 || flags & SWP_FRAMECHANGED != 0 {
                        let size = mkpoint(w.crect.r - w.crect.l, w.crect.b - w.crect.t);
                        let state = if w.style & WS_MAXIMIZE != 0 { 2 } else { 0 };
                        window::send(c, hwnd, WM_SIZE, state, size);
                    }
                }
            }
            0
        }
        WM_SETREDRAW => {
            if let Some(w) = get(hwnd) {
                w.redraw_off = wp == 0;
                if wp != 0 {
                    invalidate_frame(hwnd);
                }
            }
            0
        }
        WM_SETFONT => {
            if let Some(w) = get(hwnd) {
                w.font = wp;
            }
            0
        }
        WM_GETFONT => get(hwnd).map_or(0, |w| w.font),
        WM_CONTEXTMENU => {
            let parent = window::parent_of(hwnd);
            if parent != 0 {
                window::send(c, parent, WM_CONTEXTMENU, wp, lp);
            }
            0
        }
        WM_RBUTTONUP => {
            let (ox, oy) = client_origin(hwnd);
            window::send(
                c,
                hwnd,
                WM_CONTEXTMENU,
                hwnd,
                mkpoint(low(lp) + ox, high(lp) + oy),
            );
            0
        }
        WM_CTLCOLORMSGBOX..=WM_CTLCOLORSTATIC => {
            let white = msg == 0x133 || msg == 0x134; // EDIT, LISTBOX
            let background = if white { 5 } else { 15 };
            if let Some(d) = gdi32::dc(wp) {
                d.text_color = draw::sys_color(8);
                d.bk_color = draw::sys_color(background);
            }
            draw::sys_brush(background)
        }
        _ => 0,
    }
}

// ---- metrics ----

fn screen_size() -> (i32, i32) {
    if desktop_on() {
        return desktop_size();
    }
    let (w, h) = host::area();
    if w <= 0 || h <= 0 {
        (1024, 768)
    } else {
        (w, h)
    }
}

fn put_logfont(p: u32, height: i32, weight: u32) {
    bytes(p, 60).fill(0);
    st32(p, height as u32);
    st32(p + 16, weight);
    put_str(p + 28, 32, b"MS Sans Serif");
}

/// One monitor: the desktop.
const MONITOR: u32 = 0x00c0_ffee;

stdcall! {
    fn monitor_from_window(cpu, _window, _flags) { MONITOR }
    fn monitor_from_point(cpu, _x, _y, _flags) { MONITOR }
    // MONITORINFO: size, monitor, work area, flags.
    fn get_monitor_info(cpu, _monitor, p) {
        let (w, h) = screen_size();
        put_rect(p + 4, Rect::new(0, 0, w, h));
        put_rect(p + 20, Rect::new(0, 0, w, h));
        st32(p + 36, 1); // MONITORINFOF_PRIMARY
        if ld32(p) >= 72 {
            put_str(p + 40, 32, b"DISPLAY1");
        }
        1
    }
    fn invalidate_rect(cpu, hwnd, r, erase) {
        if hwnd == 0 || hwnd == DESKTOP_HWND {
            invalidate_all();
        } else {
            invalidate(hwnd, (r != 0).then(|| get_rect(r)), erase != 0);
        }
        1
    }
    fn invalidate_rgn(cpu, hwnd, region, erase) {
        let bounds = gobj(region, OB_REGION).map(|o| o.rgn.bounds());
        invalidate(hwnd, bounds, erase != 0);
        1
    }
    fn validate_rect(cpu, hwnd, r) {
        if let Some(w) = get(hwnd) {
            const FAR: i32 = 0x4000_0000;
            let x = if r != 0 { get_rect(r) } else { Rect::new(-FAR, -FAR, FAR, FAR) };
            if x.l <= w.upd.l && x.t <= w.upd.t && x.r >= w.upd.r && x.b >= w.upd.b {
                w.upd = Rect::default();
            }
        }
        1
    }
    fn validate_rgn(cpu, hwnd, _region) {
        if let Some(w) = get(hwnd) {
            w.upd = Rect::default();
        }
        1
    }
    fn get_update_rect(cpu, hwnd, r, _erase) {
        let Some(w) = get(hwnd) else {
            return 0;
        };
        if r != 0 {
            put_rect(r, w.upd);
        }
        (!w.upd.is_empty()).into()
    }
    fn get_update_rgn(cpu, hwnd, region, _erase) {
        let (Some(w), Some(o)) = (get(hwnd), gobj(region, OB_REGION)) else {
            return 0;
        };
        o.rgn = Rgn::from(w.upd);
        if w.upd.is_empty() { 1 } else { 2 }
    }
    // The window's update area is left out of the DC's clip region.
    fn exclude_update_rgn(cpu, hdc, hwnd) {
        if let (Some(d), Some(w)) = (gdi32::dc(hdc), get(hwnd)) {
            if !w.upd.is_empty() {
                if !d.has_clip {
                    const FAR: i32 = 0x4000_0000;
                    d.clip = Rgn::from(Rect::new(-FAR, -FAR, FAR, FAR));
                    d.has_clip = true;
                }
                d.clip.cut_rect(w.upd);
            }
        }
        2
    }
    fn update_window(cpu, hwnd) {
        update(cpu, hwnd);
        window::exists(hwnd).into()
    }
    fn redraw_window(cpu, hwnd, r, _region, flags) {
        if hwnd == 0 || hwnd == DESKTOP_HWND {
            if flags & 1 != 0 {
                invalidate_all();
            }
            return 1;
        }
        if !window::exists(hwnd) {
            return 0;
        }
        if flags & 0x1 != 0 {
            // RDW_INVALIDATE
            invalidate(hwnd, (r != 0).then(|| get_rect(r)), flags & 0x4 != 0);
            if let Some(w) = get(hwnd).filter(|_| flags & 0x400 != 0) {
                w.nc_dirty = true; // RDW_FRAME
            }
        }
        if let Some(w) = get(hwnd).filter(|_| flags & 0x8 != 0) {
            w.upd = Rect::default(); // RDW_VALIDATE
        }
        if flags & 0x300 != 0 {
            update(cpu, hwnd); // RDW_UPDATENOW, RDW_ERASENOW
        }
        1
    }
    fn lock_window_update(cpu, _hwnd) { 1 }
    // PAINTSTRUCT: hdc, fErase, rcPaint, ... (64 bytes).
    fn begin_paint(cpu, hwnd, ps) {
        let Some(w) = get(hwnd) else {
            return 0;
        };
        let hdc = window_dc(hwnd, false);
        let upd = if w.upd.is_empty() { Rect::default() } else { w.upd };
        let erase = w.erase;
        w.upd = Rect::default();
        w.erase = false;
        if let Some(d) = gdi32::dc(hdc) {
            d.vis_kind = 0; // a paint DC keeps the update region's limit
            if !upd.is_empty() {
                // drawing is limited to what was invalid
                d.vis.and_rect(upd.offset(d.org_x, d.org_y));
            }
        }
        let erased = if erase { window::send(cpu, hwnd, WM_ERASEBKGND, hdc, 0) } else { 0 };
        bytes(ps, 64).fill(0);
        st32(ps, hdc);
        st32(ps + 4, u32::from(erase && erased == 0));
        put_rect(ps + 8, upd);
        hdc
    }
    fn end_paint(cpu, _hwnd, ps) {
        release_dc(ld32(ps));
        1
    }
    fn get_dc(cpu, hwnd) { window_dc(window::desktop_as_null(hwnd), false) }
    fn get_window_dc(cpu, hwnd) { window_dc(window::desktop_as_null(hwnd), true) }
    // DCX_WINDOW 1
    fn get_dc_ex(cpu, hwnd, _clip, flags) { window_dc(window::desktop_as_null(hwnd), flags & 1 != 0) }
    fn release_dc_f(cpu, _hwnd, hdc) {
        release_dc(hdc);
        1
    }
    fn window_from_dc(cpu, hdc) {
        gdi32::dc(hdc).filter(|d| d.hwnd != u32::MAX).map_or(0, |d| d.hwnd)
    }
    fn def_window_proc_a(cpu, hwnd, msg, wp, lp) { def_window_proc(cpu, hwnd, msg, wp, lp) }
    fn get_system_metrics(cpu, which) {
        let (w, h) = screen_size();
        match which {
            0 | 16 | 61 | 78 => w as u32, // CXSCREEN, FULLSCREEN, MAXIMIZED
            1 | 62 | 79 => h as u32,
            17 => h as u32 - 19,              // CYFULLSCREEN
            2 | 3 | 9 | 10 | 20 | 21 => 16,   // scroll bars and thumbs
            4 | 15 => 19,                     // CYCAPTION, CYMENU
            5 | 6 | 19 => 1,                  // CXBORDER, MOUSEPRESENT
            7 | 8 | 43 => 3,                  // CXDLGFRAME, CMOUSEBUTTONS
            11..=14 => 32,                    // icons, cursors
            28 | 34 => 112,                   // CXMIN, CXMINTRACK
            29 | 35 => 27,
            30 | 31 | 54 | 55 => 18,          // CXSIZE, menu buttons
            32 | 33 | 36 | 37 | 68 | 69 => 4, // CXFRAME, double click, drag
            38 | 39 => 75,
            45 | 46 => 2,                     // CXEDGE
            49 | 50 => 16,                    // small icons
            51 => 15,                         // CYSMCAPTION
            52 | 53 => 12,
            71 | 72 => 13,                    // menu check marks
            75 | 80 | 83 | 84 => 1,           // wheel, monitors, focus border
            _ => 0,
        }
    }
    fn system_parameters_info(cpu, action, _param, pv, _flags) {
        match action {
            // SPI_GETWORKAREA
            0x30 if pv != 0 => {
                let (w, h) = screen_size();
                put_rect(pv, Rect::new(0, 0, w, h));
            }
            // screen saver off, keyboard delay and speed 0
            0x10 | 0x1f | 0x0a if pv != 0 => st32(pv, 0),
            // SPI_GETNONCLIENTMETRICS: sizes and the fonts (MS Sans Serif 8)
            0x29 if pv != 0 => {
                let n = ld32(pv);
                bytes(pv + 4, n.saturating_sub(4).min(0x1000) as usize).fill(0);
                for (at, v) in [(4, 1), (8, 16), (12, 16), (16, 18), (20, 18)] {
                    st32(pv + at, v);
                }
                for (i, at) in [24, 92, 160, 220, 280].into_iter().enumerate() {
                    if at + 60 <= n {
                        put_logfont(pv + at, -11, if i == 0 { 700 } else { 400 });
                    }
                }
                if n >= 92 {
                    st32(pv + 84, 15);
                    st32(pv + 88, 15);
                }
                if n >= 160 {
                    st32(pv + 152, 18);
                    st32(pv + 156, 19);
                }
            }
            // SPI_GETICONTITLELOGFONT
            0x1e if pv != 0 => put_logfont(pv, -11, 400),
            _ => {}
        }
        1
    }
}

pub fn register_all() {
    register(
        "USER32.dll",
        &[
            ("MonitorFromWindow", monitor_from_window),
            ("MonitorFromPoint", monitor_from_point),
            ("MonitorFromRect", monitor_from_window),
            ("GetMonitorInfoA", get_monitor_info),
            ("InvalidateRect", invalidate_rect),
            ("InvalidateRgn", invalidate_rgn),
            ("ValidateRect", validate_rect),
            ("ValidateRgn", validate_rgn),
            ("GetUpdateRect", get_update_rect),
            ("GetUpdateRgn", get_update_rgn),
            ("ExcludeUpdateRgn", exclude_update_rgn),
            ("UpdateWindow", update_window),
            ("RedrawWindow", redraw_window),
            ("LockWindowUpdate", lock_window_update),
            ("BeginPaint", begin_paint),
            ("EndPaint", end_paint),
            ("GetDC", get_dc),
            ("GetWindowDC", get_window_dc),
            ("GetDCEx", get_dc_ex),
            ("ReleaseDC", release_dc_f),
            ("WindowFromDC", window_from_dc),
            ("DefWindowProcA", def_window_proc_a),
            ("GetSystemMetrics", get_system_metrics),
            ("SystemParametersInfoA", system_parameters_info),
        ],
    );
}
