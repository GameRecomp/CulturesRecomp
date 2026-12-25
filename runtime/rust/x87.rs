// SPDX-License-Identifier: MIT
//! The less frequent x87 operations, in the fast mode: the register stack holds host doubles
//! (`rc/x87.h` documents what is modelled, and has the frequent operations inline).

use crate::cpu::Cpu;
use std::f64::consts::{LN_2, LOG10_2, LOG2_10, LOG2_E, PI};

const C0: u16 = 0x0100;
const C1: u16 = 0x0200;
const C2: u16 = 0x0400;
const C3: u16 = 0x4000;
const CC: u16 = C0 | C1 | C2 | C3;

impl Cpu {
    fn st_index(&self, i: usize) -> usize {
        (usize::from(self.top) + i) & 7
    }

    pub fn st_get(&self, i: usize) -> f64 {
        self.st[self.st_index(i)]
    }

    pub fn st_set(&mut self, i: usize, v: f64) {
        self.st[self.st_index(i)] = v;
    }

    pub fn fpush(&mut self, v: f64) {
        self.top = self.top.wrapping_sub(1) & 7;
        self.st[usize::from(self.top)] = v;
        self.fpu_tag &= !(3 << (2 * self.top));
    }

    pub fn fpop(&mut self) {
        self.fpu_tag |= 3 << (2 * self.top);
        self.top = (self.top + 1) & 7;
    }

    /// A result rounded to the precision the control word selects.
    fn fprec(&self, v: f64) -> f64 {
        if (self.fpu_control >> 8) & 3 == 0 {
            f64::from(v as f32)
        } else {
            v
        }
    }

    fn fround(&self, v: f64) -> f64 {
        match (self.fpu_control >> 10) & 3 {
            0 => v.round_ties_even(),
            1 => v.floor(),
            2 => v.ceil(),
            _ => v.trunc(),
        }
    }

    /// `st(dst) = st(dst) op src`: add, multiply, subtract, subtract reversed, divide, divide
    /// reversed.
    pub fn farith(&mut self, op: u32, dst: usize, src: f64) {
        let a = self.st_get(dst);
        let r = match op {
            0 => a + src,
            1 => a * src,
            2 => a - src,
            3 => src - a,
            4 => a / src,
            _ => src / a,
        };
        self.st_set(dst, self.fprec(r));
    }

    /// `st(0)` as an integer of `bits` bits; the "integer indefinite" (only the sign bit set)
    /// when it does not fit.
    pub fn fist(&self, bits: u32) -> u64 {
        let r = self.fround(self.st_get(0));
        let lim = libm::ldexp(1.0, bits as i32 - 1);
        if r >= -lim && r < lim {
            r as i64 as u64
        } else {
            1 << (bits - 1)
        }
    }

    pub fn fxch(&mut self, i: usize) {
        let (a, b) = (self.st_get(0), self.st_get(i));
        self.st_set(0, b);
        self.st_set(i, a);
    }

    pub fn ffree(&mut self, i: usize) {
        self.fpu_tag |= 3 << (2 * self.st_index(i));
    }

    fn set_cc(&mut self, cc: u16) {
        self.fpu_status = (self.fpu_status & !CC) | cc;
    }

    pub fn fstsw(&self) -> u16 {
        (self.fpu_status & !0x3800) | (u16::from(self.top) << 11)
    }

    pub fn fcom(&mut self, b: f64) {
        let a = self.st_get(0);
        self.set_cc(if a.is_nan() || b.is_nan() {
            C3 | C2 | C0
        } else if a < b {
            C0
        } else if a == b {
            C3
        } else {
            0
        });
    }

    /// `fchs`, `fabs`, `fsqrt`, `fsin`, `fcos`, `frndint`, `f2xm1`, `ftst`, `fxam`.
    pub fn funary(&mut self, op: i32) {
        let x = self.st_get(0);
        match op {
            0 => self.st_set(0, -x),
            1 => self.st_set(0, x.abs()),
            2 => self.st_set(0, self.fprec(x.sqrt())),
            3 | 4 => {
                let r = if op == 3 { x.sin() } else { x.cos() };
                self.st_set(0, self.fprec(r));
                self.set_cc(self.fpu_status & (C0 | C3));
            }
            5 => self.st_set(0, self.fround(x)),
            6 => self.st_set(0, self.fprec((x * LN_2).exp_m1())),
            7 => self.fcom(0.0),
            _ => {
                let empty = (self.fpu_tag >> (2 * self.top)) & 3 == 3;
                let class = if empty {
                    C3 | C0
                } else if x.is_nan() {
                    C0
                } else if x.is_infinite() {
                    C2 | C0
                } else if x == 0.0 {
                    C3
                } else if x.is_subnormal() {
                    C3 | C2
                } else {
                    C2
                };
                let sign = if x.is_sign_negative() { C1 } else { 0 };
                self.set_cc(sign | class);
            }
        }
    }

    /// `fpatan`, `fyl2x`, `fscale`, `fprem`, `fprem1`, `fptan`.
    pub fn fbinary(&mut self, op: i32) {
        let (a, b) = (self.st_get(0), self.st_get(1));
        match op {
            0 => {
                self.st_set(1, self.fprec(b.atan2(a)));
                self.fpop();
            }
            1 => {
                self.st_set(1, self.fprec(b * a.log2()));
                self.fpop();
            }
            2 => self.st_set(0, self.fprec(libm::ldexp(a, b.trunc() as i32))),
            3 | 4 => {
                let q = if op == 3 {
                    (a / b).trunc()
                } else {
                    (a / b).round_ties_even()
                };
                let r = if op == 3 {
                    a % b
                } else {
                    libm::remainder(a, b)
                };
                let qi = q.abs() as u64;
                let mut cc = 0;
                for (bit, flag) in [(1, C1), (2, C3), (4, C0)] {
                    if qi & bit != 0 {
                        cc |= flag;
                    }
                }
                self.st_set(0, r);
                self.set_cc(cc); // C2 = 0: the reduction is complete
            }
            _ => {
                self.st_set(0, self.fprec(a.tan()));
                self.fpush(1.0);
                self.set_cc(self.fpu_status & (C0 | C3));
            }
        }
    }

    /// `fld1`, `fldz`, `fldpi`, `fldl2e`, `fldl2t`, `fldlg2`, `fldln2`.
    pub fn fconst(&mut self, k: usize) {
        self.fpush([1.0, 0.0, PI, LOG2_E, LOG2_10, LOG10_2, LN_2][k]);
    }

    pub fn finit(&mut self) {
        self.fpu_control = 0x037f;
        self.fpu_status = 0;
        self.fpu_tag = 0xffff;
        self.top = 0;
    }

    /// `fnstenv`: the 28-byte protected-mode environment (instruction and data pointers zero).
    pub fn fstenv(&mut self, m: &mut [u8]) {
        let words = [
            u32::from(self.fpu_control),
            u32::from(self.fstsw()),
            u32::from(self.fpu_tag),
            0,
            0,
            0,
            0,
        ];
        for (d, w) in m.as_chunks_mut::<4>().0.iter_mut().zip(words) {
            *d = w.to_le_bytes();
        }
        self.fpu_control |= 0x3f; // fnstenv masks all exceptions
    }

    pub fn fldenv(&mut self, m: &[u8]) {
        let word = |i: usize| u16::from_le_bytes([m[4 * i], m[4 * i + 1]]);
        self.fpu_control = word(0);
        self.fpu_status = word(1) & !0x3800;
        self.top = ((word(1) >> 11) & 7) as u8;
        self.fpu_tag = word(2);
    }

    /// `fnsave` (108 bytes): the environment, `st(0)` to `st(7)` in 80 bits, then `fninit`.
    pub fn fsave(&mut self, m: &mut [u8]) {
        let control = u32::from(self.fpu_control);
        self.fstenv(&mut m[..28]);
        m[..4].copy_from_slice(&control.to_le_bytes());
        for i in 0..8 {
            st_f80(&mut m[28 + 10 * i..], self.st_get(i));
        }
        self.finit();
    }

    pub fn frstor(&mut self, m: &[u8]) {
        self.fldenv(&m[..28]);
        for i in 0..8 {
            self.st_set(i, f80(&m[28 + 10 * i..]));
        }
    }
}

/// An 80-bit extended number (64-bit significand with an explicit integer bit, 15-bit exponent
/// biased by 16383, sign) as a double.
pub fn f80(m: &[u8]) -> f64 {
    let mut s = [0; 8];
    s.copy_from_slice(&m[..8]);
    let sig = u64::from_le_bytes(s);
    let se = u16::from_le_bytes([m[8], m[9]]);
    let e = i32::from(se & 0x7fff);
    let v = if e == 0x7fff {
        if sig << 1 != 0 {
            f64::NAN
        } else {
            f64::INFINITY
        }
    } else if e == 0 && sig == 0 {
        0.0
    } else {
        libm::ldexp(sig as f64, e - 16383 - 63)
    };
    if se & 0x8000 != 0 {
        -v
    } else {
        v
    }
}

/// A double as 80 bits, into the first ten bytes of `m`.
pub fn st_f80(m: &mut [u8], v: f64) {
    let mut se: u16 = if v.is_sign_negative() { 0x8000 } else { 0 };
    let mut sig = 0u64;
    if v.is_nan() {
        se |= 0x7fff;
        sig = 0xc000_0000_0000_0000;
    } else if v.is_infinite() {
        se |= 0x7fff;
        sig = 0x8000_0000_0000_0000;
    } else if v != 0.0 {
        let (f, e) = libm::frexp(v.abs()); // f in [0.5, 1)
        sig = libm::ldexp(f, 64) as u64;
        se |= (e - 1 + 16383) as u16;
    }
    m[..8].copy_from_slice(&sig.to_le_bytes());
    m[8..10].copy_from_slice(&se.to_le_bytes());
}
