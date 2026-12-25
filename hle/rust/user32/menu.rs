// SPDX-License-Identifier: MIT
//! Menus: menu objects with their items (from resource templates or built by calls), the menu
//! bar in a window's frame, and tracking: a modal loop over the desktop's raw input in which
//! popups are drawn straight onto the desktop (what was under them is put back afterwards). The
//! owner window gets `WM_INITMENU`, `WM_INITMENUPOPUP` (where programs enable and check items),
//! `WM_MENUSELECT` and finally `WM_COMMAND`.

use super::{draw, input, paint, resources, window, *};
use crate::api::*;
use crate::gdi32;
use crate::gdi32::types::{Dc, Rect};
use crate::host::{EV_KEY, EV_MOUSE_BUTTON, EV_MOUSE_MOVE, EV_QUIT};
use rc_runtime::thread;

const MF_GRAYED: u32 = 0x1;
const MF_DISABLED: u32 = 0x2;
const MF_BITMAP: u32 = 0x4;
const MF_CHECKED: u32 = 0x8;
const MF_POPUP: u32 = 0x10;
const MF_MENUBARBREAK: u32 = 0x20;
const MF_MENUBREAK: u32 = 0x40;
const MF_END: u32 = 0x80;
const MF_OWNERDRAW: u32 = 0x100;
const MF_BYPOSITION: u32 = 0x400;
const MF_SEPARATOR: u32 = 0x800;
const MF_DEFAULT: u32 = 0x1000;
const MFT_RADIOCHECK: u32 = 0x200;

const MENUS: usize = 1024;
const MENU_BASE: u32 = 0x0020_0000;
const BAR_H: i32 = 19;
const ITEM_H: i32 = 18;
const SEP_H: i32 = 8;

#[derive(Default, Clone)]
struct Item {
    flags: u32,
    id: u32,
    sub: u32,
    data: u32,
    text: Vec<u8>,
}

impl Item {
    fn grayed(&self) -> bool {
        self.flags & (MF_GRAYED | MF_DISABLED) != 0
    }
}

#[derive(Default)]
struct Menu {
    items: Vec<Item>,
    default_id: u32,
}

struct Menus {
    /// Index 0 is not used.
    list: Vec<Option<Menu>>,
    system: u32,
    /// The bar item drawn pressed, and its window.
    hot: Option<(u32, usize)>,
}

static MENU_TABLE: Global<Menus> = Global::new(Menus {
    list: Vec::new(),
    system: 0,
    hot: None,
});

fn index(h: u32) -> Option<usize> {
    let off = h.checked_sub(MENU_BASE)?;
    (off % 4 == 0 && ((off / 4) as usize) < MENUS).then_some((off / 4) as usize)
}

fn get(h: u32) -> Option<&'static mut Menu> {
    let i = index(h)?;
    MENU_TABLE.get().list.get_mut(i)?.as_mut()
}

pub fn valid(h: u32) -> bool {
    get(h).is_some()
}

fn new_menu() -> u32 {
    let list = &mut MENU_TABLE.get().list;
    if list.is_empty() {
        list.push(None);
    }
    let i = (1..list.len())
        .find(|&i| list[i].is_none())
        .unwrap_or(list.len());
    if i == MENUS {
        eprintln!("user32: out of menus");
        return 0;
    }
    if i == list.len() {
        list.push(None);
    }
    list[i] = Some(Menu::default());
    MENU_BASE + 4 * i as u32
}

fn free_menu(h: u32) {
    let Some(m) = index(h).and_then(|i| MENU_TABLE.get().list.get_mut(i)?.take()) else {
        return;
    };
    for it in m.items {
        if it.flags & MF_POPUP != 0 {
            free_menu(it.sub);
        }
    }
}

/// An item by command (searched in submenus too) or position: its menu and index there.
fn find(menu: u32, what: u32, flags: u32) -> Option<(u32, usize)> {
    let m = get(menu)?;
    if flags & MF_BYPOSITION != 0 {
        return ((what as usize) < m.items.len()).then_some((menu, what as usize));
    }
    for (i, it) in m.items.iter().enumerate() {
        if it.flags & MF_POPUP == 0 {
            if it.id == what {
                return Some((menu, i));
            }
        } else {
            if let Some(found) = find(it.sub, what, flags) {
                return Some(found);
            }
            if it.sub == what {
                return Some((menu, i)); // a popup's handle as its command
            }
        }
    }
    None
}

fn item(menu: u32, what: u32, flags: u32) -> Option<&'static mut Item> {
    let (m, i) = find(menu, what, flags)?;
    get(m)?.items.get_mut(i)
}

fn set_item(it: &mut Item, flags: u32, id: u32, text: u32) {
    it.text.clear();
    it.flags = flags & !MF_BYPOSITION;
    if flags & MF_POPUP != 0 {
        it.sub = id;
    }
    it.id = id;
    if flags & (MF_SEPARATOR | MF_BITMAP | MF_OWNERDRAW) == 0 && text != 0 {
        if text >= 0x10000 {
            it.text = cstr(text).unwrap_or_default().to_vec();
        }
    } else {
        it.data = text;
    }
}

fn insert(menu: u32, at: Option<usize>, it: Item) {
    if let Some(m) = get(menu) {
        let at = at.unwrap_or(m.items.len()).min(m.items.len());
        m.items.insert(at, it);
    }
}

// ---- resources ----

/// A menu template's items (MENUITEMTEMPLATE: flags, id unless a popup, UTF-16 text) at `p`;
/// where they end.
fn parse(mut p: u32, menu: u32, depth: u32) -> u32 {
    loop {
        let flags = u32::from(ld16(p));
        p += 2;
        let mut id = 0;
        if flags & MF_POPUP == 0 {
            id = u32::from(ld16(p));
            p += 2;
        }
        let mut text = Vec::new();
        loop {
            let ch = ld16(p);
            p += 2;
            if ch == 0 {
                break;
            }
            if text.len() < 255 {
                text.push(u8::try_from(ch).unwrap_or(b'?'));
            }
        }
        let mut it = Item {
            flags: flags & !MF_END,
            id,
            ..Item::default()
        };
        if text.is_empty() && flags & MF_POPUP == 0 && id == 0 {
            it.flags |= MF_SEPARATOR;
        } else {
            it.text = text;
        }
        if flags & MF_POPUP != 0 {
            let sub = new_menu();
            if depth < 8 {
                p = parse(p, sub, depth + 1);
            }
            (it.sub, it.id) = (sub, sub);
        }
        insert(menu, None, it);
        if flags & MF_END != 0 {
            return p;
        }
    }
}

fn load_template(p: u32) -> u32 {
    let (version, offset) = (ld16(p), u32::from(ld16(p + 2)));
    let h = new_menu();
    if version == 0 {
        parse(p + 4 + offset, h, 0);
    } else {
        eprintln!("LoadMenu: extended menu templates are not read");
    }
    h
}

// ---- drawing ----

fn text_width(d: &mut Dc, t: &[u8]) -> i32 {
    let mut r = Rect::new(0, 0, 0x3fff_ffff, 0x3fff_ffff);
    draw::text(d, t, &mut r, 0x420); // CALCRECT SINGLELINE
    r.r
}

pub fn bar_height(hwnd: u32) -> i32 {
    if valid(window::menu_of(hwnd)) {
        BAR_H + 1
    } else {
        0
    }
}

fn items_of(menu: u32) -> Vec<Item> {
    get(menu).map_or_else(Vec::new, |m| m.items.clone())
}

/// The bar's items' rectangles (relative to the bar).
fn bar_layout(d: &mut Dc, items: &[Item]) -> Vec<Rect> {
    let mut x = 0;
    items
        .iter()
        .take(64)
        .map(|it| {
            let w = text_width(d, &it.text) + 14;
            let r = Rect::new(x, 0, x + w, BAR_H);
            x += w;
            r
        })
        .collect()
}

pub fn draw_bar(d: &mut Dc, hwnd: u32, r: Rect) {
    let menu = window::menu_of(hwnd);
    d.fill(r, draw::sys_color(4));
    d.fill(Rect::new(r.l, r.b - 1, r.r, r.b), draw::sys_color(15));
    if !valid(menu) {
        return;
    }
    let old = d.font;
    d.font = draw::gui_font();
    d.bk_mode = 1;
    let items = items_of(menu);
    for (i, ir) in bar_layout(d, &items).into_iter().enumerate() {
        let ir = ir.offset(r.l, r.t);
        let hot = MENU_TABLE.get().hot == Some((hwnd, i));
        if hot {
            draw::edge(d, ir, 0x2, 0xf); // BDR_SUNKENOUTER
        }
        d.text_color = draw::sys_color(if items[i].grayed() { 17 } else { 7 });
        let mut tr = ir;
        if hot {
            (tr.l, tr.t) = (tr.l + 1, tr.t + 1);
        }
        draw::text(d, &items[i].text, &mut tr, 0x25); // CENTER VCENTER SINGLELINE
    }
    d.font = old;
}

// ---- popups (drawn on the desktop while a menu is tracked) ----

struct Popup {
    menu: u32,
    /// On the screen.
    r: Rect,
    sel: Option<usize>,
    /// The pixels under it.
    saved: Vec<u32>,
}

fn item_height(it: &Item) -> i32 {
    if it.flags & MF_SEPARATOR != 0 {
        SEP_H
    } else {
        ITEM_H
    }
}

/// An item's label and accelerator (the part after a tab).
fn text_parts(t: &[u8]) -> (&[u8], &[u8]) {
    match t.iter().position(|&b| b == b'\t') {
        Some(i) => (&t[..i], &t[i + 1..]),
        None => (t, b""),
    }
}

fn popup_size(d: &mut Dc, items: &[Item]) -> (i32, i32) {
    let (mut lw, mut aw, mut h) = (0, 0, 4);
    for it in items {
        let (label, accel) = text_parts(&it.text);
        lw = lw.max(text_width(d, label));
        if !accel.is_empty() {
            aw = aw.max(text_width(d, accel));
        }
        h += item_height(it);
    }
    let w = lw + aw + 40 + if aw != 0 { 16 } else { 0 };
    (w.max(80), h)
}

fn item_rect(p: &Popup, i: usize) -> Rect {
    let items = items_of(p.menu);
    let y = p.r.t + 2 + items.iter().take(i).map(item_height).sum::<i32>();
    let h = items.get(i).map_or(0, item_height);
    Rect::new(p.r.l + 2, y, p.r.r - 2, y + h)
}

fn draw_popup(d: &mut Dc, p: &Popup) {
    if !valid(p.menu) {
        return;
    }
    d.fill(p.r, draw::sys_color(4));
    draw::edge(d, p.r, 0x5, 0xf);
    let old = d.font;
    d.font = draw::gui_font();
    d.bk_mode = 1;
    for (i, it) in items_of(p.menu).iter().enumerate() {
        let r = item_rect(p, i);
        if it.flags & MF_SEPARATOR != 0 {
            draw::edge(
                d,
                Rect::new(r.l + 1, r.t + 3, r.r - 1, r.t + 5),
                0x2 | 0x4,
                0x2 | 0x8,
            );
            continue;
        }
        let sel = p.sel == Some(i);
        if sel {
            d.fill(r, draw::sys_color(13));
        }
        let color = draw::sys_color(if it.grayed() {
            17
        } else if sel {
            14
        } else {
            7
        });
        d.text_color = color;
        if it.flags & MF_CHECKED != 0 {
            let (cx, cy) = (r.l + 8, r.t + 9);
            if it.flags & MFT_RADIOCHECK != 0 {
                d.fill(Rect::new(cx - 2, cy - 2, cx + 3, cy + 3), color);
            } else {
                for k in 0..3 {
                    d.fill(
                        Rect::new(cx - 3 + k, cy - 1 + k, cx - 2 + k, cy + 2 + k),
                        color,
                    );
                }
                for k in 0..5 {
                    d.fill(Rect::new(cx + k, cy + 1 - k, cx + k + 1, cy + 4 - k), color);
                }
            }
        }
        let (label, accel) = text_parts(&it.text);
        let mut tr = Rect::new(r.l + 18, r.t, r.r - 12, r.b);
        draw::text(d, label, &mut tr, 0x24);
        if !accel.is_empty() {
            draw::text(d, accel, &mut tr, 0x26 | 0x800);
        }
        if it.flags & MF_POPUP != 0 {
            let (ax, ay) = (r.r - 8, r.t + 5);
            for k in 0..4 {
                d.fill(Rect::new(ax + k - 2, ay + k, ax + k - 1, ay + 8 - k), color);
            }
        }
    }
    d.font = old;
}

fn pixels(r: Rect) -> impl Iterator<Item = (i32, i32)> {
    (r.t..r.b).flat_map(move |y| (r.l..r.r).map(move |x| (x, y)))
}

// ---- tracking ----

struct Tracker {
    c: *mut Cpu,
    /// Gets the messages.
    owner: u32,
    /// The menu bar's window, or 0 for a popup menu.
    bar: u32,
    dc: u32,
    stack: Vec<Popup>,
    chosen: u32,
    done: bool,
}

impl Tracker {
    fn d(&self) -> Option<&'static mut Dc> {
        gdi32::dc(self.dc)
    }

    unsafe fn send(&self, msg: u32, wp: u32, lp: u32) {
        window::send(self.c, self.owner, msg, wp, lp);
    }

    fn redraw(&self, level: usize) {
        if let (Some(d), Some(p)) = (self.d(), self.stack.get(level)) {
            draw_popup(d, p);
        }
    }

    unsafe fn select(&mut self, level: usize, sel: Option<usize>) {
        let Some(p) = self.stack.get_mut(level).filter(|p| p.sel != sel) else {
            return;
        };
        p.sel = sel;
        let menu = p.menu;
        if let Some((i, it)) = sel.and_then(|i| Some((i, items_of(menu).get(i)?.clone()))) {
            let flags = (it.flags & 0xffff) | 0x80; // MF_HILITE
            let id = if it.flags & MF_POPUP != 0 {
                i as u32
            } else {
                it.id & 0xffff
            };
            self.send(WM_MENUSELECT, id | (flags << 16), menu);
        }
        self.redraw(level);
    }

    fn close_to(&mut self, depth: usize) {
        while self.stack.len() > depth {
            let Some(p) = self.stack.pop() else {
                break;
            };
            if let Some(d) = self.d() {
                for ((x, y), v) in pixels(p.r).zip(p.saved) {
                    crate::gdi32::draw::write(&d.target, x, y, v);
                }
            }
        }
    }

    unsafe fn open(&mut self, menu: u32, x: i32, y: i32, at: usize) {
        if self.stack.len() == 8 || !valid(menu) {
            return;
        }
        self.send(WM_INITMENUPOPUP, menu, at as u32 & 0xffff);
        let items = items_of(menu);
        let Some(d) = self.d().filter(|_| !items.is_empty()) else {
            return;
        };
        let (w, h) = popup_size(d, &items);
        let (dw, dh) = paint::desktop_size();
        let (x, y) = (x.min(dw - w).max(0), y.min(dh - h).max(0));
        let r = Rect::new(x, y, x + w, y + h);
        let p = Popup {
            menu,
            r,
            sel: None,
            saved: pixels(r)
                .map(|(x, y)| crate::gdi32::draw::read(&d.target, x, y))
                .collect(),
        };
        draw_popup(d, &p);
        self.stack.push(p);
    }

    /// Open the submenu of the selected or given item of the popup on top.
    unsafe fn open_sub(&mut self, level: usize, i: usize) {
        let Some(p) = self.stack.get(level) else {
            return;
        };
        let r = item_rect(p, i);
        if let Some(it) = items_of(p.menu).get(i) {
            let sub = it.sub;
            self.open(sub, r.r - 2, r.t - 2, i);
        }
    }

    /// The bar's item rectangles on the screen.
    fn bar_items(&self) -> Vec<Rect> {
        let menu = window::menu_of(self.bar);
        let Some(d) = self.d().filter(|_| valid(menu)) else {
            return Vec::new();
        };
        let wr = window::screen_rect(self.bar);
        let (cx, cy) = window::client_origin(self.bar);
        let top = cy - bar_height(self.bar);
        let left = wr.l + (cx - wr.l).min(4);
        let old = d.font;
        d.font = draw::gui_font();
        let out = bar_layout(d, &items_of(menu));
        d.font = old;
        out.into_iter().map(|r| r.offset(left, top)).collect()
    }

    fn redraw_bar(&self) {
        if self.bar == 0 {
            return;
        }
        let hdc = paint::window_dc(self.bar, true);
        if let Some(d) = gdi32::dc(hdc) {
            let wr = window::screen_rect(self.bar);
            let (cx, cy) = window::client_origin(self.bar);
            let (bh, b) = (bar_height(self.bar), cx - wr.l);
            draw_bar(
                d,
                self.bar,
                Rect::new(b, cy - bh - wr.t, wr.r - wr.l - b, cy - wr.t),
            );
        }
        paint::release_dc(hdc);
    }

    unsafe fn open_bar_item(&mut self, i: usize) {
        let Some(&r) = self.bar_items().get(i) else {
            return;
        };
        self.close_to(0);
        MENU_TABLE.get().hot = Some((self.bar, i));
        self.redraw_bar();
        let menu = window::menu_of(self.bar);
        let Some(it) = items_of(menu).get(i).cloned() else {
            return;
        };
        self.send(
            WM_MENUSELECT,
            i as u32 | (((it.flags & 0xffff) | 0x80) << 16),
            menu,
        );
        if it.flags & MF_POPUP != 0 {
            self.open(it.sub, r.l, r.b, i);
        }
    }

    fn choose(&mut self, it: &Item) {
        if it.flags & (MF_GRAYED | MF_DISABLED | MF_SEPARATOR | MF_POPUP) == 0 {
            self.chosen = it.id;
            self.done = true;
        }
    }

    /// The popup and item under a screen point.
    fn at_item(&self, x: i32, y: i32) -> Option<(usize, Option<usize>)> {
        let (level, p) =
            self.stack.iter().enumerate().rev().find(|(_, p)| {
                x >= p.r.l && x < p.r.r && y >= p.r.t && y < p.r.b && valid(p.menu)
            })?;
        let i = (0..items_of(p.menu).len()).find(|&i| {
            let r = item_rect(p, i);
            y >= r.t && y < r.b
        });
        Some((level, i))
    }

    /// The bar's current item.
    fn hot(&self) -> Option<usize> {
        MENU_TABLE.get().hot.map(|h| h.1)
    }

    unsafe fn key(&mut self, vk: i32) {
        let level = self.stack.len().checked_sub(1);
        let (menu, sel) = level.map_or((0, None), |l| (self.stack[l].menu, self.stack[l].sel));
        let items = items_of(menu);
        let current = sel.and_then(|i| items.get(i).map(|it| (i, it)));
        match vk {
            // Esc: one level back
            0x1b => {
                if self.stack.len() > 1 || self.bar == 0 {
                    self.close_to(self.stack.len().saturating_sub(1));
                    self.done = self.stack.is_empty();
                } else {
                    self.done = true;
                }
            }
            // up, down
            0x26 | 0x28 => {
                let (Some(level), n) = (level, items.len()) else {
                    return;
                };
                if n == 0 {
                    return;
                }
                let step = if vk == 0x28 { 1 } else { n - 1 };
                let mut s = sel.unwrap_or(n - 1);
                for _ in 0..n {
                    s = (s + step) % n;
                    if items[s].flags & MF_SEPARATOR == 0 {
                        break;
                    }
                }
                self.select(level, Some(s));
            }
            // left, right
            0x25 | 0x27 => {
                let popup = current.filter(|c| c.1.flags & MF_POPUP != 0);
                match (vk == 0x27, popup, level) {
                    (true, Some((i, _)), Some(level)) => self.open_sub(level, i),
                    (false, ..) if self.stack.len() > 1 => self.close_to(self.stack.len() - 1),
                    _ if self.bar != 0 => {
                        let n = items_of(window::menu_of(self.bar)).len();
                        if n != 0 {
                            let step = if vk == 0x27 { 1 } else { n - 1 };
                            self.open_bar_item((self.hot().unwrap_or(0) + step) % n);
                        }
                    }
                    _ => {}
                }
            }
            // Enter
            0x0d => {
                if let (Some((i, it)), Some(level)) = (current, level) {
                    if it.flags & MF_POPUP != 0 {
                        self.open_sub(level, i);
                    } else {
                        self.choose(it);
                    }
                }
            }
            _ => {
                let (Some(level), true) = (level, (vk as u8).is_ascii_alphanumeric()) else {
                    return;
                };
                let found = items.iter().position(|it| {
                    mnemonic(&it.text).is_some_and(|m| i32::from(m & !0x20) == vk & !0x20)
                });
                if let Some(i) = found {
                    self.select(level, Some(i));
                    if items[i].flags & MF_POPUP != 0 {
                        self.open_sub(level, i);
                    } else {
                        self.choose(&items[i]);
                    }
                }
            }
        }
    }
}

/// The letter after the '&' of a menu text.
fn mnemonic(text: &[u8]) -> Option<u8> {
    let at = text.iter().position(|&b| b == b'&')?;
    text.get(at + 1).copied()
}

/// What to show first: a bar item, or a popup menu at a point.
struct Open {
    bar_item: Option<usize>,
    popup: u32,
    x: i32,
    y: i32,
    key: u32,
    button_down: bool,
}

/// The menu loop. Returns the chosen command (0: none).
unsafe fn track(c: *mut Cpu, owner: u32, bar: u32, first: Open) -> u32 {
    let hdc = paint::window_dc(0, true);
    if gdi32::dc(hdc).is_none() {
        return 0;
    }
    let mut t = Tracker {
        c,
        owner,
        bar,
        dc: hdc,
        stack: Vec::new(),
        chosen: 0,
        done: false,
    };
    t.send(WM_ENTERMENULOOP, u32::from(bar == 0), 0);
    let shown = if bar != 0 {
        window::menu_of(bar)
    } else {
        first.popup
    };
    t.send(WM_INITMENU, shown, 0);
    if bar != 0 {
        let mut i = first.bar_item;
        if first.key != 0 {
            let letter = first.key as u8 | 0x20;
            let found = items_of(window::menu_of(bar))
                .iter()
                .rposition(|it| mnemonic(&it.text).is_some_and(|m| m | 0x20 == letter));
            i = found.or(i);
        }
        t.open_bar_item(i.unwrap_or(0));
    } else {
        t.open(first.popup, first.x, first.y, 0);
    }
    let mut pressed = first.button_down;
    while !t.done {
        let Some(e) = input::next_raw() else {
            paint::present(false);
            thread::sleep(1);
            continue;
        };
        if e.kind == EV_QUIT {
            input::unread(e);
            break;
        }
        if e.kind == EV_MOUSE_MOVE || e.kind == EV_MOUSE_BUTTON {
            let mut over = false;
            if let Some((level, i)) = t.at_item(e.x, e.y) {
                over = true;
                t.close_to(level + 1);
                t.select(level, i);
                let it =
                    i.and_then(|i| Some((i, items_of(t.stack.get(level)?.menu).get(i)?.clone())));
                if let Some((i, it)) = it {
                    if it.flags & MF_POPUP != 0 && t.stack.len() == level + 1 {
                        t.open_sub(level, i);
                    }
                    if e.kind == EV_MOUSE_BUTTON && e.down == 0 && (pressed || e.button != 0) {
                        t.choose(&it);
                    }
                }
            } else if bar != 0 {
                let found = t
                    .bar_items()
                    .iter()
                    .position(|r| e.x >= r.l && e.x < r.r && e.y >= r.t && e.y < r.b);
                if let Some(i) = found {
                    if t.hot() != Some(i) {
                        t.open_bar_item(i);
                    }
                    over = true;
                }
            }
            if e.kind == EV_MOUSE_BUTTON && e.down != 0 {
                pressed = true;
                if !over {
                    break; // a click elsewhere ends the menu
                }
            }
            continue;
        }
        if e.kind == EV_KEY && e.down != 0 {
            t.key(e.vk);
        }
    }
    t.close_to(0);
    MENU_TABLE.get().hot = None;
    t.redraw_bar();
    paint::release_dc(hdc);
    window::send(c, owner, WM_MENUSELECT, 0xffff_0000, 0);
    window::send(c, owner, WM_EXITMENULOOP, u32::from(bar == 0), 0);
    paint::present(true);
    t.chosen
}

/// A click on the menu bar (screen coordinates, x < 0: from the keyboard): the menu runs and
/// `WM_COMMAND` follows.
pub unsafe fn bar_track(c: *mut Cpu, hwnd: u32, x: i32, _y: i32, key: u32) {
    if !valid(window::menu_of(hwnd)) || !paint::desktop_active() {
        return;
    }
    let mut bar_item = None;
    if x >= 0 {
        let hdc = paint::window_dc(0, true);
        let t = Tracker {
            c,
            owner: hwnd,
            bar: hwnd,
            dc: hdc,
            stack: Vec::new(),
            chosen: 0,
            done: false,
        };
        bar_item = t.bar_items().iter().rposition(|r| x >= r.l && x < r.r);
        paint::release_dc(hdc);
        if bar_item.is_none() {
            return;
        }
    }
    let first = Open {
        bar_item,
        popup: 0,
        x: 0,
        y: 0,
        key,
        button_down: x >= 0,
    };
    let id = track(c, hwnd, hwnd, first);
    if id != 0 {
        let message = if id & 0xfff0 >= 0xf000 {
            WM_SYSCOMMAND
        } else {
            WM_COMMAND
        };
        input::post(hwnd, message, id & 0xffff, 0);
    }
}

/// `TrackPopupMenu`'s work.
unsafe fn popup_menu(c: *mut Cpu, menu: u32, flags: u32, x: u32, y: u32, owner: u32) -> u32 {
    if !valid(menu) || !paint::desktop_active() {
        return 0;
    }
    let first = Open {
        bar_item: None,
        popup: menu,
        x: x as i32,
        y: y as i32,
        key: 0,
        button_down: false,
    };
    let id = track(c, owner, 0, first);
    if id != 0 && flags & 0x100 == 0 {
        // not TPM_RETURNCMD
        input::post(owner, WM_COMMAND, id & 0xffff, 0);
        return 1;
    }
    id
}

stdcall! {
    fn load_menu(cpu, instance, name) {
        resources::resource(instance, 4, name).map_or(0, |(data, _)| load_template(data))
    }
    fn load_menu_indirect(cpu, p) { load_template(p) }
    fn create_menu(cpu) { new_menu() }
    fn destroy_menu(cpu, h) {
        let ok = valid(h);
        free_menu(h);
        ok.into()
    }
    fn is_menu(cpu, h) { valid(h).into() }
    fn append_menu(cpu, menu, flags, id, text) {
        if !valid(menu) {
            return 0;
        }
        let mut it = Item::default();
        set_item(&mut it, flags, id, text);
        insert(menu, None, it);
        1
    }
    fn insert_menu(cpu, menu, position, flags, id, text) {
        if !valid(menu) {
            return 0;
        }
        let mut at = (menu, None);
        if position != u32::MAX {
            if flags & MF_BYPOSITION != 0 {
                at.1 = Some(position as usize);
            } else if let Some((m, i)) = find(menu, position, 0) {
                at = (m, Some(i));
            }
        }
        let mut it = Item::default();
        set_item(&mut it, flags, id, text);
        insert(at.0, at.1, it);
        1
    }
    fn modify_menu(cpu, menu, position, flags, id, text) {
        match item(menu, position, flags) {
            Some(it) => {
                set_item(it, flags, id, text);
                1
            }
            None => 0,
        }
    }
    fn delete_menu(cpu, menu, what, flags) {
        let Some((m, i)) = find(menu, what, flags) else {
            return 0;
        };
        let Some(it) = get(m).map(|m| m.items.remove(i)) else {
            return 0;
        };
        if it.flags & MF_POPUP != 0 {
            free_menu(it.sub);
        }
        1
    }
    fn remove_menu(cpu, menu, what, flags) {
        let Some((m, i)) = find(menu, what, flags) else {
            return 0;
        };
        if let Some(m) = get(m) {
            m.items.remove(i);
        }
        1
    }
    fn get_sub_menu(cpu, menu, i) {
        get(menu)
            .and_then(|m| m.items.get(i as usize))
            .filter(|it| it.flags & MF_POPUP != 0)
            .map_or(0, |it| it.sub)
    }
    fn get_menu_item_count(cpu, menu) { get(menu).map_or(u32::MAX, |m| m.items.len() as u32) }
    fn get_menu_item_id(cpu, menu, i) {
        get(menu)
            .and_then(|m| m.items.get(i as usize))
            .filter(|it| it.flags & MF_POPUP == 0)
            .map_or(u32::MAX, |it| it.id)
    }
    // The flags (a popup: its item count in the high byte).
    fn get_menu_state(cpu, menu, what, flags) {
        let Some(it) = item(menu, what, flags) else {
            return u32::MAX;
        };
        let mut f = it.flags & !MF_END;
        if it.flags & MF_POPUP != 0 {
            f |= (get(it.sub).map_or(0, |s| s.items.len()) as u32) << 8;
        }
        f
    }
    fn get_menu_string(cpu, menu, what, buffer, n, flags) {
        let Some(it) = item(menu, what, flags) else {
            return 0;
        };
        if buffer == 0 {
            return it.text.len() as u32;
        }
        put_str(buffer, n, &it.text)
    }
    fn check_menu_item(cpu, menu, what, flags) {
        let Some(it) = item(menu, what, flags) else {
            return u32::MAX;
        };
        let old = it.flags & MF_CHECKED;
        it.flags = (it.flags & !MF_CHECKED) | (flags & MF_CHECKED);
        old
    }
    fn enable_menu_item(cpu, menu, what, flags) {
        let Some(it) = item(menu, what, flags) else {
            return u32::MAX;
        };
        let old = it.flags & (MF_GRAYED | MF_DISABLED);
        it.flags = (it.flags & !(MF_GRAYED | MF_DISABLED)) | (flags & (MF_GRAYED | MF_DISABLED));
        old
    }
    fn check_menu_radio_item(cpu, menu, first, last, check, flags) {
        for i in first..=last.min(first.saturating_add(0x1000)) {
            if let Some(it) = item(menu, i, flags) {
                it.flags = if i == check {
                    it.flags | MF_CHECKED | MFT_RADIOCHECK
                } else {
                    it.flags & !MF_CHECKED
                };
            }
        }
        1
    }
    fn get_menu_check_mark_dimensions(cpu) { mkpoint(13, 13) }
    fn set_menu_item_bitmaps(cpu, _menu, _item, _flags, _unchecked, _checked) { 1 }
    fn hilite_menu_item(cpu, _window, _menu, _item, _flags) { 1 }
    fn set_menu_default_item(cpu, menu, id, _by_position) {
        match get(menu) {
            Some(m) => {
                m.default_id = id;
                1
            }
            None => 0,
        }
    }
    fn get_menu_default_item(cpu, menu, _by_position, _flags) {
        get(menu).map(|m| m.default_id).filter(|&id| id != 0).unwrap_or(u32::MAX)
    }
    // The system menu: Close only.
    fn get_system_menu(cpu, _window, _revert) {
        if !valid(MENU_TABLE.get().system) {
            let h = new_menu();
            insert(h, None, Item {
                id: 0xf060, // SC_CLOSE
                text: b"&Close\tAlt+F4".to_vec(),
                ..Item::default()
            });
            MENU_TABLE.get().system = h;
        }
        MENU_TABLE.get().system
    }
    // MENUITEMINFOA: size, mask, type, state, id, submenu, checked, unchecked, data, text, cch.
    fn get_menu_item_info(cpu, menu, what, by_position, p) {
        let Some(it) = item(menu, what, if by_position != 0 { MF_BYPOSITION } else { 0 }) else {
            return 0;
        };
        let mask = ld32(p + 4);
        let types = MF_SEPARATOR | MF_BITMAP | MF_OWNERDRAW | MFT_RADIOCHECK | MF_MENUBREAK | MF_MENUBARBREAK;
        st32(p + 8, it.flags & types);
        st32(p + 12, it.flags & (MF_GRAYED | MF_DISABLED | MF_CHECKED | MF_DEFAULT));
        st32(p + 16, it.id);
        st32(p + 20, if it.flags & MF_POPUP != 0 { it.sub } else { 0 });
        st32(p + 32, it.data);
        if mask & 0x50 != 0 {
            // MIIM_TYPE, MIIM_STRING
            let (buffer, n) = (ld32(p + 36), ld32(p + 40));
            if buffer != 0 && n != 0 {
                put_str(buffer, n, &it.text);
            }
            st32(p + 40, it.text.len() as u32);
        }
        1
    }
    fn set_menu_item_info(cpu, menu, what, by_position, p) {
        let Some(it) = item(menu, what, if by_position != 0 { MF_BYPOSITION } else { 0 }) else {
            return 0;
        };
        let mask = ld32(p + 4);
        if mask & 0x1 != 0 {
            // MIIM_STATE
            let state = MF_GRAYED | MF_DISABLED | MF_CHECKED;
            it.flags = (it.flags & !state) | (ld32(p + 12) & state);
        }
        if mask & 0x2 != 0 {
            it.id = ld32(p + 16); // MIIM_ID
        }
        if mask & 0x4 != 0 {
            // MIIM_SUBMENU
            it.sub = ld32(p + 20);
            it.flags = if it.sub != 0 { it.flags | MF_POPUP } else { it.flags & !MF_POPUP };
        }
        if mask & 0x20 != 0 {
            it.data = ld32(p + 32); // MIIM_DATA
        }
        if mask & 0x50 != 0 && ld32(p + 36) >= 0x10000 && ld32(p + 8) & MF_SEPARATOR == 0 {
            it.text = cstr(ld32(p + 36)).unwrap_or_default().to_vec();
        }
        1
    }
    // TrackPopupMenu(menu, flags, x, y, reserved, owner, rect)
    fn track_popup_menu(cpu, menu, flags, x, y, _reserved, owner, _rect) {
        popup_menu(cpu, menu, flags, x, y, owner)
    }
    fn track_popup_menu_ex(cpu, menu, flags, x, y, owner, _params) {
        popup_menu(cpu, menu, flags, x, y, owner)
    }
    fn end_menu(cpu) { 1 }
}

pub fn register_all() {
    register(
        "USER32.dll",
        &[
            ("LoadMenuA", load_menu),
            ("LoadMenuIndirectA", load_menu_indirect),
            ("CreateMenu", create_menu),
            ("CreatePopupMenu", create_menu),
            ("DestroyMenu", destroy_menu),
            ("IsMenu", is_menu),
            ("AppendMenuA", append_menu),
            ("InsertMenuA", insert_menu),
            ("ModifyMenuA", modify_menu),
            ("DeleteMenu", delete_menu),
            ("RemoveMenu", remove_menu),
            ("GetSubMenu", get_sub_menu),
            ("GetMenuItemCount", get_menu_item_count),
            ("GetMenuItemID", get_menu_item_id),
            ("GetMenuState", get_menu_state),
            ("GetMenuStringA", get_menu_string),
            ("CheckMenuItem", check_menu_item),
            ("EnableMenuItem", enable_menu_item),
            ("CheckMenuRadioItem", check_menu_radio_item),
            ("GetMenuCheckMarkDimensions", get_menu_check_mark_dimensions),
            ("SetMenuItemBitmaps", set_menu_item_bitmaps),
            ("HiliteMenuItem", hilite_menu_item),
            ("SetMenuDefaultItem", set_menu_default_item),
            ("GetMenuDefaultItem", get_menu_default_item),
            ("GetSystemMenu", get_system_menu),
            ("GetMenuItemInfoA", get_menu_item_info),
            ("SetMenuItemInfoA", set_menu_item_info),
            ("TrackPopupMenu", track_popup_menu),
            ("TrackPopupMenuEx", track_popup_menu_ex),
            ("EndMenu", end_menu),
        ],
    );
}
