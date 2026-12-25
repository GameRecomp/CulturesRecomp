// SPDX-License-Identifier: MIT
//! Dialogs. Dialog templates (DLGTEMPLATE and DLGTEMPLATEEX) become a window of the dialog
//! class (#32770) with its controls, sized in dialog units (the base units of MS Sans Serif 8:
//! 6 by 13 pixels). The dialog class's window procedure is `DefDlgProc`, which calls the
//! program's dialog procedure (`DWL_DLGPROC`) first. `IsDialogMessage` gives dialogs their
//! keyboard: Tab, Enter, Escape and the arrows in groups. Message boxes are dialogs made here
//! (on our desktop; a game's are answered without being shown).

use super::controls::*;
use super::resources;
use super::window::{self, get};
use super::{draw, input, paint, *};
use crate::api::*;
use crate::gdi32::types::{Rect, OB_FONT};
use crate::gdi32::{self, gobj};
use rc_runtime::{imports, process};

const DM_GETDEFID: u32 = 0x400;
const DM_SETDEFID: u32 = 0x401;
const DS_SETFONT: u32 = 0x40;
const DS_MODALFRAME: u32 = 0x80;
const DS_CENTER: u32 = 0x800;
const DWL_MSGRESULT: i32 = 0;
const DWL_DLGPROC: i32 = 4;
/// The high word of `DM_GETDEFID`'s answer.
const DC_HASDEFID: u32 = 0x534b;

/// A dialog's state on our side.
struct Dialog {
    default_id: u32,
    focus: u32,
    result: u32,
    message_box: bool,
    ended: bool,
}

/// The dialog state of a window, made on first use.
fn dialog(hwnd: u32) -> Option<&'static mut Dialog> {
    let w = get(hwnd)?;
    if !w.data.as_ref().is_some_and(|d| d.is::<Dialog>()) {
        w.data = Some(Box::new(Dialog {
            default_id: 1, // IDOK
            focus: 0,
            result: 0,
            message_box: false,
            ended: false,
        }));
    }
    w.data.as_mut()?.downcast_mut()
}

// ---- DefDlgProc ----

fn children(hwnd: u32) -> Vec<u32> {
    let mut list = Vec::new();
    let mut k = window::first_child(hwnd);
    while k != 0 && list.len() < 256 {
        list.push(k);
        k = window::next_sibling(k);
    }
    list
}

fn usable(hwnd: u32, needed: u32) -> bool {
    let s = window::style(hwnd);
    s & needed == needed && s & WS_VISIBLE != 0 && s & WS_DISABLED == 0
}

fn first_tab(dialog_window: u32) -> u32 {
    children(dialog_window)
        .into_iter()
        .find(|&k| usable(k, WS_TABSTOP))
        .unwrap_or(0)
}

pub fn item_by_id(dialog_window: u32, id: u32) -> u32 {
    children(dialog_window)
        .into_iter()
        .find(|&k| window::id_of(k) == id)
        .unwrap_or(0)
}

unsafe fn set_focus_control(c: *mut Cpu, control: u32) {
    if control == 0 {
        return;
    }
    window::set_focus(c, control);
    if window::send(c, control, WM_GETDLGCODE, 0, 0) & DLGC_HASSETSEL != 0 {
        window::send(c, control, 0xb1, 0, u32::MAX); // EM_SETSEL
    }
}

unsafe fn end_box(hwnd: u32, result: u32) -> bool {
    match dialog(hwnd).filter(|d| d.message_box) {
        Some(d) => {
            (d.result, d.ended) = (result, true);
            true
        }
        None => false,
    }
}

unsafe fn def_dialog_proc(c: *mut Cpu, hwnd: u32, msg: u32, wp: u32, lp: u32) -> u32 {
    dialog(hwnd);
    let proc = window::long(hwnd, DWL_DLGPROC);
    if proc != 0 {
        let r = imports::call_guest(c, proc, &[hwnd, msg, wp, lp]);
        if !window::exists(hwnd) {
            return r;
        }
        // These give the dialog procedure's answer itself: the colors, QUERYDRAGICON,
        // COMPAREITEM, VKEYTOITEM, CHARTOITEM and WM_INITDIALOG.
        let direct = msg == WM_INITDIALOG
            || (WM_CTLCOLORMSGBOX..=WM_CTLCOLORSTATIC).contains(&msg)
            || [0x37, 0x39, 0x2e, 0x2f].contains(&msg);
        if direct {
            if r != 0 || msg == WM_INITDIALOG {
                return r;
            }
        } else if r != 0 {
            return window::long(hwnd, DWL_MSGRESULT);
        }
    }
    match msg {
        WM_INITDIALOG => 1,
        WM_ERASEBKGND => {
            if let Some(d) = gdi32::dc(wp) {
                d.fill(window::client_rect(hwnd), draw::sys_color(15));
            }
            1
        }
        WM_CLOSE => {
            if !end_box(hwnd, 2) {
                input::post(hwnd, WM_COMMAND, 2, item_by_id(hwnd, 2)); // IDCANCEL
            }
            0
        }
        WM_COMMAND => {
            if (1..=7).contains(&(wp & 0xffff)) {
                end_box(hwnd, wp & 0xffff);
            }
            0
        }
        DM_GETDEFID => dialog(hwnd).map_or(0, |d| (DC_HASDEFID << 16) | (d.default_id & 0xffff)),
        DM_SETDEFID => {
            if let Some(d) = dialog(hwnd) {
                d.default_id = wp;
            }
            1
        }
        WM_NEXTDLGCTL => {
            let control = if lp & 0xffff != 0 {
                wp
            } else {
                next_tab(hwnd, window::focus(), wp != 0)
            };
            set_focus_control(c, control);
            0
        }
        WM_ACTIVATE => {
            if let Some(d) = dialog(hwnd) {
                if wp & 0xffff == 0 {
                    d.focus = window::focus();
                } else if d.focus != 0 && window::exists(d.focus) {
                    let f = d.focus;
                    window::set_focus(c, f);
                } else {
                    set_focus_control(c, first_tab(hwnd));
                }
            }
            0
        }
        WM_SETFOCUS => {
            let f = dialog(hwnd)
                .map(|d| d.focus)
                .filter(|&f| f != 0 && window::exists(f))
                .unwrap_or_else(|| first_tab(hwnd));
            set_focus_control(c, f);
            0
        }
        WM_GETDLGCODE => 0,
        _ => paint::def_window_proc(c, hwnd, msg, wp, lp),
    }
}

// ---- templates ----

struct Reader(u32);

impl Reader {
    fn u16(&mut self) -> u16 {
        self.0 += 2;
        ld16(self.0 - 2)
    }
    fn u32(&mut self) -> u32 {
        self.0 += 4;
        ld32(self.0 - 4)
    }
    fn i16(&mut self) -> i32 {
        i32::from(self.u16() as i16)
    }
    /// A UTF-16 string as code page 1252 text.
    fn string(&mut self, cap: usize) -> Vec<u8> {
        let mut out = Vec::new();
        loop {
            let ch = self.u16();
            if ch == 0 {
                return out;
            }
            if out.len() + 1 < cap {
                out.push(u8::try_from(ch).unwrap_or(b'?'));
            }
        }
    }
    /// A name or ordinal: an ordinal gives "#n" and its number.
    fn name(&mut self, cap: usize) -> (Vec<u8>, u32) {
        match ld16(self.0) {
            0 => {
                self.0 += 2;
                (Vec::new(), 0)
            }
            0xffff => {
                self.0 += 2;
                let n = u32::from(self.u16());
                (format!("#{n}").into_bytes(), n)
            }
            _ => (self.string(cap), 0),
        }
    }
    fn align4(&mut self) {
        self.0 = (self.0 + 3) & !3;
    }
}

fn dlu_x(v: i32) -> i32 {
    v.wrapping_mul(6) / 4
}

fn dlu_y(v: i32) -> i32 {
    v.wrapping_mul(13) / 8
}

/// The window size around a client area for a style (as `AdjustWindowRectEx`).
fn adjust(mut w: i32, mut h: i32, style: u32, exstyle: u32) -> (i32, i32) {
    let border = if style & WS_THICKFRAME != 0 {
        4
    } else if style & WS_DLGFRAME != 0 || exstyle & 1 != 0 {
        3
    } else {
        i32::from(style & WS_BORDER != 0)
    };
    w += 2 * border;
    h += 2 * border
        + if style & WS_CAPTION == WS_CAPTION {
            19
        } else {
            0
        };
    if exstyle & WS_EX_CLIENTEDGE != 0 {
        (w, h) = (w + 4, h + 4);
    }
    (w, h)
}

fn dialog_font(face: &[u8], points: i32, weight: u32, italic: bool) -> u32 {
    let h = gdi32::new_object(OB_FONT);
    if let Some(f) = gobj(h, OB_FONT) {
        let face: &[u8] = if face.is_empty() {
            b"MS Sans Serif"
        } else {
            face
        };
        let n = face.len().min(63);
        f.face[..n].copy_from_slice(&face[..n]);
        f.height = -(points * 96 + 36) / 72;
        f.weight = if weight != 0 { weight } else { 400 };
        f.italic = italic.into();
    }
    h
}

fn class_of(ordinal: u32, name: &[u8]) -> Vec<u8> {
    match ordinal {
        0x80 => b"Button".to_vec(),
        0x81 => b"Edit".to_vec(),
        0x82 => b"Static".to_vec(),
        0x83 => b"ListBox".to_vec(),
        0x84 => b"ScrollBar".to_vec(),
        0x85 => b"ComboBox".to_vec(),
        _ => name.to_vec(),
    }
}

/// Make a dialog from its template (the window and its controls), and send `WM_INITDIALOG`.
unsafe fn create_dialog(
    c: *mut Cpu,
    instance: u32,
    template: u32,
    owner: u32,
    proc: u32,
    param: u32,
) -> u32 {
    let mut r = Reader(template);
    let extended = ld16(template) == 1 && ld16(template + 2) == 0xffff;
    let (style, mut exstyle) = if extended {
        r.0 += 8; // version, signature, help id
        let exstyle = r.u32();
        (r.u32(), exstyle)
    } else {
        (r.u32(), r.u32())
    };
    let count = r.u16();
    let (x, y, cx, cy) = (r.i16(), r.i16(), r.i16(), r.i16());
    r.name(64); // the menu
    let (class, _) = r.name(64);
    let title = r.string(256);
    let font = if style & DS_SETFONT != 0 {
        let points = i32::from(r.u16());
        let (mut weight, mut italic) = (400, false);
        if extended {
            weight = u32::from(r.u16());
            italic = ld8(r.0) != 0;
            r.0 += 2;
        }
        dialog_font(&r.string(64), points, weight, italic)
    } else {
        draw::gui_font()
    };
    if style & DS_MODALFRAME != 0 {
        exstyle |= WS_EX_DLGMODALFRAME;
    }
    let (w, h) = adjust(dlu_x(cx), dlu_y(cy), style, exstyle);
    let (mut px, mut py) = (dlu_x(x), dlu_y(y));
    if style & WS_CHILD == 0 && owner != 0 && window::exists(owner) {
        let (ox, oy) = window::client_origin(owner);
        (px, py) = (px + ox, py + oy);
    }
    if style & DS_CENTER != 0 && style & WS_CHILD == 0 {
        let (dw, dh) = paint::desktop_size();
        (px, py) = ((dw - w) / 2, (dh - h) / 2);
    }
    let class: &[u8] = if class.is_empty() { b"#32770" } else { &class };
    let rect = (px, py, w, h);
    let hwnd = window::create(
        c,
        exstyle,
        class,
        &title,
        style & !WS_VISIBLE,
        rect,
        owner,
        0,
        instance,
    );
    if hwnd == 0 {
        return 0;
    }
    window::set_long(hwnd, DWL_DLGPROC, proc);
    dialog(hwnd);
    window::send(c, hwnd, WM_SETFONT, font, 0);
    for _ in 0..count {
        if !window::exists(hwnd) {
            break;
        }
        r.align4();
        let (istyle, iexstyle) = if extended {
            r.0 += 4; // help id
            let e = r.u32();
            (r.u32(), e)
        } else {
            (r.u32(), r.u32())
        };
        let (ix, iy, icx, icy) = (r.i16(), r.i16(), r.i16(), r.i16());
        let id = if extended { r.u32() } else { r.u16().into() };
        let (iclass, iclass_ordinal) = r.name(64);
        let (mut text, text_ordinal) = r.name(512);
        let extra = u32::from(r.u16());
        r.0 += extra;
        if text_ordinal != 0 {
            text.clear(); // an icon or bitmap resource by number
        }
        let k = class_of(iclass_ordinal, &iclass);
        let rect = (dlu_x(ix), dlu_y(iy), dlu_x(icx), dlu_y(icy));
        // WS_EX_NOPARENTNOTIFY 4
        let control = window::create(
            c,
            iexstyle | 4,
            &k,
            &text,
            istyle | WS_CHILD,
            rect,
            hwnd,
            id,
            instance,
        );
        if control != 0 {
            window::send(c, control, WM_SETFONT, font, 0);
            if k == b"Button" && istyle & 0xf == 1 {
                if let Some(d) = dialog(hwnd) {
                    d.default_id = id;
                }
            }
        }
    }
    if !window::exists(hwnd) {
        return 0;
    }
    let first = first_tab(hwnd);
    let focus = def_dialog_proc(c, hwnd, WM_INITDIALOG, first, param);
    if !window::exists(hwnd) {
        return 0;
    }
    if focus != 0 && first != 0 {
        set_focus_control(c, first);
    }
    if style & WS_VISIBLE != 0 {
        window::show(c, hwnd, 5);
    }
    hwnd
}

unsafe fn from_resource(
    c: *mut Cpu,
    instance: u32,
    name: u32,
    owner: u32,
    proc: u32,
    param: u32,
) -> u32 {
    match resources::resource(instance, 5, name) {
        Some((template, _)) => create_dialog(c, instance, template, owner, proc, param),
        None => 0,
    }
}

/// Show a dialog modally (`owner` disabled meanwhile) until it ends; destroys it and returns
/// its result, or `gone` if it was destroyed.
unsafe fn run(c: *mut Cpu, hwnd: u32, owner: u32, focus: Option<u32>, gone: u32) -> u32 {
    let Some(serial) = get(hwnd).map(|w| w.serial) else {
        return gone;
    };
    let top = window::top_level(owner);
    if owner != 0 && window::exists(owner) {
        window::enable(c, top, false);
    }
    window::show(c, hwnd, 5);
    if let Some(f) = focus {
        set_focus_control(c, if f != 0 { f } else { first_tab(hwnd) });
    }
    let done = move || !window::alive(hwnd, serial) || dialog(hwnd).is_none_or(|d| d.ended);
    input::modal_loop(c, hwnd, done);
    let result = dialog(hwnd)
        .filter(|_| window::alive(hwnd, serial))
        .map_or(gone, |d| d.result);
    if owner != 0 && window::exists(owner) {
        let top = window::top_level(owner);
        window::enable(c, top, true);
        window::activate(c, top);
    }
    if window::alive(hwnd, serial) {
        window::destroy(c, hwnd);
    }
    result
}

unsafe fn modal(c: *mut Cpu, hwnd: u32, owner: u32) -> u32 {
    if hwnd == 0 {
        u32::MAX
    } else {
        run(c, hwnd, owner, None, 0)
    }
}

// ---- dialogs made in code (message boxes, comdlg32) ----

/// A modal-frame #32770 window of client size cw x ch, centred, with the dialog procedure
/// `proc` (a guest or import address, or 0) and the default font.
pub unsafe fn make(c: *mut Cpu, owner: u32, title: &[u8], cw: i32, ch: i32, proc: u32) -> u32 {
    let style = WS_POPUP | WS_CAPTION | WS_SYSMENU | DS_MODALFRAME;
    let (w, h) = adjust(cw, ch, style, WS_EX_DLGMODALFRAME);
    let (dw, dh) = paint::desktop_size();
    let rect = ((dw - w) / 2, (dh - h) / 2, w, h);
    let hwnd = window::create(
        c,
        WS_EX_DLGMODALFRAME,
        b"#32770",
        title,
        style,
        rect,
        owner,
        0,
        0,
    );
    if hwnd == 0 {
        return 0;
    }
    window::set_long(hwnd, DWL_DLGPROC, proc);
    dialog(hwnd);
    window::send(c, hwnd, WM_SETFONT, draw::gui_font(), 0);
    hwnd
}

/// A visible control in it (a `BS_DEFPUSHBUTTON` becomes the default button).
#[allow(clippy::too_many_arguments)] // CreateWindowExA's
pub unsafe fn add_item(
    c: *mut Cpu,
    hwnd: u32,
    class: &[u8],
    text: &[u8],
    style: u32,
    rect: (i32, i32, i32, i32),
    id: u32,
) -> u32 {
    let k = window::create(
        c,
        0,
        class,
        text,
        style | WS_CHILD | WS_VISIBLE,
        rect,
        hwnd,
        id,
        0,
    );
    if k != 0 {
        window::send(c, k, WM_SETFONT, draw::gui_font(), 0);
        if class == b"Button" && style & 0xf == 1 {
            if let Some(d) = dialog(hwnd) {
                d.default_id = id;
            }
        }
    }
    k
}

/// Show a dialog made in code, `focus` or the first tab stop focused.
pub unsafe fn run_made(c: *mut Cpu, hwnd: u32, owner: u32, focus: u32) -> u32 {
    if hwnd == 0 {
        0
    } else {
        run(c, hwnd, owner, Some(focus), 2)
    }
}

pub unsafe fn end(c: *mut Cpu, hwnd: u32, result: u32) -> bool {
    let Some(d) = dialog(hwnd) else {
        return false;
    };
    (d.result, d.ended) = (result, true);
    window::show(c, hwnd, 0);
    true
}

// ---- message boxes ----

pub unsafe fn message_box(c: *mut Cpu, owner: u32, text: &[u8], caption: &[u8], kind: u32) -> u32 {
    let set = (kind & 0xf) as usize;
    if !paint::desktop_active() {
        eprintln!(
            "MessageBoxA: [{}] {}",
            String::from_utf8_lossy(caption),
            String::from_utf8_lossy(text)
        );
        // MB_OK, MB_OKCANCEL: OK; MB_YESNO(CANCEL): yes; retry/ignore boxes: retry.
        return [1, 1, 4, 6, 6, 4].get(set).copied().unwrap_or(1);
    }
    let sets: [&[(u32, &[u8])]; 6] = [
        &[(1, b"OK")],
        &[(1, b"OK"), (2, b"Cancel")],
        &[(3, b"&Abort"), (4, b"&Retry"), (5, b"&Ignore")],
        &[(6, b"&Yes"), (7, b"&No"), (2, b"Cancel")],
        &[(6, b"&Yes"), (7, b"&No")],
        &[(4, b"&Retry"), (2, b"Cancel")],
    ];
    let buttons = sets.get(set).copied().unwrap_or(sets[0]);
    // the text's size
    let hdc = paint::window_dc(0, true);
    let mut tr = Rect::new(0, 0, 420, 0);
    if let Some(d) = gdi32::dc(hdc) {
        d.font = draw::gui_font();
        draw::text(d, text, &mut tr, 0x410); // CALCRECT WORDBREAK
    }
    paint::release_dc(hdc);
    let (bw, bh, gap, n) = (75, 23, 6, buttons.len() as i32);
    let cw = (tr.r + 30).max(n * (bw + gap) + 20);
    let ch = tr.b + 20 + bh + 22;
    let hwnd = make(c, owner, caption, cw, ch, 0);
    if hwnd == 0 {
        return 1;
    }
    if let Some(d) = dialog(hwnd) {
        d.message_box = true;
    }
    add_item(
        c,
        hwnd,
        b"Static",
        text,
        0x80,
        (15, 12, tr.r + 4, tr.b),
        0xffff,
    ); // SS_NOPREFIX
    let mut x = (cw - n * (bw + gap) + gap) / 2;
    let mut first = 0;
    for (i, &(id, label)) in buttons.iter().enumerate() {
        let style = WS_TABSTOP | if i == 0 { 1 | WS_GROUP } else { 0 };
        let b = add_item(c, hwnd, b"Button", label, style, (x, tr.b + 24, bw, bh), id);
        if first == 0 {
            first = b;
        }
        x += bw + gap;
    }
    if let Some(d) = dialog(hwnd) {
        d.default_id = buttons[0].0;
    }
    run_made(c, hwnd, owner, first).max(1)
}

// ---- keyboard ----

/// The next (or previous) control with `WS_TABSTOP`, wrapping around.
pub fn next_tab(dialog_window: u32, from: u32, back: bool) -> u32 {
    let list = children(dialog_window);
    let n = list.len() as i32;
    let at = list.iter().position(|&k| k == from).map(|i| i as i32);
    let start = at.unwrap_or(if back { n } else { -1 });
    let step = if back { -1 } else { 1 };
    (1..=n)
        .map(|i| list[(start + i * step).rem_euclid(n) as usize])
        .find(|&k| usable(k, WS_TABSTOP))
        .unwrap_or(from)
}

/// The next control in the group (arrows): up to the next `WS_GROUP`.
fn next_in_group(dialog_window: u32, from: u32, back: bool) -> u32 {
    let list = children(dialog_window);
    let Some(at) = list.iter().position(|&k| k == from) else {
        return from;
    };
    let group = |i: usize| window::style(list[i]) & WS_GROUP != 0;
    let start = (1..=at).rev().find(|&i| group(i)).unwrap_or(0);
    let end = (at + 1..list.len())
        .find(|&i| group(i))
        .unwrap_or(list.len());
    let len = (end - start) as i32;
    let step = if back { -1 } else { 1 };
    (1..len)
        .map(|i| list[start + ((at - start) as i32 + i * step).rem_euclid(len) as usize])
        .find(|&k| usable(k, 0))
        .unwrap_or(from)
}

unsafe fn press_button(c: *mut Cpu, dialog_window: u32, id: u32) {
    let b = item_by_id(dialog_window, id);
    if b != 0 && !window::enabled(b) {
        return;
    }
    window::send(c, dialog_window, WM_COMMAND, id & 0xffff, b);
}

/// Whether a message's window belongs to the dialog's.
fn for_dialog(dialog_window: u32, hwnd: u32) -> bool {
    window::exists(dialog_window) && window::top_level(hwnd) == window::top_level(dialog_window)
}

pub unsafe fn is_dialog_message(c: *mut Cpu, dialog_window: u32, m: u32) -> bool {
    let (hwnd, msg, wp) = (ld32(m), ld32(m + 4), ld32(m + 8));
    if !for_dialog(dialog_window, hwnd) {
        return false;
    }
    let code = if window::exists(hwnd) {
        window::send(c, hwnd, WM_GETDLGCODE, wp, m)
    } else {
        0
    };
    if msg == WM_KEYDOWN && code & DLGC_WANTALLKEYS == 0 {
        match wp {
            // Tab
            0x09 if code & DLGC_WANTTAB == 0 => {
                let back = input::key_state(0x10) & 0x80 != 0;
                set_focus_control(c, next_tab(dialog_window, window::focus(), back));
                return true;
            }
            // Enter: the focused push button, or the default one
            0x0d => {
                let f = window::focus();
                let focus_code = if f != 0 {
                    window::send(c, f, WM_GETDLGCODE, 0, 0)
                } else {
                    0
                };
                if focus_code & (DLGC_DEFPUSHBUTTON | DLGC_UNDEFPUSHBUTTON) != 0 {
                    press_button(c, dialog_window, window::id_of(f));
                } else {
                    let default = window::send(c, dialog_window, DM_GETDEFID, 0, 0);
                    let id = if default >> 16 == DC_HASDEFID {
                        default & 0xffff
                    } else {
                        1
                    };
                    press_button(c, dialog_window, id);
                }
                return true;
            }
            // Escape
            0x1b => {
                press_button(c, dialog_window, 2);
                return true;
            }
            0x25..=0x28 if code & DLGC_WANTARROWS == 0 => {
                let next = next_in_group(dialog_window, window::focus(), wp == 0x25 || wp == 0x26);
                set_focus_control(c, next);
                if window::send(c, next, WM_GETDLGCODE, 0, 0) & DLGC_RADIOBUTTON != 0 {
                    window::send(c, next, 0xf5, 0, 0); // BM_CLICK
                }
                return true;
            }
            _ => {}
        }
    }
    let typed = msg == WM_CHAR && [0x09, 0x0d, 0x1b].contains(&wp);
    if typed && code & (DLGC_WANTALLKEYS | DLGC_WANTCHARS) == 0 {
        return true;
    }
    if window::exists(hwnd) {
        input::translate(m); // as TranslateMessage: the key's WM_CHAR comes next
        window::send(c, hwnd, msg, wp, ld32(m + 12));
    }
    true
}

/// Send a message to the control `id` of a dialog, if there is one.
unsafe fn to_item(
    c: *mut Cpu,
    dialog_window: u32,
    id: u32,
    msg: u32,
    wp: u32,
    lp: u32,
) -> Option<u32> {
    let k = item_by_id(dialog_window, id);
    (k != 0).then(|| window::send(c, k, msg, wp, lp))
}

stdcall! {
    fn def_dlg_proc(cpu, hwnd, msg, wp, lp) { def_dialog_proc(cpu, hwnd, msg, wp, lp) }
    fn create_dialog_param(cpu, instance, name, owner, proc, param) {
        from_resource(cpu, instance, name, owner, proc, param)
    }
    fn create_dialog_indirect_param(cpu, instance, template, owner, proc, param) {
        create_dialog(cpu, instance, template, owner, proc, param)
    }
    fn dialog_box_param(cpu, instance, name, owner, proc, param) {
        let hwnd = from_resource(cpu, instance, name, owner, proc, param);
        modal(cpu, hwnd, owner)
    }
    fn dialog_box_indirect_param(cpu, instance, template, owner, proc, param) {
        let hwnd = create_dialog(cpu, instance, template, owner, proc, param);
        modal(cpu, hwnd, owner)
    }
    // A modal loop of ours ends; the window is hidden.
    fn end_dialog(cpu, hwnd, result) { end(cpu, hwnd, result).into() }
    // Keys translated here too (TranslateMessage's WM_CHAR).
    fn is_dialog_message_a(cpu, dialog_window, m) {
        if !for_dialog(dialog_window, ld32(m)) {
            return 0;
        }
        if ld32(m + 4) == WM_KEYDOWN {
            input::translate(m);
        }
        is_dialog_message(cpu, dialog_window, m).into()
    }
    fn get_dlg_item(cpu, dialog_window, id) { item_by_id(dialog_window, id) }
    fn set_dlg_item_text(cpu, dialog_window, id, text) {
        to_item(cpu, dialog_window, id, WM_SETTEXT, 0, text).is_some().into()
    }
    fn get_dlg_item_text(cpu, dialog_window, id, buffer, n) {
        to_item(cpu, dialog_window, id, WM_GETTEXT, n, buffer).unwrap_or_else(|| {
            if n != 0 {
                st8(buffer, 0);
            }
            0
        })
    }
    fn get_dlg_item_int(cpu, dialog_window, id, ok_out, _signed) {
        let buffer = vm::heap_alloc(0, 64, true);
        let found = to_item(cpu, dialog_window, id, WM_GETTEXT, 64, buffer).is_some();
        let text = cstr(buffer).unwrap_or_default().trim_ascii_start();
        let signed = usize::from(matches!(text.first(), Some(b'+' | b'-')));
        let digits = text[signed..].iter().take_while(|c| c.is_ascii_digit()).count();
        let value = std::str::from_utf8(&text[..signed + digits]).ok().and_then(|s| s.parse::<i64>().ok());
        vm::heap_free(buffer);
        let value = value.filter(|_| found);
        if ok_out != 0 {
            st32(ok_out, value.is_some().into());
        }
        value.unwrap_or(0) as u32
    }
    fn set_dlg_item_int(cpu, dialog_window, id, value, signed) {
        let s = if signed != 0 { (value as i32).to_string() } else { value.to_string() };
        if item_by_id(dialog_window, id) == 0 {
            return 0;
        }
        let g = process::alloc_str(s.as_bytes());
        to_item(cpu, dialog_window, id, WM_SETTEXT, 0, g);
        1
    }
    fn send_dlg_item_message(cpu, dialog_window, id, msg, wp, lp) {
        to_item(cpu, dialog_window, id, msg, wp, lp).unwrap_or(0)
    }
    fn check_dlg_button(cpu, dialog_window, id, check) {
        to_item(cpu, dialog_window, id, 0xf1, check, 0).is_some().into()
    }
    fn is_dlg_button_checked(cpu, dialog_window, id) {
        to_item(cpu, dialog_window, id, 0xf0, 0, 0).unwrap_or(0)
    }
    fn check_radio_button(cpu, dialog_window, first, last, check) {
        for id in first..=last.min(first.saturating_add(0x1000)) {
            to_item(cpu, dialog_window, id, 0xf1, u32::from(id == check), 0);
        }
        1
    }
    fn get_next_dlg_tab_item(cpu, dialog_window, from, back) { next_tab(dialog_window, from, back != 0) }
    fn get_next_dlg_group_item(cpu, dialog_window, from, back) { next_in_group(dialog_window, from, back != 0) }
    fn map_dialog_rect(cpu, _dialog, r) {
        let a = get_rect(r);
        put_rect(r, Rect::new(dlu_x(a.l), dlu_y(a.t), dlu_x(a.r), dlu_y(a.b)));
        1
    }
    fn get_dialog_base_units(cpu) { mkpoint(6, 13) }
    fn message_box_a(cpu, owner, text, caption, kind) {
        message_box(cpu, owner, cstr(text).unwrap_or_default(), cstr(caption).unwrap_or(b"Error"), kind)
    }
    // MSGBOXPARAMSA: size, owner, instance, text, caption, style, ...
    fn message_box_indirect(cpu, p) {
        let string = |a| if a >= 0x10000 { cstr(a).unwrap_or_default() } else { &b""[..] };
        message_box(cpu, ld32(p + 4), string(ld32(p + 12)), string(ld32(p + 16)), ld32(p + 20))
    }
}

pub fn register_all() {
    register(
        "USER32.dll",
        &[
            ("DefDlgProcA", def_dlg_proc),
            ("CreateDialogParamA", create_dialog_param),
            ("CreateDialogIndirectParamA", create_dialog_indirect_param),
            ("DialogBoxParamA", dialog_box_param),
            ("DialogBoxIndirectParamA", dialog_box_indirect_param),
            ("EndDialog", end_dialog),
            ("IsDialogMessageA", is_dialog_message_a),
            ("IsDialogMessage", is_dialog_message_a),
            ("GetDlgItem", get_dlg_item),
            ("SetDlgItemTextA", set_dlg_item_text),
            ("GetDlgItemTextA", get_dlg_item_text),
            ("GetDlgItemInt", get_dlg_item_int),
            ("SetDlgItemInt", set_dlg_item_int),
            ("SendDlgItemMessageA", send_dlg_item_message),
            ("CheckDlgButton", check_dlg_button),
            ("IsDlgButtonChecked", is_dlg_button_checked),
            ("CheckRadioButton", check_radio_button),
            ("GetNextDlgTabItem", get_next_dlg_tab_item),
            ("GetNextDlgGroupItem", get_next_dlg_group_item),
            ("MapDialogRect", map_dialog_rect),
            ("GetDialogBaseUnits", get_dialog_base_units),
            ("MessageBoxA", message_box_a),
            ("MessageBoxIndirectA", message_box_indirect),
        ],
    );
    // CS_DBLCLKS | CS_SAVEBITS, COLOR_BTNFACE + 1
    resources::builtin_class(
        "#32770",
        0x808,
        def_dlg_proc,
        30,
        16,
        resources::arrow_cursor(),
    );
}
