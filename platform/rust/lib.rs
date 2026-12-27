// SPDX-License-Identifier: MIT
//! The host side on SDL3: one window showing the game's frames, the input that goes to it,
//! sound, fonts, the display settings and the host's folders.
//!
//! Coordinates in events are in the game's frame (the size passed to [`window`]), whatever size
//! the host window has. Everything here is called by the one guest thread that runs at a time.

pub mod audio;
mod gpu;
mod gpu_gl;
#[cfg(not(target_os = "emscripten"))]
mod gpu_sdl;
pub mod host;
mod input;
pub mod menu;
pub mod scale;
pub mod settings;
mod state;
pub mod text;
pub mod tweaks;
pub mod ui;
mod video;
mod words;

pub use input::{
    claim, claimed, dragged, poll, request_menu, script_finger, take_drag, text_input,
};
pub use settings::{display_load, display_store, game_size, Display};
pub use video::*;

/// A phone's or tablet's system: one program at a time on the whole screen, which cannot start
/// itself again.
pub const PHONE: bool = cfg!(any(target_os = "android", target_os = "ios"));

// An input event's kind.
pub const EV_QUIT: i32 = 0;
pub const EV_MOUSE_MOVE: i32 = 1;
pub const EV_MOUSE_BUTTON: i32 = 2;
pub const EV_WHEEL: i32 = 3;
pub const EV_KEY: i32 = 4;
pub const EV_FOCUS: i32 = 5;

// What a pointer event came from: SDL turns touch and pen into mouse events, and says so.
pub const SRC_MOUSE: i32 = 0;
pub const SRC_TOUCH: i32 = 1;
pub const SRC_PEN: i32 = 2;

/// An input event.
#[derive(Clone, Copy, Default)]
pub struct Event {
    pub kind: i32,
    /// Where the pointer is.
    pub x: i32,
    pub y: i32,
    /// 1 left, 2 right, 3 middle.
    pub button: i32,
    /// Pressed, or (focus) gained.
    pub down: i32,
    /// Wheel: 120 per notch, positive away.
    pub delta: i32,
    /// Windows virtual key and PC scan code (set 1).
    pub vk: i32,
    pub scancode: i32,
    pub extended: i32,
    pub repeat: i32,
    pub source: i32,
}

/// The system's cursors, for those a program takes from Windows.
pub mod cursor {
    pub const ARROW: i32 = 0;
    pub const TEXT: i32 = 1;
    pub const WAIT: i32 = 2;
    pub const PROGRESS: i32 = 3;
    pub const CROSSHAIR: i32 = 4;
    pub const MOVE: i32 = 5;
    pub const NOT_ALLOWED: i32 = 6;
    pub const POINTER: i32 = 7;
    pub const SIZE_NWSE: i32 = 8;
    pub const SIZE_NESW: i32 = 9;
    pub const SIZE_WE: i32 = 10;
    pub const SIZE_NS: i32 = 11;
}

pub use input::tap as tap_key;
