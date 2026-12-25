// SPDX-License-Identifier: MIT
//! MMX operations: pure functions on 64-bit values, lane by lane. `a` is the destination's
//! value, `b` the source's or a shift count. In the order of `rc_ir::MmxOp`, by which native
//! code calls them.

/// Apply `f` to every pair of `bits`-wide lanes, unsigned and sign-extended.
fn lanes(a: u64, b: u64, bits: u32, f: impl Fn(u64, u64, i64, i64) -> u64) -> u64 {
    let mask = u64::MAX >> (64 - bits);
    (0..64 / bits).fold(0, |r, i| {
        let (x, y) = ((a >> (bits * i)) & mask, (b >> (bits * i)) & mask);
        r | ((f(x, y, sx(x, bits), sx(y, bits)) & mask) << (bits * i))
    })
}

fn sx(v: u64, bits: u32) -> i64 {
    ((v << (64 - bits)) as i64) >> (64 - bits)
}

fn sat(v: i64, lo: i64, hi: i64) -> u64 {
    v.clamp(lo, hi) as u64
}

/// The lanes of `a`, then those of `b`, narrowed with saturation.
fn pack(a: u64, b: u64, from: u32, lo: i64, hi: i64) -> u64 {
    let (to, n) = (from / 2, 64 / from);
    let mask = u64::MAX >> (64 - to);
    (0..n).fold(0, |r, i| {
        let low = sat(sx(a >> (from * i), from), lo, hi) & mask;
        let high = sat(sx(b >> (from * i), from), lo, hi) & mask;
        r | (low << (to * i)) | (high << (to * (n + i)))
    })
}

/// Lanes of the low (or high) halves of `a` and `b`, interleaved.
fn unpack(a: u64, b: u64, bits: u32, high: u32) -> u64 {
    let n = 32 / bits;
    let mask = u64::MAX >> (64 - bits);
    (0..n).fold(0, |r, i| {
        let at = bits * (high * n + i);
        r | (((a >> at) & mask) << (bits * 2 * i)) | (((b >> at) & mask) << (bits * (2 * i + 1)))
    })
}

fn pmaddwd(a: u64, b: u64) -> u64 {
    (0..2).fold(0, |r, i| {
        let lane = |v: u64, k: u32| sx(v >> (16 * k), 16);
        let s = lane(a, 2 * i) * lane(b, 2 * i) + lane(a, 2 * i + 1) * lane(b, 2 * i + 1);
        r | ((s as u64 & 0xffff_ffff) << (32 * i))
    })
}

/// The operation with index `op`; `None` if there is none.
pub fn apply(op: u32, a: u64, b: u64) -> Option<u64> {
    let all = |c: bool| if c { u64::MAX } else { 0 };
    let l = |bits, f: &dyn Fn(u64, u64, i64, i64) -> u64| lanes(a, b, bits, f);
    // A shift by the whole count `b`: at or past the lane width, zero (or the sign).
    let sh = |bits: u32, f: &dyn Fn(u64, i64) -> u64| lanes(a, 0, bits, |x, _, sx, _| f(x, sx));
    Some(match op {
        0 => l(8, &|x, y, _, _| x + y),
        1 => l(16, &|x, y, _, _| x + y),
        2 => l(32, &|x, y, _, _| x + y),
        3 => l(8, &|_, _, x, y| sat(x + y, -128, 127)),
        4 => l(16, &|_, _, x, y| sat(x + y, -32768, 32767)),
        5 => l(8, &|x, y, _, _| sat((x + y) as i64, 0, 255)),
        6 => l(16, &|x, y, _, _| sat((x + y) as i64, 0, 65535)),
        7 => l(8, &|x, y, _, _| x.wrapping_sub(y)),
        8 => l(16, &|x, y, _, _| x.wrapping_sub(y)),
        9 => l(32, &|x, y, _, _| x.wrapping_sub(y)),
        10 => l(8, &|_, _, x, y| sat(x - y, -128, 127)),
        11 => l(16, &|_, _, x, y| sat(x - y, -32768, 32767)),
        12 => l(8, &|x, y, _, _| sat(x as i64 - y as i64, 0, 255)),
        13 => l(16, &|x, y, _, _| sat(x as i64 - y as i64, 0, 65535)),
        14 => l(16, &|_, _, x, y| (x * y) as u64),
        15 => l(16, &|_, _, x, y| ((x * y) >> 16) as u64),
        16 => pmaddwd(a, b),
        17 => l(8, &|x, y, _, _| all(x == y)),
        18 => l(16, &|x, y, _, _| all(x == y)),
        19 => l(32, &|x, y, _, _| all(x == y)),
        20 => l(8, &|_, _, x, y| all(x > y)),
        21 => l(16, &|_, _, x, y| all(x > y)),
        22 => l(32, &|_, _, x, y| all(x > y)),
        23 => pack(a, b, 16, -128, 127),
        24 => pack(a, b, 32, -32768, 32767),
        25 => pack(a, b, 16, 0, 255),
        26 => unpack(a, b, 8, 0),
        27 => unpack(a, b, 16, 0),
        28 => unpack(a, b, 32, 0),
        29 => unpack(a, b, 8, 1),
        30 => unpack(a, b, 16, 1),
        31 => unpack(a, b, 32, 1),
        32 => sh(16, &|x, _| if b >= 16 { 0 } else { x << b }),
        33 => sh(32, &|x, _| if b >= 32 { 0 } else { x << b }),
        34 => {
            if b >= 64 {
                0
            } else {
                a << b
            }
        }
        35 => sh(16, &|x, _| if b >= 16 { 0 } else { x >> b }),
        36 => sh(32, &|x, _| if b >= 32 { 0 } else { x >> b }),
        37 => {
            if b >= 64 {
                0
            } else {
                a >> b
            }
        }
        38 => sh(16, &|_, s| (s >> b.min(15)) as u64),
        39 => sh(32, &|_, s| (s >> b.min(31)) as u64),
        _ => return None,
    })
}
