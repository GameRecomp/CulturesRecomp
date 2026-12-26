// SPDX-License-Identifier: MIT
//! Surfaces and what copies pixels between them.

use crate::api::{bytes, ld16, ld32, ld8, st16, st32, st8, vm};

/// A surface: its pixels in guest memory.
#[derive(Clone, Copy, Default)]
pub struct Surface {
    pub w: u32,
    pub h: u32,
    pub bpp: u32,
    pub pitch: u32,
    pub pixels: u32,
    pub caps: u32,
    /// Red, green, blue, alpha.
    pub masks: [u32; 4],
    /// Object index of the attached back buffer, or 0.
    pub back: usize,
    /// Object index of the palette, or 0.
    pub palette: usize,
    /// Source colour key.
    pub key: Option<u32>,
}

#[derive(Clone, Copy)]
pub struct Rect {
    pub l: i32,
    pub t: i32,
    pub r: i32,
    pub b: i32,
}

impl Rect {
    /// A rectangle from guest memory, or the whole surface.
    pub fn read(p: u32, s: &Surface) -> Rect {
        if p == 0 {
            return Rect {
                l: 0,
                t: 0,
                r: s.w as i32,
                b: s.h as i32,
            };
        }
        let v = |at| ld32(p + at) as i32;
        Rect {
            l: v(0),
            t: v(4),
            r: v(8),
            b: v(12),
        }
    }

    pub fn width(&self) -> i32 {
        self.r.wrapping_sub(self.l)
    }

    pub fn height(&self) -> i32 {
        self.b.wrapping_sub(self.t)
    }
}

pub fn masks(bpp: u32) -> [u32; 4] {
    match bpp {
        16 => [0xf800, 0x07e0, 0x001f, 0],
        24 | 32 => [0xff0000, 0x00ff00, 0x0000ff, 0],
        _ => [0; 4],
    }
}

/// A channel of a pixel, by its mask, as 0..255.
fn channel(v: u32, mask: u32) -> i32 {
    if mask == 0 {
        return 0;
    }
    let shift = mask.trailing_zeros();
    let max = u64::from(mask >> shift);
    (u64::from((v & mask) >> shift) * 255 / max) as i32
}

/// Five bits as eight, the top bits repeated below.
fn five(c: u32) -> u32 {
    c << 3 | c >> 2
}

/// A 5-6-5 pixel as 0x00RRGGBB.
fn from_565(v: u32) -> u32 {
    let g = (v >> 5) & 63;
    five((v >> 11) & 31) << 16 | (g << 2 | g >> 4) << 8 | five(v & 31)
}

/// A 5-5-5 pixel as 0x00RRGGBB.
fn from_555(v: u32) -> u32 {
    five((v >> 10) & 31) << 16 | five((v >> 5) & 31) << 8 | five(v & 31)
}

impl Surface {
    pub fn new(w: u32, h: u32, bpp: u32, caps: u32) -> Option<Surface> {
        let pitch = w.checked_mul(bpp / 8)?.checked_add(3)? & !3;
        let pixels = vm::heap_alloc(0, pitch.checked_mul(h)?, true);
        (pixels != 0).then_some(Surface {
            w,
            h,
            bpp,
            pitch,
            pixels,
            caps,
            masks: masks(bpp),
            ..Surface::default()
        })
    }

    pub fn bytes(&self) -> usize {
        (self.pitch * self.h) as usize
    }

    fn address(&self, x: u32, y: u32) -> u32 {
        self.pixels + y * self.pitch + x * (self.bpp / 8)
    }

    #[inline]
    fn pixel(&self, x: u32, y: u32) -> u32 {
        let a = self.address(x, y);
        match self.bpp {
            8 => ld8(a).into(),
            16 => ld16(a).into(),
            24 => u32::from(ld8(a)) | u32::from(ld16(a + 1)) << 8,
            _ => ld32(a),
        }
    }

    #[inline]
    fn put_pixel(&self, x: u32, y: u32, v: u32) {
        let a = self.address(x, y);
        match self.bpp {
            8 => st8(a, v as u8),
            16 => st16(a, v as u16),
            24 => {
                st8(a, v as u8);
                st16(a + 1, (v >> 8) as u16);
            }
            _ => st32(a, v),
        }
    }

    /// A pixel as 0x00RRGGBB.
    fn rgb(&self, palette: Option<&[u32; 256]>, v: u32) -> u32 {
        match self.bpp {
            8 => palette.map_or((v & 0xff) * 0x01_0101, |p| p[(v & 0xff) as usize]),
            16 if self.masks[1] == 0x07e0 => from_565(v),
            16 => from_555(v),
            _ => v & 0xff_ffff,
        }
    }

    /// The whole surface as `w * h` pixels of 0x00RRGGBB.
    pub fn convert(&self, palette: Option<&[u32; 256]>, out: &mut [u32]) {
        let width = self.w as usize;
        let green_has_six = self.masks[1] == 0x07e0;
        for (y, row) in out.chunks_exact_mut(width).enumerate() {
            let start = self.pixels + y as u32 * self.pitch;
            match (self.bpp, palette) {
                // As `rgb`, in a form the compiler turns into vector instructions.
                (16, _) => {
                    let source = bytes(start, 2 * width).as_chunks::<2>().0;
                    if green_has_six {
                        for (o, p) in row.iter_mut().zip(source) {
                            *o = from_565(u32::from(u16::from_le_bytes(*p)));
                        }
                    } else {
                        for (o, p) in row.iter_mut().zip(source) {
                            *o = from_555(u32::from(u16::from_le_bytes(*p)));
                        }
                    }
                }
                (8, Some(palette)) => {
                    for (o, &p) in row.iter_mut().zip(bytes(start, width).iter()) {
                        *o = palette[usize::from(p)];
                    }
                }
                (32, _) => {
                    let source = bytes(start, 4 * width).as_chunks::<4>().0;
                    for (o, p) in row.iter_mut().zip(source) {
                        *o = u32::from_le_bytes(*p) & 0xff_ffff;
                    }
                }
                _ => {
                    for (x, o) in row.iter_mut().enumerate() {
                        *o = self.rgb(palette, self.pixel(x as u32, y as u32));
                    }
                }
            }
        }
    }

    /// A picture of 0x00RRGGBB pixels into the surface, from its top left.
    pub fn put_picture(&self, rgb: &[u32], w: u32, h: u32) {
        let masks = [
            if self.masks[0] != 0 {
                self.masks[0]
            } else {
                0xf800
            },
            if self.masks[1] != 0 {
                self.masks[1]
            } else {
                0x07e0
            },
            if self.masks[2] != 0 {
                self.masks[2]
            } else {
                0x001f
            },
        ];
        for y in 0..h.min(self.h) {
            for x in 0..w.min(self.w) {
                let v = rgb[(y * w + x) as usize];
                match self.bpp {
                    32 | 24 => self.put_pixel(x, y, v),
                    16 => {
                        // Scale each 8-bit channel into its mask.
                        let p = masks
                            .iter()
                            .zip([v >> 16, v >> 8, v])
                            .fold(0, |p, (&m, c)| {
                                p | ((c & 0xff) >> (8 - m.count_ones().min(8)))
                                    << m.trailing_zeros()
                            });
                        self.put_pixel(x, y, p);
                    }
                    _ => {}
                }
            }
        }
    }

    pub fn fill(&self, r: Rect, color: u32) {
        let (l, right) = (r.l.max(0), r.r.min(self.w as i32));
        if l >= right {
            return;
        }
        let n = (right - l) as usize;
        for y in r.t.max(0)..r.b.min(self.h as i32) {
            let row = self.address(l as u32, y as u32);
            match self.bpp {
                8 => bytes(row, n).fill(color as u8),
                16 => bytes(row, 2 * n)
                    .as_chunks_mut::<2>()
                    .0
                    .fill((color as u16).to_le_bytes()),
                32 => bytes(row, 4 * n)
                    .as_chunks_mut::<4>()
                    .0
                    .fill(color.to_le_bytes()),
                _ => {
                    for x in l..right {
                        self.put_pixel(x as u32, y as u32, color);
                    }
                }
            }
        }
    }

    /// The column within `range` of `sr`'s one column whose colours (over `sr`'s rows, the
    /// transparent ones left out) are closest to the average of those columns.
    pub fn typical_column(&self, sr: Rect, key: Option<u32>, range: u32) -> i32 {
        let range = range as i32;
        let from = sr.l.saturating_sub(range).max(0);
        let to = sr.l.saturating_add(range).min(self.w as i32);
        let rows = sr.height();
        if to - from < 2 || rows <= 0 || rows > 256 || sr.t < 0 || sr.b > self.h as i32 {
            return sr.l;
        }
        let colours = |v: u32| [0, 1, 2].map(|i| channel(v, self.masks[i]));
        let at = |x: i32, y: i32| {
            let v = self.pixel(x as u32, (sr.t + y) as u32);
            (key != Some(v)).then(|| colours(v))
        };
        let means: Vec<Option<[i32; 3]>> = (0..rows)
            .map(|y| {
                let (sum, n) = (from..to)
                    .filter_map(|x| at(x, y))
                    .fold(([0; 3], 0), |(s, n), c| {
                        ([s[0] + c[0], s[1] + c[1], s[2] + c[2]], n + 1)
                    });
                (n != 0).then(|| sum.map(|s| s / n))
            })
            .collect();
        let distance = |x: i32| -> i64 {
            (0..rows)
                .filter_map(|y| Some((at(x, y)?, means[y as usize]?)))
                .map(|(c, m)| (0..3).map(|i| i64::from(c[i] - m[i]).pow(2)).sum::<i64>())
                .sum()
        };
        (from..to).min_by_key(|&x| distance(x)).unwrap_or(sr.l)
    }

    /// The period of the pattern across `sr`: the shift (from 1/16 to 1/2 of its width) at
    /// which its columns' brightness repeats best.
    fn pattern_period(&self, sr: Rect, key: Option<u32>) -> i32 {
        let w = sr.width();
        if !(32..=4096).contains(&w)
            || sr.l < 0
            || sr.t < 0
            || sr.r > self.w as i32
            || sr.b > self.h as i32
        {
            return 0;
        }
        let columns: Vec<i32> = (0..w)
            .map(|x| {
                let (sum, n) = (sr.t..sr.b)
                    .map(|y| self.pixel((sr.l + x) as u32, y as u32))
                    .filter(|&v| key != Some(v))
                    .fold((0, 0), |(s, n), v| {
                        let c: i32 = (0..3).map(|i| channel(v, self.masks[i])).sum();
                        (s + c, n + 1)
                    });
                if n != 0 {
                    sum / n
                } else {
                    0
                }
            })
            .collect();
        ((w / 16).max(8)..=w / 2)
            .min_by_key(|&p| {
                let score: i64 = columns
                    .iter()
                    .zip(&columns[p as usize..])
                    .map(|(a, b)| i64::from(a - b).pow(2))
                    .sum();
                score * 1024 / i64::from(w - p)
            })
            .unwrap_or(0)
    }
}

/// Copy rectangle `sr` of `s` onto rectangle `dr` of `d`, scaling by nearest neighbour if the
/// sizes differ, skipping the colour key if there is one.
pub fn blit(d: &Surface, dr: Rect, s: &Surface, sr: Rect, key: Option<u32>) {
    let (dw, dh, sw, sh) = (dr.width(), dr.height(), sr.width(), sr.height());
    if dw <= 0 || dh <= 0 || sw <= 0 || sh <= 0 {
        return;
    }
    let same = d.bpp == s.bpp;
    let inside = sr.l >= 0 && sr.r <= s.w as i32;
    // The columns of the destination rectangle that lie on the surface.
    let (x0, x1) = (0.max(-dr.l), dw.min((d.w as i32).saturating_sub(dr.l)));
    for y in 0.max(-dr.t)..dh.min((d.h as i32).saturating_sub(dr.t)) {
        let dy = (dr.t + y) as u32;
        let sy = sr.t + (i64::from(y) * i64::from(sh) / i64::from(dh)) as i32;
        if sy < 0 || sy >= s.h as i32 {
            continue;
        }
        let sy = sy as u32;
        if same && dw == sw && inside && x0 < x1 {
            let size = s.bpp / 8;
            let from = s.pixels + sy * s.pitch + (sr.l + x0) as u32 * size;
            let to = d.pixels + dy * d.pitch + (dr.l + x0) as u32 * size;
            let n = (x1 - x0) as usize;
            if key.is_none() {
                // SAFETY: two rows inside the surfaces, which may overlap.
                unsafe {
                    std::ptr::copy(
                        bytes(from, n * size as usize).as_ptr(),
                        bytes(to, n * size as usize).as_mut_ptr(),
                        n * size as usize,
                    );
                }
                continue;
            }
            if s.bpp == 16 {
                // A keyed 16-bit row at its own size: the pixels not the key.
                let k = (key.unwrap_or(0) as u16).to_le_bytes();
                for i in 0..n as u32 {
                    let p = ld16(from + 2 * i);
                    if p.to_le_bytes() != k {
                        st16(to + 2 * i, p);
                    }
                }
                continue;
            }
        }
        for x in x0..x1 {
            let sx = sr.l + (i64::from(x) * i64::from(sw) / i64::from(dw)) as i32;
            if sx < 0 || sx >= s.w as i32 {
                continue;
            }
            let v = s.pixel(sx as u32, sy);
            if key != Some(v) {
                d.put_pixel((dr.l + x) as u32, dy, v);
            }
        }
    }
}

/// A picture with a repeating pattern (a balustrade) drawn `width` wide: its left half at the
/// left, its right half at the right end, and between them its pattern's period as often as
/// fits, each copy stretched a little so that they fit exactly.
pub fn widen(d: &Surface, dr: Rect, s: &Surface, sr: Rect, key: Option<u32>, width: i32) {
    let pw = sr.width();
    let half = pw / 2;
    let period = s.pattern_period(sr, key);
    if width <= pw || dr.width() != pw || period <= 0 || period > half {
        blit(d, dr, s, sr, key);
        return;
    }
    // The halves' meeting points lie at the source's middle: the copies of the period start
    // there too, so the pattern runs on through them.
    let (left, right) = (dr.l + half, dr.l + width - (pw - half));
    let gap = right - left;
    let middle = sr.l + half;
    let to = |l, r| Rect {
        l,
        t: dr.t,
        r,
        b: dr.b,
    };
    let from = |l, r| Rect {
        l,
        t: sr.t,
        r,
        b: sr.b,
    };
    blit(d, to(dr.l, left), s, from(sr.l, middle), key);
    let mut n = (gap + period / 2) / period;
    if n < 1 && gap > 0 {
        n = 1;
    }
    for i in 0..n {
        let at = |i| left + (i64::from(gap) * i64::from(i) / i64::from(n)) as i32;
        blit(
            d,
            to(at(i), at(i + 1)),
            s,
            from(middle, middle + period),
            key,
        );
    }
    blit(d, to(right, dr.l + width), s, from(middle, sr.r), key);
}
