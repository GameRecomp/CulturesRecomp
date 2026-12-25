// SPDX-License-Identifier: MIT
//! Where the time goes, for the extended frame rate display: at any moment the running thread
//! is in one [`Part`], and the time passed is that part's. Guest threads run one at a time and
//! every change hands back what was before, so one clock serves all of them. Off, it costs a
//! load and a branch.

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::time::Instant;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Part {
    /// The translated code of the game.
    Game,
    /// The Windows and DirectX replacement, its drawing included.
    Windows,
    /// Handing a finished frame to the window: uploading and drawing it.
    Present,
    /// The graphics card taking the frame, the display's refresh waited for.
    Graphics,
    /// Sleeping: the frame limit, or the program's own waits.
    Wait,
}

pub const PARTS: usize = 5;

static ON: AtomicBool = AtomicBool::new(false);
static NOW: AtomicUsize = AtomicUsize::new(0);
static SINCE: AtomicU64 = AtomicU64::new(0);
static TOTAL: [AtomicU64; PARTS] = [const { AtomicU64::new(0) }; PARTS];

fn nanos() -> u64 {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_nanos() as u64
}

/// Count from now on, or stop.
pub fn set_on(on: bool) {
    if ON.swap(on, Relaxed) != on {
        SINCE.store(nanos(), Relaxed);
        TOTAL.iter().for_each(|t| t.store(0, Relaxed));
    }
}

/// Go on in `part`; what was before, to hand back to the next call. The part is followed while
/// off too: counting may start in the middle of a call.
#[inline]
pub fn enter(part: usize) -> usize {
    let before = NOW.load(Relaxed);
    NOW.store(part, Relaxed);
    if ON.load(Relaxed) {
        let now = nanos();
        TOTAL[before].fetch_add(now.saturating_sub(SINCE.swap(now, Relaxed)), Relaxed);
    }
    before
}

/// Run `f` as part of `part`.
#[inline]
pub fn within<R>(part: Part, f: impl FnOnce() -> R) -> R {
    let before = enter(part as usize);
    let r = f();
    enter(before);
    r
}

/// The nanoseconds in each part since the last call, in [`Part`]'s order.
pub fn take() -> [u64; PARTS] {
    std::array::from_fn(|i| TOTAL[i].swap(0, Relaxed))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_goes_to_the_part_entered() {
        // Counting starts inside a call.
        let before = enter(Part::Windows as usize);
        set_on(true);
        enter(before);
        within(Part::Windows, || {
            within(Part::Wait, || {
                std::thread::sleep(std::time::Duration::from_millis(5))
            });
        });
        std::thread::sleep(std::time::Duration::from_millis(5));
        within(Part::Windows, || ());
        let t = take();
        assert!(t[Part::Game as usize] >= 4_000_000);
        assert!(t[Part::Wait as usize] >= 4_000_000);
        assert!(t[Part::Windows as usize] < t[Part::Wait as usize]);
        set_on(false);
    }
}
