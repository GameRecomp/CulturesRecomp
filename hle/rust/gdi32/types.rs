// SPDX-License-Identifier: MIT
//! Device contexts, regions and GDI objects, with the layout of `gdi32/dc.h` and
//! `gdi32/objects.h`: user32, still C, reads and writes them.

#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq)]
pub struct Rect {
    pub l: i32,
    pub t: i32,
    pub r: i32,
    pub b: i32,
}

pub const RGN_RECTS: usize = 128;

/// A region: rectangles that do not overlap.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Rgn {
    pub n: i32,
    pub r: [Rect; RGN_RECTS],
}

/// Pixels in guest memory a DC draws into (`pixels` 0: nowhere).
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Pixels {
    pub pixels: u32,
    pub w: u32,
    pub h: u32,
    pub pitch: u32,
    pub bpp: u32,
    pub rmask: u32,
    pub gmask: u32,
    pub bmask: u32,
}

/// What `SaveDC` keeps.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct DcState {
    pub bitmap: u32,
    pub font: u32,
    pub pen: u32,
    pub brush: u32,
    pub text_color: u32,
    pub bk_color: u32,
    pub bk_mode: u32,
    pub text_align: u32,
    pub rop2: u32,
    pub map_mode: u32,
    pub cur_x: i32,
    pub cur_y: i32,
    pub vorg_x: i32,
    pub vorg_y: i32,
    pub worg_x: i32,
    pub worg_y: i32,
    pub has_clip: bool,
    pub clip: Rgn,
}

#[repr(C)]
pub struct Dc {
    pub used: i32,
    pub target: Pixels,
    pub palette: [u32; 256],
    pub has_palette: i32,
    /// Selected objects.
    pub bitmap: u32,
    pub font: u32,
    /// 0: the default pen, black and one pixel wide.
    pub pen: u32,
    /// 0: the default brush, white.
    pub brush: u32,
    /// The current position (`MoveToEx`, `LineTo`).
    pub cur_x: i32,
    pub cur_y: i32,
    /// COLORREF: 0x00BBGGRR.
    pub text_color: u32,
    pub bk_color: u32,
    /// 1 TRANSPARENT, 2 OPAQUE.
    pub bk_mode: u32,
    pub text_align: u32,
    pub rop2: u32,
    pub map_mode: u32,
    /// Viewport origin (device) and window origin (logical).
    pub vorg_x: i32,
    pub vorg_y: i32,
    pub worg_x: i32,
    pub worg_y: i32,
    /// A window's DC: where its (0, 0) is in the target, and where it may draw there at all;
    /// `vis.n < 0`: the whole target.
    pub hwnd: u32,
    pub org_x: i32,
    pub org_y: i32,
    pub vis: Rgn,
    /// 1: a window's client DC, 2: its whole-window DC, whose origin and region follow the
    /// window (`rc_dc_refresh`); 0: fixed.
    pub vis_kind: u8,
    pub vis_gen: u32,
    /// The program's clip region, in device coordinates of the DC.
    pub has_clip: bool,
    pub clip: Rgn,
    pub saved: [DcState; 8],
    pub nsaved: i32,
}

pub const OB_FREE: i32 = 0;
pub const OB_BITMAP: i32 = 1;
pub const OB_FONT: i32 = 2;
pub const OB_PEN: i32 = 3;
pub const OB_BRUSH: i32 = 4;
pub const OB_REGION: i32 = 5;

#[repr(C)]
pub struct Gobj {
    pub kind: i32,
    pub stock: bool,
    /// Bitmap: pixels in guest memory (rows top-down for DDBs, as the DIB says for sections).
    pub w: u32,
    pub h: u32,
    pub bpp: u32,
    pub widthbytes: u32,
    pub pixels: u32,
    pub dib: bool,
    pub bottom_up: bool,
    pub own_pixels: bool,
    /// A DIB's color table (0x00RRGGBB), for 1, 4 and 8 bits.
    pub colors: [u32; 256],
    pub ncolors: u32,
    /// A DIB's 16- or 32-bit masks.
    pub masks: [u32; 3],
    /// Font.
    pub face: [u8; 64],
    pub height: i32,
    pub width: i32,
    pub weight: u32,
    pub italic: u32,
    pub underline: u32,
    pub charset: u32,
    pub pitch: u32,
    /// Pen and brush: style, width (pen), color (COLORREF), hatch, pattern bitmap (brush).
    pub style: u32,
    pub pwidth: u32,
    pub color: u32,
    pub hatch: u32,
    pub pattern: u32,
    pub rgn: Rgn,
}
