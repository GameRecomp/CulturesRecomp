// SPDX-License-Identifier: MIT
//! The window: the game's frame in a streaming texture, scaled as the display settings say (as
//! large as fits, or by a whole number; sharp or smooth), the mouse cursor, and the last frame
//! for screenshots.

use rc_runtime::timing::{self, Part};

use crate::gpu::Gpu;
use crate::scale::{self, Filter, Source};
use crate::settings::Display;
use crate::state::Global;
use crate::ui::tr;
use crate::{cursor, settings};
use sdl3_sys::everything::*;
use std::ffi::{CStr, CString};
use std::path::PathBuf;
use std::ptr::null_mut;
use std::sync::OnceLock;

struct Cursor {
    pixels: Vec<u32>,
    size: (i32, i32),
    hot: (i32, i32),
    /// A system cursor, or -1 for the image.
    system: i32,
    sdl: *mut SDL_Cursor,
    /// The width it was made at, in points.
    made_width: i32,
}

pub(crate) struct Video {
    pub window: *mut SDL_Window,
    pub renderer: *mut SDL_Renderer,
    texture: *mut SDL_Texture,
    pub frame: (i32, i32),
    pub display: Display,
    title: String,
    suffix: String,
    cursor: Cursor,
    /// RGBA pixels of a square icon, for the window once there is one.
    icon: Option<(&'static [u8], i32)>,
    last: Vec<u32>,
    last_size: (i32, i32),
    area_override: (i32, i32),
    /// The proportions of the picture the program stretches into its next frame.
    picture: Option<(u32, u32)>,
    /// Some pixels of the last frame with such a picture.
    shown: Vec<u32>,
    /// What of the frame is shown, and in which proportions.
    view: View,
    /// The rows a video's frames had cut off last.
    bars: i32,
    /// Frames shown since the time `.0` (ms), and the lines shown, made for the period before.
    /// The game's frames since then that were not shown, being no different.
    unchanged: u32,
    counted: (u64, u32),
    lines: Vec<CString>,
    /// When the canvas was last fitted to the page (a browser).
    sized: u64,
    /// The filters on the graphics card, with an OpenGL renderer.
    gpu: Option<Gpu>,
}

/// The part of the frame shown (`rows` cut off above and below) in a box of the proportions
/// `size`; (0, 0) for the whole frame in its own.
#[derive(Clone, Copy, Default, PartialEq)]
struct View {
    rows: i32,
    size: (i32, i32),
}

/// The size of the movies' frames: the games switch to it to play one.
const MOVIE: (i32, i32) = (640, 480);

/// The rows above and below a movie's picture, for one of 640 x 360 and of 640 x 400.
const BARS: [i32; 2] = [60, 40];

/// The black rows to cut off a movie's frame, after `last` rows were cut off the one before.
/// Many movies are 640 x 480 with a wider picture and black above and below; others, and some
/// scenes of those, fill the frame.
fn movie_bars(frame: &[u32], last: i32) -> i32 {
    let (w, h) = (MOVIE.0 as usize, MOVIE.1 as usize);
    // Of every other pixel of a row, those brighter than `than`.
    let brighter = |y: i32, than: u8| {
        let row = &frame[y as usize * w..][..w];
        let bright = |p: &&u32| p.to_le_bytes()[..3].iter().any(|&c| c > than);
        row.iter().step_by(2).filter(bright).count()
    };
    // Compression leaves the black of the bars uneven, most beside the picture: only what is
    // clearly lit, and not in the rows next to it, counts against them. Or the view would jump
    // from frame to frame.
    let empty = |y: i32| brighter(y, 32) <= 8;
    let dark = |bars: i32| {
        (0..bars - 4)
            .chain(h as i32 - bars + 4..h as i32)
            .all(empty)
    };
    if (0..h as i32).all(empty) {
        return last;
    }
    // A picture's edge: lit across much of the width.
    let edge = |y: i32| brighter(y, 8) > w / 4;
    let edges = |bars: i32| edge(bars) && edge(h as i32 - 1 - bars);
    match BARS.into_iter().find(|&b| dark(b) && edges(b)) {
        Some(bars) => bars,
        // A dim scene: as before.
        None if last > 0 && dark(last) => last,
        None => 0,
    }
}

/// Pixels spread over a frame.
fn samples(frame: &[u32]) -> impl Iterator<Item = u32> + '_ {
    frame.iter().step_by(1009).copied()
}

/// Whether `frame` still holds the picture `shown` was taken from: most of its samples.
fn same_picture(shown: &[u32], frame: &[u32]) -> bool {
    !shown.is_empty()
        && shown.len() == samples(frame).count()
        && samples(frame).zip(shown).filter(|(a, b)| a == *b).count() * 10 >= shown.len() * 9
}

pub(crate) static VIDEO: Global<Option<Video>> = Global::new(None);

pub(crate) fn video() -> &'static mut Video {
    VIDEO.get().get_or_insert_with(|| Video {
        window: null_mut(),
        renderer: null_mut(),
        texture: null_mut(),
        frame: (640, 480),
        display: Display::default(),
        title: "recomp".into(),
        suffix: String::new(),
        icon: None,
        cursor: Cursor {
            pixels: Vec::new(),
            size: (0, 0),
            hot: (0, 0),
            system: cursor::ARROW,
            sdl: null_mut(),
            made_width: -1,
        },
        last: Vec::new(),
        last_size: (0, 0),
        area_override: (0, 0),
        picture: None,
        shown: Vec::new(),
        view: View::default(),
        bars: 0,
        unchanged: 0,
        counted: (0, 0),
        lines: Vec::new(),
        sized: 0,
        gpu: None,
    })
}

/// SDL's last error.
pub(crate) fn error() -> String {
    // SAFETY: SDL's string.
    unsafe { CStr::from_ptr(SDL_GetError()) }
        .to_string_lossy()
        .into_owned()
}

impl Video {
    fn full_title(&self) -> CString {
        CString::new(format!("{}{}", self.title, self.suffix)).unwrap_or_default()
    }

    fn update_title(&self) {
        if !self.window.is_null() {
            // SAFETY: our window.
            unsafe { SDL_SetWindowTitle(self.window, self.full_title().as_ptr()) };
        }
    }

    /// The presentation and filter for the current settings.
    fn apply_presentation(&self) -> bool {
        if self.texture.is_null() {
            return true;
        }
        // The other filters enlarge the picture themselves, to the pixels it is shown on.
        let filter = if self.display.filter == Filter::Smooth {
            SDL_SCALEMODE_LINEAR
        } else {
            SDL_SCALEMODE_NEAREST
        };
        let size = match self.view.size {
            (0, _) | (_, 0) => self.frame,
            size => size,
        };
        let presentation = if self.display.scale > 0 {
            SDL_LOGICAL_PRESENTATION_INTEGER_SCALE
        } else {
            SDL_LOGICAL_PRESENTATION_LETTERBOX
        };
        // SAFETY: our texture and renderer.
        unsafe {
            SDL_SetTextureScaleMode(self.texture, filter);
            SDL_SetRenderLogicalPresentation(self.renderer, size.0, size.1, presentation)
        }
    }

    /// A window that is not full screen gets the size of its scale (a whole number: as set, or
    /// as large as fits).
    fn size_window(&self) {
        if cfg!(target_os = "emscripten") || self.window.is_null() || self.display.fullscreen {
            return;
        }
        let (w, h) = self.frame;
        let s = fitting_scale(self.display.scale, w, h);
        // SAFETY: our window.
        unsafe { SDL_SetWindowSize(self.window, w * s, h * s) };
    }

    /// In a browser the canvas is as large as the frame, and the page scales it. A filter of
    /// our own has to draw the pixels seen, so for one the canvas is as large as the frame is
    /// shown on the page.
    fn size_canvas(&mut self) {
        #[cfg(target_os = "emscripten")]
        {
            if self.window.is_null() {
                return;
            }
            let (w, h) = self.frame;
            let mut size = (w, h);
            if !self.display.filter.by_card() {
                let (pw, ph) = crate::host::web::page_size();
                let k = (f64::from(pw) / f64::from(w)).min(f64::from(ph) / f64::from(h));
                if k > 1.0 {
                    size = (
                        (f64::from(w) * k).round() as i32,
                        (f64::from(h) * k).round() as i32,
                    );
                }
            }
            let (mut cw, mut ch) = (0, 0);
            // SAFETY: our window.
            unsafe {
                SDL_GetWindowSize(self.window, &mut cw, &mut ch);
                if (cw, ch) != size {
                    SDL_SetWindowSize(self.window, size.0, size.1);
                }
            }
        }
    }

    fn make_texture(&mut self) -> bool {
        // SAFETY: our renderer and its texture.
        unsafe {
            if !self.texture.is_null() {
                SDL_DestroyTexture(self.texture);
            }
            self.texture = SDL_CreateTexture(
                self.renderer,
                SDL_PIXELFORMAT_XRGB8888,
                SDL_TEXTUREACCESS_STREAMING,
                self.frame.0,
                self.frame.1,
            );
        }
        !self.texture.is_null() && self.apply_presentation()
    }

    /// Points (the cursor's unit) per frame pixel, and pixels per point.
    fn shown_scale(&self) -> (f32, f32) {
        #[cfg(target_os = "emscripten")]
        let (mut points, density) = (crate::host::web::canvas_css_scale(), 1.0);
        #[cfg(not(target_os = "emscripten"))]
        let (mut points, mut density) = (1.0, 1.0);
        #[cfg(not(target_os = "emscripten"))]
        if !self.window.is_null()
            && !self.renderer.is_null()
            && self.frame.0 > 0
            && self.frame.1 > 0
        {
            let mut r = SDL_FRect::default();
            // SAFETY: our window and renderer.
            unsafe {
                if SDL_GetRenderLogicalPresentationRect(self.renderer, &mut r) && r.w > 0.0 {
                    let d = SDL_GetWindowPixelDensity(self.window);
                    if d > 0.0 {
                        density = d;
                    }
                    points = r.w / self.frame.0 as f32 / density;
                }
            }
        }
        if !(points > 0.1 && points < 64.0) {
            points = 1.0;
        }
        (points, density)
    }

    /// Points per pixel of the program's cursor: the chosen size, or the frame's.
    fn cursor_scale(&self) -> (f32, f32) {
        let (points, density) = self.shown_scale();
        let wanted = match self.display.cursor_size {
            0 => points,
            n => f32::from(n.min(4)),
        };
        (wanted.min(f32::from(largest_pointer())), density)
    }

    fn apply_cursor(&mut self) {
        let made = if self.cursor.system >= 0 {
            const SYSTEM: [SDL_SystemCursor; 12] = [
                SDL_SYSTEM_CURSOR_DEFAULT,
                SDL_SYSTEM_CURSOR_TEXT,
                SDL_SYSTEM_CURSOR_WAIT,
                SDL_SYSTEM_CURSOR_PROGRESS,
                SDL_SYSTEM_CURSOR_CROSSHAIR,
                SDL_SYSTEM_CURSOR_MOVE,
                SDL_SYSTEM_CURSOR_NOT_ALLOWED,
                SDL_SYSTEM_CURSOR_POINTER,
                SDL_SYSTEM_CURSOR_NWSE_RESIZE,
                SDL_SYSTEM_CURSOR_NESW_RESIZE,
                SDL_SYSTEM_CURSOR_EW_RESIZE,
                SDL_SYSTEM_CURSOR_NS_RESIZE,
            ];
            self.cursor.made_width = 0;
            let which = SYSTEM
                .get(self.cursor.system as usize)
                .copied()
                .unwrap_or(SYSTEM[0]);
            // SAFETY: a system cursor.
            unsafe { SDL_CreateSystemCursor(which) }
        } else {
            self.image_cursor()
        };
        if made.is_null() {
            return; // no cursors here (a scripted run): keep the one there is
        }
        // SAFETY: cursors of ours.
        unsafe {
            SDL_SetCursor(made);
            if !self.cursor.sdl.is_null() {
                SDL_DestroyCursor(self.cursor.sdl);
            }
        }
        self.cursor.sdl = made;
    }

    /// The program's cursor at the size the frame is shown at.
    fn image_cursor(&mut self) -> *mut SDL_Cursor {
        let (points, density) = self.cursor_scale();
        let (cw, ch) = self.cursor.size;
        let w = ((cw as f32 * points).round() as i32).max(1);
        let h = ((ch as f32 * points).round() as i32).max(1);
        // SAFETY: a surface on the cursor's pixels, which outlive it, and copies of it.
        unsafe {
            let source = SDL_CreateSurfaceFrom(
                cw,
                ch,
                SDL_PIXELFORMAT_ARGB8888,
                self.cursor.pixels.as_mut_ptr().cast(),
                cw * 4,
            );
            if source.is_null() {
                return null_mut();
            }
            // Enlarged, its edges are redrawn smooth (xBR).
            let original = Source {
                pixels: &self.cursor.pixels,
                stride: cw as usize,
                width: cw as usize,
                height: ch as usize,
            };
            let scaled = |w: i32, h: i32| {
                if (w, h) == (cw, ch) {
                    SDL_DuplicateSurface(source)
                } else if w > cw && w <= 512 && h <= 512 {
                    let mut pixels = scale::pointer(original, w as usize, h as usize);
                    let view = SDL_CreateSurfaceFrom(
                        w,
                        h,
                        SDL_PIXELFORMAT_ARGB8888,
                        pixels.as_mut_ptr().cast(),
                        w * 4,
                    );
                    let own = SDL_DuplicateSurface(view);
                    SDL_DestroySurface(view);
                    own
                } else {
                    SDL_ScaleSurface(source, w, h, SDL_SCALEMODE_NEAREST)
                }
            };
            let s = scaled(w, h);
            let mut made = null_mut();
            if !s.is_null() {
                if density > 1.0 {
                    // The same at the screen's pixels, for a sharp cursor there.
                    let hi = scaled(
                        (w as f32 * density).round() as i32,
                        (h as f32 * density).round() as i32,
                    );
                    if !hi.is_null() {
                        SDL_AddSurfaceAlternateImage(s, hi);
                        SDL_DestroySurface(hi);
                    }
                }
                made = SDL_CreateColorCursor(
                    s,
                    (self.cursor.hot.0 as f32 * w as f32 / cw as f32) as i32,
                    (self.cursor.hot.1 as f32 * h as f32 / ch as f32) as i32,
                );
                SDL_DestroySurface(s);
            }
            SDL_DestroySurface(source);
            self.cursor.made_width = w;
            made
        }
    }

    /// Remake the program's cursor when the frame is shown at another size.
    fn follow_cursor(&mut self) {
        if self.cursor.system >= 0 || self.cursor.pixels.is_empty() {
            return;
        }
        let points = self.cursor_scale().0;
        if (self.cursor.size.0 as f32 * points).round() as i32 != self.cursor.made_width {
            self.apply_cursor();
        }
    }
}

/// The largest size of the game's pointer the system shows properly, in points per pixel.
/// X11 has trouble with large hardware pointers; with the Vulkan renderer they are offered.
pub fn largest_pointer() -> u8 {
    let v = video();
    // SAFETY: SDL's names, or null.
    let (driver, renderer) = unsafe {
        let name = |p: *const std::ffi::c_char| {
            if p.is_null() {
                ""
            } else {
                CStr::from_ptr(p).to_str().unwrap_or("")
            }
        };
        let renderer = if v.renderer.is_null() {
            ""
        } else {
            name(SDL_GetRendererName(v.renderer))
        };
        (name(SDL_GetCurrentVideoDriver()), renderer)
    };
    if driver == "x11" && !on_vulkan(renderer) {
        2
    } else {
        4
    }
}

/// The largest scale, up to `want` (any if 0), at which a frame fits the screen with room for a
/// window's border.
fn fitting_scale(want: i32, w: i32, h: i32) -> i32 {
    let mut fit = 1;
    if let Some(m) = desktop_mode() {
        while (fit + 1) * w + 64 <= m.0 && (fit + 1) * h + 96 <= m.1 {
            fit += 1;
        }
    }
    if want > 0 && want < fit {
        want
    } else {
        fit
    }
}

/// The primary screen's size.
fn desktop_mode() -> Option<(i32, i32)> {
    // SAFETY: SDL's mode structure.
    unsafe {
        let m = SDL_GetDesktopDisplayMode(SDL_GetPrimaryDisplay());
        m.as_ref().map(|m| (m.w, m.h))
    }
}

/// Start the platform. False if there is no display.
pub fn init(title: &str) -> bool {
    let v = video();
    v.title = title.to_string();
    // SAFETY: SDL's start.
    unsafe {
        // SIGINT and SIGTERM end the program as usual: SDL would turn them into a quit message,
        // which a program busy elsewhere never reads.
        SDL_SetHint(SDL_HINT_NO_SIGNAL_HANDLERS, c"1".as_ptr());
        if crate::PHONE {
            // Landscape either way round: SDL would allow portrait too for a resizable window.
            SDL_SetHint(
                SDL_HINT_ORIENTATIONS,
                c"LandscapeLeft LandscapeRight".as_ptr(),
            );
            v.display.fullscreen = true;
        }
        // iOS: heard with the silent switch on too, as games are.
        SDL_SetHint(SDL_HINT_AUDIO_CATEGORY, c"playback".as_ptr());
        if !SDL_Init(SDL_INIT_VIDEO | SDL_INIT_EVENTS | SDL_INIT_GAMEPAD) {
            eprintln!("SDL_Init: {}", error());
            return false;
        }
        #[cfg(target_os = "ios")]
        crate::host::background::watch();
    }
    true
}

/// Appended to every title the window gets (the build's revision).
pub fn title_suffix(suffix: &str) {
    video().suffix = suffix.to_string();
    video().update_title();
}

pub fn title(title: &str) {
    video().title = title.to_string();
    video().update_title();
}

/// The window's icon: `size` x `size` straight-alpha RGBA pixels.
pub fn window_icon(rgba: &'static [u8], size: i32) {
    video().icon = Some((rgba, size));
    apply_icon();
}

fn apply_icon() {
    let v = video();
    let Some((rgba, size)) = v.icon else {
        return;
    };
    if v.window.is_null() || rgba.len() < (size * size * 4) as usize {
        return;
    }
    // SAFETY: a surface on these pixels, which SDL copies from and does not write to.
    unsafe {
        let s = SDL_CreateSurfaceFrom(
            size,
            size,
            SDL_PIXELFORMAT_ABGR8888,
            rgba.as_ptr().cast_mut().cast(),
            size * 4,
        );
        if !s.is_null() {
            SDL_SetWindowIcon(v.window, s);
            SDL_DestroySurface(s);
        }
    }
}

/// Create the window, or change the size of the game's frame.
pub fn window(width: i32, height: i32) -> bool {
    if width <= 0 || height <= 0 {
        return false;
    }
    let v = video();
    let resized = (width, height) != v.frame;
    v.frame = (width, height);
    let web = cfg!(target_os = "emscripten");
    if v.window.is_null() {
        // In a browser the window is not resizable: SDL would size the canvas to its size on
        // the page, which the page sets to scale it.
        let scale = if web {
            1
        } else {
            fitting_scale(v.display.scale, width, height)
        };
        let mut flags = SDL_WINDOW_HIDDEN;
        if !web {
            flags |= SDL_WINDOW_RESIZABLE;
        }
        if crate::PHONE {
            flags |= SDL_WINDOW_FULLSCREEN;
        }
        let mut size = (width * scale, height * scale);
        // While the resolution follows the window, the window is not made for the first frame
        // (a game's menu may have a size and shape of its own) but as large as fits, which the
        // resolution then takes.
        if !web && v.display.game_w < 0 && v.display.scale == 0 {
            size = area();
        }
        let v = video();
        // SAFETY: SDL creates the window and renderer.
        // A check of the renderers asks for a window of its own size.
        let size = std::env::var("RC_OUTPUT_SIZE")
            .ok()
            .and_then(|s| {
                let (w, h) = s.split_once('x')?;
                Some((w.parse().ok()?, h.parse().ok()?))
            })
            .unwrap_or(size);
        unsafe {
            choose_renderer();
            if !SDL_CreateWindowAndRenderer(
                v.full_title().as_ptr(),
                size.0,
                size.1,
                flags,
                &mut v.window,
                &mut v.renderer,
            ) {
                eprintln!("SDL_CreateWindowAndRenderer: {}", error());
                return false;
            }
            SDL_SetRenderVSync(v.renderer, 1);
            v.gpu = Gpu::new(v.renderer);
            if !web {
                // The smallest frame the games draw.
                SDL_SetWindowMinimumSize(v.window, MOVIE.0, MOVIE.1);
            }
            if !web && v.display.fullscreen {
                SDL_SetWindowFullscreen(v.window, true);
            }
        }
        apply_icon();
        return video().make_texture();
    }
    if !resized {
        return true;
    }
    if web {
        v.size_canvas();
    } else if v.display.scale > 0 && v.display.game_w >= 0 {
        // A new resolution: at a set scale the window follows it (unless the resolution
        // follows the window).
        v.size_window();
    }
    v.make_texture()
}

pub fn show(on: bool) {
    let v = video();
    if !v.window.is_null() {
        // SAFETY: our window.
        unsafe {
            if on {
                SDL_ShowWindow(v.window);
            } else {
                SDL_HideWindow(v.window);
            }
        }
    }
}

/// Apply display settings, at any time (before the window exists too).
pub fn display(d: &Display) {
    #[cfg(target_os = "emscripten")]
    if d.fullscreen != crate::host::web::is_fullscreen() {
        crate::host::web::fullscreen(d.fullscreen);
    }
    let v = video();
    let resize = d.scale != v.display.scale || d.fullscreen != v.display.fullscreen;
    v.display = *d;
    if crate::PHONE {
        v.display.fullscreen = true; // the system bars hidden, always
    }
    if !(0..=8).contains(&v.display.scale) {
        v.display.scale = 0;
    }
    if v.window.is_null() {
        return;
    }
    if !cfg!(target_os = "emscripten") {
        // SAFETY: our window.
        unsafe { SDL_SetWindowFullscreen(v.window, v.display.fullscreen) };
    }
    v.apply_presentation();
    if resize {
        v.size_window();
    }
    v.size_canvas();
}

/// The display settings in effect (Alt+Enter changes full screen).
pub fn display_get() -> Display {
    let v = video();
    #[cfg(target_os = "emscripten")]
    {
        v.display.fullscreen = crate::host::web::is_fullscreen();
    }
    if crate::PHONE {
        v.display.fullscreen = true;
    }
    v.display
}

/// The size of the screen the window is on, in host pixels.
pub fn screen_size() -> (i32, i32) {
    let v = video();
    // SAFETY: SDL's displays and mode structure.
    let mode = unsafe {
        let mut id = SDL_DisplayID(0);
        if !v.window.is_null() {
            id = SDL_GetDisplayForWindow(v.window);
        }
        if id.0 == 0 {
            id = SDL_GetPrimaryDisplay();
        }
        SDL_GetDesktopDisplayMode(id).as_ref().map(|m| (m.w, m.h))
    };
    let (w, h) = mode.unwrap_or((0, 0));
    (if w > 0 { w } else { 1024 }, if h > 0 { h } else { 768 })
}

/// A scripted run sets the size of the area.
pub fn area_set(width: i32, height: i32) {
    video().area_override = (width, height);
}

/// The size, in host pixels, the frame is shown in: the window's (the screen's when full
/// screen), before the window exists the size a large window would have, and in a browser the
/// page's.
pub fn area() -> (i32, i32) {
    let v = video();
    if v.area_override.0 > 0 && v.area_override.1 > 0 {
        return v.area_override;
    }
    #[cfg(target_os = "emscripten")]
    return crate::host::web::page_size();
    #[cfg(not(target_os = "emscripten"))]
    {
        let (mut w, mut h) = (0, 0);
        // SAFETY: our window.
        if !v.window.is_null()
            && unsafe { SDL_GetWindowSizeInPixels(v.window, &mut w, &mut h) }
            && w > 0
            && h > 0
        {
            return (w, h);
        }
        // No window yet: a large one, as fitting_scale leaves room for.
        match desktop_mode() {
            Some(m) if v.display.fullscreen => m,
            Some(m) => (m.0 - 64, m.1 - 96),
            None => (1024, 768),
        }
    }
}

pub fn cursor_visible(visible: bool) {
    // SAFETY: SDL's cursor.
    unsafe {
        if visible {
            SDL_ShowCursor();
        } else {
            SDL_HideCursor();
        }
    }
}

/// The mouse cursor over the frame: an image of 0xAARRGGBB pixels with its hot spot, in frame
/// pixels; scaled with the frame.
pub fn cursor_image(argb: &[u32], width: i32, height: i32, hot: (i32, i32)) {
    if !(1..=256).contains(&width)
        || !(1..=256).contains(&height)
        || argb.len() < (width * height) as usize
    {
        return;
    }
    let v = video();
    v.cursor.pixels = argb[..(width * height) as usize].to_vec();
    v.cursor.size = (width, height);
    v.cursor.hot = hot;
    v.cursor.system = -1;
    v.apply_cursor();
}

/// One of the system's cursors ([`cursor`]).
pub fn cursor_system(which: i32) {
    let v = video();
    if which == v.cursor.system && !v.cursor.sdl.is_null() {
        return;
    }
    v.cursor.system = which.max(0);
    v.apply_cursor();
}

/// Show a frame of 32-bit 0x00RRGGBB pixels; `pitch` is in pixels.
pub fn present(pixels: &[u32], width: i32, height: i32, pitch: i32) {
    let (w, h, p) = (width as usize, height as usize, pitch as usize);
    if width <= 0 || height <= 0 || p < w || pixels.len() < (h - 1) * p + w {
        return;
    }
    let v = video();
    // Keep a copy of the frame.
    v.last.clear();
    for row in pixels.chunks(p).take(h) {
        v.last.extend_from_slice(&row[..w]);
    }
    show_kept(width, height);
}

/// As [`present`] for a whole frame without gaps between its rows, but `frame` is kept itself
/// and the previous one handed back in its place: no copy.
pub fn present_swap(frame: &mut Vec<u32>, width: i32, height: i32) {
    if width <= 0 || height <= 0 || frame.len() != width as usize * height as usize {
        return;
    }
    std::mem::swap(&mut video().last, frame);
    show_kept(width, height);
}

/// The frame's size, as the program set it.
pub fn frame_size() -> (u32, u32) {
    let (w, h) = video().frame;
    (w as u32, h as u32)
}

/// The next frame holds a picture of `width` x `height` stretched over all of it: show it in
/// those proportions.
pub fn picture_next(width: u32, height: u32) {
    video().picture = Some((width, height));
}

impl Video {
    /// The view of a new frame.
    fn choose_view(&mut self) {
        let (w, h) = self.frame;
        let view = if let Some((pw, ph)) = self.picture.take() {
            let height = (i64::from(w) * i64::from(ph) / i64::from(pw.max(1))) as i32;
            self.shown = samples(&self.last).collect();
            View {
                rows: 0,
                size: (w, height),
            }
        } else if same_picture(&self.shown, &self.last) {
            // Presented again without being drawn anew (or only a little changed).
            return;
        } else if self.frame == MOVIE && self.last.len() == (w * h) as usize {
            self.shown.clear();
            self.bars = movie_bars(&self.last, self.bars);
            View {
                rows: self.bars,
                size: (w, h - 2 * self.bars),
            }
        } else {
            self.shown.clear();
            self.bars = 0;
            View::default()
        };
        if view != self.view {
            self.view = view;
            self.apply_presentation();
        }
    }

    /// The kept frame's part that is shown, onto the whole of the presentation.
    ///
    /// # Safety
    /// The renderer and the texture exist.
    unsafe fn copy_view(&mut self) {
        // SAFETY: the caller's.
        if unsafe { self.copy_filtered() } {
            return;
        }
        let part = SDL_FRect {
            x: 0.0,
            y: self.view.rows as f32,
            w: self.frame.0 as f32,
            h: (self.frame.1 - 2 * self.view.rows) as f32,
        };
        // SAFETY: the caller's.
        unsafe { SDL_RenderTexture(self.renderer, self.texture, &part, std::ptr::null()) };
    }
}

impl Video {
    /// With a filter of our own: the graphics card enlarges the view to the pixels it is shown
    /// on, and those are copied. False where the renderer scales by itself.
    ///
    /// # Safety
    /// The renderer and the texture exist.
    unsafe fn copy_filtered(&mut self) -> bool {
        let filter = self.display.filter;
        if filter.by_card() {
            return false;
        }
        let mut r = SDL_FRect::default();
        // SAFETY: the caller's renderer and a rectangle to fill.
        if !unsafe { SDL_GetRenderLogicalPresentationRect(self.renderer, &mut r) } {
            return false;
        }
        let (w, h) = (self.frame.0, self.frame.1 - 2 * self.view.rows);
        let (dw, dh) = (r.w.round() as i32, r.h.round() as i32);
        let lines = matches!(filter, Filter::Scanlines | Filter::Crt);
        // Nothing to enlarge (lines and the screen's mask are still drawn), or no window yet.
        if (dw <= w && dh <= h && !lines) || dw <= 0 || dh <= 0 || dw > 8192 || dh > 8192 {
            return false;
        }
        let first = (self.view.rows * w) as usize;
        if self.last.len() < first + (w * h) as usize {
            return false;
        }
        let Some(gpu) = self.gpu.as_mut() else {
            return false;
        };
        // SAFETY: the renderer the programs were made for.
        unsafe {
            let Some(texture) = gpu.show(filter, &self.last[first..], w, h, (dw, dh)) else {
                return false;
            };
            SDL_RenderTexture(self.renderer, texture, std::ptr::null(), std::ptr::null());
        }
        true
    }

    /// `RC_OUTPUT_SHOT=path.bmp` (with `RC_OUTPUT_SIZE=WxH` for the window): the window's picture as the renderer made it, of the last
    /// frame presented (for checking renderers).
    ///
    /// # Safety
    /// The renderer exists and has not presented the frame yet.
    unsafe fn output_shot(&self) {
        static WANTED: OnceLock<Option<CString>> = OnceLock::new();
        let wanted = WANTED.get_or_init(|| {
            std::env::var("RC_OUTPUT_SHOT")
                .ok()
                .and_then(|p| CString::new(p).ok())
        });
        let Some(path) = wanted else {
            return;
        };
        // SAFETY: the caller's renderer; the surface is ours to free.
        unsafe {
            SDL_SetRenderLogicalPresentation(
                self.renderer,
                0,
                0,
                SDL_LOGICAL_PRESENTATION_DISABLED,
            );
            let s = SDL_RenderReadPixels(self.renderer, std::ptr::null());
            if s.is_null() || !SDL_SaveBMP(s, path.as_ptr()) {
                eprintln!("RC_OUTPUT_SHOT: {}", error());
            } else {
                static ONCE: std::sync::Once = std::sync::Once::new();
                let renderer = CStr::from_ptr(SDL_GetRendererName(self.renderer));
                ONCE.call_once(|| eprintln!("output shot by {}", renderer.to_string_lossy()));
            }
            SDL_DestroySurface(s);
        }
        self.apply_presentation();
    }

    /// Count a frame shown; twice a second, the lines for the period that ends.
    fn count_frame(&mut self) {
        // SAFETY: no requirements.
        let now = unsafe { SDL_GetTicks() };
        let (since, frames) = &mut self.counted;
        *frames += 1;
        let passed = now - *since;
        if passed < 500 && !self.lines.is_empty() {
            return;
        }
        // The game's frames: those shown and those that were no different. The times are per
        // frame of the game's.
        let all = *frames + std::mem::take(&mut self.unchanged);
        let rate = u64::from(all) * 1000 / passed.max(1);
        let spent = timing::take();
        let per_frame = |ns: u64| ns as f64 / 1e6 / f64::from(all.max(1));
        let mut lines = vec![format!("{rate} FPS")];
        if self.display.overlay > 1 {
            let shown = u64::from(*frames) * 1000 / passed.max(1);
            lines.push(format!("{} {shown}", tr("shown", "gezeigt")));
            let (w, h) = self.frame;
            lines.push(format!("{w}x{h}"));
            // In the order of `timing::Part`.
            let names = [
                tr("game code", "Spielcode"),
                tr("Windows layer", "Windows-Schicht"),
                tr("picture", "Bildausgabe"),
                tr("graphics card", "Grafikkarte"),
                tr("waiting", "Warten"),
            ];
            for (name, ns) in names.iter().zip(spent) {
                lines.push(format!("{name:<16}{:>6.1} ms", per_frame(ns)));
            }
        }
        self.lines = lines
            .into_iter()
            .map(|l| CString::new(l).unwrap_or_default())
            .collect();
        (*since, *frames) = (now, 0);
    }

    /// Write the lines in the top left corner of the picture.
    ///
    /// # Safety
    /// The renderer exists.
    unsafe fn draw_overlay(&self) {
        let longest = self.lines.iter().map(|l| l.as_bytes().len()).max();
        // In the picture's coordinates, the built-in font (8 pixels) larger on a large frame.
        let scale = (self.frame.1 / 360).max(1) as f32;
        // SAFETY: the caller's renderer; strings of their lengths.
        unsafe {
            SDL_SetRenderScale(self.renderer, scale, scale);
            SDL_SetRenderDrawColor(self.renderer, 0, 0, 0, 255);
            let back = SDL_FRect {
                x: 2.0,
                y: 2.0,
                w: 8.0 * longest.unwrap_or(0) as f32 + 4.0,
                h: 10.0 * self.lines.len() as f32 + 2.0,
            };
            SDL_RenderFillRect(self.renderer, &back);
            SDL_SetRenderDrawColor(self.renderer, 255, 255, 0, 255);
            for (i, line) in self.lines.iter().enumerate() {
                SDL_RenderDebugText(self.renderer, 4.0, 4.0 + 10.0 * i as f32, line.as_ptr());
            }
            SDL_SetRenderScale(self.renderer, 1.0, 1.0);
        }
    }
}

/// The kept frame, of this size, onto the window.
fn show_kept(width: i32, height: i32) {
    let v = video();
    v.last_size = (width, height);
    if v.renderer.is_null() || (width, height) != v.frame {
        return;
    }
    timing::set_on(v.display.overlay > 1);
    if cfg!(target_os = "emscripten") && !v.display.filter.by_card() {
        // SAFETY: no requirements.
        let now = unsafe { SDL_GetTicks() };
        if now - v.sized >= 500 {
            v.sized = now;
            v.size_canvas();
        }
    }
    // SAFETY: our texture of the frame's size, and that many pixels.
    timing::within(Part::Present, || unsafe {
        v.choose_view();
        SDL_UpdateTexture(
            v.texture,
            std::ptr::null(),
            v.last.as_ptr().cast(),
            width * 4,
        );
        SDL_SetRenderDrawColor(v.renderer, 0, 0, 0, 255);
        SDL_RenderClear(v.renderer);
        v.copy_view();
        if v.display.overlay > 0 {
            v.count_frame();
            v.draw_overlay();
        }
        v.output_shot();
    });
    // SAFETY: our renderer.
    timing::within(Part::Graphics, || unsafe {
        SDL_RenderPresent(v.renderer);
    });
    v.follow_cursor();
}

/// Whether the frame kept is this one.
pub fn shows(pixels: &[u32], width: i32, height: i32) -> bool {
    let v = video();
    v.last_size == (width, height) && v.last == pixels
}

/// The game drew a frame that is the one shown: it counts as one of its frames all the same.
pub fn frame_unchanged() {
    video().unchanged += 1;
}

/// The last frame shown and its size, empty before the first.
pub fn last_frame() -> (&'static [u32], i32, i32) {
    let v = video();
    (&v.last, v.last_size.0, v.last_size.1)
}

static SCREENSHOTS: Global<Option<PathBuf>> = Global::new(None);

/// Where the screenshot key puts its pictures.
pub(crate) fn screenshot_folder(folder: PathBuf) {
    *SCREENSHOTS.get() = Some(folder);
}

/// Write the last frame, the game's picture at its own size, as the next PNG of the folder.
pub fn screenshot_png() {
    let (last, w, h) = last_frame();
    let Some(folder) = SCREENSHOTS.get().clone() else {
        return;
    };
    if last.is_empty() {
        return;
    }
    let written = std::fs::create_dir_all(&folder).and_then(|()| {
        let path = (1..)
            .map(|n| folder.join(format!("cultures-{n:04}.png")))
            .find(|p| !p.exists())
            .unwrap_or_else(|| folder.join("cultures.png"));
        let file = std::io::BufWriter::new(std::fs::File::create(&path)?);
        let mut encoder = png::Encoder::new(file, w as u32, h as u32);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let rgb: Vec<u8> = last
            .iter()
            .flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8])
            .collect();
        encoder.write_header()?.write_image_data(&rgb)?;
        Ok(path)
    });
    match written {
        Ok(path) => {
            eprintln!("screenshot: {}", path.display());
            #[cfg(target_os = "emscripten")]
            crate::host::web::download(&path);
        }
        Err(e) => eprintln!("screenshot: {e}"),
    }
}

/// Write the last frame to a 24-bit BMP file.
pub fn screenshot(path: &std::path::Path) -> bool {
    let (last, w, h) = last_frame();
    if last.is_empty() {
        return false;
    }
    let (w, h) = (w as usize, h as usize);
    let row = (w * 3 + 3) & !3;
    let size = 54 + row * h;
    let mut b = vec![0u8; size];
    b[..2].copy_from_slice(b"BM");
    let mut put = |at: usize, v: u32| b[at..at + 4].copy_from_slice(&v.to_le_bytes());
    put(2, size as u32);
    put(10, 54);
    put(14, 40);
    put(18, w as u32);
    put(22, h as u32);
    put(34, (row * h) as u32);
    b[26] = 1;
    b[28] = 24;
    for (y, line) in last.chunks(w).take(h).enumerate() {
        let at = 54 + row * (h - 1 - y);
        for (x, p) in line.iter().enumerate() {
            b[at + 3 * x..at + 3 * x + 3].copy_from_slice(&p.to_le_bytes()[..3]);
        }
    }
    std::fs::write(path, b).is_ok()
}

/// The last frame again, filling the window as the settings say (behind the menu).
pub(crate) fn render_last() {
    let v = video();
    if v.renderer.is_null() || v.texture.is_null() || v.last_size != v.frame {
        return;
    }
    // SAFETY: our texture of the frame's size, and that many pixels.
    unsafe {
        SDL_UpdateTexture(
            v.texture,
            std::ptr::null(),
            v.last.as_ptr().cast(),
            v.frame.0 * 4,
        );
        v.copy_view();
    }
}

/// Draw in the window's own pixels (`false`), or in the frame's again (`true`).
pub(crate) fn frame_coordinates(on: bool) {
    let v = video();
    if v.renderer.is_null() {
        return;
    }
    if on {
        v.apply_presentation();
    } else {
        // SAFETY: our renderer.
        unsafe {
            SDL_SetRenderLogicalPresentation(v.renderer, 0, 0, SDL_LOGICAL_PRESENTATION_DISABLED)
        };
    }
}

/// Whether an Alt+Enter switches full screen.
pub(crate) fn toggle_fullscreen() {
    let mut d = video().display;
    d.fullscreen = !d.fullscreen;
    display(&d);
    settings::display_store();
}

/// OpenGL by default, SDL's `gpu` renderer without it. The filters run on those; a request
/// (`SDL_RENDER_DRIVER`) for Vulkan, Direct3D or Metal is for the `gpu` renderer on that,
/// which takes them, where SDL's renderers of those names do not.
unsafe fn choose_renderer() {
    let asked = std::env::var("SDL_RENDER_DRIVER").unwrap_or_default();
    let driver = match asked.as_str() {
        "vulkan" => Some(c"vulkan"),
        "direct3d" | "direct3d11" | "direct3d12" => Some(c"direct3d12"),
        "metal" => Some(c"metal"),
        _ => None,
    };
    if let Some(driver) = driver {
        SDL_SetHintWithPriority(SDL_HINT_GPU_DRIVER, driver.as_ptr(), SDL_HINT_OVERRIDE);
        // SDL's own renderer of the name, should the other not start.
        let then = CString::new(format!("gpu,{asked}")).unwrap_or_default();
        SDL_SetHintWithPriority(SDL_HINT_RENDER_DRIVER, then.as_ptr(), SDL_HINT_OVERRIDE);
    } else {
        SDL_SetHint(
            SDL_HINT_RENDER_DRIVER,
            c"opengl,opengles2,gpu,software".as_ptr(),
        );
    }
}

/// The renderer draws with Vulkan: SDL's own for it, or its `gpu` one on that.
fn on_vulkan(renderer: &str) -> bool {
    if renderer != "gpu" {
        return renderer == "vulkan";
    }
    // SAFETY: the window's renderer and its device, or null.
    unsafe {
        let device = SDL_GetGPURendererDevice(video().renderer);
        !device.is_null() && CStr::from_ptr(SDL_GetGPUDeviceDriver(device)) == c"vulkan"
    }
}

/// Whether there are filters here: the renderer is one of OpenGL's.
pub fn filters_available() -> bool {
    video().renderer.is_null() || video().gpu.is_some()
}

/// `pixels` (0xAARRGGBB, `w` x `h`) enlarged to `dw` x `dh` with `filter` on the graphics card,
/// into `out`; false where there is none to do it.
pub fn enlarge(
    filter: Filter,
    pixels: &[u32],
    (w, h): (usize, usize),
    out: &mut [u32],
    (dw, dh): (usize, usize),
) -> bool {
    let v = video();
    let Some(gpu) = v.gpu.as_mut() else {
        return false;
    };
    // SAFETY: the renderer the programs were made for, on its thread.
    unsafe {
        gpu.enlarge(
            filter,
            pixels,
            w as i32,
            h as i32,
            out,
            (dw as i32, dh as i32),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A frame lit but for `bars` rows above and below, lit rows `from..to` of those too.
    fn frame(bars: usize, extra: std::ops::Range<usize>) -> Vec<u32> {
        (0..480)
            .flat_map(|y| {
                let lit = (bars..480 - bars).contains(&y) || extra.contains(&y);
                std::iter::repeat_n(if lit { 0x80_8080 } else { 0 }, 640)
            })
            .collect()
    }

    #[test]
    fn a_picture_stays_while_the_frame_does() {
        let picture: Vec<u32> = (0..100_000).collect();
        let shown: Vec<u32> = samples(&picture).collect();
        assert!(same_picture(&shown, &picture));
        assert!(!same_picture(&shown, &vec![0; 100_000]));
        assert!(!same_picture(&shown, &picture[..50_000]));
        assert!(!same_picture(&[], &picture));
    }

    #[test]
    fn a_movies_bars_are_cut_off() {
        assert_eq!(movie_bars(&frame(60, 0..0), 0), 60);
        assert_eq!(movie_bars(&frame(40, 0..0), 60), 40);
        assert_eq!(movie_bars(&frame(0, 0..0), 60), 0);
        // A black frame and a dim one keep what was.
        assert_eq!(movie_bars(&frame(240, 0..0), 60), 60);
        assert_eq!(movie_bars(&frame(240, 200..280), 60), 60);
        // A dark top alone is no letterbox.
        assert_eq!(movie_bars(&frame(100, 0..0), 0), 0);
        // Noise in a bar, and beside the picture, changes nothing.
        let mut noisy = frame(60, 0..0);
        noisy[10 * 640..11 * 640].fill(0x14_1414);
        noisy[58 * 640..59 * 640].fill(0x40_4040);
        assert_eq!(movie_bars(&noisy, 60), 60);
        // Something in a bar shows the whole frame.
        assert_eq!(movie_bars(&frame(60, 10..20), 60), 0);
    }
}
