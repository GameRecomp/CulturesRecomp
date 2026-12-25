// SPDX-License-Identifier: MIT
//! The guest CPU state, with the layout of `rc/cpu.h`: C code, the Cranelift blobs and the
//! WebAssembly modules address its fields by offset.

#[repr(C)]
#[derive(Debug)]
pub struct Cpu {
    /// General-purpose registers in encoding order.
    pub r: [u32; 8],
    /// Arithmetic flags, one byte each (0 or 1).
    pub cf: u8,
    pub pf: u8,
    pub af: u8,
    pub zf: u8,
    pub sf: u8,
    pub of: u8,
    /// Direction flag for string instructions.
    pub df: u8,
    pub pad: u8,
    /// x87 registers as host doubles, the top of stack, control, status and tag words.
    pub st: [f64; 8],
    pub top: u8,
    pub fpu_control: u16,
    pub fpu_status: u16,
    pub fpu_tag: u16,
    /// Base of the segment `fs` addresses: the thread information block.
    pub fs_base: u32,
    /// The guest address being executed, for diagnostics only.
    pub eip: u32,
    /// Base of guest memory and the runtime functions, for native code.
    pub mem: *mut u8,
    pub helpers: *const *const (),
    pub mm: [u64; 8],
}

const _: () = {
    assert!(std::mem::offset_of!(Cpu, st) == 40);
    assert!(std::mem::offset_of!(Cpu, top) == 104);
    assert!(std::mem::offset_of!(Cpu, fpu_status) == 108);
};
