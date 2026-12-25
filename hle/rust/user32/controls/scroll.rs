// SPDX-License-Identifier: MIT
//! Scroll bars: in a window's frame, and the SCROLLBAR control (SBS_VERT 1).

use super::*;
use crate::gdi32::types::Rect;
use crate::user32::input;

#[derive(Default, Clone, Copy)]
pub struct Scroll {
    pub min: i32,
    pub max: i32,
    pub page: i32,
    pub pos: i32,
    pub track: i32,
    pub disabled: bool,
}

impl Scroll {
    fn range(&self) -> i32 {
        self.max.wrapping_sub(self.min).wrapping_add(1)
    }

    /// Whether there is anything to scroll.
    fn scrolls(&self) -> bool {
        self.range() > if self.page != 0 { self.page } else { 1 }
    }

    /// The thumb within the track: position and length in pixels.
    fn thumb(&self, track: i32) -> (i32, i32) {
        let range = self.range();
        if range <= 0 || (self.page != 0 && self.page >= range) {
            return (0, 0);
        }
        let len = if self.page != 0 {
            (i64::from(track) * i64::from(self.page) / i64::from(range)) as i32
        } else {
            16
        };
        let len = len.max(8).min(track);
        let span = range - if self.page != 0 { self.page } else { 1 };
        let at = if span > 0 {
            (i64::from(track - len) * i64::from(self.pos - self.min) / i64::from(span)) as i32
        } else {
            0
        };
        (at.max(0), len)
    }
}

/// An arrow button: 0 up, 1 down, 2 left, 3 right.
fn arrow(d: &Dc, r: Rect, direction: u32, enabled: bool) {
    d.fill(r, draw::sys_color(15));
    draw::edge(d, r, 0x5, 0xf);
    let color = draw::sys_color(if enabled { 18 } else { 17 });
    let (cx, cy) = ((r.l + r.r) / 2, (r.t + r.b) / 2);
    for k in 0..4 {
        d.fill(
            match direction {
                0 => Rect::new(cx - k, cy - 2 + k, cx + k + 1, cy - 1 + k),
                1 => Rect::new(cx - 3 + k, cy - 1 + k, cx + 4 - k, cy + k),
                2 => Rect::new(cx - 2 + k, cy - k, cx - 1 + k, cy + k + 1),
                _ => Rect::new(cx - 1 + k, cy - 3 + k, cx + k, cy + 4 - k),
            },
            color,
        );
    }
}

/// The bar's length and the size of its arrow buttons.
fn sizes(r: Rect, vertical: bool) -> (i32, i32) {
    let (len, across) = if vertical {
        (r.b - r.t, r.r - r.l)
    } else {
        (r.r - r.l, r.b - r.t)
    };
    (len, across.min(len / 2))
}

pub fn draw_scroll(d: &Dc, r: Rect, vertical: bool, s: &Scroll, enabled: bool) {
    let (_, a) = sizes(r, vertical);
    let (first, last, track) = if vertical {
        (
            Rect::new(r.l, r.t, r.r, r.t + a),
            Rect::new(r.l, r.b - a, r.r, r.b),
            Rect::new(r.l, r.t + a, r.r, r.b - a),
        )
    } else {
        (
            Rect::new(r.l, r.t, r.l + a, r.b),
            Rect::new(r.r - a, r.t, r.r, r.b),
            Rect::new(r.l + a, r.t, r.r - a, r.b),
        )
    };
    let on = enabled && !s.disabled && s.scrolls();
    d.fill(track, 0xe0e0e0);
    arrow(d, first, if vertical { 0 } else { 2 }, on);
    arrow(d, last, if vertical { 1 } else { 3 }, on);
    if !on {
        return;
    }
    let (at, len) = s.thumb(if vertical {
        track.b - track.t
    } else {
        track.r - track.l
    });
    if len != 0 {
        let thumb = if vertical {
            Rect::new(track.l, track.t + at, track.r, track.t + at + len)
        } else {
            Rect::new(track.l + at, track.t, track.l + at + len, track.b)
        };
        d.fill(thumb, draw::sys_color(15));
        draw::edge(d, thumb, 0x5, 0xf);
    }
}

/// Track a click on a scroll bar (`r`: its rectangle in screen coordinates): the scroll messages
/// go to `to` (`WM_HSCROLL`/`WM_VSCROLL` with `ctl` as lParam).
#[allow(clippy::too_many_arguments)]
pub unsafe fn track_scroll(
    c: *mut Cpu,
    to: u32,
    ctl: u32,
    r: Rect,
    vertical: bool,
    scroll: &dyn Fn() -> Option<&'static mut Scroll>,
    x: i32,
    y: i32,
) {
    let Some(s) = scroll().map(|s| *s).filter(|s| !s.disabled && s.scrolls()) else {
        return;
    };
    let send = |code: u32, pos: i32| {
        let message = if vertical { WM_VSCROLL } else { WM_HSCROLL };
        window::send(c, to, message, code | ((pos as u32 & 0xffff) << 16), ctl);
    };
    let (len, a) = sizes(r, vertical);
    let along = if vertical { y - r.t } else { x - r.l };
    let track = len - 2 * a;
    let (at, thumb) = s.thumb(track);
    if along < a {
        send(0, 0); // SB_LINEUP
    } else if along >= len - a {
        send(1, 0); // SB_LINEDOWN
    } else if along < a + at {
        send(2, 0); // SB_PAGEUP
    } else if along >= a + at + thumb {
        send(3, 0); // SB_PAGEDOWN
    } else {
        // the thumb: SB_THUMBTRACK while it moves, SB_THUMBPOSITION where it is let go
        let grab = along - a - at;
        let mut pos = s.pos;
        let (mut mx, mut my) = (x, y);
        let span = s.range() - if s.page != 0 { s.page } else { 1 };
        while input::track(c, &mut mx, &mut my) {
            let p = (if vertical { my - r.t } else { mx - r.l }) - a - grab;
            pos = s.min;
            if track - thumb > 0 {
                pos += (i64::from(p) * i64::from(span) / i64::from(track - thumb)) as i32;
            }
            pos = pos.min(s.min + span).max(s.min);
            if let Some(s) = scroll() {
                s.track = pos;
            }
            send(5, pos);
        }
        send(4, pos);
    }
    send(8, 0); // SB_ENDSCROLL
}

/// The scroll bar `bar` of a window (SB_CTL 2: a SCROLLBAR control's own).
pub fn bar_of(hwnd: u32, bar: u32) -> Option<&'static mut Scroll> {
    let i = if bar == 2 { 0 } else { bar as usize };
    get(hwnd).and_then(|w| w.sb.get_mut(i))
}

/// After a change: a window's own bar appears or goes as the range needs; it is redrawn.
unsafe fn bar_changed(c: *mut Cpu, hwnd: u32, bar: u32, keep: bool) {
    if bar == 2 {
        paint::invalidate(hwnd, None, false);
        return;
    }
    let Some(s) = bar_of(hwnd, bar).map(|s| *s) else {
        return;
    };
    let flag = if bar != 0 { WS_VSCROLL } else { WS_HSCROLL };
    let style = style(hwnd);
    let need = keep || s.scrolls();
    if need != (style & flag != 0) {
        set_style(hwnd, if need { style | flag } else { style & !flag });
        window::frame_changed(c, hwnd);
    } else {
        redraw_frame(hwnd);
    }
}

pub fn set_style(hwnd: u32, style: u32) {
    if let Some(w) = get(hwnd) {
        w.style = style;
    }
}

pub fn redraw_frame(hwnd: u32) {
    if let Some(w) = get(hwnd) {
        w.nc_dirty = true;
    }
}

/// The fields a SCROLLINFO's mask names: from the structure.
fn read_info(s: &mut Scroll, p: u32) {
    let mask = ld32(p + 4);
    if mask & 1 != 0 {
        (s.min, s.max) = (ld32(p + 8) as i32, ld32(p + 12) as i32);
    }
    if mask & 2 != 0 {
        s.page = ld32(p + 16) as i32;
    }
    if mask & 4 != 0 {
        s.pos = ld32(p + 20) as i32;
    }
}

fn write_info(s: &Scroll, p: u32, mask: u32) {
    if mask & 1 != 0 {
        st32(p + 8, s.min as u32);
        st32(p + 12, s.max as u32);
    }
    if mask & 2 != 0 {
        st32(p + 16, s.page as u32);
    }
    if mask & 4 != 0 {
        st32(p + 20, s.pos as u32);
    }
    if mask & 0x10 != 0 {
        st32(p + 24, s.track as u32);
    }
}

stdcall! {
    fn set_scroll_info(cpu, hwnd, bar, p, _redraw) {
        let Some(s) = bar_of(hwnd, bar) else {
            return 0;
        };
        read_info(s, p);
        let top = s.max.wrapping_sub(if s.page != 0 { s.page - 1 } else { 0 });
        s.pos = s.pos.min(top).max(s.min);
        let pos = s.pos;
        bar_changed(cpu, hwnd, bar, ld32(p + 4) & 8 != 0);
        pos as u32
    }
    fn get_scroll_info(cpu, hwnd, bar, p) {
        let Some(s) = bar_of(hwnd, bar) else {
            return 0;
        };
        write_info(s, p, ld32(p + 4));
        1
    }
    fn set_scroll_pos(cpu, hwnd, bar, pos, _redraw) {
        let Some(s) = bar_of(hwnd, bar) else {
            return 0;
        };
        let old = std::mem::replace(&mut s.pos, pos as i32);
        if bar == 2 {
            paint::invalidate(hwnd, None, false);
        } else {
            redraw_frame(hwnd); // the position only: the bar stays as it is
        }
        old as u32
    }
    fn get_scroll_pos(cpu, hwnd, bar) { bar_of(hwnd, bar).map_or(0, |s| s.pos as u32) }
    fn set_scroll_range(cpu, hwnd, bar, min, max, _redraw) {
        let Some(s) = bar_of(hwnd, bar) else {
            return 0;
        };
        (s.min, s.max, s.page) = (min as i32, max as i32, 0);
        bar_changed(cpu, hwnd, bar, false);
        1
    }
    fn get_scroll_range(cpu, hwnd, bar, min, max) {
        let s = bar_of(hwnd, bar);
        st32(min, s.as_ref().map_or(0, |s| s.min as u32));
        st32(max, s.as_ref().map_or(0, |s| s.max as u32));
        s.is_some().into()
    }
    // SB_BOTH 3
    fn show_scroll_bar(cpu, hwnd, bar, show) {
        let flags = match bar {
            3 => WS_HSCROLL | WS_VSCROLL,
            1 => WS_VSCROLL,
            0 => WS_HSCROLL,
            _ => 0,
        };
        if flags != 0 {
            let old = style(hwnd);
            let new = if show != 0 { old | flags } else { old & !flags };
            if new != old {
                set_style(hwnd, new);
                window::frame_changed(cpu, hwnd);
            }
        } else if bar == 2 {
            window::show(cpu, hwnd, if show != 0 { 5 } else { 0 });
        }
        1
    }
    fn enable_scroll_bar(cpu, hwnd, bar, arrows) {
        for b in 0..2 {
            if bar == 3 || bar == b || (bar == 2 && b == 0) {
                if let Some(s) = bar_of(hwnd, b) {
                    s.disabled = arrows == 3; // ESB_DISABLE_BOTH
                }
            }
        }
        bar_changed(cpu, hwnd, if bar == 2 { 2 } else { 0 }, true);
        1
    }
}

stdcall! {
    pub(super) fn scrollbar_proc(cpu, hwnd, msg, wp, lp) {
        let vertical = style(hwnd) & 1 != 0;
        let Some(s) = bar_of(hwnd, 2) else {
            return default_proc(cpu, hwnd, msg, wp, lp);
        };
        match msg {
            WM_PAINT => {
                let bar = *s;
                if let Some(p) = Paint::begin(cpu, hwnd, WM_CTLCOLORSCROLLBAR) {
                    draw_scroll(p.d, window::client_rect(hwnd), vertical, &bar, window::enabled(hwnd));
                }
                0
            }
            WM_LBUTTONDOWN => {
                let (ox, oy) = window::client_origin(hwnd);
                let r = window::client_rect(hwnd).offset(ox, oy);
                let parent = window::parent_of(hwnd);
                let scroll = move || bar_of(hwnd, 2);
                track_scroll(cpu, parent, hwnd, r, vertical, &scroll, low(lp) + ox, high(lp) + oy);
                0
            }
            0xe0 => {
                // SBM_SETPOS
                let old = std::mem::replace(&mut s.pos, wp as i32);
                if lp != 0 {
                    paint::invalidate(hwnd, None, false);
                }
                old as u32
            }
            0xe1 => s.pos as u32,
            0xe2 | 0xe6 => {
                (s.min, s.max) = (wp as i32, lp as i32);
                paint::invalidate(hwnd, None, false);
                1
            }
            0xe3 => {
                st32(wp, s.min as u32);
                st32(lp, s.max as u32);
                1
            }
            0xe9 => {
                // SBM_SETSCROLLINFO
                read_info(s, lp);
                let pos = s.pos;
                paint::invalidate(hwnd, None, false);
                pos as u32
            }
            0xea => {
                write_info(s, lp, 0x17);
                1
            }
            WM_ERASEBKGND => 1,
            _ => default_proc(cpu, hwnd, msg, wp, lp),
        }
    }
}

pub fn register_calls() {
    register(
        "USER32.dll",
        &[
            ("SetScrollInfo", set_scroll_info),
            ("GetScrollInfo", get_scroll_info),
            ("SetScrollPos", set_scroll_pos),
            ("GetScrollPos", get_scroll_pos),
            ("SetScrollRange", set_scroll_range),
            ("GetScrollRange", get_scroll_range),
            ("ShowScrollBar", show_scroll_bar),
            ("EnableScrollBar", enable_scroll_bar),
        ],
    );
}
