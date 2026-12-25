// SPDX-License-Identifier: MIT
//! The games in a browser. One module serves the page (`page`) and its worker (`worker`): the
//! worker adds a game from its GOG installer or zip (rc-convert), stores its files in the
//! origin's private file system and compiles its code to WebAssembly; the page lists the games
//! and starts the player, `cultures` built for Emscripten. Nothing leaves the machine.
//!
//! The browser's objects are used through the few helpers in `js`.

mod js;
mod package;
mod page;
mod store;
mod worker;

use wasm_bindgen::prelude::*;

/// The start of the page or of its worker (web/boot.js).
#[wasm_bindgen]
pub fn start() {
    if js::global("document").is_undefined() {
        worker::listen();
    } else {
        wasm_bindgen_futures::spawn_local(page::run());
    }
}
