// SPDX-License-Identifier: MIT
//! The test cases, as the generator (rc-difftest), the reference runner (ref32.rs) and the
//! harness for the translated code (rc-difftest-harness) share them.
//!
//! stdin of a runner: a u32 count, then that many [`CaseIn`]; stdout: that many [`CaseOut`].

/// Where a case's code runs.
pub const CODE: u32 = 0x0040_1000;
/// Mapped for code; each case brings [`CODE_BYTES`] of it.
pub const CODE_MAX: usize = 0x1000;
pub const CODE_BYTES: usize = 512;
/// The memory a case reads and writes.
pub const WINDOW: u32 = 0x1000_0000;
pub const WINDOW_SIZE: usize = 0x1000;

#[repr(C)]
pub struct CaseIn {
    /// Which translated program to run (the harness's index; the reference runner ignores it).
    pub program: u32,
    pub code: [u8; CODE_BYTES],
    /// eax ecx edx ebx esp ebp esi edi; esp points at the return slot.
    pub regs: [u32; 8],
    pub eflags: u32,
    pub window: [u8; WINDOW_SIZE],
}

#[repr(C)]
pub struct CaseOut {
    pub regs: [u32; 8],
    pub eflags: u32,
    pub window: [u8; WINDOW_SIZE],
}
