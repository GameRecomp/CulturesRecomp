// SPDX-License-Identifier: MIT
//! The wheel zoom of the games on the Cultures 2 engine through the chosen upscaling filter.
//!
//! The engine draws the map at its own size and then, zoomed, enlarges the middle half of the
//! picture to the whole of it, in place, before the interface is drawn over it. That one function
//! is hooked (`[binary.patch] hooks`): with pixel-exact chosen it runs as it is; with a filter,
//! the filter does the enlargement on the graphics card (read back into the game's picture),
//! whatever the window's scale.

use std::sync::{Mutex, PoisonError};

use rc_hle::api::ret;
use rc_platform::scale::Filter;
use rc_runtime::cpu::{Cpu, EAX, ECX, ESP};
use rc_runtime::{dispatch, mem};

/// The function in each build.
const BUILDS: [u32; 5] = [
    0x0040_e4d5, // Cultures 2
    0x0040_e7dd, // Northland
    0x0040_eefa, // 8th Wonder
    0x0040_e87e, // 8th Wonder, Spanish
    0x0040_ee71, // the Saga (GameSaga.exe)
];

/// In the engine's picture (`ecx`): how its pixels are kept (1: 16 bits, 2: 32), the size, the
/// pointers to them and the pixels from one row to the next.
const DEPTH: u32 = 0x4;
const WIDTH: u32 = 0x10;
const HEIGHT: u32 = 0x14;
const PIXELS_16: u32 = 0x28;
const PIXELS_32: u32 = 0x2c;
const PITCH: u32 = 0x30;

/// The middle of the picture as it was, and enlarged.
static BUFFERS: Mutex<(Vec<u32>, Vec<u32>)> = Mutex::new((Vec::new(), Vec::new()));

fn from_565(v: u16) -> u32 {
    let (r, g, b) = (
        u32::from(v >> 11),
        u32::from(v >> 5 & 0x3f),
        u32::from(v & 0x1f),
    );
    0xff00_0000 | (r << 3 | r >> 2) << 16 | (g << 2 | g >> 4) << 8 | (b << 3 | b >> 2)
}

fn to_565(p: u32) -> u16 {
    ((p >> 8 & 0xf800) | (p >> 5 & 0x07e0) | (p >> 3 & 0x001f)) as u16
}

/// Enlarge the middle of the picture at `picture` with `filter`; false if it is not one of the
/// kinds handled.
unsafe fn enlarge(picture: u32, filter: Filter) -> bool {
    let depth = mem::ld32(picture + DEPTH);
    let (w, h) = (mem::ld32(picture + WIDTH), mem::ld32(picture + HEIGHT));
    let pitch = mem::ld32(picture + PITCH);
    let pixels = mem::ld32(picture + if depth == 1 { PIXELS_16 } else { PIXELS_32 });
    if !(depth == 1 || depth == 2) || w < 4 || h < 4 || w > 8192 || h > 8192 || pitch < w {
        return false;
    }
    if pixels == 0 {
        return false;
    }
    let (w, h, pitch) = (w as usize, h as usize, pitch as usize);
    let (mw, mh, left, top) = (w / 2, h / 2, w / 4, h / 4);
    let mut buffers = BUFFERS.lock().unwrap_or_else(PoisonError::into_inner);
    let (middle, large) = &mut *buffers;
    middle.clear();
    large.resize(w * h, 0);
    let size = if depth == 1 { 2 } else { 4 };
    let row = |y: usize| pixels + (y * pitch) as u32 * size;
    for y in top..top + mh {
        let line = mem::slice(row(y) + left as u32 * size, mw * size as usize);
        if depth == 1 {
            let pixels = line.as_chunks::<2>().0.iter();
            middle.extend(pixels.map(|p| from_565(u16::from_le_bytes(*p))));
        } else {
            let pixels = line.as_chunks::<4>().0.iter();
            middle.extend(pixels.map(|p| u32::from_le_bytes(*p) | 0xff00_0000));
        }
    }
    // The screen's lines belong to the screen, not to the zoomed map.
    let filter = match filter {
        Filter::Scanlines | Filter::Crt => Filter::Smooth,
        f => f,
    };
    // Without a graphics card to do it (`false`) the game enlarges its picture itself.
    if !rc_platform::enlarge(filter, middle, (mw, mh), large, (w, h)) {
        return false;
    }
    for (y, from) in large.chunks_exact(w).enumerate() {
        let line = mem::slice(row(y), w * size as usize);
        if depth == 1 {
            for (to, p) in line.as_chunks_mut::<2>().0.iter_mut().zip(from) {
                *to = to_565(*p).to_le_bytes();
            }
        } else {
            for (to, p) in line.as_chunks_mut::<4>().0.iter_mut().zip(from) {
                *to = p.to_le_bytes();
            }
        }
    }
    true
}

unsafe extern "C" fn zoom<const BUILD: usize>(cpu: *mut Cpu) {
    let c = &mut *cpu;
    let filter = rc_platform::display_get().filter;
    if filter != Filter::Sharp && enlarge(c.r[ECX], filter) {
        let eax = c.r[EAX];
        ret(c, eax, 0);
    } else if let Some(original) = dispatch::lookup_lifted(BUILDS[BUILD]) {
        original(cpu);
    }
}

/// 8th Wonder's and the Saga's wheel only zooms out: the functions that step the zoom level
/// (cycling through them, and one step in) are told by their argument not to go beyond the
/// plain view, which Northland's are told to. The level one in is there all the same. Points at
/// their entries set the argument (`[binary.patch] points`).
const ZOOM_IN: [u32; 6] = [
    0x0047_cf2b, // 8th Wonder: cycle
    0x0047_cf4e, // 8th Wonder: in
    0x0047_be1b, // 8th Wonder, Spanish
    0x0047_be3e,
    0x0047_c661, // the Saga (GameSaga.exe)
    0x0047_c684,
];

unsafe extern "C" fn allow_in(c: *mut Cpu) {
    mem::st8((*c).r[ESP].wrapping_add(4), 1);
}

pub fn register() {
    for at in ZOOM_IN {
        dispatch::on_point(at, allow_in);
    }
    let wrappers: [unsafe extern "C" fn(*mut Cpu); 5] =
        [zoom::<0>, zoom::<1>, zoom::<2>, zoom::<3>, zoom::<4>];
    for (at, wrapper) in BUILDS.into_iter().zip(wrappers) {
        dispatch::hook(at, wrapper);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sixteen_bit_colours_survive_the_round_trip() {
        for v in 0..=u16::MAX {
            assert_eq!(to_565(from_565(v)), v);
        }
    }
}
