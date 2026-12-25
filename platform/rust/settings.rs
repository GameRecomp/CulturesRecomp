// SPDX-License-Identifier: MIT
//! How the game is shown and played: the settings, from `config.json` in the user directory and
//! from the environment.

use crate::state::Global;
use std::path::{Path, PathBuf};

/// How the frame is shown in the window.
#[derive(Clone, Copy, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Display {
    /// 0: as large as fits, keeping the aspect ratio; 1 to 8: exactly that many host pixels per
    /// pixel of the frame.
    pub scale: i32,
    /// Filter when scaling, instead of sharp pixels.
    pub smooth: bool,
    /// The whole screen, without a border.
    pub fullscreen: bool,
    /// A resolution of the user's choosing for the game, beyond those it knows; 0 x 0 for none,
    /// -1 x -1 for the size of the window, -2 x -2 for that of the screen.
    pub game_w: i32,
    pub game_h: i32,
    /// At most this many frames a second; 0 for as many as the display shows.
    pub max_fps: i32,
    /// The window's or screen's size is divided by this, in tenths.
    pub game_scale: i32,
    /// The mouse pointer is the system's, not one the game draws.
    pub hardware_cursor: bool,
    /// Only the sharp "pixel art" filter between sharp and smooth (with `smooth`).
    pub pixel_art: bool,
    /// A gamepad moves the pointer and clicks.
    pub gamepad: bool,
    /// A long press is a right click, and two fingers dragged scroll the map.
    pub touch_gestures: bool,
    /// The frames a second, shown in the top left corner: 0 not, 1 shown, 2 with where the
    /// time of a frame goes.
    pub overlay: u8,
    /// Start at the main menu: no logos, copyright screen or intro film.
    pub skip_intro: bool,
    /// The size of the program's own pointer (with `hardware_cursor`): 0 as the picture is
    /// shown, 1 to 4 that many points per pixel of it.
    pub cursor_size: u8,
}

impl Default for Display {
    fn default() -> Self {
        Display {
            scale: 0,
            smooth: false,
            fullscreen: false,
            game_w: 0,
            game_h: 0,
            max_fps: 0,
            game_scale: 10,
            hardware_cursor: true,
            pixel_art: false,
            gamepad: true,
            touch_gestures: true,
            overlay: 0,
            skip_intro: false,
            cursor_size: 0,
        }
    }
}

/// As many frames a second as a common screen shows; a game drawing as many as it can keeps a
/// processor busy (and a phone warm).
const DEFAULT_FPS: i32 = 60;

/// A factor such as 1.5 (or 1,5) in tenths, 10 to 80; 10 for anything else.
fn scale_tenths(text: &str) -> i32 {
    let v: f64 = text.trim().replace(',', ".").parse().unwrap_or(0.0);
    if (1.0..=8.0).contains(&v) {
        (v * 10.0 + 0.5) as i32
    } else {
        10
    }
}

fn yes(value: &str) -> bool {
    matches!(value, "yes" | "1" | "true")
}

/// The number a value starts with (0 if none).
fn number(value: &str) -> i32 {
    let end = value
        .find(|c: char| !c.is_ascii_digit() && c != '-')
        .unwrap_or(value.len());
    value[..end].parse().unwrap_or(0)
}

/// Set one setting; `value` in lower case.
pub fn set(d: &mut Display, key: &str, value: &str) {
    match key {
        "scale" => {
            d.scale = if value == "fit" { 0 } else { number(value) };
            if !(0..=8).contains(&d.scale) {
                d.scale = 0;
            }
        }
        "pixels" => {
            d.smooth = value == "smooth" || value == "pixelart";
            d.pixel_art = value == "pixelart";
        }
        "fullscreen" => d.fullscreen = yes(value),
        "fps" => {
            d.max_fps = number(value);
            if !(0..=1000).contains(&d.max_fps) {
                d.max_fps = 0;
            }
        }
        // an older settings.ini: now `window x1.5`
        "game_scale" => d.game_scale = scale_tenths(value),
        "hardware_cursor" => d.hardware_cursor = yes(value),
        "show_fps" => {
            d.overlay = if value == "extended" {
                2
            } else {
                u8::from(yes(value))
            };
        }
        "skip_intro" => d.skip_intro = yes(value),
        "cursor_size" => d.cursor_size = u8::try_from(number(value)).unwrap_or(0).min(4),
        "resolution" => {
            let follow = value
                .strip_prefix("window")
                .map(|f| (-1, f))
                .or_else(|| value.strip_prefix("screen").map(|f| (-2, f)));
            if let Some((which, factor)) = follow {
                // "window", "window x1.5" (also "window 1.5", "window*1.5").
                let factor = factor.trim_start_matches([' ', 'x', '*']);
                (d.game_w, d.game_h) = (which, which);
                if !factor.is_empty() {
                    d.game_scale = scale_tenths(factor);
                } else if d.game_scale == 0 {
                    d.game_scale = 10;
                }
            } else {
                let size = value
                    .split_once('x')
                    .map(|(w, h)| (number(w.trim()), number(h.trim())));
                let ok = |v: i32| (1..=8192).contains(&v);
                (d.game_w, d.game_h) = size.filter(|&(w, h)| ok(w) && ok(h)).unwrap_or((0, 0));
            }
        }
        _ => {}
    }
}

struct Stored {
    path: PathBuf,
    /// What the file holds: without the environment's overrides.
    saved: Display,
}

static STORED: Global<Option<Stored>> = Global::new(None);

fn write(s: &Stored) {
    if let Ok(mut text) = serde_json::to_string_pretty(&s.saved) {
        text.push('\n');
        // A file that cannot be written keeps the old settings.
        let _ = std::fs::write(&s.path, text);
    }
}

/// Write the settings that change while playing (full screen, and the resolution) back to the
/// file [`display_load`] read.
pub fn display_store() {
    let now = crate::display_get();
    if let Some(s) = STORED.get() {
        s.saved.fullscreen = now.fullscreen;
        (s.saved.game_w, s.saved.game_h, s.saved.game_scale) =
            (now.game_w, now.game_h, now.game_scale);
        write(s);
    }
}

/// Apply settings the user chose in the menu, and keep them.
pub fn change(d: &Display) {
    crate::display(d);
    if let Some(s) = STORED.get() {
        s.saved = *d;
        write(s);
    }
}

/// The settings of a new user directory.
fn defaults() -> Display {
    Display {
        max_fps: DEFAULT_FPS,
        game_w: -1,
        game_h: -1,
        ..Display::default()
    }
}

fn read(dir: &Path) -> Display {
    std::fs::read_to_string(dir.join("config.json"))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_else(defaults)
}

/// Read the settings from `config.json` in `user_dir` (written if it is missing), then from the
/// environment (`RC_SCALE`, `RC_PIXELS`, `RC_FULLSCREEN`, `RC_RESOLUTION`, ...), and apply them.
pub fn display_load(user_dir: Option<&Path>) {
    crate::tweaks::load(user_dir);
    let mut d = defaults();
    // A browser has no file of settings: the page's size, as large (window x1).
    if !cfg!(target_os = "emscripten") {
        if let Some(dir) = user_dir {
            d = read(dir);
            let stored = Stored {
                path: dir.join("config.json"),
                saved: d,
            };
            if !stored.path.exists() {
                write(&stored);
            }
            *STORED.get() = Some(stored);
        }
    }
    for (variable, key) in [
        ("RC_SCALE", "scale"),
        ("RC_PIXELS", "pixels"),
        ("RC_FULLSCREEN", "fullscreen"),
        ("RC_RESOLUTION", "resolution"),
        ("RC_FPS", "fps"),
        ("RC_GAME_SCALE", "game_scale"),
        ("RC_HARDWARE_CURSOR", "hardware_cursor"),
        ("RC_SHOW_FPS", "show_fps"),
        ("RC_SKIP_INTRO", "skip_intro"),
        ("RC_CURSOR_SIZE", "cursor_size"),
    ] {
        if let Ok(v) = std::env::var(variable) {
            if !v.is_empty() {
                set(&mut d, key, &v.to_ascii_lowercase());
            }
        }
    }
    if let Some(dir) = user_dir {
        crate::video::screenshot_folder(dir.join("screenshots"));
    }
    crate::display(&d);
}

/// The resolution a game should play at by the settings: an explicit size, or the window's or
/// the screen's divided by `game_scale` (the width a multiple of 8, the height of 2, at least
/// 800 x 600 in its shape). `None` for "off": the game's own.
pub fn game_size() -> Option<(i32, i32)> {
    let d = crate::display_get();
    let (mut w, mut h) = (d.game_w, d.game_h);
    if w == 0 || h == 0 {
        return None;
    }
    if w < 0 {
        (w, h) = if w == -2 {
            crate::screen_size()
        } else {
            crate::area()
        };
        let scale = if d.game_scale >= 10 { d.game_scale } else { 10 };
        (w, h) = (w * 10 / scale, h * 10 / scale);
    }
    // At least 800x600 in its shape: the games' interfaces need that much.
    if w < 800 || h < 600 {
        let k = if f64::from(w) * 600.0 > f64::from(h) * 800.0 {
            600.0 / f64::from(h)
        } else {
            800.0 / f64::from(w)
        };
        w = (f64::from(w) * k + 0.5) as i32;
        h = (f64::from(h) * k + 0.5) as i32;
    }
    (w, h) = (w & !7, h & !1);
    ((1..=8192).contains(&w) && (1..=8192).contains(&h)).then_some((w, h))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_of_the_environment_and_the_file() {
        let mut d = Display::default();
        set(&mut d, "fullscreen", "yes");
        set(&mut d, "resolution", "window x1,5");
        set(&mut d, "fps", "max");
        set(&mut d, "game_scale", "2");
        assert!(d.fullscreen && d.game_w == -1 && d.max_fps == 0);
        assert_eq!(d.game_scale, 20);
        let text = serde_json::to_string(&d).unwrap_or_default();
        assert_eq!(serde_json::from_str::<Display>(&text).ok(), Some(d));
        let partial: Display = serde_json::from_str("{\"scale\": 2}").unwrap_or_default();
        assert!(partial.scale == 2 && partial.gamepad);
    }
}
