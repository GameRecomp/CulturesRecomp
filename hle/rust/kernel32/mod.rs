// SPDX-License-Identifier: MIT
//! kernel32, and the ole32 and VERSION.dll functions that go with it.

pub mod file;
mod locale;
mod memory;
mod misc;
pub mod ole32;
mod process;
mod profile;
pub mod sync;
mod version;

pub const ERROR_SUCCESS: u32 = 0;
pub const ERROR_FILE_NOT_FOUND: u32 = 2;
pub const ERROR_PATH_NOT_FOUND: u32 = 3;
pub const ERROR_ACCESS_DENIED: u32 = 5;
pub const ERROR_INVALID_HANDLE: u32 = 6;
pub const ERROR_NOT_ENOUGH_MEMORY: u32 = 8;
pub const ERROR_NO_MORE_FILES: u32 = 18;
pub const ERROR_FILE_EXISTS: u32 = 80;
pub const ERROR_INVALID_PARAMETER: u32 = 87;
pub const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
pub const ERROR_MOD_NOT_FOUND: u32 = 126;
pub const ERROR_PROC_NOT_FOUND: u32 = 127;
pub const ERROR_ALREADY_EXISTS: u32 = 183;
pub const ERROR_ENVVAR_NOT_FOUND: u32 = 203;

pub const INVALID_HANDLE: u32 = u32::MAX;

#[no_mangle]
pub extern "C" fn rc_hle_kernel32() {
    process::register_all();
    memory::register_all();
    locale::register_all();
    file::register_all();
    profile::register_all();
    sync::register_all();
    misc::register_all();
    version::register_all(); // VERSION.dll, on the same files
    ole32::register_all();
}
