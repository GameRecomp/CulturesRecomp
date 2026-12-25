// SPDX-License-Identifier: MIT
//! COMCTL32: the common controls programs built with MFC use: the toolbar, the status bar, the
//! progress bar, the trackbar, and tool tips (which take their messages and show nothing). They
//! are window procedures of our own on user32's windows, drawn with the drawing core.

use crate::api::*;
use crate::gdi32::types::{Dc, Rect, OB_BITMAP};
use crate::gdi32::{self, draw::Surface, gobj, text};
use crate::user32::window::{self, get};
use crate::user32::*;

const CLASS_STYLE: u32 = 8;

/// What a control keeps on its window, made on first use.
fn state<T: Default + 'static>(hwnd: u32) -> &'static mut T {
    match get(hwnd) {
        Some(w) => {
            if !w.data.as_ref().is_some_and(|d| d.is::<T>()) {
                w.data = Some(Box::<T>::default());
            }
            match w.data.as_mut().and_then(|d| d.downcast_mut()) {
                Some(d) => d,
                None => Box::leak(Box::default()),
            }
        }
        None => Box::leak(Box::default()),
    }
}

unsafe fn default_proc(c: *mut Cpu, hwnd: u32, msg: u32, wp: u32, lp: u32) -> u32 {
    paint::def_window_proc(c, hwnd, msg, wp, lp)
}

fn redraw(hwnd: u32) {
    paint::invalidate(hwnd, None, true);
}

/// A DC to paint a control with: its font; released when dropped.
struct Paint(u32, &'static mut Dc);

impl Paint {
    unsafe fn begin(c: *mut Cpu, hwnd: u32) -> Option<Paint> {
        paint::validate(hwnd);
        let hdc = paint::window_dc(hwnd, false);
        let d = gdi32::dc(hdc)?;
        let font = default_proc(c, hwnd, WM_GETFONT, 0, 0);
        d.font = if font != 0 { font } else { draw::gui_font() };
        d.bk_mode = 1;
        d.text_color = draw::sys_color(18);
        Some(Paint(hdc, d))
    }
}

impl Drop for Paint {
    fn drop(&mut self) {
        paint::release_dc(self.0);
    }
}

unsafe fn font_height(c: *mut Cpu, hwnd: u32) -> i32 {
    match Paint::begin(c, hwnd) {
        Some(p) => {
            let f = text::font_of(p.1);
            if f.is_null() {
                13
            } else {
                text::metrics(f).height
            }
        }
        None => 13,
    }
}

/// Common controls along an edge of their parent (CCS_TOP 1, CCS_BOTTOM 3) size themselves.
unsafe fn dock(c: *mut Cpu, hwnd: u32, height: i32) {
    let (style, parent) = (window::style(hwnd), window::parent_of(hwnd));
    // CCS_NOPARENTALIGN 8, CCS_NORESIZE 4
    if style & (8 | 4) != 0 || parent == 0 {
        return;
    }
    let pr = window::client_rect(parent);
    let top = if style & 3 == 3 { pr.b - height } else { 0 };
    window::move_window(c, hwnd, Rect::new(0, top, pr.r, top + height), true);
}

fn low(v: u32) -> i32 {
    i32::from(v as u16 as i16)
}

fn high(v: u32) -> i32 {
    i32::from((v >> 16) as u16 as i16)
}

// ---- status bar ----

#[derive(Default)]
struct StatusBar {
    parts: Vec<i32>,
    text: [Vec<u8>; 32],
    simple: bool,
    simple_text: Vec<u8>,
}

unsafe fn status_paint(c: *mut Cpu, hwnd: u32) {
    let Some(p) = Paint::begin(c, hwnd) else {
        return;
    };
    let s: &StatusBar = state(hwnd);
    let d = &mut *p.1;
    let r = window::client_rect(hwnd);
    d.fill(r, draw::sys_color(15));
    let mut x = 0;
    let n = if s.simple { 1 } else { s.parts.len().max(1) };
    for i in 0..n {
        let part = if s.simple {
            None
        } else {
            s.parts.get(i).copied()
        };
        let right = part.filter(|&p| p >= 0).unwrap_or(r.r).min(r.r);
        let pr = Rect::new(x, r.t + 2, right - 2, r.b);
        draw::edge(d, pr, 0x2, 0xf); // SUNKENOUTER
        let t = if s.simple { &s.simple_text } else { &s.text[i] };
        let mut tr = Rect::new(pr.l + 3, pr.t, pr.r - 2, pr.b);
        draw::text(d, t, &mut tr, 0x8824); // VCENTER SINGLELINE NOPREFIX END_ELLIPSIS
        x = right;
    }
    if window::style(hwnd) & 0x100 != 0 {
        // SBARS_SIZEGRIP
        for k in 0..3 {
            let o = 4 * k + 3;
            d.fill(
                Rect::new(r.r - o, r.b - 2, r.r - o + 1, r.b - 1),
                draw::sys_color(16),
            );
        }
    }
}

stdcall! {
    fn status_bar(cpu, hwnd, msg, wp, lp) {
        let s: &mut StatusBar = state(hwnd);
        let part = (wp & 0xff) as usize;
        match msg {
            WM_CREATE | WM_SIZE => {
                if msg == WM_CREATE || window::style(hwnd) & 3 != 0 {
                    let height = font_height(cpu, hwnd) + 8;
                    dock(cpu, hwnd, height);
                }
                0
            }
            WM_PAINT => {
                status_paint(cpu, hwnd);
                0
            }
            WM_ERASEBKGND => 1,
            // SB_SETPARTS(n, widths)
            0x404 => {
                s.parts = (0..wp.min(32)).map(|i| ld32(lp + 4 * i) as i32).collect();
                redraw(hwnd);
                1
            }
            // SB_GETPARTS(n, widths)
            0x406 => {
                for (i, &p) in s.parts.iter().take(wp as usize).enumerate() {
                    st32(lp + 4 * i as u32, p as u32);
                }
                s.parts.len() as u32
            }
            // SB_SETTEXTA(part | type, text)
            0x401 => {
                let t = cstr(lp).unwrap_or_default().to_vec();
                if part == 0xff {
                    s.simple_text = t;
                } else if let Some(slot) = s.text.get_mut(part) {
                    *slot = t;
                }
                redraw(hwnd);
                1
            }
            // SB_GETTEXTA
            0x402 => {
                let t = s.text.get(part).map_or(&b""[..], |t| t);
                if lp != 0 {
                    put_str(lp, 0x7fff_ffff, t);
                }
                t.len() as u32
            }
            0x403 => s.text.get(part).map_or(0, |t| t.len() as u32), // SB_GETTEXTLENGTHA
            // SB_GETBORDERS
            0x407 => {
                for (i, v) in [0, 2, 2].into_iter().enumerate() {
                    st32(lp + 4 * i as u32, v);
                }
                1
            }
            0x408 => 0, // SB_SETMINHEIGHT
            0x409 => {
                s.simple = wp != 0; // SB_SIMPLE
                redraw(hwnd);
                0
            }
            // SB_GETRECT(part, rect)
            0x40a => {
                let r = window::client_rect(hwnd);
                let i = wp as usize;
                let left = i.min(s.parts.len()).checked_sub(1).map_or(0, |k| s.parts[k]);
                let right = s.parts.get(i).copied().filter(|&p| p >= 0).unwrap_or(r.r);
                put_rect(lp, Rect::new(left, 2, right, r.b));
                1
            }
            WM_SETTEXT => {
                s.text[0] = cstr(lp).unwrap_or_default().to_vec();
                redraw(hwnd);
                1
            }
            WM_GETTEXT => if wp != 0 { put_str(lp, wp, &s.text[0]) } else { 0 },
            WM_GETTEXTLENGTH => s.text[0].len() as u32,
            WM_DESTROY => {
                *s = StatusBar::default();
                0
            }
            _ => default_proc(cpu, hwnd, msg, wp, lp),
        }
    }
}

// ---- progress bar ----

struct Progress {
    low: i32,
    high: i32,
    pos: i32,
    step: i32,
}

impl Default for Progress {
    fn default() -> Self {
        Progress {
            low: 0,
            high: 100,
            pos: 0,
            step: 10,
        }
    }
}

stdcall! {
    fn progress_bar(cpu, hwnd, msg, wp, lp) {
        let p: &mut Progress = state(hwnd);
        let old = p.pos;
        match msg {
            WM_PAINT => {
                if let Some(paint) = Paint::begin(cpu, hwnd) {
                    let p: &Progress = state(hwnd);
                    let d = &mut *paint.1;
                    let r = window::client_rect(hwnd);
                    d.fill(r, draw::sys_color(15));
                    draw::edge(d, r, 0x2, 0xf);
                    let range = i64::from(p.high) - i64::from(p.low);
                    let mut w = 0;
                    if range > 0 {
                        w = (i64::from(r.r - 2) * i64::from(p.pos - p.low) / range) as i32;
                    }
                    d.fill(Rect::new(1, 1, 1 + w.max(0), r.b - 1), draw::sys_color(13));
                }
                return 0;
            }
            WM_ERASEBKGND => return 1,
            0x401 => {
                (p.low, p.high) = ((lp & 0xffff) as i32, (lp >> 16) as i32); // PBM_SETRANGE
                return 0;
            }
            0x406 => {
                (p.low, p.high) = (wp as i32, lp as i32); // PBM_SETRANGE32
                return 0;
            }
            0x402 => p.pos = wp as i32,                      // PBM_SETPOS
            0x403 => p.pos = p.pos.wrapping_add(wp as i32), // PBM_DELTAPOS
            0x404 => return std::mem::replace(&mut p.step, wp as i32) as u32, // PBM_SETSTEP
            0x405 => {
                // PBM_STEPIT
                p.pos = p.pos.wrapping_add(p.step);
                if p.pos > p.high {
                    p.pos = p.low.wrapping_add(p.pos - p.high);
                }
            }
            0x407 => return if wp != 0 { p.low } else { p.high } as u32, // PBM_GETRANGE
            0x408 => return p.pos as u32,                                // PBM_GETPOS
            _ => return default_proc(cpu, hwnd, msg, wp, lp),
        }
        p.pos = p.pos.min(p.high).max(p.low);
        paint::invalidate(hwnd, None, false);
        old as u32
    }
}

// ---- trackbar ----

struct TrackBar {
    low: i32,
    high: i32,
    pos: i32,
    page: i32,
    line: i32,
    tracking: bool,
}

impl Default for TrackBar {
    fn default() -> Self {
        TrackBar {
            low: 0,
            high: 100,
            pos: 0,
            page: 20,
            line: 1,
            tracking: false,
        }
    }
}

impl TrackBar {
    fn clamp(&self, pos: i32) -> i32 {
        pos.min(self.high).max(self.low)
    }

    fn offset(&self, len: i32) -> i32 {
        let range = i64::from(self.high) - i64::from(self.low);
        if range > 0 {
            (i64::from(len) * i64::from(self.pos - self.low) / range) as i32
        } else {
            0
        }
    }
}

fn vertical(hwnd: u32) -> bool {
    window::style(hwnd) & 2 != 0
}

/// The channel and the thumb (client coordinates).
fn geometry(hwnd: u32, t: &TrackBar) -> (Rect, Rect) {
    let r = window::client_rect(hwnd);
    if vertical(hwnd) {
        let cx = r.r / 2;
        let channel = Rect::new(cx - 2, 8, cx + 2, r.b - 8);
        let y = channel.t + t.offset(channel.b - channel.t);
        (channel, Rect::new(cx - 10, y - 5, cx + 10, y + 6))
    } else {
        let cy = r.b / 2;
        let channel = Rect::new(8, cy - 2, r.r - 8, cy + 2);
        let x = channel.l + t.offset(channel.r - channel.l);
        (channel, Rect::new(x - 5, cy - 10, x + 6, cy + 10))
    }
}

unsafe fn set_position(c: *mut Cpu, hwnd: u32, pos: i32, code: u32) {
    let t: &mut TrackBar = state(hwnd);
    let pos = t.clamp(pos);
    if pos == t.pos && code != 8 {
        return;
    }
    t.pos = pos;
    redraw(hwnd);
    let parent = window::parent_of(hwnd);
    if parent != 0 {
        let message = if vertical(hwnd) {
            WM_VSCROLL
        } else {
            WM_HSCROLL
        };
        window::send(
            c,
            parent,
            message,
            code | ((pos as u32 & 0xffff) << 16),
            hwnd,
        );
    }
}

fn position_at(hwnd: u32, t: &TrackBar, x: i32, y: i32) -> i32 {
    let (channel, _) = geometry(hwnd, t);
    let (len, at) = if vertical(hwnd) {
        (channel.b - channel.t, y - channel.t)
    } else {
        (channel.r - channel.l, x - channel.l)
    };
    if len > 0 {
        let range = i64::from(t.high) - i64::from(t.low);
        t.low + ((i64::from(at) * range + i64::from(len) / 2) / i64::from(len)) as i32
    } else {
        t.low
    }
}

stdcall! {
    fn track_bar(cpu, hwnd, msg, wp, lp) {
        let t: &mut TrackBar = state(hwnd);
        match msg {
            WM_PAINT => {
                if let Some(p) = Paint::begin(cpu, hwnd) {
                    let t: &TrackBar = state(hwnd);
                    let d = &mut *p.1;
                    let r = window::client_rect(hwnd);
                    d.fill(r, draw::sys_color(15));
                    let (channel, thumb) = geometry(hwnd, t);
                    draw::edge(d, channel, 0xa, 0xf);
                    d.fill(thumb, draw::sys_color(15));
                    draw::edge(d, thumb, 0x5, 0xf);
                    if window::focus() == hwnd {
                        draw::focus_rect(d, r);
                    }
                }
                return 0;
            }
            WM_ERASEBKGND => return 1,
            WM_GETDLGCODE => return 1, // DLGC_WANTARROWS
            WM_SETFOCUS | WM_KILLFOCUS => {
                redraw(hwnd);
                return 0;
            }
            WM_LBUTTONDOWN => {
                window::set_focus(cpu, hwnd);
                let (x, y) = (low(lp), high(lp));
                let t: &mut TrackBar = state(hwnd);
                let (_, th) = geometry(hwnd, t);
                if x >= th.l && x < th.r && y >= th.t && y < th.b {
                    t.tracking = true;
                    window::set_capture(hwnd);
                } else {
                    let before = position_at(hwnd, t, x, y) < t.pos;
                    let to = if before { t.pos - t.page } else { t.pos + t.page };
                    set_position(cpu, hwnd, to, if before { 2 } else { 3 });
                }
                return 0;
            }
            WM_MOUSEMOVE => {
                if t.tracking {
                    let to = position_at(hwnd, t, low(lp), high(lp));
                    set_position(cpu, hwnd, to, 5); // TB_THUMBTRACK
                }
                return 0;
            }
            WM_LBUTTONUP => {
                let pos = t.pos;
                if t.tracking {
                    t.tracking = false;
                    window::set_capture(0);
                    set_position(cpu, hwnd, pos, 4); // TB_THUMBPOSITION
                }
                set_position(cpu, hwnd, pos, 8); // TB_ENDTRACK
                return 0;
            }
            WM_KEYDOWN => {
                let (to, code) = match wp {
                    0x25 | 0x26 => (t.pos - t.line, 0),
                    0x27 | 0x28 => (t.pos + t.line, 1),
                    0x21 => (t.pos - t.page, 2),
                    0x22 => (t.pos + t.page, 3),
                    0x24 => (t.low, 1),
                    0x23 => (t.high, 1),
                    _ => return 0,
                };
                set_position(cpu, hwnd, to, code);
                let pos = state::<TrackBar>(hwnd).pos;
                set_position(cpu, hwnd, pos, 8);
                return 0;
            }
            0x400 => return t.pos as u32,  // TBM_GETPOS
            0x401 => return t.low as u32,  // TBM_GETRANGEMIN
            0x402 => return t.high as u32, // TBM_GETRANGEMAX
            0x405 => t.pos = t.clamp(lp as i32), // TBM_SETPOS
            0x406 => (t.low, t.high) = (low(lp), high(lp)), // TBM_SETRANGE
            0x407 => t.low = lp as i32,    // TBM_SETRANGEMIN
            0x408 => t.high = lp as i32,   // TBM_SETRANGEMAX
            0x415 => return std::mem::replace(&mut t.page, lp as i32) as u32, // TBM_SETPAGESIZE
            0x416 => return t.page as u32,
            0x417 => return std::mem::replace(&mut t.line, lp as i32) as u32, // TBM_SETLINESIZE
            0x418 => return t.line as u32,
            // tics, selection, TBM_GETNUMTICS
            0x403 | 0x404 | 0x409..=0x40c | 0x410 | 0x414 => return 0,
            _ => return default_proc(cpu, hwnd, msg, wp, lp),
        }
        t.pos = t.clamp(t.pos);
        redraw(hwnd);
        0
    }
}

// ---- tool tips: messages taken, nothing shown ----

stdcall! {
    fn tool_tips(cpu, hwnd, msg, wp, lp) {
        match msg {
            WM_NCHITTEST => HTTRANSPARENT,
            0x400..=0x4ff => (msg == 0x404).into(), // TTM_ADDTOOLA
            _ => default_proc(cpu, hwnd, msg, wp, lp),
        }
    }
}

// ---- toolbar ----

#[derive(Clone, Copy)]
struct Button {
    image: i32,
    id: u32,
    state: u8,
    style: u8,
    data: u32,
    string: i32,
}

struct ToolBar {
    buttons: Vec<Button>,
    /// Bitmaps and the number of the first image in each.
    bitmaps: Vec<(u32, i32)>,
    images: i32,
    button: (i32, i32),
    image: (i32, i32),
    indent: i32,
    owner: u32,
    pressed: Option<usize>,
    tracking: bool,
}

impl Default for ToolBar {
    fn default() -> Self {
        ToolBar {
            buttons: Vec::new(),
            bitmaps: Vec::new(),
            images: 0,
            button: (24, 22),
            image: (16, 15),
            indent: 0,
            owner: 0,
            pressed: None,
            tracking: false,
        }
    }
}

impl ToolBar {
    fn width(&self, b: &Button) -> i32 {
        if b.style & 1 == 0 {
            self.button.0
        } else if b.image > 0 {
            b.image // a separator's width
        } else {
            8
        }
    }

    fn rect(&self, i: usize) -> Rect {
        let before = self.buttons.iter().take(i).filter(|b| b.state & 0x8 == 0); // TBSTATE_HIDDEN
        let x = self.indent + before.map(|b| self.width(b)).sum::<i32>();
        let w = self.buttons.get(i).map_or(0, |b| self.width(b));
        Rect::new(x, 2, x + w, 2 + self.button.1)
    }

    fn index(&self, id: u32) -> Option<usize> {
        self.buttons.iter().position(|b| b.id == id)
    }

    fn at(&self, x: i32, y: i32) -> Option<usize> {
        (0..self.buttons.len()).find(|&i| {
            let (b, r) = (&self.buttons[i], self.rect(i));
            b.state & 0x8 == 0 && b.style & 1 == 0 && x >= r.l && x < r.r && y >= r.t && y < r.b
        })
    }

    /// The bitmap and its column for image number `image`.
    fn picture(&self, image: i32) -> Option<(u32, i32)> {
        let &(bitmap, base) = self.bitmaps.iter().rev().find(|b| image >= b.1)?;
        Some((bitmap, (image - base).wrapping_mul(self.image.0)))
    }

    fn insert(&mut self, at: u32, p: u32) {
        let at = (at as usize).min(self.buttons.len());
        self.buttons.insert(
            at,
            Button {
                image: ld32(p) as i32,
                id: ld32(p + 4),
                state: ld8(p + 8),
                style: ld8(p + 9),
                data: ld32(p + 12),
                string: ld32(p + 16) as i32,
            },
        );
    }

    /// A button was released over itself.
    fn click(&mut self, i: usize) {
        let style = self.buttons[i].style;
        if style & 2 == 0 {
            return; // not TBSTYLE_CHECK
        }
        if style & 4 != 0 {
            if self.buttons[i].state & 1 == 0 {
                // a check group: the others go off
                for b in self.buttons.iter_mut().filter(|b| b.style & 6 == 6) {
                    b.state &= !1;
                }
                self.buttons[i].state |= 1;
            }
        } else {
            self.buttons[i].state ^= 1;
        }
    }
}

fn button_picture(d: &Dc, t: &ToolBar, b: &Button, r: Rect, down: bool) {
    let Some((bitmap, sx)) = t.picture(b.image) else {
        return;
    };
    let Some(o) = gobj(bitmap, OB_BITMAP).filter(|o| o.pixels != 0) else {
        return;
    };
    let source = Surface::of_bitmap(o);
    let shift = i32::from(down);
    let ox = r.l + (t.button.0 - t.image.0) / 2 + shift;
    let oy = r.t + (t.button.1 - t.image.1) / 2 + shift;
    let face = draw::sys_color(15) & 0xff_ffff;
    let enabled = b.state & 0x4 != 0;
    for y in 0..t.image.1.min(o.h as i32) {
        for x in 0..t.image.0.min(o.w as i32 - sx) {
            let mut color = source.color(sx + x, y) & 0xff_ffff;
            if color == face || color == 0xc0c0c0 {
                continue;
            }
            if !enabled {
                // disabled: the picture's dark parts embossed in the shadow color
                let light = ((color & 0xff) + ((color >> 8) & 0xff) + ((color >> 16) & 0xff)) / 3;
                if light > 0xa0 {
                    continue;
                }
                d.plot(ox + x + 1, oy + y + 1, d.pixel(draw::sys_color(20)));
                color = draw::sys_color(16);
            }
            d.plot(ox + x, oy + y, d.pixel(color));
        }
    }
}

unsafe fn toolbar_paint(c: *mut Cpu, hwnd: u32) {
    let Some(p) = Paint::begin(c, hwnd) else {
        return;
    };
    let t: &ToolBar = state(hwnd);
    let d = &*p.1;
    d.fill(window::client_rect(hwnd), draw::sys_color(15));
    for (i, b) in t.buttons.iter().enumerate() {
        if b.state & 0x8 != 0 {
            continue;
        }
        let r = t.rect(i);
        if b.style & 1 != 0 {
            // separator
            let mx = (r.l + r.r) / 2;
            draw::edge(d, Rect::new(mx - 1, r.t, mx + 1, r.b), 0x6, 0x1 | 0x4);
            continue;
        }
        let held = t.pressed == Some(i) && t.tracking;
        let down = b.state & 0x3 != 0 || held;
        if b.state & 0x1 != 0 && !held {
            d.fill(Rect::new(r.l + 1, r.t + 1, r.r - 1, r.b - 1), 0xe8e8e8);
        }
        draw::edge(d, r, if down { 0xa } else { 0x5 }, 0xf);
        button_picture(d, t, b, r, down);
    }
}

/// The state bit of the TB_ENABLEBUTTON ... TB_INDETERMINATE (and TB_IS*) messages.
const STATE_BITS: [u8; 5] = [0x4, 0x1, 0x2, 0x8, 0x10];

stdcall! {
    fn tool_bar(cpu, hwnd, msg, wp, lp) {
        let t: &mut ToolBar = state(hwnd);
        match msg {
            WM_CREATE => {
                t.owner = window::parent_of(hwnd);
                0
            }
            WM_PAINT => {
                toolbar_paint(cpu, hwnd);
                0
            }
            WM_ERASEBKGND => 1,
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                if let Some(i) = t.at(low(lp), high(lp)).filter(|&i| t.buttons[i].state & 0x4 != 0) {
                    t.pressed = Some(i);
                    t.tracking = true;
                    window::set_capture(hwnd);
                    redraw(hwnd);
                }
                0
            }
            WM_LBUTTONUP => {
                if t.tracking {
                    t.tracking = false;
                    window::set_capture(0);
                    let over = t.at(low(lp), high(lp));
                    if let Some(i) = over.filter(|&i| t.pressed == Some(i)) {
                        t.click(i);
                        let id = t.buttons[i].id;
                        let owner = if t.owner != 0 { t.owner } else { window::parent_of(hwnd) };
                        redraw(hwnd);
                        window::send(cpu, owner, WM_COMMAND, id & 0xffff, hwnd);
                        return 0;
                    }
                    t.pressed = None;
                    redraw(hwnd);
                }
                0
            }
            // TB_ENABLEBUTTON, CHECKBUTTON, PRESSBUTTON, HIDEBUTTON, INDETERMINATE
            0x401..=0x405 => {
                let Some(i) = t.index(wp) else {
                    return 0;
                };
                let bit = STATE_BITS[(msg - 0x401) as usize];
                let b = &mut t.buttons[i];
                b.state = if lp & 0xffff != 0 { b.state | bit } else { b.state & !bit };
                redraw(hwnd);
                1
            }
            // TB_IS*
            0x409..=0x40d => {
                let bit = STATE_BITS[(msg - 0x409) as usize];
                t.index(wp).is_some_and(|i| t.buttons[i].state & bit != 0).into()
            }
            // TB_SETSTATE
            0x411 => {
                let Some(i) = t.index(wp) else {
                    return 0;
                };
                if t.buttons[i].state != lp as u8 {
                    t.buttons[i].state = lp as u8;
                    redraw(hwnd);
                }
                1
            }
            0x412 => t.index(wp).map_or(u32::MAX, |i| t.buttons[i].state.into()), // TB_GETSTATE
            // TB_ADDBITMAP(n, TBADDBITMAP: instance, id)
            0x413 => {
                let (instance, id) = (ld32(lp), ld32(lp + 4));
                let bitmap = match instance {
                    0 => id,
                    u32::MAX => 0, // the standard images: none here
                    _ => draw::load_bitmap(instance, id),
                };
                let t: &mut ToolBar = state(hwnd);
                let base = t.images;
                if t.bitmaps.len() < 16 {
                    t.bitmaps.push((bitmap, base));
                }
                t.images = t.images.wrapping_add(wp as i32);
                base as u32
            }
            // TB_REPLACEBITMAP(TBREPLACEBITMAP: old inst, old id, new inst, new id, n)
            0x42e => {
                let (old, new) = (ld32(lp + 4), ld32(lp + 12));
                for b in t.bitmaps.iter_mut().filter(|b| b.0 == old) {
                    b.0 = new;
                }
                redraw(hwnd);
                1
            }
            // TB_ADDBUTTONSA(n, buttons)
            0x414 => {
                for k in 0..wp.min(1024) {
                    t.insert(u32::MAX, lp + 20 * k);
                }
                redraw(hwnd);
                1
            }
            0x415 => {
                t.insert(wp, lp); // TB_INSERTBUTTONA
                redraw(hwnd);
                1
            }
            // TB_DELETEBUTTON
            0x416 => {
                if (wp as usize) < t.buttons.len() {
                    t.buttons.remove(wp as usize);
                    redraw(hwnd);
                    1
                } else {
                    0
                }
            }
            // TB_GETBUTTON(index, button)
            0x417 => match t.buttons.get(wp as usize) {
                Some(b) => {
                    st32(lp, b.image as u32);
                    st32(lp + 4, b.id);
                    st8(lp + 8, b.state);
                    st8(lp + 9, b.style);
                    st16(lp + 10, 0);
                    st32(lp + 12, b.data);
                    st32(lp + 16, b.string as u32);
                    1
                }
                None => 0,
            },
            0x418 => t.buttons.len() as u32,                           // TB_BUTTONCOUNT
            0x419 => t.index(wp).map_or(u32::MAX, |i| i as u32),       // TB_COMMANDTOINDEX
            // TB_GETITEMRECT(index, rect), TB_GETRECT(id, rect)
            0x41d | 0x433 => {
                let i = if msg == 0x433 { t.index(wp) } else { Some(wp as usize) };
                match i.filter(|&i| i < t.buttons.len()) {
                    Some(i) => {
                        put_rect(lp, t.rect(i));
                        1
                    }
                    None => 0,
                }
            }
            0x41f => {
                t.button = (low(lp), high(lp)); // TB_SETBUTTONSIZE
                redraw(hwnd);
                1
            }
            0x420 => {
                t.image = (low(lp), high(lp)); // TB_SETBITMAPSIZE
                1
            }
            0x43a => mkpoint(t.button.0, t.button.1), // TB_GETBUTTONSIZE
            0x425 => std::mem::replace(&mut t.owner, wp), // TB_SETPARENT
            0x428 => 1,                                // TB_GETROWS
            0x42a => {
                if let Some(b) = t.buttons.get_mut(wp as usize) {
                    b.id = lp; // TB_SETCMDID
                }
                1
            }
            // TB_CHANGEBITMAP(id, image)
            0x42b => match t.index(wp) {
                Some(i) => {
                    t.buttons[i].image = lp as i32;
                    redraw(hwnd);
                    1
                }
                None => 0,
            },
            0x42c => t.index(wp).map_or(0, |i| t.buttons[i].image as u32), // TB_GETBITMAP
            0x42f => {
                t.indent = wp as i32; // TB_SETINDENT
                1
            }
            0x42d => u32::MAX, // TB_GETBUTTONTEXTA
            0x438 => {
                if let Some(w) = get(hwnd) {
                    w.style = lp; // TB_SETSTYLE
                }
                0
            }
            0x439 => window::style(hwnd), // TB_GETSTYLE
            0x41a..=0x41c | 0x41e | 0x421 | 0x423 | 0x424 | 0x427 | 0x430 | 0x431 | 0x43b..=0x43d => 0,
            WM_DESTROY => {
                t.buttons = Vec::new();
                0
            }
            _ => default_proc(cpu, hwnd, msg, wp, lp),
        }
    }
}

stdcall! {
    // Image lists: kept as the bitmap they were made from.
    fn image_list_create(cpu, _cx, _cy, _flags, _initial, _grow) { 0x00ab_1000 }
    fn image_list_destroy(cpu, _list) { 1 }
    fn init_common_controls(cpu) { 0 }
    fn init_common_controls_ex(cpu, _classes) { 1 }
    // TRACKMOUSEEVENT: accepted (no WM_MOUSELEAVE is sent).
    fn track_mouse_event(cpu, _event) { 1 }
    // DLLVERSIONINFO: size, major, minor, build, platform: 4.71, as Internet Explorer 4's.
    fn dll_get_version(cpu, p) {
        for (i, v) in [4, 71, 3110, 1].into_iter().enumerate() {
            st32(p + 4 + 4 * i as u32, v);
        }
        0
    }
}

pub fn register_all() {
    register(
        "COMCTL32.dll",
        &[
            ("DllGetVersion", dll_get_version),
            ("#17", init_common_controls),
            ("InitCommonControls", init_common_controls),
            ("InitCommonControlsEx", init_common_controls_ex),
            ("_TrackMouseEvent", track_mouse_event),
            ("ImageList_Create", image_list_create),
            ("ImageList_Destroy", image_list_destroy),
        ],
    );
    let arrow = resources::arrow_cursor();
    let classes: [(&str, GuestFn); 5] = [
        ("msctls_statusbar32", status_bar),
        ("msctls_progress32", progress_bar),
        ("msctls_trackbar32", track_bar),
        ("tooltips_class32", tool_tips),
        ("ToolbarWindow32", tool_bar),
    ];
    for (name, proc) in classes {
        resources::builtin_class(name, CLASS_STYLE, proc, 8, 0, arrow);
    }
}
