// SPDX-License-Identifier: MIT
//! Messages and fatal errors, through `log.c` while C code is left: there is one fatal hook.

use std::ffi::{c_char, c_int, CString};

extern "C" {
    fn rc_fatal(fmt: *const c_char, ...) -> !;
    #[link_name = "rc_trace"]
    fn c_trace(what: *const c_char) -> c_int;
}

pub fn fatal(message: &str) -> ! {
    let message = CString::new(message.replace('\0', " ")).unwrap_or_default();
    // SAFETY: a format with one string and that string.
    unsafe { rc_fatal(c"%s".as_ptr(), message.as_ptr()) }
}

/// Whether `RC_TRACE` (a comma-separated list) names `what`.
pub fn trace(what: &std::ffi::CStr) -> bool {
    // SAFETY: a NUL-ended string.
    unsafe { c_trace(what.as_ptr()) != 0 }
}
