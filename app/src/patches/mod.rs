// SPDX-License-Identifier: MIT
//! Where this project changes what the games do, each in a file of its own, with the addresses
//! for the lifter under `[binary.patch]` in the games' manifests. How each was found is in
//! docs/RESEARCH.md ("Resolutions").

mod button;
mod c2engine;
mod cultures1;
mod fields;
mod fixes;
mod options;
mod pictures;
mod sprites;
mod touch;
mod tweaks;
mod tweaks_table;
mod zoom;

pub use button::set_language;

/// The patches of the games on the Cultures 2 engine (Cultures 2, Northland, 8th Wonder, the
/// Saga).
pub fn c2engine() {
    c2engine::resolution();
    options::c2engine();
    pictures::register();
    button::register();
    fixes::register();
    tweaks::register();
    zoom::register();
    touch::register();
    sprites::register();
    fields::register();
}

pub fn cultures1() {
    cultures1::resolution();
    cultures1::cursor();
    options::cultures1();
    button::register_cultures1();
    fields::register_cultures1();
    cultures1::wheel();
    touch::register_cultures1();
    pictures::register_cultures1();
}
