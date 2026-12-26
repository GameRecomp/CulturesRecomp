// SPDX-License-Identifier: MIT
//! Two blitters of the games on the Cultures 2 engine, in Rust: sprites with transparency, and
//! their shadows.
//!
//! The first is the busiest function of a mission: it draws a sprite whose pixels are a palette
//! index and how opaque it is, run by run, in MMX. The second darkens the picture under a
//! shadow's runs, with three divisions a pixel in the game's code (slow above all in a browser).
//! The hooks (`[binary.patch] hooks`) draw the 32-bit case themselves and leave everything else
//! (16 bits, a sprite of another kind, a palette not yet made) to the game's functions. What
//! they write is, pixel for pixel, what those write (docs/RESEARCH.md, "The sprite blitter").
//!
//! Both are methods of a set of sprites (`ecx`), called with the sprite's number, the picture to
//! draw into, where, and the palette.

use rc_hle::api::ret;
use rc_runtime::cpu::{Cpu, EAX, ECX, ESP};
use rc_runtime::{dispatch, mem};

/// The function in each build.
const BUILDS: [u32; 5] = [
    0x0045_9aaa, // Cultures 2
    0x0046_15b2, // Northland
    0x0046_534f, // 8th Wonder
    0x0046_427f, // 8th Wonder, Spanish
    0x0046_4b77, // the Saga (GameSaga.exe)
];

/// The shadows' function in each build, in the same order.
const SHADOWS: [u32; 5] = [
    0x0048_bdc5, // Cultures 2
    0x0049_6f45, // Northland
    0x0049_b930, // 8th Wonder
    0x0049_a3cb, // 8th Wonder, Spanish
    0x0049_ac25, // the Saga
];

/// In the set: the number of its first sprite, how many, their entries (24 bytes each), the
/// runs of pixels and where each line's run is.
const FIRST: u32 = 0x4;
const COUNT: u32 = 0x8;
const ENTRIES: u32 = 0x24;
const DATA: u32 = 0x28;
const LINES: u32 = 0x2c;
/// An entry: its kind, its rectangle (x, y, width, height) and its first line.
const KIND: u32 = 0x0;
const RECT: u32 = 0x4;
const FIRST_LINE: u32 = 0x14;
/// The kinds the two functions draw.
const BLENDED: u32 = 4;
const SHADOW: u32 = 2;
/// In the picture: how its pixels are kept (2: 32 bits), the rectangle drawing keeps to, the
/// width, the 32-bit pixels and the pixels from one row to the next.
const DEPTH: u32 = 0x4;
const CLIP: u32 = 0x8;
const WIDTH: u32 = 0x10;
const PIXELS: u32 = 0x2c;
const PITCH: u32 = 0x30;
/// In the palette: its 256 colours as 32-bit pixels, once made.
const COLOURS: u32 = 0x408;
/// A line without pixels.
const EMPTY: u32 = 0xffff_ffff;

#[derive(Clone, Copy)]
struct Rect {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

unsafe fn rect(at: u32) -> Rect {
    let word = |i: u32| mem::ld32(at + 4 * i) as i32;
    Rect {
        x: word(0),
        y: word(1),
        w: word(2),
        h: word(3),
    }
}

impl Rect {
    fn overlaps(&self, c: &Rect) -> bool {
        self.x.wrapping_add(self.w) > c.x
            && c.x.wrapping_add(c.w) > self.x
            && self.y.wrapping_add(self.h) > c.y
            && c.h.wrapping_add(c.y) > self.y
    }

    /// The part inside `c`, as the game cuts it.
    fn within(&self, c: &Rect) -> Rect {
        let mut r = *self;
        if r.x < c.x {
            r.w = r.w.wrapping_add(r.x.wrapping_sub(c.x));
            r.x = c.x;
        }
        if r.y < c.y {
            r.h = r.h.wrapping_add(r.y.wrapping_sub(c.y));
            r.y = c.y;
        }
        if r.x.wrapping_add(r.w) > c.w.wrapping_add(c.x) {
            r.w = c.w.wrapping_sub(r.x).wrapping_add(c.x);
        }
        if r.y.wrapping_add(r.h) > c.h.wrapping_add(c.y) {
            r.h = c.h.wrapping_sub(r.y).wrapping_add(c.y);
        }
        r
    }
}

/// `under` with `over` on it, `a` of 256 parts: each of the four channels
/// `(u * (256 - a) + o * a) / 256`, two at a time (their sums stay within 16 bits each).
#[inline]
fn blend(under: u32, over: u32, a: u32) -> u32 {
    const PAIR: u32 = 0x00ff_00ff;
    let b = 256 - a;
    let low = (under & PAIR) * b + (over & PAIR) * a;
    let high = ((under >> 8) & PAIR) * b + ((over >> 8) & PAIR) * a;
    ((low >> 8) & PAIR) | (high & !PAIR)
}

/// A pixel in shadow, as the game computes it: two thirds of each channel, and a sixteenth of
/// two thirds of red and blue added to blue. The fourth byte counts into red (the game shifts
/// without masking it away), so the same is done here, wrapping.
#[inline]
fn shade(p: u32) -> u32 {
    let r = ((p >> 15) & 0x1_fffe) / 3;
    let g = ((p >> 7) & 0x1fe) / 3;
    let b = ((p & 0xff) << 1) / 3;
    ((g | r.wrapping_shl(8)).wrapping_shl(8)) | (b + ((b + r) >> 4))
}

/// What one call draws.
struct Sprite {
    /// The runs, the table of the lines' starts (at the first line drawn) and the colours.
    data: u32,
    lines: u32,
    colours: u32,
    /// Where the sprite's left edge is, and the rows and columns it is cut to.
    x: i32,
    cut: Rect,
    /// Its right edge is beyond the picture's.
    over_right: bool,
    pixels: u32,
    pitch: u32,
}

impl Sprite {
    /// What the call `c` of the function for `kind` draws, or `None` for one the game's
    /// function is to handle.
    unsafe fn of(c: &Cpu, kind: u32) -> Option<Sprite> {
        let argument = |i: u32| mem::ld32(c.r[ESP].wrapping_add(4 + 4 * i));
        let (set, id, picture) = (c.r[ECX], argument(0), argument(1));
        let number = id.wrapping_sub(mem::ld32(set + FIRST));
        if number >= mem::ld32(set + COUNT) {
            return None;
        }
        let entry = mem::ld32(set + ENTRIES).wrapping_add(number.wrapping_mul(24));
        if mem::ld32(entry + KIND) != kind || mem::ld32(picture + DEPTH) != 2 {
            return None;
        }
        let colours = if kind == BLENDED {
            let made = mem::ld32(argument(4) + COLOURS);
            if made == 0 {
                return None;
            }
            made
        } else {
            0
        };
        let mut at = rect(entry + RECT);
        at.x = at.x.wrapping_add(argument(2) as i32);
        at.y = at.y.wrapping_add(argument(3) as i32);
        let clip = rect(picture + CLIP);
        if !at.overlaps(&clip) {
            return None;
        }
        let mut lines =
            mem::ld32(set + LINES).wrapping_add(mem::ld32(entry + FIRST_LINE).wrapping_mul(4));
        if at.y < 0 {
            lines = lines.wrapping_add((at.y.wrapping_neg() as u32).wrapping_mul(4));
        }
        Some(Sprite {
            data: mem::ld32(set + DATA),
            lines,
            colours,
            x: at.x,
            cut: at.within(&clip),
            over_right: at.x.wrapping_add(at.w).wrapping_sub(1)
                >= mem::ld32(picture + WIDTH) as i32,
            pixels: mem::ld32(picture + PIXELS),
            pitch: mem::ld32(picture + PITCH),
        })
    }

    /// Darken the picture under the sprite's runs: a shadow has no pixels of its own.
    unsafe fn shadow(&self) {
        let mut row = self.cut.y as u32;
        // The game counts the rows in 16 bits.
        for i in 0..self.cut.h.max(0) as u32 {
            let line = mem::ld32(self.lines.wrapping_add(4 * i));
            let this = row;
            row = row.wrapping_add(1);
            if line == EMPTY {
                continue;
            }
            let start = self
                .pixels
                .wrapping_add(self.pitch.wrapping_mul(this).wrapping_mul(4));
            let mut x = self.x.wrapping_add((line >> 22) as i32);
            let mut run = self.data.wrapping_add(line & 0x3f_ffff);
            let cut = x < 0 || self.over_right;
            let last = self.cut.x.wrapping_add(self.cut.w).wrapping_sub(1);
            loop {
                let k = mem::ld8(run);
                run = run.wrapping_add(1);
                if k == 0 {
                    break;
                }
                let n = u32::from(k & 0x7f);
                if k & 0x80 != 0 {
                    x = x.wrapping_add(n as i32);
                    continue;
                }
                if cut {
                    for _ in 0..n {
                        if x >= 0 && x <= last {
                            let at = start.wrapping_add((x as u32).wrapping_mul(4));
                            mem::st32(at, shade(mem::ld32(at)));
                        }
                        x = x.wrapping_add(1);
                    }
                } else {
                    let at = start.wrapping_add((x as u32).wrapping_mul(4));
                    for p in mem::slice(at, 4 * n as usize).as_chunks_mut::<4>().0 {
                        *p = shade(u32::from_le_bytes(*p)).to_le_bytes();
                    }
                    x = x.wrapping_add(n as i32);
                }
            }
        }
    }

    unsafe fn draw(&self) {
        let colour = |index: u8| mem::ld32(self.colours + 4 * u32::from(index));
        let mut row = self.cut.y as u32;
        for i in 0..self.cut.h.max(0) as u32 {
            let line = mem::ld32(self.lines.wrapping_add(4 * i));
            let this = row;
            row = row.wrapping_add(1);
            if line == EMPTY {
                continue;
            }
            let start = self
                .pixels
                .wrapping_add(self.pitch.wrapping_mul(this).wrapping_mul(4));
            let mut x = self.x.wrapping_add((line >> 22) as i32);
            let mut run = self.data.wrapping_add(line & 0x3f_ffff);
            // A line that starts left of the picture, or of a sprite that reaches beyond its
            // right edge, is drawn pixel by pixel against the columns; the others as they are.
            let cut = x < 0 || self.over_right;
            let last = self.cut.x.wrapping_add(self.cut.w).wrapping_sub(1);
            loop {
                let k = mem::ld8(run);
                run = run.wrapping_add(1);
                if k == 0 {
                    break;
                }
                let n = u32::from(k & 0x7f);
                if k & 0x80 != 0 {
                    x = x.wrapping_add(n as i32);
                    continue;
                }
                let pairs = mem::slice(run, 2 * n as usize).as_chunks::<2>().0;
                run = run.wrapping_add(2 * n);
                if cut {
                    for &[index, a] in pairs {
                        if x >= 0 && x <= last {
                            let at = start.wrapping_add((x as u32).wrapping_mul(4));
                            // The game leaves the fourth channel empty here.
                            let mixed = blend(mem::ld32(at), colour(index), a.into());
                            mem::st32(at, mixed & 0x00ff_ffff);
                        }
                        x = x.wrapping_add(1);
                    }
                } else {
                    let at = start.wrapping_add((x as u32).wrapping_mul(4));
                    let under = mem::slice(at, 4 * n as usize).as_chunks_mut::<4>().0;
                    for (to, &[index, a]) in under.iter_mut().zip(pairs) {
                        let mixed = blend(u32::from_le_bytes(*to), colour(index), a.into());
                        *to = mixed.to_le_bytes();
                    }
                    x = x.wrapping_add(n as i32);
                }
            }
        }
    }
}

unsafe extern "C" fn blit<const BUILD: usize>(cpu: *mut Cpu) {
    let c = &mut *cpu;
    if let Some(sprite) = Sprite::of(c, BLENDED) {
        sprite.draw();
        // The function ends its use of MMX (`emms`) and takes its five arguments with it.
        c.fpu_tag = 0xffff;
        let eax = c.r[EAX];
        ret(c, eax, 5);
    } else if let Some(original) = dispatch::lookup_lifted(BUILDS[BUILD]) {
        original(cpu);
    }
}

unsafe extern "C" fn darken<const BUILD: usize>(cpu: *mut Cpu) {
    let c = &mut *cpu;
    if let Some(sprite) = Sprite::of(c, SHADOW) {
        sprite.shadow();
        let eax = c.r[EAX];
        ret(c, eax, 5);
    } else if let Some(original) = dispatch::lookup_lifted(SHADOWS[BUILD]) {
        original(cpu);
    }
}

pub fn register() {
    let shadows: [unsafe extern "C" fn(*mut Cpu); 5] = [
        darken::<0>,
        darken::<1>,
        darken::<2>,
        darken::<3>,
        darken::<4>,
    ];
    for (at, wrapper) in SHADOWS.into_iter().zip(shadows) {
        dispatch::hook(at, wrapper);
    }
    let wrappers: [unsafe extern "C" fn(*mut Cpu); 5] =
        [blit::<0>, blit::<1>, blit::<2>, blit::<3>, blit::<4>];
    for (at, wrapper) in BUILDS.into_iter().zip(wrappers) {
        dispatch::hook(at, wrapper);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_channels_at_a_time_give_what_one_at_a_time_does() {
        let mut seed = 0x1234_5678_9abc_def0u64;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed as u32
        };
        for case in 0..100_000u32 {
            let (under, over) = match case {
                0 => (0, 0xffff_ffff),
                1 => (0xffff_ffff, 0xffff_ffff),
                _ => (next(), next()),
            };
            for a in [0, 1, 127, 128, 254, 255, next() & 0xff] {
                let one = (0..4).fold(0, |sum, i| {
                    let u = (under >> (8 * i)) & 0xff;
                    let o = (over >> (8 * i)) & 0xff;
                    sum | ((u * (256 - a) + o * a) >> 8) << (8 * i)
                });
                assert_eq!(blend(under, over, a), one, "{under:08x} {over:08x} {a}");
            }
        }
    }

    #[test]
    fn a_shadow_darkens_and_tints_blue() {
        assert_eq!(shade(0x00ff_ffff), 0x00aa_aabf);
        assert_eq!(shade(0x0000_0000), 0);
        assert_eq!(shade(0x0030_6090), 0x0020_4068);
    }

    #[test]
    fn cut_as_the_game_cuts() {
        let clip = Rect {
            x: 0,
            y: 0,
            w: 800,
            h: 600,
        };
        let r = Rect {
            x: -10,
            y: 590,
            w: 30,
            h: 30,
        }
        .within(&clip);
        assert_eq!((r.x, r.y, r.w, r.h), (0, 590, 20, 10));
    }
}
