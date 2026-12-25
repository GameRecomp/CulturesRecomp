// SPDX-License-Identifier: MIT
//! GDI: device contexts and the objects selected into them. A DC draws into pixels in guest
//! memory: a DirectDraw surface (`GetDC` on a surface), a memory bitmap, a window of our
//! desktop, or nothing (the screen and window DCs in a game, whose drawing it never relies on).
//!
//! Coordinates: logical (what the program passes), device (after the viewport and window
//! origins), target (device plus the window's place in the target).

pub mod draw;
mod objects;
mod palette;
mod region;
pub mod text;
pub mod types;

pub use objects::{bitmap_from_dib, solid_brush, stock};

use crate::api::*;
use std::sync::atomic::{AtomicPtr, Ordering::Relaxed};
use types::*;

const DCS: usize = 256;
const DC_HANDLE: u32 = 0x0200_0000;
const OBJS: usize = 8192;
const OBJ_HANDLE: u32 = 0x0300_0000;

// The tables: each entry is made on first use and stays, so that pointers to it (user32 holds
// some) stay valid. Guest threads run one at a time.
static DC_TABLE: [AtomicPtr<Dc>; DCS] = [const { AtomicPtr::new(std::ptr::null_mut()) }; DCS];
static OBJ_TABLE: [AtomicPtr<Gobj>; OBJS] = [const { AtomicPtr::new(std::ptr::null_mut()) }; OBJS];

/// A zeroed entry of a table (both kinds are plain data).
fn entry<T>(cell: &AtomicPtr<T>) -> *mut T {
    let mut p = cell.load(Relaxed);
    if p.is_null() {
        // SAFETY: zero is a valid Dc and Gobj (integers, false, empty regions).
        p = Box::into_raw(Box::new(unsafe { std::mem::zeroed::<T>() }));
        cell.store(p, Relaxed);
    }
    p
}

fn index(handle: u32, base: u32, n: usize) -> Option<usize> {
    let off = handle.checked_sub(base)?;
    (off % 4 == 0 && ((off / 4) as usize) < n).then_some((off / 4) as usize)
}

/// The DC behind a handle, brought up to date. The reference is used by the one running guest
/// thread only; do not keep two to the same DC.
pub fn dc(hdc: u32) -> Option<&'static mut Dc> {
    let p = DC_TABLE[index(hdc, DC_HANDLE, DCS)?].load(Relaxed);
    // SAFETY: an entry of the table, never freed.
    let d = unsafe { p.as_mut() }?;
    if d.used == 0 {
        return None;
    }
    if d.vis_kind != 0 {
        crate::user32::paint::refresh_if_stale(d);
    }
    Some(d)
}

pub fn new_dc() -> u32 {
    for (i, cell) in DC_TABLE.iter().enumerate().skip(1) {
        let p = entry(cell);
        // SAFETY: the entry just made or found.
        let d = unsafe { &mut *p };
        if d.used == 0 {
            // SAFETY: zero is a valid Dc.
            unsafe { std::ptr::write_bytes(p, 0, 1) };
            d.used = 1;
            d.bk_color = 0xffffff;
            d.bk_mode = 2; // OPAQUE
            d.rop2 = 13; // R2_COPYPEN
            d.map_mode = 1; // MM_TEXT
            d.vis.n = -1;
            return DC_HANDLE + 4 * i as u32;
        }
    }
    fatal("gdi32: out of device contexts")
}

pub fn free_dc(hdc: u32) {
    if let Some(d) = dc(hdc) {
        d.used = 0;
    }
}

/// The object of a handle, whatever its kind (`OB_FREE` if it has been deleted).
fn slot(h: u32) -> Option<&'static mut Gobj> {
    let i = index(h, OBJ_HANDLE, OBJS)?;
    // SAFETY: an entry of the table, never freed.
    unsafe { OBJ_TABLE[i].load(Relaxed).as_mut() }
}

/// The object of a handle if it is of the kind.
pub fn gobj(h: u32, kind: i32) -> Option<&'static mut Gobj> {
    objects::stock(0); // the stock objects exist
    slot(h).filter(|o| o.kind == kind)
}

pub fn kind_of(h: u32) -> i32 {
    objects::stock(0);
    slot(h).map_or(OB_FREE, |o| o.kind)
}

pub fn new_object(kind: i32) -> u32 {
    // The first 64 are the stock objects.
    for (i, cell) in OBJ_TABLE.iter().enumerate().skip(64) {
        let p = entry(cell);
        // SAFETY: the entry just made or found.
        if unsafe { (*p).kind } == OB_FREE {
            // SAFETY: zero is a valid Gobj.
            unsafe {
                std::ptr::write_bytes(p, 0, 1);
                (*p).kind = kind;
            }
            return OBJ_HANDLE + 4 * i as u32;
        }
    }
    fatal("gdi32: out of objects")
}

pub fn free_object(h: u32) {
    let Some(o) = slot(h) else {
        return;
    };
    if o.stock || o.kind == OB_FREE {
        return;
    }
    if o.kind == OB_BITMAP && o.own_pixels && o.pixels != 0 {
        vm::heap_free(o.pixels);
    }
    o.kind = OB_FREE;
}

#[no_mangle]
pub extern "C" fn rc_hle_gdi32() {
    device::register_all();
    objects::register_all();
    draw::register_all();
    region::register_all();
    text::register_all();
    palette::register_all();
}

/// Device queries.
mod device {
    use super::*;
    use crate::c;
    use std::sync::atomic::AtomicU32;

    static BATCH_LIMIT: AtomicU32 = AtomicU32::new(20);

    /// The desktop: 2048 x 1536, or larger for a larger resolution of the settings (games offer
    /// only modes up to the desktop's size).
    fn desktop_size() -> (i32, i32) {
        let (mut w, mut h) = (0, 0);
        // SAFETY: two integers to fill.
        if unsafe { c::rc_plat_game_size(&mut w, &mut h) } {
            (w.max(2048), h.max(1536))
        } else {
            (2048, 1536)
        }
    }

    stdcall! {
        fn set_batch_limit(c, limit) {
            BATCH_LIMIT.swap(if limit != 0 { limit } else { 20 }, Relaxed)
        }
        fn get_device_caps(c, _hdc, what) {
            match what {
                2 => 3,                          // DRIVERVERSION
                4 => 320,                        // HORZSIZE, mm
                6 => 240,                        // VERTSIZE, mm
                8 => desktop_size().0 as u32,    // HORZRES
                10 => desktop_size().1 as u32,   // VERTRES
                12 => 32,                        // BITSPIXEL
                14 => 1,                         // PLANES
                24 => u32::MAX,                  // NUMCOLORS: more than 8 bits
                38 => 0x7e99,                    // RASTERCAPS, without RC_PALETTE
                88 | 90 => 96,                   // LOGPIXELSX, Y
                116 => 60,                       // VREFRESH
                _ => 0,
            }
        }
        // No palette on a 32-bit display.
        fn get_system_palette_entries(c, _hdc, _start, n, entries) {
            if entries != 0 {
                bytes(entries, 4 * n as usize).fill(0);
            }
            0
        }
    }

    pub fn register_all() {
        register(
            "GDI32.dll",
            &[
                ("GdiSetBatchLimit", set_batch_limit),
                ("GetDeviceCaps", get_device_caps),
                ("GetSystemPaletteEntries", get_system_palette_entries),
            ],
        );
    }
}

/// A DC on pixels in guest memory (a DirectDraw surface), with its palette for 8 bits.
pub fn surface_dc(target: Pixels, palette: Option<&[u32; 256]>) -> u32 {
    let hdc = new_dc();
    if let Some(d) = dc(hdc) {
        d.target = target;
        if let Some(p) = palette {
            d.palette = *p;
            d.has_palette = 1;
        }
    }
    hdc
}
