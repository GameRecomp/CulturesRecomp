// SPDX-License-Identifier: MIT
//! Upscaling filters, computed on the processor: the same picture from every SDL renderer and in
//! a browser, and usable where the game itself enlarges its picture (the wheel zoom). Pixels are
//! 0xAARRGGBB words.
//!
//! xBR and FSR 1.0 follow MIT-licensed code; their notices are in `THIRD-PARTY.md`:
//! - `xbr`: Hyllian's xBR-lv2 (the edge rules of its "noblend" shader, with the corners mixed by
//!   how much of a pixel an edge line covers), Copyright (C) 2011-2016 Hyllian - sergiogdb@gmail.com
//! - `fsr`: AMD FidelityFX Super Resolution 1.0 (EASU and RCAS), Copyright (c) 2021 Advanced
//!   Micro Devices, Inc.
//!
//! Bicubic, Lanczos, scanlines and CRT are this project's own.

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

    /// Whether the menu offers it here. A browser computes on one processor, where FSR takes a
    /// quarter of a second a frame.
    pub fn offered(self) -> bool {
        !(cfg!(target_os = "emscripten") && self == Filter::Fsr)
    }

    /// Whether the graphics card does it by itself.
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

/// Enlarge `src` to `dw` x `dh` pixels of `dst`.
pub fn scale(filter: Filter, src: Source, dst: &mut [u32], dw: usize, dh: usize) {
    if src.width == 0 || src.height == 0 || dw == 0 || dh == 0 || dst.len() < dw * dh {
        return;
    }
    let dst = &mut dst[..dw * dh];
    match filter {
        Filter::Sharp => sharp(src, dst, dw, dh),
        Filter::Smooth => separable(src, dst, dw, dh, 1, |d| (1.0 - d).max(0.0)),
        Filter::Bicubic => separable(src, dst, dw, dh, 2, catmull_rom),
        Filter::Lanczos => separable(src, dst, dw, dh, 2, lanczos2),
        Filter::Xbr => xbr(src, dst, dw, dh, OPAQUE),
        Filter::Fsr => fsr(src, dst, dw, dh),
        Filter::Scanlines => screen(src, dst, dw, dh, false),
        Filter::Crt => screen(src, dst, dw, dh, true),
    }
}

fn sharp(src: Source, dst: &mut [u32], dw: usize, dh: usize) {
    rows(dst, dw, |y, line| {
        let sy = ((2 * y + 1) * src.height / (2 * dh)) as i32;
        for (x, p) in line.iter_mut().enumerate() {
            *p = src.at(((2 * x + 1) * src.width / (2 * dw)) as i32, sy);
        }
    });
}

#[inline]
fn channels(p: u32) -> [f32; 3] {
    [
        ((p >> 16) & 0xff) as f32,
        ((p >> 8) & 0xff) as f32,
        (p & 0xff) as f32,
    ]
}

#[inline]
fn pixel(c: [f32; 3]) -> u32 {
    let byte = |v: f32| (v + 0.5).clamp(0.0, 255.0) as u32;
    0xff00_0000 | byte(c[0]) << 16 | byte(c[1]) << 8 | byte(c[2])
}

fn catmull_rom(d: f32) -> f32 {
    let d = d.abs();
    if d < 1.0 {
        1.5 * d * d * d - 2.5 * d * d + 1.0
    } else if d < 2.0 {
        -0.5 * d * d * d + 2.5 * d * d - 4.0 * d + 2.0
    } else {
        0.0
    }
}

fn lanczos2(d: f32) -> f32 {
    let d = d.abs();
    if d < 1e-4 {
        1.0
    } else if d < 2.0 {
        let p = std::f32::consts::PI * d;
        2.0 * p.sin() * (p / 2.0).sin() / (p * p)
    } else {
        0.0
    }
}

/// For each of `n` output places: the first source place and the weights of the taps.
fn taps(from: usize, n: usize, radius: usize, kernel: fn(f32) -> f32) -> Vec<(i32, [f32; 4])> {
    (0..n)
        .map(|i| {
            let at = (i as f32 + 0.5) * from as f32 / n as f32 - 0.5;
            let first = at.floor() as i32 - (radius as i32 - 1);
            let mut w = [0.0; 4];
            for (k, w) in w.iter_mut().enumerate().take(2 * radius) {
                *w = kernel(at - (first + k as i32) as f32);
            }
            let sum: f32 = w.iter().sum();
            (first, w.map(|v| v / sum))
        })
        .collect()
}

fn separable(
    src: Source,
    dst: &mut [u32],
    dw: usize,
    dh: usize,
    radius: usize,
    kernel: fn(f32) -> f32,
) {
    let across = taps(src.width, dw, radius, kernel);
    let down = taps(src.height, dh, radius, kernel);
    let n = 2 * radius;
    rows(dst, dw, |y, line| {
        let (top, weights) = down[y];
        // The source rows of this line mixed first, then along the line.
        let mut mixed = vec![[0.0f32; 3]; src.width];
        for (k, w) in weights.iter().enumerate().take(n) {
            for (x, m) in mixed.iter_mut().enumerate() {
                let c = channels(src.at(x as i32, top + k as i32));
                for i in 0..3 {
                    m[i] += c[i] * w;
                }
            }
        }
        for (x, p) in line.iter_mut().enumerate() {
            let (first, weights) = across[x];
            let mut c = [0.0; 3];
            for (k, w) in weights.iter().enumerate().take(n) {
                let m = mixed[(first + k as i32).clamp(0, src.width as i32 - 1) as usize];
                for i in 0..3 {
                    c[i] += m[i] * w;
                }
            }
            *p = pixel(c);
        }
    });
}

/// Lines of a tube screen: each source row is bright at its top and darker towards its foot;
/// with `mask`, also red, green and blue stripes of the screen itself.
fn screen(src: Source, dst: &mut [u32], dw: usize, dh: usize, mask: bool) {
    let across = taps(src.width, dw, 1, |d| (1.0 - d.abs()).max(0.0));
    rows(dst, dw, |y, line| {
        let at = (y as f32 + 0.5) * src.height as f32 / dh as f32;
        let off = at.fract(); // 0 at the row's top, 1 at its foot
        let light = 1.0 - 0.5 * off * off;
        let sy = at as i32;
        for (x, p) in line.iter_mut().enumerate() {
            let (first, w) = across[x];
            let a = channels(src.at(first, sy));
            let b = channels(src.at(first + 1, sy));
            let mut c = [0.0; 3];
            for i in 0..3 {
                c[i] = (a[i] * w[0] + b[i] * w[1]) * light * 1.12;
                if mask {
                    c[i] *= if x % 3 == i { 1.18 } else { 0.86 };
                }
            }
            *p = pixel(c);
        }
    });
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

/// A frame's pixels say nothing in their top byte: they are all opaque.
const OPAQUE: u32 = 0xff00_0000;

/// `solid` is added to every pixel read: [`OPAQUE`] for a frame, 0 for a picture with its own
/// transparency.
fn xbr(src: Source, dst: &mut [u32], dw: usize, dh: usize, solid: u32) {
    let (w, h) = (src.width, src.height);
    let mut lumas = vec![0i16; w * h];
    rows(&mut lumas, w, |y, line| {
        for (x, l) in line.iter_mut().enumerate() {
            *l = luma(src.at(x as i32, y as i32) | solid) as i16;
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
                src.at(x, y) | solid
            } else {
                let near = [(0, 0), (0, -1), (-1, 0), (0, 1), (1, 0)]
                    .map(|(dx, dy)| src.at(x + dx, y + dy) | solid);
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

/// A colour with room to compute with; the fourth value is its brightness for FSR.
type Colour = [f32; 4];

/// The source in numbers, with a border of two pixels around it, and for each pixel the edge
/// through it (direction across and down, strength across and down).
struct Fine {
    colours: Vec<Colour>,
    edges: Vec<[f32; 4]>,
    stride: usize,
}

impl Fine {
    fn new(src: &Source) -> Fine {
        let stride = src.width + 4;
        let mut colours = vec![[0.0; 4]; stride * (src.height + 4)];
        rows(&mut colours, stride, |y, line| {
            for (x, c) in line.iter_mut().enumerate() {
                let [r, g, b] = channels(src.at(x as i32 - 2, y as i32 - 2));
                *c = [r, g, b, g + 0.5 * (r + b)];
            }
        });
        let mut edges = vec![[0.0; 4]; colours.len()];
        rows(&mut edges, stride, |y, line| {
            for (x, e) in line.iter_mut().enumerate() {
                if x == 0 || y == 0 || x + 1 >= stride || y + 1 >= src.height + 4 {
                    continue;
                }
                let at = y * stride + x;
                let m = colours[at][3];
                let axis = |before: f32, after: f32| {
                    let most = (after - m).abs().max((m - before).abs());
                    let d = after - before;
                    let l = if most > 0.0 {
                        (d.abs() / most).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    (d, l * l)
                };
                let (dx, lx) = axis(colours[at - 1][3], colours[at + 1][3]);
                let (dy, ly) = axis(colours[at - stride][3], colours[at + stride][3]);
                *e = [dx, dy, lx, ly];
            }
        });
        Fine {
            colours,
            edges,
            stride,
        }
    }
}

/// FSR 1.0: the edge-adapting enlargement (EASU), then its sharpening (RCAS).
fn fsr(src: Source, dst: &mut [u32], dw: usize, dh: usize) {
    let fine = Fine::new(&src);
    let mut enlarged = vec![[0.0f32; 4]; dw * dh];
    rows(&mut enlarged, dw, |y, line| {
        let at_y = (y as f32 + 0.5) * src.height as f32 / dh as f32 - 0.5;
        for (x, p) in line.iter_mut().enumerate() {
            let at_x = (x as f32 + 0.5) * src.width as f32 / dw as f32 - 0.5;
            *p = easu(&fine, at_x, at_y);
        }
    });
    rows(dst, dw, |y, line| {
        let row = |y: usize| &enlarged[y * dw..(y + 1) * dw];
        let (above, here, below) = (row(y.saturating_sub(1)), row(y), row((y + 1).min(dh - 1)));
        for (x, p) in line.iter_mut().enumerate() {
            let (left, right) = (x.saturating_sub(1), (x + 1).min(dw - 1));
            *p = rcas(&above[x], &here[left], &here[x], &here[right], &below[x]);
        }
    });
}

#[inline]
fn easu(fine: &Fine, at_x: f32, at_y: f32) -> Colour {
    let (fx, fy) = (at_x.floor(), at_y.floor());
    let (px, py) = (at_x - fx, at_y - fy);
    let s = fine.stride;
    // The pixel up and left of the place (`f` in the reference), inside the border.
    let at = (fy as isize + 2) as usize * s + (fx as isize + 2) as usize;
    // The edge at the place, between those of the four pixels around it.
    let shares = [
        (1.0 - px) * (1.0 - py),
        px * (1.0 - py),
        (1.0 - px) * py,
        px * py,
    ];
    let mut edge = [0.0f32; 4];
    for (share, offset) in shares.into_iter().zip([0, 1, s, s + 1]) {
        for (e, v) in edge.iter_mut().zip(fine.edges[at + offset]) {
            *e += share * v;
        }
    }
    let mut dir = [edge[0], edge[1]];
    let mut len = (edge[2] + edge[3]) * 0.5;
    let r = dir[0] * dir[0] + dir[1] * dir[1];
    // The threshold of the reference is for colours of 0 to 1.
    if r < 255.0 * 255.0 / 32768.0 {
        dir = [1.0, 0.0];
    } else {
        let r = r.sqrt().recip();
        dir = [dir[0] * r, dir[1] * r];
    }
    len *= len;
    let stretch = (dir[0] * dir[0] + dir[1] * dir[1]) / dir[0].abs().max(dir[1].abs());
    let size = [1.0 + (stretch - 1.0) * len, 1.0 - 0.5 * len];
    let lobe = 0.5 - 0.29 * len;
    let clip = 1.0 / lobe;
    // The twelve pixels around, by the names of the reference:
    //      b c
    //    e f g h
    //    i j k l
    //      n o
    const AT: [(f32, f32); 12] = [
        (0.0, -1.0),
        (1.0, -1.0),
        (-1.0, 0.0),
        (0.0, 0.0),
        (1.0, 0.0),
        (2.0, 0.0),
        (-1.0, 1.0),
        (0.0, 1.0),
        (1.0, 1.0),
        (2.0, 1.0),
        (0.0, 2.0),
        (1.0, 2.0),
    ];
    // All twelve weights first, side by side: the processor does several at once.
    let mut weights = [0.0f32; 12];
    for (w, (dx, dy)) in weights.iter_mut().zip(AT) {
        let (x, y) = (dx - px, dy - py);
        let u = (x * dir[0] + y * dir[1]) * size[0];
        let v = (y * dir[0] - x * dir[1]) * size[1];
        let d2 = lesser(u * u + v * v, clip);
        let base = 0.4 * d2 - 1.0;
        let window = lobe * d2 - 1.0;
        *w = (1.5625 * base * base - 0.5625) * window * window;
    }
    let taps = [
        at - s,
        at - s + 1,
        at - 1,
        at,
        at + 1,
        at + 2,
        at + s - 1,
        at + s,
        at + s + 1,
        at + s + 2,
        at + 2 * s,
        at + 2 * s + 1,
    ];
    let mut sum = [0.0f32; 4];
    let mut weight = 0.0;
    for (tap, w) in taps.into_iter().zip(weights) {
        let colour = fine.colours[tap];
        for i in 0..4 {
            sum[i] += colour[i] * w;
        }
        weight += w;
    }
    // No ringing beyond the four pixels nearest the place.
    let near = [at, at + 1, at + s, at + s + 1].map(|i| fine.colours[i]);
    let scale = weight.recip();
    let mut out = [0.0f32; 4];
    for i in 0..4 {
        let low = lesser(
            lesser(near[0][i], near[1][i]),
            lesser(near[2][i], near[3][i]),
        );
        let high = greater(
            greater(near[0][i], near[1][i]),
            greater(near[2][i], near[3][i]),
        );
        out[i] = lesser(greater(sum[i] * scale, low), high);
    }
    out
}

/// The smaller and the greater of two numbers, without the care for NaN of `min` and `max`,
/// which costs time here.
#[inline]
fn lesser(a: f32, b: f32) -> f32 {
    if a < b {
        a
    } else {
        b
    }
}

#[inline]
fn greater(a: f32, b: f32) -> f32 {
    if a > b {
        a
    } else {
        b
    }
}

#[inline]
fn rcas(b: &Colour, d: &Colour, e: &Colour, f: &Colour, h: &Colour) -> u32 {
    // The strongest sharpening that no channel clips with.
    let mut lobe = f32::MIN;
    for i in 0..3 {
        let low = lesser(lesser(b[i], d[i]), lesser(f[i], h[i]));
        let high = greater(greater(b[i], d[i]), greater(f[i], h[i]));
        let at_low = lesser(low, e[i]) / greater(4.0 * high, 1e-6);
        let at_high = (255.0 - greater(high, e[i])) / lesser(4.0 * low - 4.0 * 255.0, -1e-6);
        lobe = greater(lobe, greater(-at_low, at_high));
    }
    // 2^-SHARPNESS
    const AMOUNT: f32 = 0.659_754;
    let lobe = lobe.clamp(-(0.25 - 1.0 / 16.0), 0.0) * AMOUNT;
    let scale = (4.0 * lobe + 1.0).recip();
    pixel(std::array::from_fn(|i| {
        (lobe * (b[i] + d[i] + f[i] + h[i]) + e[i]) * scale
    }))
}

/// Enlarge a picture with transparency (the pointer): xBR at twice the size wanted, then each
/// four pixels mixed into one, which smooths the edges.
pub fn pointer(src: Source, dw: usize, dh: usize) -> Vec<u32> {
    let mut fine = vec![0; 4 * dw * dh];
    xbr(src, &mut fine, 2 * dw, 2 * dh, 0);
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

    fn enlarge(filter: Filter, src: &[u32], w: usize, h: usize, dw: usize, dh: usize) -> Vec<u32> {
        let mut out = vec![0; dw * dh];
        let src = Source {
            pixels: src,
            stride: w,
            width: w,
            height: h,
        };
        scale(filter, src, &mut out, dw, dh);
        out
    }

    #[test]
    fn an_even_colour_stays_even() {
        let grey = vec![0xff80_8080; 16 * 16];
        for f in Filter::ALL
            .into_iter()
            .filter(|f| !matches!(f, Filter::Scanlines | Filter::Crt))
        {
            let out = enlarge(f, &grey, 16, 16, 48, 40);
            assert!(out.iter().all(|&p| p & 0xff_ffff == 0x80_8080), "{f:?}");
        }
    }

    #[test]
    fn xbr_smooths_a_diagonal_at_every_size() {
        let (black, white) = (0xff00_0000, 0xffff_ffff);
        let src: Vec<u32> = (0..256)
            .map(|i| if i % 16 > i / 16 { white } else { black })
            .collect();
        // Twice the size is what the wheel zoom does, and where cutting only pixels wholly
        // past the line would change nothing.
        for k in [2, 3, 4] {
            let out = enlarge(Filter::Xbr, &src, 16, 16, 16 * k, 16 * k);
            let sharp = enlarge(Filter::Sharp, &src, 16, 16, 16 * k, 16 * k);
            let changed = out.iter().zip(&sharp).filter(|(a, b)| a != b).count();
            assert!(changed >= 14, "x{k}: {changed}");
        }
    }

    #[test]
    fn a_frame_with_an_empty_top_byte_is_filtered_like_any_other() {
        // The games' frames are XRGB: the byte a pointer's transparency would be in is 0.
        let src: Vec<u32> = (0..256)
            .map(|i| if i % 16 > i / 16 { 0x00ff_ffff } else { 0 })
            .collect();
        let opaque: Vec<u32> = src.iter().map(|p| p | 0xff00_0000).collect();
        // Only the colours are shown; the top byte is not part of the picture.
        let colours = |src: &[u32], f| -> Vec<u32> {
            let out = enlarge(f, src, 16, 16, 32, 32);
            out.into_iter().map(|p| p & 0xff_ffff).collect()
        };
        for f in Filter::ALL {
            let out = colours(&src, f);
            assert_eq!(out, colours(&opaque, f), "{f:?}");
            if f != Filter::Sharp {
                assert_ne!(out, colours(&opaque, Filter::Sharp), "{f:?}");
            }
        }
    }

    #[test]
    fn filters_fill_large_pictures_on_several_threads() {
        let src: Vec<u32> = (0..640 * 480u32)
            .map(|i| 0xff00_0000 | i.wrapping_mul(2654435761))
            .collect();
        for f in Filter::ALL {
            let out = enlarge(f, &src, 640, 480, 1280, 960);
            assert!(out.iter().all(|&p| p >> 24 == 0xff), "{f:?}");
        }
    }

    #[test]
    fn scanlines_show_at_twice_the_size() {
        let out = enlarge(Filter::Scanlines, &[0xff80_8080; 16], 4, 4, 8, 8);
        assert!(out[0] & 0xff > (out[8] & 0xff) + 16);
    }

    /// `cargo test --release -p rc-platform -- --ignored --nocapture time`
    #[test]
    #[ignore = "prints how long each filter takes"]
    fn time() {
        let (w, h, dw, dh) = (1136, 582, 2272, 1166);
        let src: Vec<u32> = (0..w * h)
            .map(|i| 0xff00_0000 | ((i / 7) as u32).wrapping_mul(2654435761))
            .collect();
        for f in Filter::ALL {
            let start = std::time::Instant::now();
            for _ in 0..5 {
                std::hint::black_box(enlarge(f, &src, w, h, dw, dh));
            }
            eprintln!("{f:?} {:.1} ms", start.elapsed().as_secs_f64() * 200.0);
        }
    }

    #[test]
    fn a_transparent_pointer_stays_transparent_around_it() {
        let mut src = vec![0; 8 * 8];
        src[27] = 0xffff_0000;
        let out = pointer(
            Source {
                pixels: &src,
                stride: 8,
                width: 8,
                height: 8,
            },
            24,
            24,
        );
        assert_eq!(out[0], 0);
        assert!(out.iter().any(|&p| p >> 24 == 0xff));
    }
}
