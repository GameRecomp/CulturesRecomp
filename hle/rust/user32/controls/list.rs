// SPDX-License-Identifier: MIT
//! LISTBOX and the list of a COMBOBOX.

use super::scroll::{redraw_frame, set_style};
use super::*;
use crate::gdi32::types::Rect;
use crate::host::{EV_KEY, EV_MOUSE_BUTTON, EV_MOUSE_MOVE, EV_QUIT, EV_WHEEL};
use crate::user32::input;
use rc_runtime::thread;

#[derive(Clone, Default)]
struct Item {
    text: Vec<u8>,
    data: u32,
    selected: bool,
}

#[derive(Clone)]
struct List {
    items: Vec<Item>,
    current: i32,
    top: i32,
    anchor: i32,
    item_height: i32,
}

impl Default for List {
    fn default() -> Self {
        List {
            items: Vec::new(),
            current: -1,
            top: 0,
            anchor: 0,
            item_height: 16,
        }
    }
}

impl List {
    fn n(&self) -> i32 {
        self.items.len() as i32
    }

    fn item(&mut self, i: u32) -> Option<&mut Item> {
        self.items.get_mut(usize::try_from(i as i32).ok()?)
    }

    fn insert(&mut self, at: i32, text: &[u8], data: u32, sorted: bool) -> i32 {
        let at = if sorted {
            self.items
                .iter()
                .position(|i| i.text.to_ascii_lowercase() > text.to_ascii_lowercase())
                .unwrap_or(self.items.len())
        } else {
            usize::try_from(at)
                .ok()
                .filter(|&a| a <= self.items.len())
                .unwrap_or(self.items.len())
        };
        let item = Item {
            text: text.to_vec(),
            data,
            selected: false,
        };
        self.items.insert(at, item);
        if self.current >= at as i32 {
            self.current += 1;
        }
        at as i32
    }

    fn delete(&mut self, i: i32) {
        self.items.remove(i as usize);
        if self.current == i {
            self.current = -1;
        } else if self.current > i {
            self.current -= 1;
        }
    }

    /// The first item after `after` (wrapping) equal to `s`, or starting with it.
    fn find(&self, after: i32, s: &[u8], exact: bool) -> i32 {
        let n = self.n();
        (0..n)
            .map(|k| (after.wrapping_add(1).wrapping_add(k)).rem_euclid(n))
            .find(|&i| {
                let text = &self.items[i as usize].text;
                let part = if exact {
                    &text[..]
                } else {
                    &text[..s.len().min(text.len())]
                };
                part.eq_ignore_ascii_case(s)
            })
            .unwrap_or(-1)
    }
}

/// The messages a list box and a combo box share (`LB_*` and `CB_*` as `m`).
fn list_message(l: &mut List, m: u32, wp: u32, lp: u32, sorted: bool, has_strings: bool) -> u32 {
    let string = |a| cstr(a).unwrap_or_default();
    // lp is a string only for some messages.
    let added = || {
        if has_strings {
            (string(lp), 0)
        } else {
            (&b""[..], lp)
        }
    };
    const ERR: u32 = u32::MAX;
    match m {
        0 => {
            let (text, data) = added();
            l.insert(-1, text, data, sorted) as u32
        } // ADDSTRING
        1 => {
            let (text, data) = added();
            l.insert(wp as i32, text, data, false) as u32
        } // INSERTSTRING
        2 => {
            // DELETESTRING
            if l.item(wp).is_none() {
                return ERR;
            }
            l.delete(wp as i32);
            l.n() as u32
        }
        3 => {
            // RESETCONTENT
            *l = List {
                item_height: l.item_height,
                ..List::default()
            };
            0
        }
        4 => l.n() as u32,     // GETCOUNT
        5 => l.current as u32, // GETCURSEL
        6 => {
            // SETCURSEL
            l.current = if (wp as i32) < l.n() { wp as i32 } else { -1 };
            l.items.iter_mut().for_each(|i| i.selected = false);
            l.current as u32
        }
        7 => match l.item(wp) {
            // GETTEXT
            None => ERR,
            Some(i) if !has_strings => {
                st32(lp, i.data);
                4
            }
            Some(i) => put_str(lp, 0x7fff_ffff, &i.text),
        },
        8 => l.item(wp).map_or(ERR, |i| i.text.len() as u32), // GETTEXTLEN
        9 => l.item(wp).map_or(ERR, |i| i.data),              // GETITEMDATA
        10 => match l.item(wp) {
            // SETITEMDATA
            Some(i) => {
                i.data = lp;
                1
            }
            None => ERR,
        },
        11 => l.find(wp as i32, string(lp), false) as u32, // FINDSTRING
        12 => l.find(wp as i32, string(lp), true) as u32,  // FINDSTRINGEXACT
        13 => {
            // SELECTSTRING
            let i = l.find(wp as i32, string(lp), false);
            if i >= 0 {
                l.current = i;
            }
            i as u32
        }
        14 => {
            l.item_height = (lp & 0xffff) as i32; // SETITEMHEIGHT
            0
        }
        _ => l.item_height as u32, // GETITEMHEIGHT
    }
}

fn visible(hwnd: u32, l: &List) -> i32 {
    let h = window::client_rect(hwnd).b;
    if l.item_height > 0 {
        (h / l.item_height).max(1)
    } else {
        1
    }
}

fn update_scrollbar(hwnd: u32, l: &List) {
    let rows = visible(hwnd, l);
    if style(hwnd) & WS_VSCROLL == 0 && l.n() <= rows {
        return;
    }
    if let Some(s) = super::scroll::bar_of(hwnd, 1) {
        (s.min, s.max, s.page, s.pos) = (0, (l.n() - 1).max(0), rows, l.top);
    }
}

/// The items from the top; `owner` draws them itself.
#[allow(clippy::too_many_arguments)]
unsafe fn draw_list(
    c: *mut Cpu,
    hwnd: u32,
    l: &List,
    d: &mut Dc,
    hdc: u32,
    r: Rect,
    background: u32,
    focus: bool,
    owner: bool,
) {
    d.fill(r, background);
    d.bk_mode = 1;
    for i in l.top.max(0)..l.n() {
        let y = r.t + (i - l.top) * l.item_height;
        if y >= r.b {
            break;
        }
        let ir = Rect::new(r.l, y, r.r, y + l.item_height);
        let item = &l.items[i as usize];
        let selected = item.selected || i == l.current;
        let focused = focus && i == l.current;
        if owner {
            let state = u32::from(selected) | if focused { 0x10 } else { 0 };
            draw_owner(c, hwnd, hdc, 2, i as u32, 1, state, ir, item.data); // ODT_LISTBOX
            continue;
        }
        let color = d.text_color;
        if selected {
            d.fill(ir, draw::sys_color(13));
            d.text_color = draw::sys_color(14);
        }
        let mut tr = Rect::new(ir.l + 2, ir.t, ir.r, ir.b);
        draw::text(d, &item.text, &mut tr, 0x824 | 0x40);
        d.text_color = color;
        if focused {
            draw::focus_rect(d, ir);
        }
    }
}

unsafe fn select(c: *mut Cpu, hwnd: u32, i: i32, user: bool) {
    let style = style(hwnd);
    let l: &mut List = state(hwnd);
    if i < 0 || i >= l.n() {
        return;
    }
    if style & 0x8 != 0 {
        // LBS_MULTIPLESEL: toggles
        l.items[i as usize].selected ^= true;
    } else if style & 0x800 != 0 {
        // LBS_EXTENDEDSEL
        let held = |vk| input::key_state(vk) & 0x80 != 0;
        let (shift, ctrl) = (held(0x10), held(0x11));
        if !ctrl {
            l.items.iter_mut().for_each(|i| i.selected = false);
        }
        if shift && l.anchor >= 0 && l.anchor < l.n() {
            for k in l.anchor.min(i)..=l.anchor.max(i) {
                l.items[k as usize].selected = true;
            }
        } else {
            let item = &mut l.items[i as usize];
            item.selected = !ctrl || !item.selected;
            l.anchor = i;
        }
    }
    l.current = i;
    let rows = visible(hwnd, l);
    if i < l.top {
        l.top = i;
    } else if i >= l.top + rows {
        l.top = i - rows + 1;
    }
    update_scrollbar(hwnd, l);
    paint::invalidate(hwnd, None, true);
    redraw_frame(hwnd);
    if user && style & 1 != 0 {
        notify(c, hwnd, 1); // LBS_NOTIFY: LBN_SELCHANGE
    }
}

/// The height of a line of the control's font, plus one.
unsafe fn font_height(c: *mut Cpu, hwnd: u32) -> i32 {
    let hdc = paint::window_dc(hwnd, false);
    let mut h = 16;
    if let Some(d) = gdi32::dc(hdc) {
        d.font = control_font(c, hwnd);
        if text::font_of(d).is_some() {
            h = metrics(d).height + 1;
        }
    }
    paint::release_dc(hdc);
    h
}

fn lb_message(msg: u32) -> Option<u32> {
    [
        0x180, 0x181, 0x182, 0x184, 0x18b, 0x188, 0x186, 0x189, 0x18a, 0x199, 0x19a, 0x18f, 0x1a2,
        0x18c, 0x1a0, 0x1a1,
    ]
    .iter()
    .position(|&m| m == msg)
    .map(|i| i as u32)
}

unsafe fn list_key(c: *mut Cpu, hwnd: u32, vk: u32) {
    let style = style(hwnd);
    let l: &mut List = state(hwnd);
    let rows = visible(hwnd, l);
    let i = l.current.max(0);
    let i = match vk {
        0x26 => i - 1,
        0x28 => i + 1,
        0x21 => i - rows,
        0x22 => i + rows,
        0x24 => 0,
        0x23 => l.n() - 1,
        _ => return,
    };
    if l.n() == 0 {
        return;
    }
    let i = i.min(l.n() - 1).max(0);
    if style & 0x808 == 0 {
        select(c, hwnd, i, true);
    } else {
        l.current = i;
        paint::invalidate(hwnd, None, true);
    }
}

stdcall! {
    pub(super) fn listbox_proc(cpu, hwnd, msg, wp, lp) {
        let l: &mut List = state(hwnd);
        let style = style(hwnd);
        let owner = style & 0x30 != 0;
        let has_strings = !owner || style & 0x40 != 0;
        let redraw = || paint::invalidate(hwnd, None, true);
        if let Some(m) = lb_message(msg) {
            let r = list_message(l, m, wp, lp, style & 2 != 0, has_strings);
            update_scrollbar(hwnd, l);
            redraw();
            return r;
        }
        match msg {
            WM_CREATE => {
                let h = font_height(cpu, hwnd);
                state::<List>(hwnd).item_height = h;
                if owner {
                    let id = window::id_of(hwnd);
                    let mis = vm::heap_alloc(0, 24, true);
                    st32(mis, 2);
                    st32(mis + 4, id);
                    st32(mis + 12, window::client_rect(hwnd).r as u32);
                    st32(mis + 16, h as u32);
                    window::send(cpu, window::parent_of(hwnd), WM_MEASUREITEM, id, mis);
                    state::<List>(hwnd).item_height = ld32(mis + 16) as i32;
                    vm::heap_free(mis);
                }
                0
            }
            WM_PAINT => {
                if let Some(p) = Paint::begin(cpu, hwnd, WM_CTLCOLORLISTBOX) {
                    let l = state::<List>(hwnd).clone();
                    let focus = window::focus() == hwnd;
                    let r = window::client_rect(hwnd);
                    draw_list(cpu, hwnd, &l, p.d, p.hdc, r, p.background, focus, owner);
                }
                0
            }
            WM_ERASEBKGND => 1,
            WM_GETDLGCODE => DLGC_WANTARROWS | DLGC_WANTCHARS,
            WM_SETFOCUS | WM_KILLFOCUS => {
                redraw();
                if style & 1 != 0 {
                    notify(cpu, hwnd, if msg == WM_SETFOCUS { 4 } else { 5 });
                }
                0
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                window::set_focus(cpu, hwnd);
                let l: &mut List = state(hwnd);
                let height = if l.item_height != 0 { l.item_height } else { 16 };
                let i = l.top + high(lp) / height;
                if i < l.n() {
                    select(cpu, hwnd, i, true);
                    if msg == WM_LBUTTONDBLCLK && style & 1 != 0 {
                        notify(cpu, hwnd, 2); // LBN_DBLCLK
                    }
                }
                0
            }
            WM_KEYDOWN => {
                list_key(cpu, hwnd, wp);
                0
            }
            WM_MOUSEWHEEL | WM_VSCROLL => {
                let rows = visible(hwnd, l);
                let mut top = l.top;
                if msg == WM_MOUSEWHEEL {
                    top -= high(wp) / 40;
                } else {
                    match wp & 0xffff {
                        0 => top -= 1,
                        1 => top += 1,
                        2 => top -= rows,
                        3 => top += rows,
                        4 | 5 => top = high(wp),
                        _ => {}
                    }
                }
                l.top = top.min((l.n() - rows).max(0)).max(0);
                update_scrollbar(hwnd, l);
                redraw();
                redraw_frame(hwnd); // the frame's bar
                0
            }
            // LB_SETSEL(select, index): -1 all
            0x185 => {
                if lp as i32 == -1 {
                    l.items.iter_mut().for_each(|i| i.selected = wp != 0);
                } else if let Some(i) = l.item(lp) {
                    i.selected = wp != 0;
                }
                redraw();
                0
            }
            0x187 => {
                // LB_GETSEL
                let current = wp as i32 == l.current && style & 0x808 == 0;
                l.item(wp).map_or(u32::MAX, |i| (i.selected || current).into())
            }
            0x190 => l.items.iter().filter(|i| i.selected).count() as u32, // LB_GETSELCOUNT
            // LB_GETSELITEMS(max, array)
            0x191 => {
                let chosen = l.items.iter().enumerate().filter(|i| i.1.selected).take(wp as usize);
                let mut n = 0;
                for (i, _) in chosen {
                    st32(lp + 4 * n, i as u32);
                    n += 1;
                }
                n
            }
            0x18e => l.top as u32, // LB_GETTOPINDEX
            0x197 => {
                // LB_SETTOPINDEX
                if (wp as i32) < l.n() {
                    l.top = wp as i32;
                }
                update_scrollbar(hwnd, l);
                redraw();
                0
            }
            0x198 => {
                // LB_GETITEMRECT
                let y = (wp as i32 - l.top) * l.item_height;
                put_rect(lp, Rect::new(0, y, window::client_rect(hwnd).r, y + l.item_height));
                1
            }
            0x19e => {
                l.current = wp as i32; // LB_SETCARETINDEX
                redraw();
                0
            }
            0x19f => l.current as u32, // LB_GETCARETINDEX
            // extents, tab stops, LB_ITEMFROMPOINT
            0x194..=0x196 | 0x1a8 => 0,
            0x18d => u32::MAX, // LB_DIR
            WM_DESTROY => {
                *l = List::default();
                0
            }
            _ => default_proc(cpu, hwnd, msg, wp, lp),
        }
    }
}

#[derive(Default)]
struct Combo {
    list: List,
    text: Vec<u8>,
    list_height: i32,
    dropped: bool,
}

fn cb_message(msg: u32) -> Option<u32> {
    [
        0x143, 0x14a, 0x144, 0x14b, 0x146, 0x147, 0x14e, 0x148, 0x149, 0x150, 0x151, 0x14c, 0x158,
        0x14d, 0x153, 0x154,
    ]
    .iter()
    .position(|&m| m == msg)
    .map(|i| i as u32)
}

impl Combo {
    /// The box shows the current item.
    fn sync(&mut self) {
        match usize::try_from(self.list.current) {
            Ok(i) => {
                if let Some(item) = self.list.items.get(i) {
                    self.text = item.text.iter().take(255).copied().collect();
                }
            }
            Err(_) => self.text.clear(),
        }
    }
}

/// Show the box's text as the window's and repaint.
fn show_text(hwnd: u32) {
    let text = state::<Combo>(hwnd).text.clone();
    window::set_text(hwnd, &text);
    paint::invalidate(hwnd, None, true);
}

/// The drop-down list: drawn on the desktop below the box while it is tracked.
unsafe fn drop_down(c: *mut Cpu, hwnd: u32) {
    if state::<Combo>(hwnd).list.items.is_empty() || !paint::desktop_active() {
        return;
    }
    notify(c, hwnd, 7); // CBN_DROPDOWN
    let wr = window::screen_rect(hwnd);
    let mut view = state::<Combo>(hwnd).list.clone();
    if view.items.is_empty() {
        return;
    }
    let (height, n) = (view.item_height.max(1), view.n());
    let rows = n.min(12);
    let (_, dh) = paint::desktop_size();
    let mut r = Rect::new(wr.l, wr.b, wr.r, wr.b + rows * height + 2);
    if r.b > dh {
        r = Rect::new(wr.l, wr.t - rows * height - 2, wr.r, wr.t);
    }
    let hdc = paint::window_dc(0, true);
    let Some(d) = gdi32::dc(hdc) else {
        return;
    };
    d.font = control_font(c, hwnd);
    let saved: Vec<u32> = pixels(r)
        .map(|(x, y)| crate::gdi32::draw::read(&d.target, x, y))
        .collect();
    let old = view.current;
    let mut hot = view.current;
    let mut top = if hot >= rows { hot - rows + 1 } else { 0 };
    state::<Combo>(hwnd).dropped = true;
    let mut chosen = false;
    loop {
        (view.current, view.top) = (hot, top);
        d.fill(r, 0);
        let inner = Rect::new(r.l + 1, r.t + 1, r.r - 1, r.b - 1);
        draw_list(
            c,
            hwnd,
            &view,
            d,
            hdc,
            inner,
            draw::sys_color(5),
            false,
            false,
        );
        paint::present(true);
        let e = loop {
            match input::next_raw() {
                Some(e) => break e,
                None => thread::sleep(1),
            }
        };
        if e.kind == EV_QUIT {
            input::unread(e);
            break;
        }
        let inside = e.x >= r.l && e.x < r.r && e.y > r.t && e.y < r.b - 1;
        let at = top + (e.y - r.t - 1) / height;
        let on_item = inside && at < n;
        if e.kind == EV_MOUSE_MOVE && on_item {
            hot = at;
        } else if e.kind == EV_MOUSE_BUTTON && e.down == 0 && on_item {
            hot = at;
            chosen = true;
            break;
        } else if e.kind == EV_MOUSE_BUTTON && e.down != 0 && !inside {
            break;
        } else if e.kind == EV_WHEEL {
            top -= e.delta / 40;
        } else if e.kind == EV_KEY && e.down != 0 {
            match e.vk {
                0x26 if hot > 0 => hot -= 1,
                0x28 if hot + 1 < n => hot += 1,
                0x0d => {
                    chosen = true;
                    break;
                }
                0x1b => break,
                _ => {}
            }
        }
        if hot >= 0 && hot < top {
            top = hot;
        } else if hot >= top + rows {
            top = hot - rows + 1;
        }
        top = top.min(n - rows).max(0);
    }
    for ((x, y), v) in pixels(r).zip(saved) {
        crate::gdi32::draw::write(&d.target, x, y, v);
    }
    paint::release_dc(hdc);
    state::<Combo>(hwnd).dropped = false;
    paint::present(true);
    notify(c, hwnd, 8); // CBN_CLOSEUP
    if chosen && hot >= 0 && hot != old {
        let b: &mut Combo = state(hwnd);
        b.list.current = hot;
        b.sync();
        show_text(hwnd);
        notify(c, hwnd, 9); // CBN_SELENDOK
        notify(c, hwnd, 1); // CBN_SELCHANGE
    } else {
        notify(c, hwnd, 10); // CBN_SELENDCANCEL
    }
}

fn pixels(r: Rect) -> impl Iterator<Item = (i32, i32)> {
    (r.t..r.b).flat_map(move |y| (r.l..r.r).map(move |x| (x, y)))
}

unsafe fn combo_paint(c: *mut Cpu, hwnd: u32) {
    let style = style(hwnd);
    let ctlcolor = if style & 3 == 3 {
        WM_CTLCOLORLISTBOX
    } else {
        WM_CTLCOLOREDIT
    };
    let Some(p) = Paint::begin(c, hwnd, ctlcolor) else {
        return;
    };
    let d = &mut *p.d;
    let r = window::client_rect(hwnd);
    let enabled = window::enabled(hwnd);
    let focus = window::focus() == hwnd;
    d.fill(r, draw::sys_color(if enabled { 5 } else { 15 }));
    draw::edge(d, r, 0xa, 0xf);
    let button = Rect::new(r.r - 18, r.t + 2, r.r - 2, r.b - 2);
    d.fill(button, draw::sys_color(15));
    draw::edge(d, button, 0x5, 0xf);
    let (ax, ay) = ((button.l + button.r) / 2, (button.t + button.b) / 2 - 1);
    let arrow = draw::sys_color(if enabled { 18 } else { 17 });
    for i in 0..4 {
        d.fill(Rect::new(ax - 3 + i, ay + i, ax + 4 - i, ay + i + 1), arrow);
    }
    let mut tr = Rect::new(r.l + 4, r.t + 2, button.l - 2, r.b - 2);
    d.bk_mode = 1;
    let b: &Combo = state(hwnd);
    let current = b.list.items.get(b.list.current as usize);
    if let Some(item) = current.filter(|_| style & 0x30 != 0) {
        let data = item.data;
        // ODT_COMBOBOX
        draw_owner(
            c,
            hwnd,
            p.hdc,
            3,
            b.list.current as u32,
            1,
            focus.into(),
            tr,
            data,
        );
    } else {
        if focus && style & 3 == 3 {
            d.fill(tr, draw::sys_color(13));
            d.text_color = draw::sys_color(14);
        } else if !enabled {
            d.text_color = draw::sys_color(17);
        }
        draw::text(d, &b.text, &mut tr, 0x824);
    }
}

/// An editable box: typing changes the text.
unsafe fn combo_type(c: *mut Cpu, hwnd: u32, wp: u32) {
    if style(hwnd) & 3 == 3 {
        return;
    }
    let b: &mut Combo = state(hwnd);
    if wp >= 0x20 {
        if b.text.len() < 255 {
            b.text.push(wp as u8);
        }
    } else if wp == 8 {
        b.text.pop();
    } else {
        return;
    }
    show_text(hwnd);
    notify(c, hwnd, 5); // CBN_EDITCHANGE
}

stdcall! {
    pub(super) fn combobox_proc(cpu, hwnd, msg, wp, lp) {
        let b: &mut Combo = state(hwnd);
        let style = style(hwnd);
        let has_strings = style & 0x30 == 0 || style & 0x200 != 0;
        let redraw = || paint::invalidate(hwnd, None, true);
        if let Some(m) = cb_message(msg) {
            let r = list_message(&mut b.list, m, wp, lp, style & 0x100 != 0, has_strings);
            if m == 6 || m == 13 || m == 3 {
                b.sync();
                show_text(hwnd);
            }
            redraw();
            return r;
        }
        match msg {
            // WM_NCCREATE: WS_VSCROLL and WS_HSCROLL are the list's, not the box's own
            WM_NCCREATE => {
                set_style(hwnd, style & !(WS_VSCROLL | WS_HSCROLL));
                default_proc(cpu, hwnd, msg, wp, lp)
            }
            WM_CREATE => {
                let item = font_height(cpu, hwnd);
                let b: &mut Combo = state(hwnd);
                b.list.item_height = item;
                b.list_height = window::client_rect(hwnd).b;
                let wr = window::screen_rect(hwnd);
                let parent = window::parent_of(hwnd);
                let (px, py) = if parent != 0 { window::client_origin(parent) } else { (0, 0) };
                let field = item + 6;
                if style & 3 != 1 && wr.b - wr.t > field {
                    // not CBS_SIMPLE: the box is one line high
                    let to = Rect::new(wr.l - px, wr.t - py, wr.r - px, wr.t - py + field);
                    window::move_window(cpu, hwnd, to, false);
                }
                0
            }
            WM_PAINT => {
                combo_paint(cpu, hwnd);
                0
            }
            WM_ERASEBKGND => 1,
            WM_GETDLGCODE => DLGC_WANTARROWS | DLGC_WANTCHARS,
            WM_SETFOCUS | WM_KILLFOCUS => {
                redraw();
                notify(cpu, hwnd, if msg == WM_SETFOCUS { 3 } else { 4 });
                0
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                window::set_focus(cpu, hwnd);
                drop_down(cpu, hwnd);
                0
            }
            WM_KEYDOWN => {
                let i = b.list.current;
                let i = match wp {
                    0x26 if i > 0 => i - 1,
                    0x28 if i + 1 < b.list.n() => i + 1,
                    0x73 => {
                        drop_down(cpu, hwnd); // F4
                        return 0;
                    }
                    _ => return 0,
                };
                b.list.current = i;
                b.sync();
                show_text(hwnd);
                notify(cpu, hwnd, 1);
                0
            }
            WM_CHAR => {
                combo_type(cpu, hwnd, wp);
                0
            }
            WM_SETTEXT => {
                b.text = cstr(lp).unwrap_or_default().iter().take(255).copied().collect();
                default_proc(cpu, hwnd, msg, wp, lp);
                redraw();
                1
            }
            WM_GETTEXT => if wp != 0 { put_str(lp, wp, &b.text) } else { 0 },
            WM_GETTEXTLENGTH => b.text.len() as u32,
            WM_ENABLE => {
                redraw();
                0
            }
            // CB_SHOWDROPDOWN
            0x14f => {
                if wp != 0 && !b.dropped {
                    drop_down(cpu, hwnd);
                }
                1
            }
            0x157 => b.dropped.into(), // CB_GETDROPPEDSTATE
            0x152 => {
                // CB_GETDROPPEDCONTROLRECT
                let wr = window::screen_rect(hwnd);
                put_rect(lp, Rect::new(wr.l, wr.t, wr.r, wr.b + b.list_height));
                1
            }
            // CB_GETEDITSEL, extended UI
            0x140 | 0x155 | 0x156 => 0,
            0x141 | 0x142 => 1,                       // CB_LIMITTEXT, CB_SETEDITSEL
            0x15f => window::client_rect(hwnd).r as u32, // CB_GETDROPPEDWIDTH
            0x160 => wp,
            0x145 => u32::MAX, // CB_DIR
            WM_DESTROY => {
                b.list = List::default();
                0
            }
            _ => default_proc(cpu, hwnd, msg, wp, lp),
        }
    }
}
