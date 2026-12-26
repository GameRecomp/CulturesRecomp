// SPDX-License-Identifier: MIT
//! The upscaling filters. The pictures are enlarged on the graphics card (`gpu.rs`); what is
//! here on the processor is the mouse pointer's enlargement, a small picture made rarely. Pixels
//! are 0xAARRGGBB words.
//!
//! xBR and FSR 1.0 follow MIT-licensed code; their notices are in `THIRD-PARTY.md`:
//! - `xbr`: Hyllian's xBR-lv2 (the edge rules of its "noblend" shader, with the corners mixed by
//!   how much of a pixel an edge line covers), Copyright (C) 2011-2016 Hyllian - sergiogdb@gmail.com
//!
//! FSR, bicubic, Lanczos, scanlines and CRT are in `shaders/`.

/// How a picture is enlarged.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Filter {
    /// Every pixel a sharp square.
    #[default]
    Sharp,
    /// Bilinear.
    Smooth,
    Bicubic,
    Lanczos,
    Xbr,
    Fsr,
    Scanlines,
    Crt,
}

impl Filter {
    pub const ALL: [Filter; 8] = [
        Filter::Sharp,
        Filter::Smooth,
        Filter::Bicubic,
        Filter::Lanczos,
        Filter::Xbr,
        Filter::Fsr,
        Filter::Scanlines,
        Filter::Crt,
    ];

    /// The name in the settings file and the environment.
    pub fn name(self) -> &'static str {
        match self {
            Filter::Sharp => "sharp",
            Filter::Smooth => "smooth",
            Filter::Bicubic => "bicubic",
            Filter::Lanczos => "lanczos",
            Filter::Xbr => "xbr",
            Filter::Fsr => "fsr",
            Filter::Scanlines => "scanlines",
            Filter::Crt => "crt",
        }
    }

    pub fn by_name(name: &str) -> Option<Filter> {
        Filter::ALL.into_iter().find(|f| f.name() == name)
    }

    /// Whether the renderer does it by itself, with no program of ours.
    pub fn by_card(self) -> bool {
        matches!(self, Filter::Sharp | Filter::Smooth)
    }
}

/// A picture to read: `stride` pixels from one row to the next.
#[derive(Clone, Copy)]
pub struct Source<'a> {
    pub pixels: &'a [u32],
    pub stride: usize,
    pub width: usize,
    pub height: usize,
}

impl Source<'_> {
    /// The pixel at (x, y), the nearest one of the picture if that is outside.
    #[inline]
    fn at(&self, x: i32, y: i32) -> u32 {
        let x = x.clamp(0, self.width as i32 - 1) as usize;
        let y = y.clamp(0, self.height as i32 - 1) as usize;
        self.pixels[y * self.stride + x]
    }
}

/// Fewer pixels than this are not worth another thread.
const PER_THREAD: usize = 60_000;

/// Fill the rows of `out` (`width` pixels each) with `row(y, pixels)`, on several threads.
fn rows<T: Send>(out: &mut [T], width: usize, row: impl Fn(usize, &mut [T]) + Sync) {
    let threads = std::thread::available_parallelism()
        .map_or(1, |n| n.get())
        .min(16)
        .min(out.len() / PER_THREAD + 1);
    let height = out.len() / width.max(1);
    let band = height.div_ceil(threads).max(1);
    let work = |first: usize, part: &mut [T]| {
        for (i, line) in part.chunks_mut(width).enumerate() {
            row(first + i, line);
        }
    };
    if threads < 2 {
        work(0, out);
        return;
    }
    let mut left = Vec::new();
    std::thread::scope(|s| {
        for (n, part) in out.chunks_mut(band * width).enumerate() {
            let (work, first) = (&work, n * band);
            // A system without threads (a page without shared memory) does it all itself.
            let spawned = std::thread::Builder::new()
                .spawn_scoped(s, move || work(first, part))
                .is_ok();
            if !spawned {
                left.push(first);
            }
        }
    });
    for first in left {
        let end = ((first + band) * width).min(out.len());
        work(first, &mut out[first * width..end]);
    }
}

#[inline]
fn luma(p: u32) -> i32 {
    // Transparent (only in the pointer's pictures) is a colour of its own.
    if p >> 24 < 0x80 {
        return -256;
    }
    let [r, g, b] = [(p >> 16) & 0xff, (p >> 8) & 0xff, p & 0xff];
    ((2126 * r + 7152 * g + 722 * b) / 10000) as i32
}

/// What xBR finds out about one source pixel: a bit for each of its four corners.
#[derive(Clone, Copy, Default)]
struct Edges {
    any: u8,
    edr: u8,
    left: u8,
    up: u8,
    first: u8,
}

/// xBR over a picture with its own transparency.
fn xbr(src: Source, dst: &mut [u32], dw: usize, dh: usize) {
    let (w, h) = (src.width, src.height);
    let mut lumas = vec![0i16; w * h];
    rows(&mut lumas, w, |y, line| {
        for (x, l) in line.iter_mut().enumerate() {
            *l = luma(src.at(x as i32, y as i32)) as i16;
        }
    });
    let lumas = Lumas {
        of: &lumas,
        width: w,
        height: h,
    };
    let mut edges = vec![Edges::default(); w * h];
    rows(&mut edges, w, |y, line| {
        for (x, e) in line.iter_mut().enumerate() {
            *e = look(&lumas, x as i32, y as i32);
        }
    });
    // How much of a source pixel an output pixel is.
    let step = (w as f32 / dw as f32 + h as f32 / dh as f32) / 2.0;
    rows(dst, dw, |y, line| {
        let at_y = (y as f32 + 0.5) * h as f32 / dh as f32;
        let (sy, fy) = ((at_y as usize).min(h - 1), at_y.fract());
        for (x, out) in line.iter_mut().enumerate() {
            let at_x = (x as f32 + 0.5) * w as f32 / dw as f32;
            let (sx, fx) = ((at_x as usize).min(w - 1), at_x.fract());
            let edges = &edges[sy * w + sx];
            let (x, y) = (sx as i32, sy as i32);
            *out = if edges.any == 0 {
                src.at(x, y)
            } else {
                let near = [(0, 0), (0, -1), (-1, 0), (0, 1), (1, 0)]
                    .map(|(dx, dy)| src.at(x + dx, y + dy));
                corner(edges, &near, fx, fy, step)
            };
        }
    });
}

/// The lightness of every source pixel.
struct Lumas<'a> {
    of: &'a [i16],
    width: usize,
    height: usize,
}

impl Lumas<'_> {
    #[inline]
    fn at(&self, x: i32, y: i32) -> i32 {
        let x = x.clamp(0, self.width as i32 - 1) as usize;
        let y = y.clamp(0, self.height as i32 - 1) as usize;
        i32::from(self.of[y * self.width + x])
    }
}

/// What the edges around a pixel are.
fn look(lumas: &Lumas, x: i32, y: i32) -> Edges {
    let l = |dx: i32, dy: i32| lumas.at(x + dx, y + dy);
    let le = l(0, 0);
    let (ld, lf, lb, lh) = (l(-1, 0), l(1, 0), l(0, -1), l(0, 1));
    // No corner is cut unless two neighbours at it differ from the pixel.
    if (le == lf || le == lh)
        && (le == lb || le == lf)
        && (le == ld || le == lb)
        && (le == lh || le == ld)
    {
        return Edges::default();
    }
    let (a1, b1, c1) = (l(-1, -2), l(0, -2), l(1, -2));
    let (la, lc) = (l(-1, -1), l(1, -1));
    let (lg, li) = (l(-1, 1), l(1, 1));
    let (g5, h5, i5) = (l(-1, 2), l(0, 2), l(1, 2));
    let (a0, d0, g0) = (l(-2, -1), l(-2, 0), l(-2, 1));
    let (c4, f4, i4) = (l(2, -1), l(2, 0), l(2, 1));
    // The same neighbourhood turned for each of the four corners.
    let b = [lb, ld, lh, lf];
    let c = [lc, la, lg, li];
    let dr = [ld, lh, lf, lb];
    let fr = [lf, lb, ld, lh];
    let gr = [lg, li, lc, la];
    let hr = [lh, lf, lb, ld];
    let ir = [li, lc, la, lg];
    let i4r = [i4, c1, a0, g5];
    let i5r = [i5, c4, a1, g0];
    let h5r = [h5, f4, b1, d0];
    let f4r = [f4, b1, d0, h5];
    let df = |a: i32, b: i32| (a - b).abs();
    let wd = |v: [i32; 8]| {
        df(v[0], v[1]) + df(v[0], v[2]) + df(v[3], v[4]) + df(v[3], v[5]) + 4 * df(v[6], v[7])
    };
    let mut edges = Edges::default();
    for k in 0..4 {
        let level1 = le != fr[k] && le != hr[k];
        let wd1 = wd([le, c[k], gr[k], ir[k], h5r[k], f4r[k], hr[k], fr[k]]);
        let wd2 = wd([hr[k], dr[k], i5r[k], fr[k], i4r[k], b[k], le, ir[k]]);
        if !(level1 && wd2 >= wd1 + 26) {
            continue;
        }
        let bit = 1 << k;
        edges.any |= bit;
        edges.edr |= bit;
        if le != gr[k] && dr[k] != gr[k] && 2 * df(fr[k], gr[k]) <= df(hr[k], c[k]) {
            edges.left |= bit;
        }
        if le != c[k] && b[k] != c[k] && 2 * df(hr[k], c[k]) <= df(fr[k], gr[k]) {
            edges.up |= bit;
        }
        if df(le, fr[k]) <= df(le, hr[k]) {
            edges.first |= bit;
        }
    }
    edges
}

/// `a` with a share `t` of `b`, by opacity (the pointer's pictures have transparent pixels).
#[inline]
fn mix(a: u32, b: u32, t: f32) -> u32 {
    let (wa, wb) = ((a >> 24) as f32 * (1.0 - t), (b >> 24) as f32 * t);
    let alpha = wa + wb;
    if alpha <= 0.0 {
        return 0;
    }
    let channel = |shift: u32| {
        let (ca, cb) = ((a >> shift & 0xff) as f32, (b >> shift & 0xff) as f32);
        (((ca * wa + cb * wb) / alpha + 0.5) as u32) << shift
    };
    ((alpha + 0.5) as u32) << 24 | channel(16) | channel(8) | channel(0)
}

/// The colour at (fx, fy) inside the pixel; `near` is the pixel and its neighbours B, D, H and F,
/// `step` the size of an output pixel.
#[inline]
fn corner(edges: &Edges, near: &[u32; 5], fx: f32, fy: f32, step: f32) -> u32 {
    const A: [[f32; 4]; 3] = [[1.0, -1.0, -1.0, 1.0]; 3];
    const B: [[f32; 4]; 3] = [
        [1.0, 1.0, -1.0, -1.0],
        [0.5, 2.0, -0.5, -2.0],
        [2.0, 0.5, -2.0, -0.5],
    ];
    const C: [[f32; 4]; 3] = [
        [1.5, 0.5, -0.5, 0.5],
        [1.0, 1.0, -0.5, 0.0],
        [2.0, 0.0, -1.0, 0.5],
    ];
    // 1 / (|A| + |B|) of each line, the same for all four corners.
    const NORM: [f32; 3] = [1.0 / 2.0, 1.0 / 2.5, 1.0 / 2.5];
    let fine = 1.0 / step;
    // How much of the output pixel lies beyond the line: all, none, or a part of it.
    let beyond = |line: usize, k: usize| {
        let past = A[line][k] * fy + B[line][k] * fx - C[line][k];
        // The second and third line are steeper in one direction for one pair of corners and
        // in the other for the other, their sum the same.
        (past * NORM[line] * fine + 0.5).clamp(0.0, 1.0)
    };
    let mut share = [0.0f32; 4];
    for (k, share) in share.iter_mut().enumerate() {
        let bit = 1 << k;
        if edges.edr & bit != 0 {
            *share = beyond(0, k);
            if edges.left & bit != 0 {
                *share = share.max(beyond(1, k));
            }
        }
        if edges.up & bit != 0 {
            *share = share.max(beyond(2, k));
        }
    }
    // Which neighbour each corner takes: of F, H / B, F / D, B / H, D.
    const PICK: [[usize; 2]; 4] = [[4, 3], [1, 4], [2, 1], [3, 2]];
    let cut = |k: &usize| share[*k] > 0.0;
    let mixed = |k: Option<usize>| {
        k.map_or(near[0], |k| {
            let from = PICK[k][usize::from(edges.first & (1 << k) == 0)];
            mix(near[0], near[from], share[k])
        })
    };
    if share == [0.0; 4] {
        return near[0];
    }
    let one = mixed([0, 1, 2].into_iter().find(cut));
    let two = mixed([3, 2, 1].into_iter().find(cut));
    // Of two corners meeting here, the one that changes the pixel more.
    let here = luma(near[0]);
    if (luma(two) - here).abs() >= (luma(one) - here).abs() {
        two
    } else {
        one
    }
}

/// Enlarge a picture with transparency (the pointer): xBR at twice the size wanted, then each
/// four pixels mixed into one, which smooths the edges.
pub fn pointer(src: Source, dw: usize, dh: usize) -> Vec<u32> {
    let mut fine = vec![0; 4 * dw * dh];
    xbr(src, &mut fine, 2 * dw, 2 * dh);
    (0..dw * dh)
        .map(|i| {
            let at = 2 * (i / dw) * 2 * dw + 2 * (i % dw);
            let four = [
                fine[at],
                fine[at + 1],
                fine[at + 2 * dw],
                fine[at + 2 * dw + 1],
            ];
            // Colours weighted by how opaque they are.
            let (mut alpha, mut sum) = (0, [0; 3]);
            for p in four {
                let a = p >> 24;
                alpha += a;
                for (i, s) in sum.iter_mut().enumerate() {
                    *s += ((p >> (16 - 8 * i)) & 0xff) * a;
                }
            }
            if alpha == 0 {
                return 0;
            }
            (alpha / 4) << 24 | (sum[0] / alpha) << 16 | (sum[1] / alpha) << 8 | (sum[2] / alpha)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pointer_is_smoothed_and_keeps_its_transparency() {
        let white = 0xffff_ffffu32;
        // A diagonal edge between a white half and nothing.
        let src: Vec<u32> = (0..64)
            .map(|i| if i % 8 > i / 8 { white } else { 0 })
            .collect();
        let source = Source {
            pixels: &src,
            stride: 8,
            width: 8,
            height: 8,
        };
        let out = pointer(source, 16, 16);
        assert!(out.contains(&0) && out.contains(&white));
        assert!(
            out.iter().any(|&p| p != 0 && p >> 24 < 0xff),
            "no edge was smoothed"
        );
    }
}
