// SPDX-License-Identifier: MIT
//! The standard controls (BUTTON, STATIC, EDIT, LISTBOX, COMBOBOX, SCROLLBAR) as window
//! procedures of our own, and scroll bars (the ones in a window's frame and the control). Each
//! control keeps its state on its window; it tells its parent what happens with `WM_COMMAND`,
//! asks it for colors (`WM_CTLCOLOR*`) and lets it draw owner-drawn items (`WM_DRAWITEM`).

mod button;
mod edit;
mod list;
mod scroll;

pub use scroll::{draw_scroll, track_scroll, Scroll};

use super::window::{self, get};
use super::{draw, paint, resources, *};
use crate::api::*;
use crate::gdi32::types::{Dc, Rect};
use crate::gdi32::{self, text};

pub const DLGC_WANTARROWS: u32 = 0x1;
pub const DLGC_WANTTAB: u32 = 0x2;
pub const DLGC_WANTALLKEYS: u32 = 0x4;
pub const DLGC_HASSETSEL: u32 = 0x8;
pub const DLGC_DEFPUSHBUTTON: u32 = 0x10;
pub const DLGC_UNDEFPUSHBUTTON: u32 = 0x20;
pub const DLGC_RADIOBUTTON: u32 = 0x40;
pub const DLGC_WANTCHARS: u32 = 0x80;
pub const DLGC_STATIC: u32 = 0x100;
pub const DLGC_BUTTON: u32 = 0x2000;

/// What a control keeps on its window, made on first use. A window that is gone gets a spare.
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

fn style(hwnd: u32) -> u32 {
    window::style(hwnd)
}

unsafe fn notify(c: *mut Cpu, hwnd: u32, code: u32) {
    let parent = window::parent_of(hwnd);
    if parent != 0 {
        let wp = (window::id_of(hwnd) & 0xffff) | (code << 16);
        window::send(c, parent, WM_COMMAND, wp, hwnd);
    }
}

unsafe fn default_proc(c: *mut Cpu, hwnd: u32, msg: u32, wp: u32, lp: u32) -> u32 {
    paint::def_window_proc(c, hwnd, msg, wp, lp)
}

/// The font set for the control, or the default one.
unsafe fn control_font(c: *mut Cpu, hwnd: u32) -> u32 {
    match default_proc(c, hwnd, WM_GETFONT, 0, 0) {
        0 => draw::gui_font(),
        f => f,
    }
}

fn metrics(d: &Dc) -> text::Metrics {
    text::metrics(text::font_of(d))
}

/// A DC to paint a control with: its font, colors from the parent (`WM_CTLCOLOR*`).
struct Paint {
    hdc: u32,
    d: &'static mut Dc,
    background: u32,
    has_background: bool,
}

impl Paint {
    unsafe fn begin(c: *mut Cpu, hwnd: u32, ctlcolor: u32) -> Option<Paint> {
        paint::validate(hwnd);
        let hdc = paint::window_dc(hwnd, false);
        let d = gdi32::dc(hdc)?;
        d.font = control_font(c, hwnd);
        d.bk_mode = 2;
        let parent = window::parent_of(hwnd);
        let mut brush = 0;
        if parent != 0 {
            brush = window::send(c, parent, ctlcolor, hdc, hwnd);
        }
        if brush == 0 {
            brush = default_proc(c, hwnd, ctlcolor, hdc, hwnd);
        }
        let background = draw::brush_color(brush);
        Some(Paint {
            hdc,
            d,
            background: background.unwrap_or_else(|| draw::sys_color(15)),
            has_background: background.is_some(),
        })
    }
}

impl Drop for Paint {
    fn drop(&mut self) {
        paint::release_dc(self.hdc);
    }
}

/// `WM_DRAWITEM` to the parent of an owner-drawn control.
#[allow(clippy::too_many_arguments)] // DRAWITEMSTRUCT's fields
unsafe fn draw_owner(
    c: *mut Cpu,
    hwnd: u32,
    hdc: u32,
    kind: u32,
    item: u32,
    action: u32,
    state: u32,
    r: Rect,
    data: u32,
) {
    let dis = vm::heap_alloc(0, 48, true);
    let id = window::id_of(hwnd);
    let fields = [
        kind, id, item, action, state, hwnd, hdc, r.l as u32, r.t as u32, r.r as u32, r.b as u32,
        data,
    ];
    for (i, v) in fields.into_iter().enumerate() {
        st32(dis + 4 * i as u32, v);
    }
    window::send(c, window::parent_of(hwnd), WM_DRAWITEM, id, dis);
    vm::heap_free(dis);
}

fn low(v: u32) -> i32 {
    i32::from(v as u16 as i16)
}

fn high(v: u32) -> i32 {
    i32::from((v >> 16) as u16 as i16)
}

pub fn register_all() {
    scroll::register_calls();
    let arrow = resources::arrow_cursor();
    let builtin = |name, style, proc, background, cursor| {
        resources::builtin_class(name, style, proc, 8, background, cursor)
    };
    builtin("Button", 0x0b, button::button_proc, 16, arrow); // DBLCLKS VREDRAW HREDRAW
    builtin("Static", 0, button::static_proc, 0, arrow);
    builtin("Edit", 8, edit::edit_proc, 0, 0);
    builtin("ListBox", 8, list::listbox_proc, 0, arrow);
    builtin("ComboBox", 8, list::combobox_proc, 0, arrow);
    builtin("ComboLBox", 8, list::listbox_proc, 0, arrow);
    builtin("ScrollBar", 8, scroll::scrollbar_proc, 0, arrow);
}
