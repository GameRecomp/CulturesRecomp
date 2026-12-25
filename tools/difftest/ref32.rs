// SPDX-License-Identifier: MIT
//! The reference CPU for differential tests: runs each test case on the real processor in
//! 32-bit mode and reports the state it ends in.
//!
//! A freestanding 32-bit Linux program without a C library, which rc-difftest builds with rustc
//! for i686 and links with its own linker. Test code is copied to 0x00401000 and memory to the
//! window at 0x10000000, the same addresses the translated code uses. The case's ESP points at
//! the return address, which leads back to `rc_capture`. Input on stdin, output on stdout, as
//! described in case.rs. A development tool only: nothing here ships.
#![no_std]
#![no_main]

mod case;

use core::arch::global_asm;
use core::ptr::{addr_of, addr_of_mut};

use case::{CaseIn, CaseOut, CODE, CODE_MAX, WINDOW, WINDOW_SIZE};

/// In: eax ecx edx ebx esp ebp esi edi eflags. Out: the same.
#[no_mangle]
static mut G_IN: [u32; 9] = [0; 9];
#[no_mangle]
static mut G_OUT: [u32; 9] = [0; 9];
#[no_mangle]
static mut G_SAVED_ESP: u32 = 0;
#[no_mangle]
static G_CODE: u32 = CODE;

global_asm!(
    // The entry: an aligned stack for Rust.
    ".globl _start",
    "_start:",
    "and esp, -16",
    "call rc_main",
    // syscall(number, a, b, c, d, e, f): the kernel's arguments in ebx ecx edx esi edi ebp.
    ".globl rc_syscall",
    "rc_syscall:",
    "push ebx",
    "push esi",
    "push edi",
    "push ebp",
    "mov eax, [esp+20]",
    "mov ebx, [esp+24]",
    "mov ecx, [esp+28]",
    "mov edx, [esp+32]",
    "mov esi, [esp+36]",
    "mov edi, [esp+40]",
    "mov ebp, [esp+44]",
    "int 0x80",
    "pop ebp",
    "pop edi",
    "pop esi",
    "pop ebx",
    "ret",
    // Run the case's code with the registers of G_IN; it returns to rc_capture.
    ".globl run_case",
    "run_case:",
    "pushad",
    "mov [G_SAVED_ESP], esp",
    "push dword ptr [G_IN+32]",
    "popfd",
    "mov eax, [G_IN+0]",
    "mov ecx, [G_IN+4]",
    "mov edx, [G_IN+8]",
    "mov ebx, [G_IN+12]",
    "mov ebp, [G_IN+20]",
    "mov esi, [G_IN+24]",
    "mov edi, [G_IN+28]",
    "mov esp, [G_IN+16]",
    "jmp dword ptr [G_CODE]",
    ".globl rc_capture",
    "rc_capture:",
    "mov [G_OUT+0], eax",
    "mov [G_OUT+4], ecx",
    "mov [G_OUT+8], edx",
    "mov [G_OUT+12], ebx",
    "mov [G_OUT+16], esp",
    "mov [G_OUT+20], ebp",
    "mov [G_OUT+24], esi",
    "mov [G_OUT+28], edi",
    "pushfd",
    "pop dword ptr [G_OUT+32]",
    "cld",
    "mov esp, [G_SAVED_ESP]",
    "popad",
    "ret",
    // What the compiler may call for copying and clearing memory.
    ".globl memcpy",
    "memcpy:",
    ".globl memmove",
    "memmove:",
    "push esi",
    "push edi",
    "mov edi, [esp+12]",
    "mov esi, [esp+16]",
    "mov ecx, [esp+20]",
    "mov eax, edi",
    "rep movsb",
    "pop edi",
    "pop esi",
    "ret",
    ".globl memset",
    "memset:",
    "push edi",
    "mov edi, [esp+8]",
    "mov eax, [esp+12]",
    "mov ecx, [esp+16]",
    "rep stosb",
    "mov eax, [esp+8]",
    "pop edi",
    "ret",
);

extern "C" {
    fn rc_syscall(n: u32, a: u32, b: u32, c: u32, d: u32, e: u32, f: u32) -> i32;
    fn run_case();
    fn rc_capture();
}

fn exit(code: u32) -> ! {
    loop {
        // SAFETY: exit ends the process.
        unsafe { rc_syscall(1, code, 0, 0, 0, 0, 0) };
    }
}

/// `read` (3) or `write` (4) all of `n` bytes; false at the end of the input or an error.
///
/// # Safety
/// `at` points at `n` bytes of the kind the call needs.
unsafe fn all(number: u32, file: u32, mut at: *mut u8, mut n: usize) -> bool {
    while n != 0 {
        let done = rc_syscall(number, file, at as u32, n as u32, 0, 0, 0);
        if done <= 0 {
            return false;
        }
        at = at.add(done as usize);
        n -= done as usize;
    }
    true
}

/// Memory at exactly `addr`, readable, writable and executable.
fn map_fixed(addr: u32, len: usize) -> *mut u8 {
    // SAFETY: mmap2(addr, len, rwx, MAP_PRIVATE | MAP_ANONYMOUS | MAP_FIXED, -1, 0).
    let at = unsafe { rc_syscall(192, addr, len as u32, 7, 0x32, u32::MAX, 0) };
    if at as u32 != addr {
        exit(2);
    }
    at as *mut u8
}

static mut IN: CaseIn = CaseIn {
    program: 0,
    code: [0; case::CODE_BYTES],
    regs: [0; 8],
    eflags: 0,
    window: [0; WINDOW_SIZE],
};
static mut OUT: CaseOut = CaseOut {
    regs: [0; 8],
    eflags: 0,
    window: [0; WINDOW_SIZE],
};

#[no_mangle]
extern "C" fn rc_main() -> ! {
    let code = map_fixed(CODE, CODE_MAX);
    let window = map_fixed(WINDOW, WINDOW_SIZE);
    // SAFETY: one thread; the statics and the two mappings are this program's alone.
    unsafe {
        let mut count = 0u32;
        if !all(3, 0, addr_of_mut!(count).cast(), 4) {
            exit(1);
        }
        for _ in 0..count {
            let input = addr_of_mut!(IN);
            if !all(3, 0, input.cast(), size_of::<CaseIn>()) {
                exit(1);
            }
            code.copy_from_nonoverlapping(addr_of!((*input).code).cast(), case::CODE_BYTES);
            window.copy_from_nonoverlapping(addr_of!((*input).window).cast(), WINDOW_SIZE);
            // The return address leads back here.
            let slot = ((*input).regs[4] - WINDOW) as usize;
            let back = rc_capture as usize as u32;
            window.add(slot).cast::<u32>().write_unaligned(back);
            let given = addr_of_mut!(G_IN);
            for (i, &r) in (*input).regs.iter().enumerate() {
                (*given)[i] = r;
            }
            (*given)[8] = (*input).eflags;
            run_case();
            let out = addr_of_mut!(OUT);
            let got = addr_of!(G_OUT).read_volatile();
            (*out).regs.copy_from_slice(&got[..8]);
            (*out).eflags = got[8];
            addr_of_mut!((*out).window)
                .cast::<u8>()
                .copy_from_nonoverlapping(window, WINDOW_SIZE);
            if !all(4, 1, out.cast(), size_of::<CaseOut>()) {
                exit(3);
            }
        }
    }
    exit(0)
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    exit(4)
}
