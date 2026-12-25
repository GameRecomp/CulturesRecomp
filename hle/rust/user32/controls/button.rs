// SPDX-License-Identifier: MIT
//! BUTTON (push buttons, check boxes, radio buttons, group boxes) and STATIC.

use super::scroll::set_style;
use super::*;
use crate::gdi32::gobj;
use crate::gdi32::types::{Rect, OB_BITMAP};

#[derive(Default)]
struct Button {
    /// BST_CHECKED 1, BST_INDETERMINATE 2.
    check: u32,
    /// BST_PUSHED 4.
    state: u32,
    tracking: bool,
}

fn button_type(hwnd: u32) -> u32 {
    style(hwnd) & 0xf
}

fn outline(d: &Dc, r: Rect, color: u32) {
    d.fill(Rect::new(r.l, r.t, r.r, r.t + 1), color);
    d.fill(Rect::new(r.l, r.b - 1, r.r, r.b), color);
    d.fill(Rect::new(r.l, r.t, r.l + 1, r.b), color);
    d.fill(Rect::new(r.r - 1, r.t, r.r, r.b), color);
}

fn inset(r: Rect, n: i32) -> Rect {
    Rect::new(r.l + n, r.t + n, r.r - n, r.b - n)
}

/// The mark of a checked box.
fn check_mark(d: &Dc, b: Rect, color: u32) {
    for k in 0..3 {
        d.fill(
            Rect::new(b.l + 3 + k, b.t + 5 + k, b.l + 4 + k, b.t + 8 + k),
            color,
        );
    }
    for k in 0..4 {
        d.fill(
            Rect::new(b.l + 6 + k, b.t + 6 - k, b.l + 7 + k, b.t + 9 - k),
            color,
        );
    }
}

unsafe fn button_paint(c: *mut Cpu, hwnd: u32) {
    let b: &Button = state(hwnd);
    let (check, pushed) = (b.check, b.state & 4 != 0);
    let (t, style) = (button_type(hwnd), style(hwnd));
    let push = t <= 1;
    let ctlcolor = if push {
        WM_CTLCOLORBTN
    } else {
        WM_CTLCOLORSTATIC
    };
    let Some(p) = Paint::begin(c, hwnd, ctlcolor) else {
        return;
    };
    let r = window::client_rect(hwnd);
    let enabled = window::enabled(hwnd);
    let focus = window::focus() == hwnd;
    if t == 0xb {
        // BS_OWNERDRAW: ODT_BUTTON, ODA_DRAWENTIRE
        let state = u32::from(pushed) | if enabled { 0 } else { 4 } | if focus { 0x10 } else { 0 };
        draw_owner(c, hwnd, p.hdc, 4, 0, 1, state, r, 0);
        return;
    }
    let text = window::text_of(hwnd);
    let d = &mut *p.d;
    d.bk_mode = 1;
    d.text_color = draw::sys_color(if enabled { 18 } else { 17 });
    if push {
        d.fill(r, draw::sys_color(15));
        let mut e = r;
        if t == 1 {
            outline(d, r, 0); // the default button
            e = inset(r, 1);
        }
        if pushed {
            draw::edge(d, e, 0, 0xf | 0x4000);
        } else {
            draw::edge(d, e, 0x5, 0xf);
        }
        let mut tr = if pushed { e.offset(1, 1) } else { e };
        // BS_MULTILINE: word wrap at the top; else centred
        draw::text(
            d,
            &text,
            &mut tr,
            if style & 0x2000 != 0 { 0x11 } else { 0x25 },
        );
        if focus {
            draw::focus_rect(d, inset(e, 3));
        }
    } else if t == 7 {
        // a group box
        let height = metrics(d).height;
        draw::edge(d, Rect::new(r.l, r.t + height / 2, r.r, r.b), 0x6, 0xf); // EDGE_ETCHED
        let mut tr = Rect::new(r.l + 8, r.t, r.r - 8, r.t + height);
        let mut measured = tr;
        draw::text(d, &text, &mut measured, 0x420);
        if !text.is_empty() {
            d.fill(
                Rect::new(tr.l - 2, tr.t, measured.r + 2, tr.b),
                p.background,
            );
        }
        draw::text(d, &text, &mut tr, 0x20);
    } else {
        // check box or radio button: the box, then the text
        if p.has_background {
            d.fill(r, p.background);
        }
        let left_text = style & 0x20 != 0; // BS_LEFTTEXT
        let cy = (r.t + r.b) / 2;
        let x = if left_text { r.r - 13 } else { r.l };
        let mark_box = Rect::new(x, cy - 6, x + 13, cy + 7);
        d.fill(
            mark_box,
            draw::sys_color(if enabled && !pushed { 5 } else { 15 }),
        );
        draw::edge(d, mark_box, 0xa, 0xf);
        let mark = draw::sys_color(if enabled { 8 } else { 17 });
        if check & 1 != 0 {
            if t == 4 || t == 9 {
                d.fill(inset(mark_box, 4), mark);
            } else {
                check_mark(d, mark_box, mark);
            }
        } else if check & 2 != 0 {
            d.fill(inset(mark_box, 3), draw::sys_color(16));
        }
        let mut tr = if left_text {
            Rect::new(r.l, r.t, r.r - 17, r.b)
        } else {
            Rect::new(r.l + 17, r.t, r.r, r.b)
        };
        let measured_in = tr;
        draw::text(
            d,
            &text,
            &mut tr,
            if style & 0x2000 != 0 { 0x10 } else { 0x24 },
        );
        if focus && !text.is_empty() {
            let mut measured = measured_in;
            draw::text(d, &text, &mut measured, 0x420);
            let h = measured.b - measured.t;
            let y = (measured_in.t + measured_in.b - h) / 2;
            draw::focus_rect(
                d,
                Rect::new(measured_in.l - 1, y - 1, measured.r + 1, y + h + 1),
            );
        }
    }
}

unsafe fn button_click(c: *mut Cpu, hwnd: u32) {
    let t = button_type(hwnd);
    let b: &mut Button = state(hwnd);
    if t == 3 {
        b.check = u32::from(b.check & 1 == 0); // BS_AUTOCHECKBOX
    } else if t == 6 {
        b.check = (b.check + 1) % 3; // BS_AUTO3STATE
    } else if t == 9 {
        // BS_AUTORADIOBUTTON: the others of its group go off
        b.check = 1;
        let mut k = window::first_child(window::parent_of(hwnd));
        while k != 0 {
            if k != hwnd && window::class_name_of(k) == b"Button" && button_type(k) == 9 {
                let other: &mut Button = state(k);
                if other.check != 0 {
                    other.check = 0;
                    paint::invalidate(k, None, true);
                }
            }
            k = window::next_sibling(k);
        }
    }
    paint::invalidate(hwnd, None, true);
    notify(c, hwnd, 0); // BN_CLICKED
}

stdcall! {
    pub(super) fn button_proc(cpu, hwnd, msg, wp, lp) {
        let b: &mut Button = state(hwnd);
        let t = button_type(hwnd);
        let redraw = || paint::invalidate(hwnd, None, true);
        match msg {
            WM_PAINT => {
                button_paint(cpu, hwnd);
                0
            }
            WM_ERASEBKGND => 1,
            WM_GETDLGCODE => match t {
                0 => DLGC_BUTTON | DLGC_UNDEFPUSHBUTTON,
                1 => DLGC_BUTTON | DLGC_DEFPUSHBUTTON,
                4 | 9 => DLGC_BUTTON | DLGC_RADIOBUTTON,
                7 => DLGC_STATIC,
                _ => DLGC_BUTTON,
            },
            WM_NCHITTEST if t == 7 => HTTRANSPARENT,
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                if t != 7 {
                    window::set_focus(cpu, hwnd);
                    window::set_capture(hwnd);
                    let b: &mut Button = state(hwnd);
                    b.tracking = true;
                    b.state |= 4;
                    redraw();
                }
                0
            }
            WM_MOUSEMOVE => {
                if b.tracking {
                    let r = window::client_rect(hwnd);
                    let (x, y) = (low(lp), high(lp));
                    let inside = x >= r.l && x < r.r && y >= r.t && y < r.b;
                    let new = if inside { b.state | 4 } else { b.state & !4 };
                    if new != b.state {
                        b.state = new;
                        redraw();
                    }
                }
                0
            }
            WM_LBUTTONUP => {
                if b.tracking {
                    b.tracking = false;
                    window::set_capture(0);
                    let inside = b.state & 4 != 0;
                    b.state &= !4;
                    redraw();
                    if inside {
                        button_click(cpu, hwnd);
                    }
                }
                0
            }
            WM_KEYDOWN => {
                if wp == 0x20 {
                    button_click(cpu, hwnd);
                }
                0
            }
            WM_SETFOCUS | WM_KILLFOCUS => {
                redraw();
                if msg == WM_SETFOCUS && style(hwnd) & 0x4000 != 0 {
                    notify(cpu, hwnd, 6); // BS_NOTIFY: BN_SETFOCUS
                }
                0
            }
            WM_ENABLE | WM_SETTEXT => {
                let r = default_proc(cpu, hwnd, msg, wp, lp);
                redraw();
                r
            }
            0xf0 => b.check, // BM_GETCHECK
            0xf1 => {
                b.check = wp; // BM_SETCHECK
                redraw();
                0
            }
            0xf2 => b.check | b.state | if window::focus() == hwnd { 8 } else { 0 }, // BM_GETSTATE
            0xf3 => {
                // BM_SETSTATE
                b.state = if wp != 0 { b.state | 4 } else { b.state & !4 };
                redraw();
                0
            }
            0xf4 => {
                // BM_SETSTYLE
                set_style(hwnd, (style(hwnd) & !0xffff) | (wp & 0xffff));
                if lp != 0 {
                    redraw();
                }
                0
            }
            0xf5 => {
                button_click(cpu, hwnd); // BM_CLICK
                0
            }
            0xf6 | 0xf7 => 0, // BM_GETIMAGE, BM_SETIMAGE
            _ => default_proc(cpu, hwnd, msg, wp, lp),
        }
    }
}

#[derive(Default)]
struct Static {
    image: u32,
}

/// SS_ICON, SS_BITMAP: the bitmap at the top left.
fn draw_image(d: &Dc, image: u32, r: Rect) {
    let Some(bitmap) = gobj(image, OB_BITMAP).filter(|b| b.pixels != 0) else {
        return;
    };
    let mut source = crate::gdi32::draw::Surface::of_bitmap(bitmap);
    source.has_palette = false;
    for y in 0..(bitmap.h as i32).min(r.b) {
        for x in 0..(bitmap.w as i32).min(r.r) {
            d.plot(x, y, d.pixel(source.color(x, y)));
        }
    }
}

unsafe fn static_paint(c: *mut Cpu, hwnd: u32) {
    let style = style(hwnd);
    let t = style & 0x1f;
    let Some(p) = Paint::begin(c, hwnd, WM_CTLCOLORSTATIC) else {
        return;
    };
    let mut r = window::client_rect(hwnd);
    let color = |i| draw::sys_color(i);
    match t {
        4 => p.d.fill(r, color(21)), // SS_BLACKRECT
        5 => p.d.fill(r, color(16)),
        6 => p.d.fill(r, color(20)),
        7..=9 => outline(p.d, r, color([21, 16, 20][t as usize - 7])),
        0x10 => draw::edge(p.d, Rect::new(r.l, r.t, r.r, r.t + 2), 0x6, 0xf), // ETCHEDHORZ
        0x11 => draw::edge(p.d, Rect::new(r.l, r.t, r.l + 2, r.b), 0x6, 0xf),
        0x12 => draw::edge(p.d, r, 0x6, 0xf),
        0xd => draw_owner(c, hwnd, p.hdc, 3, 0, 1, 0, r, 0), // ODT_STATIC
        3 | 0xe => {
            if p.has_background {
                p.d.fill(r, p.background);
            }
            draw_image(p.d, state::<Static>(hwnd).image, r);
        }
        _ => {
            if p.has_background {
                p.d.fill(r, p.background);
            }
            let d = &mut *p.d;
            d.bk_mode = 1;
            if !window::enabled(hwnd) {
                d.text_color = color(17);
            }
            let align = match t {
                1 => 0x1,
                2 => 0x2,
                _ => 0,
            };
            let format = align
                | if t == 0xb || t == 0xc { 0x20 } else { 0x10 }
                | if style & 0x80 != 0 { 0x800 } else { 0 }
                | if style & 0x200 != 0 { 0x24 } else { 0 }
                | if style & 0xc000 != 0 { 0x8000 } else { 0 };
            draw::text(d, &window::text_of(hwnd), &mut r, format);
        }
    }
    if style & 0x1000 != 0 {
        draw::edge(p.d, r, 0x2, 0xf); // SS_SUNKEN
    }
}

stdcall! {
    pub(super) fn static_proc(cpu, hwnd, msg, wp, lp) {
        match msg {
            // SS_NOTIFY: HTCLIENT, else HTTRANSPARENT
            WM_NCHITTEST => if style(hwnd) & 0x100 != 0 { HTCLIENT } else { HTTRANSPARENT },
            WM_ERASEBKGND => 1,
            WM_PAINT => {
                static_paint(cpu, hwnd);
                0
            }
            WM_SETTEXT | WM_ENABLE => {
                let r = default_proc(cpu, hwnd, msg, wp, lp);
                paint::invalidate(hwnd, None, true);
                r
            }
            // STM_SETICON, STM_SETIMAGE
            0x170 | 0x172 => {
                let s: &mut Static = state(hwnd);
                let old = std::mem::replace(&mut s.image, if msg == 0x170 { wp } else { lp });
                paint::invalidate(hwnd, None, true);
                old
            }
            0x171 | 0x173 => state::<Static>(hwnd).image,
            _ => default_proc(cpu, hwnd, msg, wp, lp),
        }
    }
}
