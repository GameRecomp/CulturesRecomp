// SPDX-License-Identifier: MIT
//! State of the host side.

use std::cell::UnsafeCell;

/// State that one thread uses at a time (guest threads are scheduled one at a time).
pub struct Global<T>(UnsafeCell<T>);

// SAFETY: see above.
unsafe impl<T> Sync for Global<T> {}

impl<T> Global<T> {
    pub const fn new(v: T) -> Self {
        Global(UnsafeCell::new(v))
    }

    #[allow(clippy::mut_from_ref)]
    pub fn get(&self) -> &mut T {
        // SAFETY: one thread at a time, and no reference is kept across a call that gets again.
        unsafe { &mut *self.0.get() }
    }
}
