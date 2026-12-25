// SPDX-License-Identifier: MIT
//! High-level emulation of what the games import, one module per DLL, module by module taking
//! over from the C one (docs/RUST-PORT.md). The modules still in C register themselves from
//! `modules.c`, which also calls the `rc_hle_*` functions of those here.

#[macro_use]
pub mod api;
mod c;

pub mod advapi32;
pub mod ddraw;
pub mod dinput;
pub mod dmusic;
pub mod dplay;
pub mod dshow;
pub mod dsound;
pub mod frames;
pub mod gdi32;
pub mod kernel32;
pub mod mss32;
pub mod shell32;
pub mod winmm;
pub mod wsock;

pub use rc_runtime as runtime;
