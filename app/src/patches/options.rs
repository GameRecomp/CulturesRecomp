// SPDX-License-Identifier: MIT
//! The games' own graphics options show the level of detail only: the resolution, the mouse
//! pointer and the rest are the settings menu's (F12). The points are in the manifests.
//!
//! The C2 engine builds its "Video" tab in code: an object per widget, filled, then added to the
//! window. The add method leaves alone a widget already marked as added, so marking the unwanted
//! ones hides them; the "Graphic Detail" group moves up to the first row.
//!
//! Cultures 1 lays its screens out from a data file: a factory makes a widget for every entry,
//! adds it to the screen if there is one, and keeps its address by name. The program reads the
//! values of its widgets when the screen is left, so an unwanted one has to exist: the factory
//! is shown none while it would add it, and gets it back to keep.
//!
//! The pages of the window in a mission are tables in the program, a heading and its buttons
//! one after the other: the unwanted ones are taken out of the tables.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};

use rc_runtime::cpu::{Cpu, EBP, EBX, EDI, ESP};
use rc_runtime::{dispatch, mem};

use super::button;

/// What a point of the C2 engine's Video tab does, in the order of each row below.
#[derive(Clone, Copy)]
enum Site {
    /// The first heading is added: keep its row, leave it out.
    Top,
    /// A widget is added: leave it out.
    Hide,
    /// The detail group's rows are about to be made: from the first row on.
    Move,
    /// The "Hardware" button is being made; it is added by code other tabs use too.
    Flag,
    /// That shared add: leave the widget out if it is the flagged one.
    Last,
}

const SITES: [Site; 8] = [
    Site::Top,
    Site::Hide,
    Site::Hide,
    Site::Move,
    Site::Hide,
    Site::Hide,
    Site::Flag,
    Site::Last,
];

/// The points of each program on the C2 engine.
const C2: [[u32; 8]; 13] = [
    [
        0x004a_ecd9,
        0x004a_ee06,
        0x004a_ee3f,
        0x004a_ee6b,
        0x004a_efd9,
        0x004a_f039,
        0x004a_f064,
        0x004a_f443,
    ], // cultures2 Cultures2.exe e3ba0b22
    [
        0x004a_ecac,
        0x004a_edd9,
        0x004a_ee12,
        0x004a_ee3e,
        0x004a_efac,
        0x004a_f00c,
        0x004a_f037,
        0x004a_f416,
    ], // cultures2 Cultures2MP.exe 01beaa31
    [
        0x004b_bc07,
        0x004b_bd33,
        0x004b_bd6c,
        0x004b_bd98,
        0x004b_bf06,
        0x004b_bf66,
        0x004b_bf91,
        0x004b_bb8c,
    ], // northland Game.exe 538fce0d
    [
        0x004b_c3c2,
        0x004b_c4ee,
        0x004b_c527,
        0x004b_c553,
        0x004b_c6c1,
        0x004b_c721,
        0x004b_c74c,
        0x004b_c347,
    ], // northland GameMp.exe 698539de
    [
        0x004b_bb56,
        0x004b_bc82,
        0x004b_bcbb,
        0x004b_bce7,
        0x004b_be55,
        0x004b_beb5,
        0x004b_bee0,
        0x004b_badb,
    ], // northland GameMp.exe c2657bcf
    [
        0x004c_11e6,
        0x004c_1313,
        0x004c_134c,
        0x004c_1378,
        0x004c_14e6,
        0x004c_1546,
        0x004c_1571,
        0x004c_116b,
    ], // eighthwonder Game.exe 7ea1ff9d
    [
        0x004b_f59f,
        0x004b_f6cb,
        0x004b_f704,
        0x004b_f730,
        0x004b_f89e,
        0x004b_f8fe,
        0x004b_f929,
        0x004b_f524,
    ], // eighthwonder Game.exe 5d0c5751
    [
        0x004b_f4fa,
        0x004b_f626,
        0x004b_f65f,
        0x004b_f68b,
        0x004b_f7f9,
        0x004b_f859,
        0x004b_f884,
        0x004b_f47f,
    ], // eighthwonder GameMp.exe bdf07c34
    [
        0x004c_116a,
        0x004c_1297,
        0x004c_12d0,
        0x004c_12fc,
        0x004c_146a,
        0x004c_14ca,
        0x004c_14f5,
        0x004c_10ef,
    ], // eighthwonder GameMp.exe f3d97155
    [
        0x004b_f4fa,
        0x004b_f626,
        0x004b_f65f,
        0x004b_f68b,
        0x004b_f7f9,
        0x004b_f859,
        0x004b_f884,
        0x004b_f47f,
    ], // eighthwonder GameMp.exe 0488895e
    [
        0x004c_223b,
        0x004c_2368,
        0x004c_23a1,
        0x004c_23cd,
        0x004c_253b,
        0x004c_259b,
        0x004c_25c6,
        0x004c_21c0,
    ], // saga Game.exe 1ac4f291
    [
        0x004b_ff20,
        0x004c_004c,
        0x004c_0085,
        0x004c_00b1,
        0x004c_021f,
        0x004c_027f,
        0x004c_02aa,
        0x004b_fea5,
    ], // saga GameSaga.exe a712d51a
    [
        0x004c_219f,
        0x004c_22cc,
        0x004c_2305,
        0x004c_2331,
        0x004c_249f,
        0x004c_24ff,
        0x004c_252a,
        0x004c_2124,
    ], // saga GameMp.exe 5a3c57c0
];

/// The widget's flag word, and the bit the add method sets and checks.
const WIDGET_FLAGS: u32 = 0x18;
const ADDED: u32 = 0x800;
/// Where the Video tab keeps the row it lays out, below `ebp`.
const ROW: u32 = 0xc;

static TOP_ROW: AtomicU32 = AtomicU32::new(0);
static FLAGGED: AtomicBool = AtomicBool::new(false);

/// Mark the widget about to be added (the call's argument) as added already.
fn leave_out(c: &Cpu) {
    let widget = mem::ld32(c.r[ESP]);
    if widget != 0 {
        let flags = widget + WIDGET_FLAGS;
        mem::st32(flags, mem::ld32(flags) | ADDED);
    }
}

unsafe extern "C" fn video_tab(c: *mut Cpu) {
    let c = &*c;
    let Some(at) = C2.iter().find_map(|p| p.iter().position(|&a| a == c.eip)) else {
        return;
    };
    let row = c.r[EBP].wrapping_sub(ROW);
    match SITES[at] {
        Site::Top => {
            TOP_ROW.store(mem::ld32(row), Relaxed);
            leave_out(c);
        }
        Site::Hide => leave_out(c),
        Site::Move => mem::st32(row, TOP_ROW.load(Relaxed)),
        Site::Flag => FLAGGED.store(true, Relaxed),
        Site::Last => {
            if FLAGGED.swap(false, Relaxed) {
                leave_out(c);
            }
        }
    }
}

/// Cultures 1's method that fills a widget from its layout entry: GOG and Gold.
const C1_FILL: [u32; 2] = [0x0047_671b, 0x0047_7669];

/// Its factory's branches, one for each kind of widget: where the widget just made is in `edi`
/// and about to be added, and where the branch goes on after adding. GOG.
const C1_BRANCHES: [(u32, u32); 7] = [
    (0x0047_3373, 0x0047_3391),
    (0x0047_3602, 0x0047_3620),
    (0x0047_36cb, 0x0047_36dd),
    (0x0047_370f, 0x0047_3721),
    (0x0047_37ab, 0x0047_37bd),
    (0x0047_38e8, 0x0047_38fa),
    (0x0047_397d, 0x0047_398f),
];
/// Gold's lie this much higher.
const GOLD_FACTORY: u32 = 0xf4f;

/// The widget kept out of its screen, until its branch goes on.
static KEPT: AtomicU32 = AtomicU32::new(0);

/// Its "Graphic Options" screen, but for the title and the level of detail.
const HIDDEN: [&str; 17] = [
    "Resolution Text",
    "Resolution Back",
    "ScrollSpeed Text",
    "Scroll Speed",
    "Scroll Speed - Text",
    "Scroll Speed + Text",
    "Brightness Text",
    "Brightness",
    "Brightness - Text",
    "Brightness + Text",
    "Mousewheel Text",
    "Mousewheel Tilt",
    "Mousewheel Zoom",
    "Mousewheel None",
    "Hardware Mouse Text",
    "Hardware Mouse On",
    "Hardware Mouse Off",
];

/// The list of resolutions stays on the screen, which cannot be left without it, but with no
/// size, in the bottom right corner: it shows no line, its arrows are drawn off the screen, and its
/// scroll bar is left out.
const EMPTY: &str = "Resolution Listbox";
/// The bottom right corner of the screen the menus are laid out for.
const CORNER: (u32, u32) = (800, 600);
/// Where a list has made its scroll bar (`ebx` the list) and jumps past adding it if there is
/// none: GOG, Gold.
const C1_SCROLL_BAR: [u32; 2] = [0x0047_a3b1, 0x0047_b2f9];

/// The level of detail, moved to the middle of the screen: its label and its wheel.
const CENTRED: [(&str, u32); 2] = [("Detail Level Text", 300), ("Detail Level", 420)];

/// Where a widget keeps its name, and a layout entry the widget's left edge.
const NAME: u32 = 0x68;
const LEFT: u32 = 0x104;
const TOP: u32 = 0x108;
const WIDTH: u32 = 0x10c;
const HEIGHT: u32 = 0x110;

fn name_at(at: u32) -> Vec<u8> {
    (0..32)
        .map(|i| mem::ld8(at + i))
        .take_while(|&b| b != 0)
        .collect()
}

/// The pages of a mission's window with something graphical on them (the main page and
/// "Settings"), by the command of their first button: GOG, Gold.
const PAGES: [(u32, u32); 4] = [
    (0x004b_12e8, 0xc351),
    (0x004b_1528, 0xc411),
    (0x004b_25b0, 0xc351),
    (0x004b_27f0, 0xc411),
];
/// Their buttons to take out: "Screen resolutions", the two for the brightness and the two for
/// the mouse pointer. The level of detail stays.
const COMMANDS: [u32; 5] = [0xc357, 0xc41d, 0xc41e, 0xc418, 0xc419];

/// The first button of the main page: "Load".
const MAIN_PAGE: u32 = 0xc351;

/// A page's entry: eight words; the first byte 1 for a heading, the third the command.
const ENTRY: u32 = 32;

/// Take the buttons of `COMMANDS` out of the page at `page`, and a heading left without any.
fn trim(page: u32) {
    let mut entries = Vec::new();
    for i in 0..64 {
        let at = page + i * ENTRY;
        let words: [u32; 8] = std::array::from_fn(|k| mem::ld32(at + 4 * k as u32));
        if words[2] == 0 && words[0] & 0xff == 0 {
            entries.push(words); // the end
            break;
        }
        entries.push(words);
    }
    let heading = |e: &[u32; 8]| e[0] & 0xff == 1;
    let dropped = |e: &[u32; 8]| !heading(e) && COMMANDS.contains(&e[2]);
    let main = entries.get(1).is_some_and(|e| e[2] == MAIN_PAGE);
    let mut kept = Vec::new();
    for (i, entry) in entries.iter().enumerate() {
        let mut under = entries[i + 1..]
            .iter()
            .take_while(|e| !heading(e) && e[2] != 0)
            .peekable();
        let emptied = heading(entry) && under.peek().is_some() && under.all(dropped);
        if !dropped(entry) && !emptied {
            kept.push(*entry);
        }
    }
    // The settings button takes the place one of the taken-out buttons left.
    if main && kept.len() < entries.len() {
        button::c1_entry(&mut kept);
    }
    for (i, words) in kept.iter().enumerate() {
        for (k, &w) in words.iter().enumerate() {
            mem::st32(page + i as u32 * ENTRY + 4 * k as u32, w);
        }
    }
}

/// Once the program is loaded (its first widget is being made).
fn trim_pages() {
    static DONE: AtomicBool = AtomicBool::new(false);
    if DONE.swap(true, Relaxed) {
        return;
    }
    for (page, first) in PAGES {
        // The page of this build: its second entry is the button named.
        if mem::ld32(page + ENTRY + 8) == first {
            trim(page);
        }
    }
}

unsafe extern "C" fn layout_entry(c: *mut Cpu) {
    trim_pages();
    let entry = mem::ld32((*c).r[ESP] + 4);
    let name = name_at(entry);
    if let Some(&(_, left)) = CENTRED.iter().find(|w| w.0.as_bytes() == name) {
        mem::st32(entry + LEFT, left);
    } else if name == EMPTY.as_bytes() {
        mem::st32(entry + LEFT, CORNER.0);
        mem::st32(entry + TOP, CORNER.1);
        mem::st32(entry + WIDTH, 0);
        mem::st32(entry + HEIGHT, 0);
    }
}

unsafe extern "C" fn made(c: *mut Cpu) {
    let widget = (*c).r[EDI];
    if widget != 0 {
        let name = name_at(widget + NAME);
        if HIDDEN.iter().any(|h| h.as_bytes() == name) {
            KEPT.store(widget, Relaxed);
            (*c).r[EDI] = 0;
        }
    }
}

unsafe extern "C" fn added(c: *mut Cpu) {
    let widget = KEPT.swap(0, Relaxed);
    if widget != 0 {
        (*c).r[EDI] = widget;
    }
}

unsafe extern "C" fn scroll_bar(c: *mut Cpu) {
    let c = &mut *c;
    if name_at(c.r[EBX] + NAME) == EMPTY.as_bytes() {
        c.zf = 1; // as if there were none
    }
}

pub fn cultures1() {
    for at in C1_SCROLL_BAR {
        dispatch::on_point(at, scroll_bar);
    }
    for at in C1_FILL {
        dispatch::on_point(at, layout_entry);
    }
    for shift in [0, GOLD_FACTORY] {
        for (before, after) in C1_BRANCHES {
            dispatch::on_point(before + shift, made);
            dispatch::on_point(after + shift, added);
        }
    }
}

pub fn c2engine() {
    for at in C2.iter().flatten() {
        dispatch::on_point(*at, video_tab);
    }
}
