// SPDX-License-Identifier: MIT
//! What the browser's player (`runtime/web/library_rc.js`) calls, and the thread's last error.
#![allow(clippy::missing_safety_doc)]

/// The thread's last-error value.
pub static LAST_ERROR: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

#[cfg(target_os = "emscripten")]
mod wasm {
    use crate::native;

    #[no_mangle]
    pub extern "C" fn rc_wasm_helpers() -> *const u32 {
        static SLOTS: std::sync::OnceLock<[u32; 9]> = std::sync::OnceLock::new();
        SLOTS.get_or_init(native::helper_slots).as_ptr()
    }

    #[no_mangle]
    pub unsafe extern "C" fn rc_wasm_register(
        tables: *const u8,
        size: u32,
        table_base: u32,
    ) -> i32 {
        let tables = std::slice::from_raw_parts(tables, size as usize);
        match native::load(tables, table_base) {
            Ok(()) => 1,
            Err(e) => {
                eprintln!("game code: {e}");
                0
            }
        }
    }

    extern "C" {
        fn emscripten_get_now() -> f64;
        fn rc_web_yield();
    }

    /// Give the browser its turn if 16 ms have passed since the last time.
    #[no_mangle]
    pub extern "C" fn rc_web_poll() {
        static LAST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        // SAFETY: the player's functions, without requirements.
        unsafe {
            let last = f64::from_bits(LAST.load(std::sync::atomic::Ordering::Relaxed));
            if emscripten_get_now() - last >= 16.0 {
                rc_web_yield();
                let now = emscripten_get_now();
                LAST.store(now.to_bits(), std::sync::atomic::Ordering::Relaxed);
            }
        }
    }
}
