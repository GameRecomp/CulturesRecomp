// SPDX-License-Identifier: MIT
//! From a game's media to its lifted programs and files, without touching the file system, so
//! that the program (`cultures`), the command line and the converter in the browser share it.
//!
//! - [`install`]: a GOG installer or a zip of an installed copy.
//! - [`lift`]: the programs of an install's binaries, and their code.

pub mod apk;
pub mod appimage;
pub mod code;
pub mod install;
pub mod language;
pub mod lift;
pub mod macho;
pub mod package;
pub mod zip;

pub use rc_manifest;
pub use rc_media;

pub type Error = String;
