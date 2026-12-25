// SPDX-License-Identifier: MIT
//! EDIT: single and multi line, with selection, password character and the EM_* messages.

use super::scroll::set_style;
use super::*;
use crate::gdi32::types::Rect;
use crate::user32::input;

struct Edit {
    text: Vec<u8>,
    limit: u32,
    /// The selection goes from `anchor` to `caret`.
    caret: usize,
    anchor: usize,
    /// Single line: pixels scrolled.
    scroll_x: i32,
    /// Multi line: the first line shown.
    top_line: i32,
    modified: bool,
    password: u8,
}

impl Default for Edit {
    fn default() -> Self {
        Edit {
            text: Vec::new(),
            limit: 30000,
            caret: 0,
            anchor: 0,
            scroll_x: 0,
            top_line: 0,
            modified: false,
            password: 0,
        }
    }
}

fn multiline(hwnd: u32) -> bool {
    style(hwnd) & 4 != 0
}

impl Edit {
    fn set(&mut self, text: &[u8]) {
        self.text = text.to_vec();
        (self.caret, self.anchor, self.scroll_x, self.top_line) = (0, 0, 0, 0);
    }

    fn selection(&self) -> (usize, usize) {
        (self.anchor.min(self.caret), self.anchor.max(self.caret))
    }

    /// The start of line `n` (or the length).
    fn line_start(&self, n: i32) -> usize {
        if n <= 0 {
            return 0;
        }
        self.text
            .iter()
            .enumerate()
            .filter(|c| *c.1 == b'\n')
            .nth(n as usize - 1)
            .map_or(self.text.len(), |c| c.0 + 1)
    }

    fn line_of(&self, pos: usize) -> i32 {
        self.text.iter().take(pos).filter(|&&c| c == b'\n').count() as i32
    }

    fn line_len(&self, start: usize) -> usize {
        self.text[start.min(self.text.len())..]
            .iter()
            .take_while(|&&c| c != b'\n' && c != b'\r')
            .count()
    }

    fn lines(&self) -> i32 {
        self.line_of(self.text.len()) + 1
    }

    /// The characters as shown.
    fn shown(&self, from: usize, n: usize) -> Vec<u8> {
        let end = (from + n).min(self.text.len());
        let from = from.min(end);
        if self.password != 0 {
            vec![self.password; (end - from).min(1023)]
        } else {
            self.text[from..end].to_vec()
        }
    }

    fn width(&self, d: &Dc, from: usize, n: usize) -> i32 {
        let s = self.shown(from, n);
        if s.is_empty() {
            0
        } else {
            text::size(d, &s).0
        }
    }
}

/// Replace the selection.
unsafe fn replace(c: *mut Cpu, hwnd: u32, insert: &[u8], notify_change: bool) {
    let style = style(hwnd);
    let e: &mut Edit = state(hwnd);
    let (a, b) = e.selection();
    let (a, b) = (a.min(e.text.len()), b.min(e.text.len()));
    let mut add: Vec<u8> = insert
        .iter()
        .take(1023)
        .copied()
        .filter(|ch| style & 0x2000 == 0 || ch.is_ascii_digit()) // ES_NUMBER
        .filter(|&ch| style & 4 != 0 || (ch != b'\r' && ch != b'\n'))
        .map(|ch| {
            if style & 0x8 != 0 {
                ch.to_ascii_uppercase()
            } else if style & 0x10 != 0 {
                ch.to_ascii_lowercase()
            } else {
                ch
            }
        })
        .collect();
    let kept = e.text.len() - (b - a);
    let mut full = false;
    if kept + add.len() > e.limit as usize {
        add.truncate((e.limit as usize).saturating_sub(kept));
        full = true;
    }
    e.text.splice(a..b, add.iter().copied());
    e.caret = a + add.len();
    e.anchor = e.caret;
    e.modified = true;
    let text = e.text.clone();
    if full && notify_change {
        notify(c, hwnd, 0x501); // EN_MAXTEXT
    }
    window::set_text(hwnd, &text);
    paint::invalidate(hwnd, None, true);
    if notify_change {
        notify(c, hwnd, 0x400); // EN_UPDATE
        notify(c, hwnd, 0x300); // EN_CHANGE
    }
}

unsafe fn edit_paint(c: *mut Cpu, hwnd: u32) {
    let style = style(hwnd);
    let ctlcolor = if style & 0x800 != 0 {
        WM_CTLCOLORSTATIC
    } else {
        WM_CTLCOLOREDIT
    };
    let Some(p) = Paint::begin(c, hwnd, ctlcolor) else {
        return;
    };
    let e: &Edit = state(hwnd);
    let d = &mut *p.d;
    let r = window::client_rect(hwnd);
    let enabled = window::enabled(hwnd);
    d.fill(
        r,
        if enabled {
            p.background
        } else {
            draw::sys_color(15)
        },
    );
    if !enabled {
        d.text_color = draw::sys_color(17);
    }
    let height = metrics(d).height;
    let focus = window::focus() == hwnd;
    let (sa, sb) = e.selection();
    let multi = style & 4 != 0;
    let (lines, top) = if multi {
        (e.lines(), e.top_line)
    } else {
        (1, 0)
    };
    for ln in top..lines {
        let y = 1 + (ln - top) * height;
        if y > r.b {
            break;
        }
        let start = if multi { e.line_start(ln) } else { 0 };
        let n = if multi {
            e.line_len(start)
        } else {
            e.text.len()
        };
        let mut x0 = 2 - if multi { 0 } else { e.scroll_x };
        let align = style & 3;
        if align != 0 && !multi {
            let w = e.width(d, start, n);
            x0 = if align == 1 {
                (r.r - w) / 2
            } else {
                r.r - w - 2
            };
        }
        // text, with the selection drawn highlighted when focused
        let selected = |at: usize| focus && at >= sa && at < sb;
        let mut i = 0;
        while i < n {
            let at = start + i;
            let sel = selected(at);
            let mut j = i;
            while j < n && selected(start + j) == sel {
                j += 1;
            }
            let x = x0 + e.width(d, start, i);
            let w = e.width(d, at, j - i);
            let color = d.text_color;
            if sel {
                d.fill(Rect::new(x, y, x + w, y + height), draw::sys_color(13));
                d.text_color = draw::sys_color(14);
            }
            text::draw(d, x, y, &e.shown(at, j - i));
            d.text_color = color;
            i = j;
        }
        if focus && sa == sb && e.line_of(e.caret) == ln {
            let cx = x0 + e.width(d, start, e.caret.saturating_sub(start));
            d.fill(Rect::new(cx, y, cx + 1, y + height), draw::sys_color(8));
        }
    }
}

/// The character position at client point (x, y).
unsafe fn hit(c: *mut Cpu, hwnd: u32, x: i32, y: i32) -> usize {
    let multi = multiline(hwnd);
    let hdc = paint::window_dc(hwnd, false);
    let mut pos = 0;
    if let Some(d) = gdi32::dc(hdc) {
        d.font = control_font(c, hwnd);
        let e: &Edit = state(hwnd);
        let height = metrics(d).height;
        let mut ln = 0;
        if multi {
            ln = e.top_line + (y - 1) / if height != 0 { height } else { 16 };
        }
        let ln = ln.min(e.lines() - 1);
        let start = if multi { e.line_start(ln) } else { 0 };
        let n = if multi {
            e.line_len(start)
        } else {
            e.text.len()
        };
        let px = x - 2 + if multi { 0 } else { e.scroll_x };
        pos = (0..=n)
            .find(|&i| {
                let half = if i < n {
                    e.width(d, start + i, 1) / 2
                } else {
                    0
                };
                e.width(d, start, i) + half >= px
            })
            .map_or(start + n, |i| start + i);
    }
    paint::release_dc(hdc);
    pos
}

/// Keep the caret in view (single line: scroll sideways).
unsafe fn follow(c: *mut Cpu, hwnd: u32) {
    let r = window::client_rect(hwnd);
    if multiline(hwnd) {
        let e: &mut Edit = state(hwnd);
        let ln = e.line_of(e.caret);
        let visible = (r.b - 2) / 16;
        if ln < e.top_line {
            e.top_line = ln;
        } else if visible > 0 && ln >= e.top_line + visible {
            e.top_line = ln - visible + 1;
        }
        return;
    }
    let hdc = paint::window_dc(hwnd, false);
    if let Some(d) = gdi32::dc(hdc) {
        d.font = control_font(c, hwnd);
        let e: &mut Edit = state(hwnd);
        let (cx, w) = (e.width(d, 0, e.caret), r.r - 4);
        if cx - e.scroll_x > w {
            e.scroll_x = cx - w;
        } else if cx < e.scroll_x {
            e.scroll_x = cx;
        }
    }
    paint::release_dc(hdc);
}

/// A key that moves the caret or deletes.
unsafe fn key(c: *mut Cpu, hwnd: u32, vk: u32) {
    let multi = multiline(hwnd);
    let shift = input::key_state(0x10) & 0x80 != 0;
    let read_only = style(hwnd) & 0x800 != 0;
    let e: &mut Edit = state(hwnd);
    let mut pos = e.caret;
    let line_start = |e: &Edit, pos| e.line_start(e.line_of(pos));
    match vk {
        0x25 => pos = pos.saturating_sub(1),
        0x27 => pos = (pos + 1).min(e.text.len()),
        0x24 => pos = if multi { line_start(e, pos) } else { 0 },
        0x23 => {
            pos = if multi {
                let s = line_start(e, pos);
                s + e.line_len(s)
            } else {
                e.text.len()
            }
        }
        0x26 | 0x28 => {
            if multi {
                let ln = e.line_of(pos) + if vk == 0x28 { 1 } else { -1 };
                if ln >= 0 && ln < e.lines() {
                    let column = pos - line_start(e, pos);
                    let s = e.line_start(ln);
                    pos = s + column.min(e.line_len(s));
                }
            }
        }
        0x2e => {
            // Delete
            if !read_only {
                if e.anchor == e.caret && e.caret < e.text.len() {
                    e.anchor = e.caret + 1;
                }
                replace(c, hwnd, b"", true);
            }
            return;
        }
        _ => return,
    }
    e.caret = pos;
    if !shift {
        e.anchor = pos;
    }
    follow(c, hwnd);
    paint::invalidate(hwnd, None, true);
}

unsafe fn character(c: *mut Cpu, hwnd: u32, wp: u32) {
    let e: &mut Edit = state(hwnd);
    if style(hwnd) & 0x800 != 0 || input::key_state(0x11) & 0x80 != 0 {
        if wp == 1 {
            // Ctrl+A
            (e.anchor, e.caret) = (0, e.text.len());
            paint::invalidate(hwnd, None, true);
        }
        return;
    }
    match wp {
        8 => {
            if e.anchor == e.caret && e.caret > 0 {
                e.anchor = e.caret - 1;
            }
            replace(c, hwnd, b"", true);
        }
        0x0d => {
            if multiline(hwnd) {
                replace(c, hwnd, b"\r\n", true);
            }
        }
        9 if !multiline(hwnd) => return,
        9 | 0x20.. => replace(c, hwnd, &[wp as u8], true),
        _ => {}
    }
    follow(c, hwnd);
}

stdcall! {
    pub(super) fn edit_proc(cpu, hwnd, msg, wp, lp) {
        let e: &mut Edit = state(hwnd);
        let multi = multiline(hwnd);
        let redraw = || paint::invalidate(hwnd, None, true);
        match msg {
            WM_CREATE => {
                e.set(&window::text_of(hwnd));
                if style(hwnd) & 0x20 != 0 {
                    e.password = b'*'; // ES_PASSWORD
                }
                0
            }
            WM_PAINT => {
                edit_paint(cpu, hwnd);
                0
            }
            WM_ERASEBKGND => 1,
            WM_GETDLGCODE => {
                let mut code = DLGC_WANTCHARS | DLGC_HASSETSEL | DLGC_WANTARROWS;
                if multi && style(hwnd) & 0x1000 != 0 {
                    code |= DLGC_WANTALLKEYS; // ES_WANTRETURN
                }
                code
            }
            WM_SETTEXT => {
                e.set(cstr(lp).unwrap_or_default());
                default_proc(cpu, hwnd, msg, wp, lp);
                redraw();
                notify(cpu, hwnd, 0x300);
                1
            }
            WM_GETTEXT => if wp != 0 { put_str(lp, wp, &e.text) } else { 0 },
            WM_GETTEXTLENGTH => e.text.len() as u32,
            WM_SETFOCUS => {
                redraw();
                notify(cpu, hwnd, 0x100); // EN_SETFOCUS
                0
            }
            WM_KILLFOCUS => {
                e.anchor = e.caret;
                redraw();
                notify(cpu, hwnd, 0x200); // EN_KILLFOCUS
                0
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                window::set_focus(cpu, hwnd);
                let pos = hit(cpu, hwnd, low(lp), high(lp));
                let e: &mut Edit = state(hwnd);
                if msg == WM_LBUTTONDBLCLK {
                    (e.anchor, e.caret) = (0, e.text.len());
                } else {
                    e.caret = pos;
                    if input::key_state(0x10) & 0x80 == 0 {
                        e.anchor = pos;
                    }
                    window::set_capture(hwnd);
                }
                redraw();
                0
            }
            WM_MOUSEMOVE => {
                if window::capture() == hwnd && wp & 1 != 0 {
                    let pos = hit(cpu, hwnd, low(lp), high(lp));
                    state::<Edit>(hwnd).caret = pos;
                    follow(cpu, hwnd);
                    redraw();
                }
                0
            }
            WM_LBUTTONUP => {
                if window::capture() == hwnd {
                    window::set_capture(0);
                }
                0
            }
            WM_CHAR => {
                character(cpu, hwnd, wp);
                0
            }
            WM_KEYDOWN => {
                key(cpu, hwnd, wp);
                0
            }
            WM_ENABLE => {
                redraw();
                0
            }
            // EM_GETSEL
            0xb0 => {
                let (a, b) = e.selection();
                if wp != 0 {
                    st32(wp, a as u32);
                }
                if lp != 0 {
                    st32(lp, b as u32);
                }
                mkpoint(a as i32, b as i32)
            }
            // EM_SETSEL
            0xb1 => {
                let (a, b) = (wp as i32, lp as i32);
                if a < 0 {
                    e.anchor = e.caret;
                } else {
                    let n = e.text.len();
                    e.anchor = (a as usize).min(n);
                    e.caret = if b < 0 { n } else { (b as usize).min(n) };
                }
                follow(cpu, hwnd);
                redraw();
                1
            }
            0xb7 => {
                follow(cpu, hwnd); // EM_SCROLLCARET
                1
            }
            0xb8 => e.modified.into(), // EM_GETMODIFY
            0xb9 => {
                e.modified = wp != 0;
                0
            }
            0xba => e.lines() as u32, // EM_GETLINECOUNT
            0xbb => {
                // EM_LINEINDEX
                let ln = if wp as i32 == -1 { e.line_of(e.caret) } else { wp as i32 };
                e.line_start(ln) as u32
            }
            0xc1 => e.line_len(e.line_start(e.line_of(wp as usize))) as u32, // EM_LINELENGTH
            0xc9 => e.line_of(wp as usize) as u32,                          // EM_LINEFROMCHAR
            0xce => e.top_line as u32,                                      // EM_GETFIRSTVISIBLELINE
            // EM_GETLINE: the buffer's first word is its size
            0xc4 => {
                let s = e.line_start(wp as i32);
                let n = e.line_len(s).min(ld16(lp).into());
                bytes(lp, n).copy_from_slice(&e.text[s..s + n]);
                n as u32
            }
            0xc2 => {
                replace(cpu, hwnd, cstr(lp).unwrap_or_default(), false); // EM_REPLACESEL
                0
            }
            0xc5 => {
                e.limit = if wp != 0 { wp } else { 0x7fff_fffe }; // EM_LIMITTEXT
                0
            }
            0xd5 => e.limit, // EM_GETLIMITTEXT
            // EM_CANUNDO, EM_UNDO, EM_SETMARGINS
            0xc6 | 0xc7 | 0xd3 => 0,
            0xcc => {
                e.password = wp as u8; // EM_SETPASSWORDCHAR
                redraw();
                0
            }
            0xcf => {
                // EM_SETREADONLY
                set_style(hwnd, if wp != 0 { style(hwnd) | 0x800 } else { style(hwnd) & !0x800 });
                redraw();
                1
            }
            // WM_CUT, WM_PASTE, WM_CLEAR
            0x300 | 0x302 | 0x303 => {
                if msg != 0x302 && style(hwnd) & 0x800 == 0 {
                    replace(cpu, hwnd, b"", true);
                }
                0
            }
            _ => default_proc(cpu, hwnd, msg, wp, lp),
        }
    }
}
