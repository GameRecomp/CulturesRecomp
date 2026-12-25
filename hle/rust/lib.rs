// SPDX-License-Identifier: MIT
//! High-level emulation of what the games import, one module per DLL, module by module taking
//! over from the C one (docs/RUST-PORT.md). The modules still in C register themselves from
//! `modules.c`, which also calls the `rc_hle_*` functions of those here.

#[macro_use]
pub mod api;
mod host;

pub mod advapi32;
pub mod comctl32;
pub mod comdlg32;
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
pub mod user32;
pub mod winmm;
pub mod wsock;

pub use rc_runtime as runtime;

/// Make every DLL's functions available to the program.
#[no_mangle]
pub extern "C" fn rc_hle_all() {
    dplay::rc_hle_dplay();
    dshow::rc_hle_dshow();
    wsock::rc_hle_wsock();
    advapi32::rc_hle_advapi32();
    dinput::rc_hle_dinput();
    dmusic::rc_hle_dmusic();
    dsound::rc_hle_dsound();
    shell32::rc_hle_shell32();
    winmm::rc_hle_winmm();
    mss32::rc_hle_mss32();
    ddraw::rc_hle_ddraw();
    kernel32::rc_hle_kernel32();
    user32::rc_hle_user32();
    gdi32::rc_hle_gdi32();
}
