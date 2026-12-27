// SPDX-License-Identifier: MIT
//! Fonts for GDI text on SDL3_ttf: Windows faces by name, answered with the host's fonts.
//! Arial, Times New Roman and Courier New are looked for as themselves first (on a Windows
//! host), then as the metric-compatible Liberation fonts, then as DejaVu. `RC_FONT_DIR` names
//! one more directory to search first; the iPhone app brings the Liberation fonts in `fonts/`.
//! Text is drawn without antialiasing, as Windows of the time drew it.

use crate::state::Global;
use sdl3_sys::everything::*;
use sdl3_ttf_sys::ttf::*;
use std::ffi::CString;

const FONTS: usize = 64;

const DIRS: [&str; 11] = [
    "/usr/share/fonts/truetype/msttcorefonts",
    "/usr/share/fonts/truetype/liberation",
    "/usr/share/fonts/truetype/liberation2",
    "/usr/share/fonts/truetype/dejavu",
    "/usr/share/fonts/TTF",
    "/usr/share/fonts/liberation",
    "/usr/share/fonts/dejavu",
    "/Library/Fonts",
    "/System/Library/Fonts/Supplemental",
    "C:/Windows/Fonts",
    "/system/fonts",
];

/// Regular, bold, italic: candidates.
type Family = [&'static [&'static str]; 3];

const TIMES: Family = [
    &[
        "times.ttf",
        "Times New Roman.ttf",
        "LiberationSerif-Regular.ttf",
        "DejaVuSerif.ttf",
        "NotoSerif-Regular.ttf",
    ],
    &[
        "timesbd.ttf",
        "Times New Roman Bold.ttf",
        "LiberationSerif-Bold.ttf",
        "DejaVuSerif-Bold.ttf",
        "NotoSerif-Bold.ttf",
        "NotoSerif-Regular.ttf",
    ],
    &[
        "timesi.ttf",
        "Times New Roman Italic.ttf",
        "LiberationSerif-Italic.ttf",
        "DejaVuSerif-Italic.ttf",
        "NotoSerif-Italic.ttf",
        "NotoSerif-Regular.ttf",
    ],
];
const COURIER: Family = [
    &[
        "cour.ttf",
        "Courier New.ttf",
        "LiberationMono-Regular.ttf",
        "DejaVuSansMono.ttf",
        "DroidSansMono.ttf",
    ],
    &[
        "courbd.ttf",
        "Courier New Bold.ttf",
        "LiberationMono-Bold.ttf",
        "DejaVuSansMono-Bold.ttf",
        "DroidSansMono.ttf",
    ],
    &[
        "couri.ttf",
        "Courier New Italic.ttf",
        "LiberationMono-Italic.ttf",
        "DejaVuSansMono-Oblique.ttf",
        "DroidSansMono.ttf",
    ],
];
/// Everything else: a sans serif like Arial.
const ARIAL: Family = [
    &[
        "arial.ttf",
        "Arial.ttf",
        "LiberationSans-Regular.ttf",
        "DejaVuSans.ttf",
        "Roboto-Regular.ttf",
    ],
    &[
        "arialbd.ttf",
        "Arial Bold.ttf",
        "LiberationSans-Bold.ttf",
        "DejaVuSans-Bold.ttf",
        "Roboto-Bold.ttf",
        "Roboto-Regular.ttf",
    ],
    &[
        "ariali.ttf",
        "Arial Italic.ttf",
        "LiberationSans-Italic.ttf",
        "DejaVuSans-Oblique.ttf",
        "Roboto-Italic.ttf",
        "Roboto-Regular.ttf",
    ],
];

fn family_of(face: &[u8]) -> &'static Family {
    let low = String::from_utf8_lossy(face).to_ascii_lowercase();
    if low.contains("times") {
        &TIMES
    } else if low.contains("courier") {
        &COURIER
    } else {
        &ARIAL
    }
}

struct Loaded {
    face: Vec<u8>,
    height: i32,
    weight: i32,
    italic: bool,
    ttf: usize,
}

struct Fonts {
    ready: bool,
    list: Vec<Loaded>,
}

static TABLE: Global<Fonts> = Global::new(Fonts {
    ready: false,
    list: Vec::new(),
});

/// A font of the host (it stays for the program's life).
#[derive(Clone, Copy, PartialEq)]
pub struct Font(usize);

#[derive(Clone, Copy)]
pub struct Metrics {
    pub ascent: i32,
    pub descent: i32,
    pub height: i32,
    pub internal_leading: i32,
    pub avg_width: i32,
    pub max_width: i32,
}

impl Metrics {
    /// What is assumed without a font.
    pub const FALLBACK: Metrics = Metrics {
        ascent: 13,
        descent: 3,
        height: 16,
        internal_leading: 0,
        avg_width: 7,
        max_width: 14,
    };
}

fn open_file(family: &Family, style: usize, size: f32) -> *mut TTF_Font {
    let env = std::env::var("RC_FONT_DIR").ok().filter(|d| !d.is_empty());
    #[cfg(target_os = "ios")]
    let env = env.or_else(|| Some(crate::host::base_dir()?.join("fonts").to_str()?.to_string()));
    for dir in env.iter().map(String::as_str).chain(DIRS) {
        for file in family[style] {
            let Ok(path) = CString::new(format!("{dir}/{file}")) else {
                continue;
            };
            // SAFETY: a path.
            let f = unsafe { TTF_OpenFont(path.as_ptr(), size) };
            if !f.is_null() {
                return f;
            }
        }
    }
    std::ptr::null_mut()
}

/// A font as `CreateFontA` describes it: `height` < 0 is the character (em) height in pixels,
/// > 0 the cell height, 0 a default; `weight` 400 is normal, 700 bold.
pub fn get(face: &[u8], height: i32, weight: i32, italic: bool) -> Option<Font> {
    let t = TABLE.get();
    if !t.ready {
        // SAFETY: the library's start.
        if !unsafe { TTF_Init() } {
            return None;
        }
        t.ready = true;
    }
    let found = t
        .list
        .iter()
        .find(|f| f.height == height && f.weight == weight && f.italic == italic && f.face == face);
    if let Some(f) = found {
        return Some(Font(f.ttf));
    }
    if t.list.len() == FONTS {
        return Some(Font(t.list[0].ttf));
    }
    let style = if weight >= 600 {
        1
    } else if italic {
        2
    } else {
        0
    };
    let px = if height != 0 {
        height.saturating_abs()
    } else {
        16
    };
    let ttf = open_file(family_of(face), style, px as f32);
    if ttf.is_null() {
        return None;
    }
    // SAFETY: the font just opened.
    unsafe {
        if height > 0 {
            // A cell height: scale the em size until the cell fits.
            let cell = TTF_GetFontHeight(ttf);
            if cell > 0 && cell != height {
                TTF_SetFontSizeDPI(ttf, px as f32 * height as f32 / cell as f32, 72, 72);
            }
        }
        if style == 0 && italic {
            TTF_SetFontStyle(ttf, TTF_STYLE_ITALIC);
        }
        TTF_SetFontHinting(ttf, TTF_HINTING_MONO);
    }
    t.list.push(Loaded {
        face: face.to_vec(),
        height,
        weight,
        italic,
        ttf: ttf as usize,
    });
    Some(Font(ttf as usize))
}

impl Font {
    fn ttf(self) -> *mut TTF_Font {
        self.0 as *mut TTF_Font
    }

    fn string_size(self, text: &CString) -> (i32, i32) {
        let (mut w, mut h) = (0, 0);
        // SAFETY: our font and a NUL-ended string.
        unsafe { TTF_GetStringSize(self.ttf(), text.as_ptr(), 0, &mut w, &mut h) };
        (w, h)
    }

    pub fn metrics(self) -> Metrics {
        // SAFETY: our font.
        let (ascent, descent) = unsafe {
            (
                TTF_GetFontAscent(self.ttf()),
                -TTF_GetFontDescent(self.ttf()),
            )
        };
        let height = ascent + descent;
        let asked = TABLE
            .get()
            .list
            .iter()
            .find(|f| f.ttf == self.0)
            .map_or(0, |f| f.height);
        let em = if asked < 0 { -asked } else { height };
        Metrics {
            ascent,
            descent,
            height,
            internal_leading: (height - em).max(0),
            avg_width: self.string_size(&c"x".to_owned()).0,
            max_width: self.string_size(&c"W".to_owned()).0,
        }
    }

    /// A glyph's ABC widths: left bearing, black box width, right bearing.
    pub fn abc(self, ch: char) -> Option<(i32, i32, i32)> {
        let (mut minx, mut maxx, mut miny, mut maxy, mut advance) = (0, 0, 0, 0, 0);
        // SAFETY: our font and integers to fill.
        let ok = unsafe {
            TTF_GetGlyphMetrics(
                self.ttf(),
                ch.into(),
                &mut minx,
                &mut maxx,
                &mut miny,
                &mut maxy,
                &mut advance,
            )
        };
        if !ok {
            return None;
        }
        if maxx <= minx {
            return Some((0, if advance > 0 { advance } else { 1 }, 0));
        }
        Some((minx, maxx - minx, advance - maxx))
    }

    /// The width and height of the text's cell.
    pub fn size(self, text: &str) -> (i32, i32) {
        // SAFETY: our font.
        let height = unsafe { TTF_GetFontHeight(self.ttf()) };
        match CString::new(text) {
            Ok(t) if !text.is_empty() => self.string_size(&t),
            _ => (0, height),
        }
    }

    /// Draw text with its cell's top-left at (0, 0): `plot` is called for every pixel that is
    /// set. Returns the advance width.
    pub fn draw(self, text: &str, mut plot: impl FnMut(i32, i32)) -> i32 {
        let Some(t) = CString::new(text).ok().filter(|_| !text.is_empty()) else {
            return 0;
        };
        let white = SDL_Color {
            r: 255,
            g: 255,
            b: 255,
            a: 255,
        };
        // SAFETY: our font; the surface is 8 bits with `pitch` bytes a row, and freed here.
        unsafe {
            let s = TTF_RenderText_Solid(self.ttf(), t.as_ptr(), 0, white);
            let Some(surface) = s.as_ref() else {
                return 0;
            };
            let w = surface.w;
            for y in 0..surface.h {
                let row = surface
                    .pixels
                    .cast::<u8>()
                    .offset(y as isize * surface.pitch as isize);
                for x in 0..w {
                    if *row.offset(x as isize) != 0 {
                        plot(x, y);
                    }
                }
            }
            SDL_DestroySurface(s);
            w
        }
    }
}
