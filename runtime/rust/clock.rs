// SPDX-License-Identifier: MIT
//! A monotonic millisecond clock, as `GetTickCount` and message times use it.
//!
//! `RC_CLOCK=virtual`: time advances by a fixed step per reading (100 us, or
//! `RC_CLOCK_STEP_US`) and by what `Sleep` asks for, so a run depends only on what the program
//! does and replays exactly (scripted runs use it). The step is small because the game reads
//! the clock about a hundred times a frame.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;

/// The virtual clock's step, or `None` for the host's clock.
fn step_us() -> Option<u64> {
    static STEP: OnceLock<Option<u64>> = OnceLock::new();
    *STEP.get_or_init(|| {
        let is_virtual = std::env::var_os("RC_CLOCK").is_some_and(|v| v == "virtual");
        let step = std::env::var("RC_CLOCK_STEP_US")
            .ok()
            .and_then(|s| s.parse().ok())
            .filter(|&s: &u64| s > 0);
        is_virtual.then_some(step.unwrap_or(100))
    })
}

static VIRTUAL_US: AtomicU64 = AtomicU64::new(1_000_000_000);

pub fn is_virtual() -> bool {
    step_us().is_some()
}

/// Wait; with the virtual clock, only advance it.
pub fn sleep_ms(ms: u32) {
    if is_virtual() {
        VIRTUAL_US.fetch_add(u64::from(ms) * 1000, Ordering::Relaxed);
        return;
    }
    host_sleep(ms);
}

#[cfg(not(target_os = "emscripten"))]
fn host_sleep(ms: u32) {
    std::thread::sleep(std::time::Duration::from_millis(ms.into()));
}

/// The browser runs meanwhile; `Sleep(0)` gives it a turn when due.
#[cfg(target_os = "emscripten")]
fn host_sleep(ms: u32) {
    extern "C" {
        fn rc_web_poll();
        fn rc_web_sleep(ms: u32);
    }
    // SAFETY: the player's JavaScript functions (rc/web.h), without requirements.
    unsafe {
        if ms == 0 {
            rc_web_poll();
        } else {
            rc_web_sleep(ms);
        }
    }
}

/// Milliseconds since "start"; advances the virtual clock.
pub fn ticks_ms() -> u64 {
    if let Some(step) = step_us() {
        return VIRTUAL_US.fetch_add(step, Ordering::Relaxed) / 1000;
    }
    // As if the machine had been up for a while: some code of the time treats small tick
    // counts specially.
    static START: OnceLock<std::time::Instant> = OnceLock::new();
    1_000_000
        + START
            .get_or_init(std::time::Instant::now)
            .elapsed()
            .as_millis() as u64
}

/// [`ticks_ms`] without advancing the virtual clock.
pub fn peek_ms() -> u64 {
    if is_virtual() {
        VIRTUAL_US.load(Ordering::Relaxed) / 1000
    } else {
        ticks_ms()
    }
}
