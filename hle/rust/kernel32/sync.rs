// SPDX-License-Identifier: MIT
//! Events, mutexes and waiting for them (and for threads).
//!
//! Threads run cooperatively, so a wait that cannot be satisfied yet lets the others run (a
//! millisecond's sleep at a time) until it can, or until its time-out. An auto-reset event is
//! reset by the wait it satisfies; a mutex is owned by a thread and counts its recursion.
//! Handles that are none of these (files, the process) count as signalled.

use super::*;
use crate::api::*;
use rc_runtime::{clock, thread};
use std::sync::{Mutex, MutexGuard};

const WAIT_OBJECT_0: u32 = 0;
const WAIT_TIMEOUT: u32 = 0x102;
const WAIT_FAILED: u32 = u32::MAX;
const INFINITE: u32 = u32::MAX;
const OBJECTS: usize = 256;
const BASE: u32 = 0x2000;

#[derive(Clone, Copy)]
enum State {
    Event {
        manual: bool,
        signalled: bool,
    },
    /// Owner thread (0 free) and recursion.
    Mutex {
        owner: u32,
        count: u32,
    },
}

struct Object {
    name: Vec<u8>,
    state: State,
}

static TABLE: Mutex<Vec<Object>> = Mutex::new(Vec::new());

fn objects() -> MutexGuard<'static, Vec<Object>> {
    lock(&TABLE)
}

fn handle(i: usize) -> u32 {
    BASE + 4 * (i as u32 + 1)
}

fn get(t: &mut [Object], h: u32) -> Option<&mut Object> {
    let off = h.checked_sub(BASE + 4)?;
    if off % 4 != 0 {
        return None;
    }
    t.get_mut((off / 4) as usize)
}

/// A new object, or the one of that name and kind there is.
fn create(name: u32, state: State) -> u32 {
    let name = cstr(name).unwrap_or_default();
    let name = &name[..name.len().min(63)];
    let mut t = objects();
    let same = |o: &Object| {
        o.name == name && std::mem::discriminant(&o.state) == std::mem::discriminant(&state)
    };
    if !name.is_empty() {
        if let Some(i) = t.iter().position(same) {
            set_last_error(ERROR_ALREADY_EXISTS);
            return handle(i);
        }
    }
    if t.len() == OBJECTS - 1 {
        fatal("kernel32: out of event and mutex handles");
    }
    set_last_error(ERROR_SUCCESS);
    t.push(Object {
        name: name.to_vec(),
        state,
    });
    handle(t.len() - 1)
}

/// Signal an event object; false if `h` is none.
pub fn set_event(h: u32) -> bool {
    match get(&mut objects(), h).map(|o| &mut o.state) {
        Some(State::Event { signalled, .. }) => {
            *signalled = true;
            true
        }
        _ => false,
    }
}

#[no_mangle]
pub extern "C" fn rc_k32_set_event(handle: u32) -> bool {
    set_event(handle)
}

/// Whether `h` is signalled for the current thread; `take` consumes it.
fn ready(h: u32, take: bool) -> bool {
    let me = thread::id();
    match get(&mut objects(), h).map(|o| &mut o.state) {
        Some(State::Event { manual, signalled }) => {
            let was = *signalled;
            if was && take && !*manual {
                *signalled = false;
            }
            was
        }
        Some(State::Mutex { owner, count }) => {
            if *owner != 0 && *owner != me {
                return false;
            }
            if take {
                *owner = me;
                *count += 1;
            }
            true
        }
        None => thread::query(h).is_none_or(|(ended, _)| ended),
    }
}

/// Wait for one of the handles (all of them with `all`).
fn wait(h: &[u32], all: bool, timeout: u32) -> u32 {
    let start = clock::peek_ms();
    loop {
        if all {
            if h.iter().all(|&h| ready(h, false)) {
                for &h in h {
                    ready(h, true);
                }
                return WAIT_OBJECT_0;
            }
        } else if let Some(i) = h.iter().position(|&h| ready(h, true)) {
            return WAIT_OBJECT_0 + i as u32;
        }
        if timeout == 0 {
            // A poll, as a loop of them waits: the others get their turn.
            thread::yield_now();
            thread::poll();
            return WAIT_TIMEOUT;
        }
        if timeout != INFINITE && clock::peek_ms() - start >= u64::from(timeout) {
            return WAIT_TIMEOUT;
        }
        thread::sleep(1);
    }
}

stdcall! {
    fn create_event(c, _security, manual, initial, name) {
        create(name, State::Event { manual: manual != 0, signalled: initial != 0 })
    }
    fn set_event_a(c, h) {
        let found = get(&mut objects(), h).is_some();
        set_event(h);
        found.into()
    }
    fn reset_event(c, h) {
        match get(&mut objects(), h) {
            Some(o) => {
                if let State::Event { signalled, .. } = &mut o.state {
                    *signalled = false;
                }
                1
            }
            None => 0,
        }
    }
    fn create_mutex(c, _security, owned, name) {
        let me = thread::id();
        let state = if owned != 0 {
            State::Mutex { owner: me, count: 1 }
        } else {
            State::Mutex { owner: 0, count: 0 }
        };
        create(name, state)
    }
    fn release_mutex(c, h) {
        let me = thread::id();
        match get(&mut objects(), h).map(|o| &mut o.state) {
            Some(State::Mutex { owner, count }) if *owner == me => {
                *count = count.saturating_sub(1);
                if *count == 0 {
                    *owner = 0;
                }
                1
            }
            _ => 0,
        }
    }
    fn wait_for_single_object(c, h, timeout) { wait(&[h], false, timeout) }
    fn wait_for_multiple_objects(c, n, list, all, timeout) {
        if n == 0 || n > 64 {
            set_last_error(ERROR_INVALID_PARAMETER);
            return WAIT_FAILED;
        }
        let h: Vec<u32> = (0..n).map(|i| ld32(list + 4 * i)).collect();
        wait(&h, all != 0, timeout)
    }
    fn exit_thread(c, code) { thread::exit(code) }
}

pub fn register_all() {
    register(
        "KERNEL32.dll",
        &[
            ("CreateEventA", create_event),
            ("SetEvent", set_event_a),
            ("ResetEvent", reset_event),
            ("CreateMutexA", create_mutex),
            ("ReleaseMutex", release_mutex),
            ("WaitForSingleObject", wait_for_single_object),
            ("WaitForMultipleObjects", wait_for_multiple_objects),
            ("ExitThread", exit_thread),
        ],
    );
}
