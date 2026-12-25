// SPDX-License-Identifier: MIT
//! Guest threads, run cooperatively: one runs at a time, each with its own CPU state, guest
//! stack and thread information block. A thread gives way only where the program waits or looks
//! at the clock (`Sleep`, the message pump, the time functions), so a run is as deterministic as
//! one with a single thread. The libraries of the time (Bink) use threads as polling loops
//! around `Sleep`, which this serves.
//!
//! One host backend carries them: fibers on Windows; `ucontext` on Linux; one host thread
//! each, handing on a baton, on macOS and Android (which have no usable `ucontext`);
//! coroutines through the player's JavaScript in a browser.

use crate::cpu::{Cpu, ESP};
use crate::log::{fatal, trace};
use crate::{clock, imports, mem, process, vm};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard};

const THREADS: usize = 16;
const HANDLE_BASE: u32 = 0x3000;
const GUEST_STACK_MIN: u32 = 64 << 10;

struct Thread {
    done: bool,
    /// Its own CPU state; the main thread's belongs to the loader, which outlives it.
    cpu: *mut Cpu,
    tib: u32,
    start: u32,
    param: u32,
    exit_code: u32,
    /// Runs again from this time on.
    wake: u64,
    /// `SuspendThread` count: runs only at 0.
    suspended: u32,
}

struct Threads {
    list: Vec<Thread>,
    current: usize,
}

// SAFETY: guest threads run one at a time, and each uses only its own CPU state.
unsafe impl Send for Threads {}

/// Never held across a switch.
static STATE: Mutex<Threads> = Mutex::new(Threads {
    list: Vec::new(),
    current: 0,
});

fn state() -> MutexGuard<'static, Threads> {
    STATE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Register the main thread.
pub fn init_main(cpu: *mut Cpu, tib: u32) {
    let mut s = state();
    s.list = vec![Thread {
        done: false,
        cpu,
        tib,
        start: 0,
        param: 0,
        exit_code: 0,
        wake: 0,
        suspended: 0,
    }];
    s.current = 0;
    drop(s);
    host::init_main();
}

pub fn id() -> u32 {
    state().current as u32 + 1
}

/// The current thread's TIB.
pub fn tib() -> u32 {
    let s = state();
    s.list.get(s.current).map_or(0, |t| t.tib)
}

fn index(s: &Threads, handle: u32) -> Option<usize> {
    let i = handle.checked_sub(HANDLE_BASE)? as usize;
    (i < s.list.len()).then_some(i)
}

/// `SuspendThread` (delta 1) and `ResumeThread` (-1): the suspend count before.
pub fn suspend(handle: u32, delta: i32) -> Option<u32> {
    let mut s = state();
    let i = index(&s, handle)?;
    let t = &mut s.list[i];
    let before = t.suspended;
    if delta > 0 {
        t.suspended += 1;
    } else {
        t.suspended = before.saturating_sub(1);
    }
    Some(before)
}

/// (ended, exit code) if `handle` is a thread's.
pub fn query(handle: u32) -> Option<(bool, u32)> {
    let s = state();
    let i = index(&s, handle).filter(|&i| i != 0)?;
    Some((s.list[i].done, s.list[i].exit_code))
}

/// The next thread that is due, round-robin from the current one; if none is (the current one
/// sleeps too), wait for the earliest.
fn pick() -> usize {
    loop {
        let now = clock::peek_ms();
        let mut earliest = u64::MAX;
        {
            let s = state();
            let n = s.list.len();
            for k in 1..=n {
                let i = (s.current + k) % n;
                let t = &s.list[i];
                if t.done || t.suspended != 0 {
                    continue;
                }
                if t.wake <= now {
                    return i;
                }
                earliest = earliest.min(t.wake);
            }
        }
        if earliest == u64::MAX {
            fatal("every thread has ended or waits forever");
        }
        clock::sleep_ms((earliest - now) as u32);
    }
}

fn schedule() {
    host::relax();
    let next = pick();
    let prev = {
        let mut s = state();
        std::mem::replace(&mut s.current, next)
    };
    if prev != next {
        host::switch(prev, next);
    }
}

/// Let other threads that are due run.
pub fn yield_now() {
    host::relax();
    let now = clock::peek_ms();
    {
        let mut s = state();
        let current = s.current;
        let due = s
            .list
            .iter()
            .enumerate()
            .any(|(i, t)| i != current && !t.done && t.suspended == 0 && t.wake <= now);
        if !due {
            return;
        }
        s.list[current].wake = now;
    }
    schedule();
}

/// `Sleep`: the current thread waits `ms`, the others run meanwhile.
pub fn sleep(ms: u32) {
    crate::timing::within(crate::timing::Part::Wait, || sleep_now(ms));
}

fn sleep_now(ms: u32) {
    if ms == 0 && clock::is_virtual() {
        // Sleep(0) takes a clock step, as a reading does: a loop of them waiting for a thread
        // that sleeps until later must get there.
        clock::ticks_ms();
    }
    let alone = state().list.len() < 2;
    if alone {
        clock::sleep_ms(ms);
        return;
    }
    let wake = clock::peek_ms() + u64::from(ms);
    {
        let mut s = state();
        let current = s.current;
        s.list[current].wake = wake;
    }
    schedule();
}

/// Polls without work before a wait counts as spinning (a frame of a game polls about a hundred
/// times), and between rests once it does.
const SPIN_POLLS: u32 = 500;
const SPIN_REST_POLLS: u32 = 50;
static POLLS: AtomicU32 = AtomicU32::new(0);

/// The program asked for the time or for messages and had none. Many polls without work are a
/// loop that waits by spinning: on the real clock it then sleeps 1 ms now and then.
pub fn poll() {
    if clock::is_virtual() {
        return;
    }
    if POLLS.fetch_add(1, Relaxed) + 1 >= SPIN_POLLS {
        POLLS.store(SPIN_POLLS - SPIN_REST_POLLS, Relaxed);
        sleep(1);
    }
}

/// The program drew a frame.
pub fn work() {
    POLLS.store(0, Relaxed);
}

/// The body of every thread but the main one.
fn run_current() {
    let (cpu, start, param) = {
        let s = state();
        let t = &s.list[s.current];
        (t.cpu, t.start, t.param)
    };
    // SAFETY: this thread's CPU and its start function.
    let code = unsafe { imports::call_guest(cpu, start, &[param]) };
    finish(code);
}

/// `ExitThread`: end the current thread; on the main thread, the process.
pub fn exit(code: u32) -> ! {
    if state().current == 0 {
        process::exit(code);
    }
    finish(code)
}

/// End the current thread (not the main one) and run another; its host stack is left behind.
fn finish(code: u32) -> ! {
    let current = {
        let mut s = state();
        let current = s.current;
        s.list[current].exit_code = code;
        s.list[current].done = true;
        current
    };
    if trace(c"threads") {
        eprintln!("[thread] {} ended with {code:#x}", current + 1);
    }
    let next = pick();
    state().current = next;
    host::leave(next)
}

/// Start a thread at `start(param)`; it first runs when the current one gives way. Its handle
/// and id.
pub fn create(start: u32, param: u32, stack_size: u32) -> Option<(u32, u32)> {
    let (i, main_tib) = {
        let s = state();
        (s.list.len(), s.list.first()?.tib)
    };
    if i == THREADS {
        return None;
    }
    // The guest side: a stack and a TIB like the main thread's.
    let size = if stack_size < GUEST_STACK_MIN {
        1 << 20
    } else {
        stack_size.checked_next_multiple_of(0x10000)?
    };
    let stack = vm::alloc(0, size, true);
    let tib = vm::alloc(0, vm::GRANULE, true);
    if stack == 0 || tib == 0 {
        return None;
    }
    mem::st32(tib, 0xffff_ffff);
    mem::st32(tib + 0x04, stack + size);
    mem::st32(tib + 0x08, stack);
    mem::st32(tib + 0x18, tib);
    mem::st32(tib + 0x20, mem::ld32(main_tib + 0x20));
    mem::st32(tib + 0x24, i as u32 + 1);
    mem::st32(tib + 0x30, mem::ld32(main_tib + 0x30));
    let cpu = Box::into_raw(Cpu::new(tib, stack + size - 16));
    debug_assert!(unsafe { (&(*cpu).r)[ESP] } != 0);
    if !host::create(i) {
        return None;
    }
    state().list.push(Thread {
        done: false,
        cpu,
        tib,
        start,
        param,
        exit_code: 0,
        wake: 0,
        suspended: 0,
    });
    if trace(c"threads") {
        eprintln!(
            "[thread] {} starts at {start:#010x}({param:#x}), stack {stack:#010x}",
            i + 1
        );
    }
    Some((HANDLE_BASE + i as u32, i as u32 + 1))
}

/// Lifted functions keep many locals: give each thread a generous stack.
#[cfg(not(target_os = "emscripten"))]
const HOST_STACK: usize = 16 << 20;

#[cfg(all(
    unix,
    not(any(
        target_vendor = "apple",
        target_os = "android",
        target_os = "emscripten"
    ))
))]
mod host {
    use super::{fatal, run_current, HOST_STACK, THREADS};
    use std::cell::UnsafeCell;

    struct Contexts(UnsafeCell<[std::mem::MaybeUninit<libc::ucontext_t>; THREADS]>);
    // SAFETY: only the one running guest thread touches them.
    unsafe impl Sync for Contexts {}
    static CONTEXTS: Contexts = Contexts(UnsafeCell::new(
        [const { std::mem::MaybeUninit::uninit() }; THREADS],
    ));

    fn context(i: usize) -> *mut libc::ucontext_t {
        // SAFETY: an element of the array; i < THREADS.
        unsafe { CONTEXTS.0.get().cast::<libc::ucontext_t>().add(i) }
    }

    pub fn init_main() {}
    pub fn relax() {}

    extern "C" fn entry() {
        run_current();
    }

    pub fn create(i: usize) -> bool {
        let stack =
            Box::leak(vec![std::mem::MaybeUninit::<u8>::uninit(); HOST_STACK].into_boxed_slice());
        // SAFETY: the context gets a stack of its own that lives as long as the program.
        unsafe {
            let ctx = context(i);
            if libc::getcontext(ctx) != 0 {
                return false;
            }
            (*ctx).uc_stack.ss_sp = stack.as_mut_ptr().cast();
            (*ctx).uc_stack.ss_size = HOST_STACK;
            (*ctx).uc_link = std::ptr::null_mut();
            libc::makecontext(ctx, entry, 0);
        }
        true
    }

    pub fn switch(prev: usize, next: usize) {
        // SAFETY: both were set up (the main thread's is filled by this call).
        if unsafe { libc::swapcontext(context(prev), context(next)) } != 0 {
            fatal("cannot switch threads");
        }
    }

    pub fn leave(next: usize) -> ! {
        // SAFETY: the next thread's context.
        unsafe { libc::setcontext(context(next)) };
        fatal("cannot switch threads")
    }
}

#[cfg(any(target_vendor = "apple", target_os = "android"))]
mod host {
    use super::{run_current, HOST_STACK};
    use std::sync::{Condvar, Mutex};

    /// The thread that may run.
    static BATON: Mutex<usize> = Mutex::new(0);
    static MOVED: Condvar = Condvar::new();

    pub fn init_main() {
        *BATON
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = 0;
    }
    pub fn relax() {}

    fn pass(next: usize, wait_for: Option<usize>) {
        let mut baton = BATON
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *baton = next;
        MOVED.notify_all();
        if let Some(me) = wait_for {
            while *baton != me {
                baton = MOVED
                    .wait(baton)
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
            }
        }
    }

    pub fn create(i: usize) -> bool {
        std::thread::Builder::new()
            .stack_size(HOST_STACK)
            .spawn(move || {
                let mut baton = BATON
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                while *baton != i {
                    baton = MOVED
                        .wait(baton)
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                }
                drop(baton);
                run_current();
            })
            .is_ok()
    }

    pub fn switch(prev: usize, next: usize) {
        pass(next, Some(prev));
    }

    /// The ended thread's host thread waits for the process to end: guest code is still on its
    /// stack, which must not be unwound.
    pub fn leave(next: usize) -> ! {
        pass(next, None);
        loop {
            std::thread::park();
        }
    }
}

#[cfg(windows)]
mod host {
    use super::{fatal, run_current, HOST_STACK, THREADS};
    use std::sync::atomic::{AtomicPtr, Ordering::Relaxed};
    use windows_sys::Win32::System::Threading::{ConvertThreadToFiber, CreateFiber, SwitchToFiber};

    static FIBERS: [AtomicPtr<std::ffi::c_void>; THREADS] =
        [const { AtomicPtr::new(std::ptr::null_mut()) }; THREADS];

    pub fn init_main() {}
    pub fn relax() {}

    unsafe extern "system" fn entry(_: *mut std::ffi::c_void) {
        run_current();
    }

    pub fn create(i: usize) -> bool {
        // SAFETY: the calling thread becomes a fiber once; the new one has its own entry.
        unsafe {
            if FIBERS[0].load(Relaxed).is_null() {
                FIBERS[0].store(ConvertThreadToFiber(std::ptr::null()), Relaxed);
            }
            let f = CreateFiber(HOST_STACK, Some(entry), std::ptr::null());
            FIBERS[i].store(f, Relaxed);
            !f.is_null() && !FIBERS[0].load(Relaxed).is_null()
        }
    }

    pub fn switch(_prev: usize, next: usize) {
        // SAFETY: a fiber `create` made (or the main thread's).
        unsafe { SwitchToFiber(FIBERS[next].load(Relaxed)) }
    }

    pub fn leave(next: usize) -> ! {
        switch(next, next);
        fatal("an ended thread ran again")
    }
}

#[cfg(target_os = "emscripten")]
mod host {
    use super::{fatal, run_current, THREADS};
    use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

    // The player's functions (rc/web.h, runtime/web/library_rc.js).
    extern "C" {
        fn rc_web_poll();
        fn rc_web_switch(prev: u32, next: u32, pb: u32, pe: u32, nb: u32, ne: u32);
        fn rc_web_finish(next: u32, nb: u32, ne: u32);
        fn emscripten_stack_get_base() -> usize;
        fn emscripten_stack_get_end() -> usize;
    }

    /// The C shadow stacks: (base = top, end).
    static STACKS: [[AtomicU32; 2]; THREADS] =
        [const { [AtomicU32::new(0), AtomicU32::new(0)] }; THREADS];

    fn stack(i: usize) -> (u32, u32) {
        (STACKS[i][0].load(Relaxed), STACKS[i][1].load(Relaxed))
    }

    pub fn init_main() {
        // SAFETY: no requirements.
        unsafe {
            STACKS[0][0].store(emscripten_stack_get_base() as u32, Relaxed);
            STACKS[0][1].store(emscripten_stack_get_end() as u32, Relaxed);
        }
    }

    /// Switching threads runs in microtasks, which never let the browser have its turn: a
    /// thread that polls would starve the page.
    pub fn relax() {
        // SAFETY: no requirements.
        unsafe { rc_web_poll() }
    }

    pub fn create(i: usize) -> bool {
        const SHADOW: usize = 1 << 20;
        let p = Box::leak(vec![0u128; SHADOW / 16].into_boxed_slice()).as_ptr() as usize;
        STACKS[i][0].store((p + SHADOW) as u32, Relaxed);
        STACKS[i][1].store(p as u32, Relaxed);
        true
    }

    pub fn switch(prev: usize, next: usize) {
        let ((pb, pe), (nb, ne)) = (stack(prev), stack(next));
        // SAFETY: the stacks of two guest threads.
        unsafe { rc_web_switch(prev as u32, next as u32, pb, pe, nb, ne) }
    }

    pub fn leave(next: usize) -> ! {
        let (nb, ne) = stack(next);
        // SAFETY: as `switch`.
        unsafe { rc_web_finish(next as u32, nb, ne) };
        fatal("ExitThread: the thread could not end here")
    }

    /// Where the page starts a thread, on its own shadow stack.
    #[no_mangle]
    pub extern "C" fn rc_web_thread_entry(_i: u32) {
        run_current();
    }
}
