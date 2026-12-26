// SPDX-License-Identifier: MIT
//! Where the games on the Cultures 2 engine draw a field that is being typed into (the player's
//! name, the host's address, the chat): its place on the screen is given to the system, whose
//! on-screen keyboard opens when the field is tapped.
//!
//! The engine has one kind of field, which measures the text up to the caret each time it is
//! drawn. The points are behind those calls (`[binary.patch] points`): the field's top and
//! height are then on the stack, and its left edge is a constant of the code.

use std::sync::{Mutex, PoisonError};

use rc_runtime::cpu::{Cpu, ECX, ESP};
use rc_runtime::{clock, dispatch, mem};

/// (the point, the text's left edge)
const FIELDS: [(u32, i32); 26] = [
    (0x004b3c86, 14), // Cultures 2
    (0x004b4609, 10), // Cultures 2
    (0x004bf101, 60), // Cultures 2
    (0x004c0e66, 14), // Northland
    (0x004c1845, 10), // Northland
    (0x004c4543, 66), // Cultures 2
    (0x004c4639, 66), // Cultures 2
    (0x004c4f18, 14), // Cultures 2
    (0x004c547d, 14), // 8th Wonder, Spanish
    (0x004c5e01, 14), // the Saga
    (0x004c5e5c, 10), // 8th Wonder, Spanish
    (0x004c67e0, 10), // the Saga
    (0x004c72e7, 14), // 8th Wonder
    (0x004c7cbe, 10), // 8th Wonder
    (0x004d30b3, 66), // Northland
    (0x004d31b2, 66), // Northland
    (0x004d3e38, 14), // Northland
    (0x004d763c, 66), // 8th Wonder, Spanish
    (0x004d773b, 66), // 8th Wonder, Spanish
    (0x004d83c1, 14), // 8th Wonder, Spanish
    (0x004d89af, 66), // the Saga
    (0x004d8aae, 66), // the Saga
    (0x004d96d8, 66), // 8th Wonder
    (0x004d9734, 14), // the Saga
    (0x004d97ce, 66), // 8th Wonder
    (0x004da48b, 14), // 8th Wonder
];

/// A field is wide enough for what these games let one type.
const WIDTH: i32 = 360;
/// Not drawn for this long: the field is gone.
const GONE_MS: u64 = 400;

/// The field shown and when it was last drawn.
type Field = (i32, i32, i32, i32);
static SHOWN: Mutex<Option<(Field, u64)>> = Mutex::new(None);

unsafe extern "C" fn drawn(c: *mut Cpu) {
    let c = &*c;
    let Some(&(_, left)) = FIELDS.iter().find(|f| f.0 == c.eip) else {
        return;
    };
    let (top, height) = (mem::ld32(c.r[ESP]) as i32, mem::ld32(c.r[ESP] + 4) as i32);
    if !(8..=64).contains(&height) {
        return;
    }
    show((left - 4, top - 4, WIDTH, height + 8));
}

/// Cultures 1: the draw method of its input widgets (the player's name, the chat) and their
/// class, in GOG (EN, DE) and Gold. The widget keeps its own rectangle.
const C1: [(u32, u32); 2] = [(0x0047_9599, 0x004a_6b84), (0x0047_a4e1, 0x004a_7bc8)];

unsafe extern "C" fn drawn_c1(c: *mut Cpu) {
    let c = &*c;
    let widget = c.r[ECX];
    if !C1
        .iter()
        .any(|&(at, class)| at == c.eip && mem::ld32(widget) == class)
    {
        return;
    }
    let word = |at| mem::ld32(widget + at) as i32;
    let field = (word(4), word(8), word(0xc), word(0x10));
    if field.2 > 0 && field.3 > 0 {
        show(field);
    }
}

/// The field is on the screen now.
fn show(field: Field) {
    let mut shown = SHOWN.lock().unwrap_or_else(PoisonError::into_inner);
    if shown.is_none_or(|(before, _)| before != field) {
        eprintln!(
            "text field at {},{} {}x{}",
            field.0, field.1, field.2, field.3
        );
        rc_platform::text_input(Some(field));
    }
    *shown = Some((field, clock::peek_ms()));
}

/// Called every round of the main loop: forget a field no longer drawn.
pub fn tick() {
    let mut shown = SHOWN.lock().unwrap_or_else(PoisonError::into_inner);
    if shown.is_some_and(|(_, at)| clock::peek_ms().saturating_sub(at) > GONE_MS) {
        *shown = None;
        rc_platform::text_input(None);
    }
}

pub fn register() {
    for (at, _) in FIELDS {
        dispatch::on_point(at, drawn);
    }
}

pub fn register_cultures1() {
    for (at, _) in C1 {
        dispatch::on_point(at, drawn_c1);
    }
}
