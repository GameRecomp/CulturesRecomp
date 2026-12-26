// SPDX-License-Identifier: MIT
//! A button of the program's own in the games' menus, which opens its settings. On the C2
//! engine it is the third on the options window's "General" page, below "Exit Game" and
//! "Restart Game", made as they are with the engine's own functions; its command is one the
//! window does not know, seen where the window hears it. The addresses are in the manifests
//! (`[binary.patch] points`) and here.
//!
//! Cultures 1 lays the pages of a mission's window out from tables (see `options`): the button
//! is an entry of the main page's table, in the place "Screen resolutions" left free, and its
//! text is given where the page fetches an entry's.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};

use rc_runtime::cpu::{Cpu, EAX, EBP, ECX, ESI, ESP};
use rc_runtime::{dispatch, imports, mem, vm};

/// Where a build hears a command and has added "Restart Game", and its functions: `new`, the
/// text of a number, the button's constructor, the window's "add".
#[derive(Clone, Copy)]
struct Build {
    /// Where the page lays out its first button.
    first: u32,
    command: u32,
    added: u32,
    new: u32,
    ctor: u32,
    add: u32,
}

const fn build(
    first: u32,
    command: u32,
    added: u32,
    new: u32,
    _text: u32,
    ctor: u32,
    add: u32,
) -> Build {
    Build {
        first,
        command,
        added,
        new,
        ctor,
        add,
    }
}

const BUILDS: [Build; 13] = [
    build(
        0x004a_f3b7,
        0x004a_d55a,
        0x004a_f448,
        0x004d_0d2d,
        0x004c_cdf7,
        0x004a_6bf5,
        0x0046_c06f,
    ), // cultures2 Cultures2.exe e3ba0b22
    build(
        0x004a_f38a,
        0x004a_d52d,
        0x004a_f41b,
        0x004c_ffbd,
        0x004c_c07b,
        0x004a_6be3,
        0x0046_c00c,
    ), // cultures2 Cultures2MP.exe 01beaa31
    build(
        0x004c_18c7,
        0x004b_fa55,
        0x004c_1965,
        0x004e_5ddd,
        0x004e_1e27,
        0x004b_8da2,
        0x0047_85b1,
    ), // eighthwonder Game.exe 7ea1ff9d
    build(
        0x004b_fbda,
        0x004b_dd81,
        0x004b_fc78,
        0x004e_281d,
        0x004d_e879,
        0x004b_7182,
        0x0047_743a,
    ), // eighthwonder GameMp.exe bdf07c34
    build(
        0x004b_c2e7,
        0x004b_a48e,
        0x004b_c385,
        0x004d_f7bd,
        0x004d_b825,
        0x004b_36ee,
        0x0047_4818,
    ), // northland Game.exe 538fce0d
    build(
        0x004b_caa2,
        0x004b_ac49,
        0x004b_cb40,
        0x004d_ee1d,
        0x004d_ae7f,
        0x004b_3eec,
        0x0047_4ff8,
    ), // northland GameMp.exe 698539de
    build(
        0x004c_291c,
        0x004c_0aaa,
        0x004c_29ba,
        0x004e_7efd,
        0x004e_3f3a,
        0x004b_9dbb,
        0x0047_947e,
    ), // saga Game.exe 1ac4f291
    build(
        0x004c_2880,
        0x004c_0a0e,
        0x004c_291e,
        0x004e_5b5d,
        0x004e_1b9c,
        0x004b_9d1f,
        0x0047_93be,
    ), // saga GameMp.exe 5a3c57c0
    build(
        0x004c_0600,
        0x004b_e7a7,
        0x004c_069e,
        0x004e_55bd,
        0x004e_1604,
        0x004b_7ba4,
        0x0047_7d18,
    ), // saga GameSaga.exe a712d51a
    build(
        0x004c_184b,
        0x004b_f9d9,
        0x004c_18e9,
        0x004e_498d,
        0x004e_09d5,
        0x004b_8d0a,
        0x0047_8560,
    ), // 8th_wonder_german GameMp.exe f3d97155
    build(
        0x004b_fc7f,
        0x004b_de26,
        0x004b_fd1d,
        0x004e_3c3d,
        0x004d_fc99,
        0x004b_720a,
        0x0047_74c2,
    ), // 8th_wonder_spanish Game.exe 5d0c5751
    build(
        0x004b_fbda,
        0x004b_dd81,
        0x004b_fc78,
        0x004e_281d,
        0x004d_e879,
        0x004b_7182,
        0x0047_743a,
    ), // 8th_wonder_spanish GameMp.exe 0488895e
    build(
        0x004b_c236,
        0x004b_a3dd,
        0x004b_c2d4,
        0x004d_e3ad,
        0x004d_a411,
        0x004b_365f,
        0x0047_47a8,
    ), // northland_german GameMp.exe c2657bcf
];

/// The page's three buttons start this much higher than its two did, to sit in its middle.
const RAISED: u32 = 0x36;
/// The space below a button; the engine leaves less below its last one.
const GAP: u32 = 0x24;
const LAST_GAP: u32 = 0x10;

/// Where the first button of the page being built was put.
static TOP: AtomicU32 = AtomicU32::new(0);
/// The "General" page is being built. All pages end where the third button is added.
static GENERAL: AtomicBool = AtomicBool::new(false);

/// The button's command; the engine's "Exit Game" and "Restart Game" are 0x32c8 and 0x32c9.
const COMMAND: u32 = 0x32ca;
/// What a button sends with its command.
const CLICKED: u32 = 0x800;
/// The size of the engine's button object.
const BUTTON: u32 = 0x60;
/// Where the page lays out its rectangle (x, y, width, height), below `ebp`.
const RECT: u32 = 0x10;

static LABEL: OnceLock<&'static str> = OnceLock::new();

/// The button's text in the game's language, by the variant's code.
pub fn set_language(code: &str) {
    let label = match code {
        "de" => "Recomp Optionen",
        "es" => "Opciones Recomp",
        "fr" => "Options Recomp",
        "it" => "Opzioni Recomp",
        "pl" => "Opcje Recomp",
        _ => "Recomp Options",
    };
    let _ = LABEL.set(label);
}

/// The label as a string of the program's.
fn guest_label() -> u32 {
    static AT: OnceLock<u32> = OnceLock::new();
    *AT.get_or_init(|| {
        let text = LABEL.get().copied().unwrap_or("Recomp Options");
        let at = vm::heap_alloc(0, text.len() as u32 + 1, true);
        for (i, b) in text.bytes().enumerate() {
            mem::st8(at + i as u32, b);
        }
        at
    })
}

/// Make the button and add it to the window `esi`, in the rectangle laid out next.
///
/// # Safety
/// `c` is the calling guest thread's CPU, in the page's function.
unsafe fn make(c: *mut Cpu, b: Build) {
    let registers = (*c).r;
    // `new` is cdecl: its argument is ours to take off the stack.
    imports::call_guest(c, b.new, &[BUTTON]);
    let button = (*c).r[EAX];
    (*c).r = registers;
    if button != 0 {
        let window = registers[ESI];
        let rect = registers[EBP].wrapping_sub(RECT);
        // Both are methods: the object in `ecx`, their arguments theirs to take off.
        (*c).r[ECX] = button;
        imports::call_guest(c, b.ctor, &[rect, guest_label(), COMMAND, window]);
        (*c).r = registers;
        (*c).r[ECX] = window;
        imports::call_guest(c, b.add, &[button]);
        (*c).r = registers;
    }
    debug_assert_eq!((*c).r[ESP], registers[ESP]);
}

unsafe extern "C" fn first(c: *mut Cpu) {
    let y = (*c).r[EBP].wrapping_sub(RECT - 4);
    let top = mem::ld32(y).wrapping_sub(RAISED);
    mem::st32(y, top);
    TOP.store(top, Relaxed);
    GENERAL.store(true, Relaxed);
}

unsafe extern "C" fn added(c: *mut Cpu) {
    if !GENERAL.swap(false, Relaxed) {
        return;
    }
    if let Some(&b) = BUILDS.iter().find(|b| b.added == (*c).eip) {
        let rect = (*c).r[EBP].wrapping_sub(RECT);
        let (y, height) = (mem::ld32(rect + 4), mem::ld32(rect + 12));
        // After "Restart Game" (left out in a multiplayer game) the same space as above it.
        if y.wrapping_sub(TOP.load(Relaxed)) > height + GAP {
            mem::st32(rect + 4, y + GAP - LAST_GAP);
        }
        make(c, b);
    }
}

unsafe extern "C" fn command(c: *mut Cpu) {
    let c = &*c;
    let argument = |n: u32| mem::ld32(c.r[ESP] + 4 * n);
    if argument(1) == CLICKED && argument(2) == COMMAND {
        rc_platform::request_menu();
    }
}

/// Cultures 1's command of the button: beyond those of its window.
const C1_COMMAND: u32 = 0xc4f0;
/// The last button of the main page before the line: "Music options".
const C1_AFTER: u32 = 0xc355;
/// The flag of an event that is a click, in the handler's first argument.
const C1_CLICK: u32 = 0x4_0000;
/// The handler of the window's commands and where an entry's text has been fetched: GOG, Gold.
const C1: [(u32, u32); 2] = [(0x0043_daa0, 0x0043_d57c), (0x0043_e253, 0x0043_dd2f)];

/// Put the button into the main page's entries (eight words each: the third the command, the
/// seventh the space below), in a table that has room for one more.
pub fn c1_entry(entries: &mut Vec<[u32; 8]>) {
    let Some(at) = entries.iter().position(|e| e[2] == C1_AFTER) else {
        return;
    };
    let mut ours = entries[at];
    ours[2] = C1_COMMAND;
    entries[at][6] = 0; // the space comes below ours
    entries.insert(at + 1, ours);
}

/// The entry is `esi`, its text just fetched in `eax`.
unsafe extern "C" fn c1_text(c: *mut Cpu) {
    let c = &mut *c;
    if mem::ld32(c.r[ESI] + 8) == C1_COMMAND {
        c.r[EAX] = guest_label();
    }
}

unsafe extern "C" fn c1_command(c: *mut Cpu) {
    let c = &*c;
    let argument = |n: u32| mem::ld32(c.r[ESP] + 4 * n);
    if argument(1) & C1_CLICK != 0 && argument(2) == C1_COMMAND {
        rc_platform::request_menu();
    }
}

pub fn register_cultures1() {
    for (handler, text) in C1 {
        dispatch::on_point(handler, c1_command);
        dispatch::on_point(text, c1_text);
    }
}

pub fn register() {
    for b in BUILDS {
        dispatch::on_point(b.first, first);
        dispatch::on_point(b.added, added);
        dispatch::on_point(b.command, command);
    }
}
