// SPDX-License-Identifier: MIT
//! Messages and fatal errors: there is one fatal hook.

use std::sync::{Mutex, OnceLock};

static HOOK: Mutex<Option<fn(&str)>> = Mutex::new(None);

/// Called once with the message before the program dies of a fatal error.
pub fn set_fatal_hook(hook: fn(&str)) {
    *HOOK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(hook);
}

pub fn fatal(message: &str) -> ! {
    eprintln!("fatal: {message}");
    // Once only: the hook itself might fail fatally.
    let hook = HOOK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take();
    if let Some(hook) = hook {
        hook(message);
    }
    std::process::abort()
}

/// Whether `RC_TRACE` (a comma-separated list) names `what`.
pub fn trace(what: &std::ffi::CStr) -> bool {
    static LIST: OnceLock<String> = OnceLock::new();
    let list = LIST.get_or_init(|| std::env::var("RC_TRACE").unwrap_or_default());
    let what = what.to_bytes();
    !list.is_empty() && list.split(',').any(|w| w.as_bytes() == what)
}
