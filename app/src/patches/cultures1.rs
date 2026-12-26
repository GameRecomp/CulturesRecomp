// SPDX-License-Identifier: MIT
//! Cultures 1's patches.
//!
//! **Resolution.** The game's two lists of resolutions (Graphic Options in the main menu,
//! "Screen resolutions" in a mission) offer "Window x1" to "Window x3" first, the size of the
//! window divided by that factor, and only 16-bit modes (hle/ddraw lists no 8-bit ones). The
//! choice is settings.ini's `resolution` both ways: it is what the lists show chosen, and
//! choosing in a list stores it. While a mission plays at a window size, the game changes its
//! mode when the window does. The menus keep their 800x600 (640x480 for the intro).
//!
//! In the game's terms a window entry is a mode of width 0 and height 1 to 5 (the factor), 16
//! bits:
//!
//! - the mode table (0xb8 into the application object: the count at +0xc, 12-byte entries of
//!   width, height and depth from +0x10), filled once from EnumDisplayModes, gets the five
//!   entries first;
//! - the settings (read from the registry into an object: the width at +0x11, the height at
//!   +0x13, the depth at +0x15, 16-bit) get the choice of settings.ini before the game checks
//!   them, and a window entry passes that check;
//! - every mode change goes through one function (application object; width, height, depth, a
//!   flag: 1 skips the check against the table and the desktop): at its start a window entry
//!   becomes the window's size, and 8 bits become 16;
//! - the places that write an entry's label get "Window x1.5" written over theirs;
//! - in a mission (the dword at `mission` is 1) the main loop, between messages and the frame,
//!   calls that function when the window's size has stayed different for a moment.
//!
//! **Wheel.** The game can zoom the map with the mouse wheel but comes set to change the
//! perspective with it ("MouseWheel Usage" in its options). The first time, it is set to zoom; a
//! point at the check of that value, after it was read from the registry, does it. The wheel
//! turned up then zooms in, as in the other games (the game's own way round is the other one):
//! a point where the map takes the wheel turns the sign.
//!
//! **Cursor.** The system's mouse pointer instead of the one the game draws (settings.ini
//! `hardware_cursor`, on by default). The game's "Hardware Mouse" registry value chooses; GOG's
//! installer writes 0. The point is just after the game asked the registry for it (eax: the
//! result, [ebp-4]: the value): it makes the answer "found, 1", so the game switches to the
//! system's pointer itself.

use rc_runtime::cpu::{Cpu, EAX, EBP, ECX, EDI, ESI, ESP};
use rc_runtime::{clock, dispatch, imports, mem};
use std::sync::Mutex;

struct Build {
    /// esi: the settings object
    settings_read: u32,
    /// After the game checked them against the mode table: al.
    checked: u32,
    /// The mode change function (thiscall, 4 arguments).
    change: u32,
    /// After EnumDisplayModes: edi is the mode table.
    enumerated: u32,
    /// After the label's sprintf: [ebp-0x1c] is the entry's height.
    label_mission: u32,
    /// After the label's sprintf: edi+0x10 is the entry.
    label_menu: u32,
    /// The same in "Screen resolutions" (its sprintf's arguments still on the stack).
    label_screen: u32,
    /// The main loop, after the messages.
    mainloop: u32,
    /// The mission list's call of the mode change.
    click: u32,
    /// A mission starts: the settings object is read next.
    start: u32,
    /// The settings object.
    settings: u32,
    /// The application object.
    app: u32,
    /// 1 while a mission plays.
    mission: u32,
}

const BUILDS: [Build; 2] = [
    // GOG EN, DE
    Build {
        settings_read: 0x0046_6c24,
        checked: 0x0046_6c3d,
        change: 0x0046_2f21,
        enumerated: 0x0049_3597,
        label_mission: 0x0046_4522,
        label_menu: 0x0046_d937,
        label_screen: 0x0043_d378,
        mainloop: 0x0049_7e4b,
        click: 0x0046_43e8,
        start: 0x0045_1fed,
        settings: 0x004b_cb88,
        app: 0x004b_d878,
        mission: 0x004b_e1b0,
    },
    // Gold DE
    Build {
        settings_read: 0x0046_7712,
        checked: 0x0046_772b,
        change: 0x0046_39ff,
        enumerated: 0x0049_44f7,
        label_mission: 0x0046_4fe8,
        label_menu: 0x0046_e7bd,
        label_screen: 0x0043_db2b,
        mainloop: 0x0049_8dab,
        click: 0x0046_4eae,
        start: 0x0045_27bd,
        settings: 0x004b_def8,
        app: 0x004b_ebe8,
        mission: 0x004b_f528,
    },
];

/// The window factors, in tenths, by the entry's height (1 to 5).
const FACTORS: [i32; 5] = [10, 15, 20, 25, 30];
const NFACTORS: u32 = 5;
/// Entries the game's table holds.
const TABLE_MAX: u32 = 0x50;
/// How long the window keeps a new size before the mode follows.
const SETTLE_MS: u64 = 300;

struct State {
    /// What the settings object held when this patch last wrote it (or saw a choice stored): a
    /// different value there is a choice made in the main menu's list.
    known: Option<(u16, u16)>,
    /// A window size waiting to settle, and since when.
    pending: Option<((i32, i32), u64)>,
}

static STATE: Mutex<State> = Mutex::new(State {
    known: None,
    pending: None,
});

fn state() -> std::sync::MutexGuard<'static, State> {
    STATE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn build(eip: u32, field: fn(&Build) -> u32) -> Option<&'static Build> {
    BUILDS.iter().find(|b| field(b) == eip)
}

fn is_entry(w: u32, h: u32) -> bool {
    w == 0 && (1..=NFACTORS).contains(&h)
}

/// The window entry (1 to 5) settings.ini chooses.
fn window_entry() -> Option<u32> {
    let d = rc_platform::display_get();
    if d.game_w != -1 {
        return None;
    }
    let scale = if d.game_scale >= 10 { d.game_scale } else { 10 };
    (1..=NFACTORS).min_by_key(|&k| (scale - FACTORS[k as usize - 1]).abs())
}

/// The size of window entry `k`.
fn entry_size(k: u32) -> Option<(i32, i32)> {
    let was = rc_platform::display_get();
    let mut d = was;
    (d.game_w, d.game_h, d.game_scale) = (-1, -1, FACTORS[k as usize - 1]);
    rc_platform::display(&d);
    let size = rc_platform::game_size();
    rc_platform::display(&was);
    size
}

/// An entry's label, in the language of the install.
fn write_label(at: u32, k: u32) {
    let german = crate::shell::language() == Some("Deutsch");
    let word = if german { "Fenster" } else { "Window" };
    let f = FACTORS[k as usize - 1];
    let label = if f % 10 != 0 {
        let comma = if german { ',' } else { '.' };
        format!("{word} x{}{comma}{}", f / 10, f % 10)
    } else {
        format!("{word} x{}", f / 10)
    };
    let bytes = label.as_bytes();
    let n = bytes.len().min(0x3f);
    // SAFETY: the label's buffer on the guest's stack, of 0x40 bytes at least.
    let d = unsafe { mem::slice(at, n + 1) };
    d[..n].copy_from_slice(&bytes[..n]);
    d[n] = 0;
}

/// Store a choice of the game's (a window entry, or a size) as settings.ini's resolution.
fn choose(w: u32, h: u32) {
    let mut d = rc_platform::display_get();
    let chosen = if is_entry(w, h) {
        (-1, -1, FACTORS[h as usize - 1])
    } else if w != 0 && h != 0 {
        (w as i32, h as i32, d.game_scale)
    } else {
        return;
    };
    if (d.game_w, d.game_h, d.game_scale) == chosen {
        return;
    }
    (d.game_w, d.game_h, d.game_scale) = chosen;
    rc_platform::display(&d);
    rc_platform::display_store();
}

/// settings.ini's choice into the settings object at `s`.
fn put_settings(s: u32) {
    let d = rc_platform::display_get();
    if let Some(k) = window_entry() {
        mem::st16(s + 0x11, 0);
        mem::st16(s + 0x13, k as u16);
    } else if let Some((w, h)) = rc_platform::game_size().filter(|_| d.game_w != 0) {
        mem::st16(s + 0x11, w as u16);
        mem::st16(s + 0x13, h as u16);
    }
    if d.game_w != 0 || mem::ld16(s + 0x15) == 8 {
        mem::st16(s + 0x15, 16);
    }
    state().known = Some((mem::ld16(s + 0x11), mem::ld16(s + 0x13)));
}

/// The settings object, if the game never read the registry into it (the Gold CD's installer
/// writes no settings, and the game keeps its defaults): settings.ini's choice, once. Then a
/// choice made in a list is stored.
fn sync_settings(b: &Build, init: bool) {
    if init && state().known.is_none() {
        put_settings(b.settings);
    }
    let now = (mem::ld16(b.settings + 0x11), mem::ld16(b.settings + 0x13));
    let before = state().known;
    if before != Some(now) {
        if before.is_some() {
            choose(now.0.into(), now.1.into());
        }
        state().known = Some(now);
    }
}

unsafe extern "C" fn settings_read(c: *mut Cpu) {
    put_settings((&*c).r[ESI]);
}

/// The game's check of the settings (in the table, and in the desktop's depth unless 8 bits, no
/// larger than the desktop): a window entry passes, and so does any 16-bit size (the lists have
/// nothing else now; DirectDraw sets any), rather than giving way to 800x600.
unsafe extern "C" fn checked(c: *mut Cpu) {
    let c = &mut *c;
    let Some(b) = build(c.eip, |b| b.checked) else {
        return;
    };
    let v = |at| u32::from(mem::ld16(b.settings + at));
    let (w, h, bpp) = (v(0x11), v(0x13), v(0x15));
    if is_entry(w, h) || (bpp == 16 && w >= 640 && h >= 480) {
        c.r[EAX] = (c.r[EAX] & !0xff) | 1;
    }
}

/// The mode table: the window entries first, and a size of settings.ini's that the list lacks.
unsafe extern "C" fn enumerated(c: *mut Cpu) {
    let t = (&*c).r[EDI];
    let mut n = mem::ld32(t + 0xc).min(TABLE_MAX - NFACTORS - 1);
    let old = mem::slice(t + 0x10, 12 * n as usize).to_vec();
    mem::slice(t + 0x10 + 12 * NFACTORS, old.len()).copy_from_slice(&old);
    let entry = |i: u32, w: u32, h: u32| {
        mem::st32(t + 0x10 + 12 * i, w);
        mem::st32(t + 0x14 + 12 * i, h);
        mem::st32(t + 0x18 + 12 * i, 16);
    };
    for k in 0..NFACTORS {
        entry(k, 0, k + 1);
    }
    n += NFACTORS;
    let chosen = rc_platform::game_size().filter(|_| rc_platform::display_get().game_w > 0);
    if let Some((w, h)) = chosen {
        let listed = (0..n).any(|i| {
            mem::ld32(t + 0x10 + 12 * i) == w as u32 && mem::ld32(t + 0x14 + 12 * i) == h as u32
        });
        if !listed {
            entry(n, w as u32, h as u32);
            n += 1;
        }
    }
    mem::st32(t + 0xc, n);
}

/// The start of the mode change: [esp+4] width, +8 height, +0xc depth, +0x10 flag.
unsafe extern "C" fn change(c: *mut Cpu) {
    let sp = (&*c).r[ESP];
    let (w, h) = (mem::ld32(sp + 4), mem::ld32(sp + 8));
    if let Some((ww, wh)) = is_entry(w, h).then(|| entry_size(h)).flatten() {
        mem::st32(sp + 4, ww as u32);
        mem::st32(sp + 8, wh as u32);
        mem::st32(sp + 0x10, 1); // not in the table, perhaps larger than the desktop it knew
        eprintln!("resolution: {ww}x{wh} (window entry {h})");
    }
    if mem::ld32(sp + 0xc) == 8 {
        mem::st32(sp + 0xc, 16);
    }
}

/// The mission list's call of the mode change (the entry's width, height and depth on the
/// stack): the choice is settings.ini's from now on, and the settings object's.
unsafe extern "C" fn click(c: *mut Cpu) {
    let c = &*c;
    let sp = c.r[ESP];
    let (w, h, bpp) = (mem::ld32(sp), mem::ld32(sp + 4), mem::ld32(sp + 8));
    choose(w, h);
    if let Some(b) = build(c.eip, |b| b.click) {
        mem::st16(b.settings + 0x11, w as u16);
        mem::st16(b.settings + 0x13, h as u16);
        mem::st16(b.settings + 0x15, bpp as u16);
        state().known = Some((w as u16, h as u16));
    }
}

unsafe extern "C" fn label_mission(c: *mut Cpu) {
    let ebp = (&*c).r[EBP];
    let p = mem::ld32(ebp - 0x1c); // the entry's height; the width before it
    let (w, h) = (mem::ld32(p - 4), mem::ld32(p));
    if is_entry(w, h) {
        write_label(ebp - 0x94, h);
    }
}

unsafe extern "C" fn label_menu(c: *mut Cpu) {
    let c = &*c;
    if let Some(b) = build(c.eip, |b| b.label_menu) {
        sync_settings(b, true); // a choice of the list, before the page is drawn again
    }
    let e = c.r[EDI] + 0x10;
    let (w, h) = (mem::ld32(e), mem::ld32(e + 4));
    if is_entry(w, h) {
        write_label(c.r[EBP] - 0xa8, h);
    }
}

/// sprintf(buffer, the text's "%d * %d pixel - %d bit color depth", width, height, depth)
unsafe extern "C" fn label_screen(c: *mut Cpu) {
    let c = &*c;
    let sp = c.r[ESP];
    let (w, h) = (mem::ld32(sp + 8), mem::ld32(sp + 12));
    let k = window_entry();
    if is_entry(w, h) {
        write_label(mem::ld32(sp), h);
        mem::st8(c.r[EBP] - 0x10, u8::from(k == Some(h))); // the page marks the mode in use
    } else if k.is_some() {
        mem::st8(c.r[EBP] - 0x10, 0); // a size the window has now, not the choice
    }
}

unsafe extern "C" fn start(c: *mut Cpu) {
    if let Some(b) = build((&*c).eip, |b| b.start) {
        sync_settings(b, true);
    }
}

/// The main loop: in a mission at a window size, follow the window.
unsafe extern "C" fn mainloop(cpu: *mut Cpu) {
    super::fields::tick();
    let c = &mut *cpu;
    let Some(b) = build(c.eip, |b| b.mainloop) else {
        return;
    };
    sync_settings(b, false); // a choice of the main menu's list, once the game has it
    if mem::ld32(b.mission) != 1 {
        state().pending = None;
        return;
    }
    let Some((k, size)) = window_entry().and_then(|k| Some((k, entry_size(k)?))) else {
        return;
    };
    let graphics = mem::ld32(b.app + 0x30);
    let display = if graphics != 0 {
        mem::ld32(graphics + 0xc)
    } else {
        0
    };
    let shown = display != 0
        && mem::ld32(display + 4) == size.0 as u32
        && mem::ld32(display + 8) == size.1 as u32;
    if display == 0 || shown {
        state().pending = None;
        return;
    }
    let now = clock::peek_ms();
    // (Read first: the lock of `match state().pending` would last through its arms, which
    // lock again.)
    let pending = state().pending;
    match pending {
        Some((pending, since)) if pending == size => {
            if now - since < SETTLE_MS {
                return;
            }
        }
        _ => {
            state().pending = Some((size, now));
            return;
        }
    }
    state().pending = None;
    // change(app; 0, k, 16, 0): the start of it makes the entry the window's size.
    let c = &mut *cpu;
    let registers = c.r;
    let flags = [c.cf, c.pf, c.af, c.zf, c.sf, c.of, c.df];
    c.r[ECX] = b.app;
    imports::call_guest(cpu, b.change, &[0, k, 16, 0]);
    let c = &mut *cpu;
    c.r = registers;
    [c.cf, c.pf, c.af, c.zf, c.sf, c.of, c.df] = flags;
}

pub fn resolution() {
    // The lists offer the window's size as their own entries.
    rc_hle::ddraw::rc_ddraw_list_settings_size(false);
    for b in &BUILDS {
        dispatch::on_point(b.settings_read, settings_read);
        dispatch::on_point(b.checked, checked);
        dispatch::on_point(b.change, change);
        dispatch::on_point(b.enumerated, enumerated);
        dispatch::on_point(b.label_mission, label_mission);
        dispatch::on_point(b.label_menu, label_menu);
        dispatch::on_point(b.label_screen, label_screen);
        dispatch::on_point(b.mainloop, mainloop);
        dispatch::on_point(b.click, click);
        dispatch::on_point(b.start, start);
    }
}

unsafe extern "C" fn hardware_mouse_read(c: *mut Cpu) {
    let c = &mut *c;
    if rc_platform::display_get().hardware_cursor {
        c.r[EAX] = 0; // ERROR_SUCCESS
        mem::st32(c.r[EBP] - 4, 1);
    }
}

/// The check of "MouseWheel Usage" just read, and where the map takes the wheel in zoom mode
/// (the notch at `[ebp+0x14]`); the value, per build.
const WHEEL: [(u32, u32, u32); 2] = [
    (0x0046_6eb7, 0x0040_fab1, 0x004b_cb94), // GOG EN, DE
    (0x0046_79a5, 0x0040_fb25, 0x004b_df04), // Gold DE
];
/// Its value for zooming.
const ZOOM: u32 = 1;

unsafe extern "C" fn wheel_usage(c: *mut Cpu) {
    let Some(&(_, _, usage)) = WHEEL.iter().find(|w| w.0 == (*c).eip) else {
        return;
    };
    let key = "HKLM\\SOFTWARE\\Funatics\\Cultures";
    if rc_hle::advapi32::set_once(key, "Recomp Wheel", "MouseWheel Usage", ZOOM) {
        mem::st32(usage, ZOOM);
    }
}

unsafe extern "C" fn wheel_turned(c: *mut Cpu) {
    let notch = (*c).r[EBP].wrapping_add(0x14);
    mem::st16(notch, (mem::ld16(notch) as i16).wrapping_neg() as u16);
}

pub fn wheel() {
    for (read, turned, _) in WHEEL {
        dispatch::on_point(read, wheel_usage);
        dispatch::on_point(turned, wheel_turned);
    }
}

pub fn cursor() {
    dispatch::on_point(0x0046_6b44, hardware_mouse_read); // GOG EN, DE
    dispatch::on_point(0x0046_7632, hardware_mouse_read); // Gold DE
}
