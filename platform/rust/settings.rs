// SPDX-License-Identifier: MIT
//! How the game is shown: the settings, from `settings.ini` in the user directory and from the
//! environment.

use crate::state::Global;
use std::path::{Path, PathBuf};

/// How the frame is shown in the window.
#[derive(Clone, Copy, PartialEq)]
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
        }
    }
}

/// As many frames a second as a common screen shows; a game drawing as many as it can keeps a
/// processor busy (and a phone warm).
const DEFAULT_FPS: i32 = 60;

const DEFAULTS: &str = "\
# How the game is shown. Change a value and start the game again.

# fit: as large as fits the window or the screen.
# 1, 2, 3 or 4: that many pixels of the screen for each pixel of the game
# (sharpest; the window is sized to it).
scale = fit

# sharp or smooth: how the picture is scaled.
pixels = sharp

# yes or no. Alt+Enter switches while playing.
fullscreen = no

# The resolution the game plays at (its menus may keep their own).
# window x1 (the default): the size of the window (of the screen when full
# screen), following it when it changes. window x1.5, x2, x2.5, x3: that
# size divided by 1.5, 2, 2.5 or 3 (larger interface and figures). The
# game screen is at least 800x600. screen: the size of the screen. A size
# such as 1920x1080 or 2560x1080 (any shape). off: only the game's own
# resolutions and its own setting. A game's options page may choose too.
resolution = window x1

# yes (the default): the mouse pointer is the system's (smooth, at the
# screen's rate). no: the game's own setting.
hardware_cursor = yes

# At most this many frames a second, so that the processor rests between
# frames (cooler and quieter; fewer are less smooth): for example 30.
# max: as many as the screen shows.
fps = 60
";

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
        "pixels" => d.smooth = value == "smooth",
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

/// `key = value` lines; '#' starts a comment.
pub fn parse(d: &mut Display, text: &str) {
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or_default();
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let (key, value) = (key.trim(), value.trim().to_ascii_lowercase());
        if !key.is_empty() && !value.is_empty() {
            set(d, key, &value);
        }
    }
}

static PATH: Global<Option<PathBuf>> = Global::new(None);

/// The file with the lines of the settings that change while playing (full screen, and the
/// resolution) replaced.
fn rewrite(text: &str, d: &Display) -> String {
    let fullscreen = format!("fullscreen = {}\n", if d.fullscreen { "yes" } else { "no" });
    let resolution = if d.game_w < 0 {
        let s = if d.game_scale >= 10 { d.game_scale } else { 10 };
        let what = if d.game_w == -2 { "screen" } else { "window" };
        if s % 10 != 0 {
            format!("resolution = {what} x{}.{}\n", s / 10, s % 10)
        } else {
            format!("resolution = {what} x{}\n", s / 10)
        }
    } else if d.game_w > 0 && d.game_h > 0 {
        format!("resolution = {}x{}\n", d.game_w, d.game_h)
    } else {
        "resolution = off\n".to_string()
    };
    let replacements = [("fullscreen", &fullscreen), ("resolution", &resolution)];
    let mut done = [false; 2];
    let mut out = String::new();
    for line in text.split_inclusive('\n') {
        let start = line.trim_start_matches([' ', '\t']);
        let setting = start.split_once('=').map(|s| s.0.trim_end());
        // game_scale, from an older settings.ini, is in the resolution now: its line goes.
        if setting == Some("game_scale") {
            continue;
        }
        match replacements.iter().position(|r| Some(r.0) == setting) {
            Some(i) => {
                out.push_str(replacements[i].1);
                done[i] = true;
            }
            None => out.push_str(line),
        }
    }
    for (i, r) in replacements.iter().enumerate() {
        if !done[i] {
            out.push_str(r.1);
        }
    }
    out
}

/// Write the settings that change while playing back to the file [`display_load`] read.
pub fn display_store() {
    if let Some(path) = PATH.get() {
        let text = std::fs::read_to_string(&*path).unwrap_or_default();
        // A file that cannot be written keeps the old settings.
        let _ = std::fs::write(&*path, rewrite(&text, &crate::display_get()));
    }
}

/// Read display settings from `settings.ini` in `user_dir` (created with the defaults and
/// comments if it is missing), then from the environment (`RC_SCALE`, `RC_PIXELS`,
/// `RC_FULLSCREEN`, `RC_RESOLUTION`, ...), and apply them.
pub fn display_load(user_dir: Option<&Path>) {
    let mut d = Display {
        max_fps: DEFAULT_FPS,
        ..Display::default()
    };
    if cfg!(target_os = "emscripten") {
        // A browser has no settings.ini: the page's size, as large (window x1).
        (d.game_w, d.game_h) = (-1, -1);
    } else if let Some(dir) = user_dir {
        let path = dir.join("settings.ini");
        match std::fs::read_to_string(&path) {
            Ok(text) => parse(&mut d, &text),
            Err(_) => {
                // A new user directory: the defaults, as written.
                set(&mut d, "resolution", "window");
                let _ = std::fs::write(&path, DEFAULTS);
            }
        }
        *PATH.get() = Some(path);
    }
    for (variable, key) in [
        ("RC_SCALE", "scale"),
        ("RC_PIXELS", "pixels"),
        ("RC_FULLSCREEN", "fullscreen"),
        ("RC_RESOLUTION", "resolution"),
        ("RC_FPS", "fps"),
        ("RC_GAME_SCALE", "game_scale"),
        ("RC_HARDWARE_CURSOR", "hardware_cursor"),
    ] {
        if let Ok(v) = std::env::var(variable) {
            if !v.is_empty() {
                set(&mut d, key, &v.to_ascii_lowercase());
            }
        }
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
    fn settings_are_read_and_written_back() {
        let mut d = Display::default();
        parse(
            &mut d,
            "fullscreen = yes\nresolution = window x1,5 # larger\nfps=max\ngame_scale=2\n",
        );
        assert!(d.fullscreen && d.game_w == -1 && d.max_fps == 0);
        assert_eq!(d.game_scale, 20);
        d.fullscreen = false;
        d.game_w = 1920;
        d.game_h = 1080;
        let text = rewrite("# a\nfullscreen = yes\ngame_scale = 2\n", &d);
        assert_eq!(text, "# a\nfullscreen = no\nresolution = 1920x1080\n");
    }
}
