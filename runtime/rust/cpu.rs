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

/// Register numbers in encoding order.
pub const EAX: usize = 0;
pub const ECX: usize = 1;
pub const EDX: usize = 2;
pub const EBX: usize = 3;
pub const ESP: usize = 4;
pub const EBP: usize = 5;
pub const ESI: usize = 6;
pub const EDI: usize = 7;

impl Cpu {
    /// A CPU as Windows starts threads with, `fs` at `tib` and the stack at `esp`.
    pub fn new(tib: u32, esp: u32) -> Box<Cpu> {
        let mut c = Box::new(Cpu {
            r: [0; 8],
            cf: 0,
            pf: 0,
            af: 0,
            zf: 0,
            sf: 0,
            of: 0,
            df: 0,
            pad: 0,
            st: [0.0; 8],
            top: 0,
            fpu_control: 0x027f, // 53-bit precision
            fpu_status: 0,
            fpu_tag: 0xffff,
            fs_base: tib,
            eip: 0,
            mem: std::ptr::null_mut(),
            helpers: std::ptr::null(),
            mm: [0; 8],
        });
        c.r[ESP] = esp;
        crate::native::bind(&mut c);
        c
    }

    pub fn push32(&mut self, v: u32) {
        self.r[ESP] = self.r[ESP].wrapping_sub(4);
        crate::mem::st32(self.r[ESP], v);
    }
}
