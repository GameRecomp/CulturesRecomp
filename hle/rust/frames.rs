// SPDX-License-Identifier: MIT
//! What happens after each presented frame: screenshots, the end of a scripted run, and its
//! input.
//!
//! - `RC_SCREENSHOT=N:path.bmp`: write frame N (several, separated by `,`).
//! - `RC_FRAMES=N`: end the run, successfully, after frame N.
//! - `RC_INPUT=path`: scripted input, keyed to frames:
//!   `FRAME move X Y`, `FRAME down|up BUTTON` (1 left, 2 right, 3 middle), `FRAME wheel N`
//!   (notches, positive away from the user), `FRAME key|keyup VK`, `FRAME focus 0|1`,
//!   `FRAME area W H` (the window becomes W x H), `FRAME touch|pen|mouse` (what the pointer
//!   events from here on come from), `FRAME menu` (the settings menu), `FRAME wait PATH` (hold the script, not the game, until
//!   the file exists; later lines count from then: runs of several programs are lined up that
//!   way) and `FRAME shot PATH` (a screenshot of the next frame).
//! - `RC_RECORD=path`: write the input of this run as such a script (with `RC_CLOCK=virtual` it
//!   replays exactly).
//!
//! Lines starting with `#` are comments. Keying input to frames rather than time makes a run
//! replay the same on a fast and a slow machine.

use crate::api::{lock, rc_exit};
use crate::host;
use std::io::{BufRead, Write};
use std::sync::Mutex;

const WHEEL_DELTA: i32 = 120;
const SOURCE_MOUSE: i32 = 0;
const SOURCE_TOUCH: i32 = 1;
const SOURCE_PEN: i32 = 2;

struct Script {
    lines: std::vec::IntoIter<String>,
    /// The next line and its frame.
    next: Option<(u32, String)>,
    /// Frames the script waited (added to the frames of later lines).
    shift: u32,
    /// The file a wait line waits for.
    wait: Option<String>,
    /// Where the script last put the pointer, as the device has it.
    pointer: Option<(i32, i32)>,
    source: i32,
}

#[derive(Default)]
struct State {
    /// `None` until the first frame.
    script: Option<Option<Script>>,
    /// A screenshot a shot line asked for (taken at the next frame).
    shot: Option<String>,
    record: Option<Option<std::fs::File>>,
    current: u32,
}

static STATE: Mutex<State> = Mutex::new(State {
    script: None,
    shot: None,
    record: None,
    current: 0,
});

impl Script {
    fn advance(&mut self) {
        self.next = self
            .lines
            .find(|l| !l.is_empty() && !l.starts_with('#'))
            .map(|l| {
                let frame: u32 = l
                    .split_whitespace()
                    .next()
                    .and_then(|f| f.parse().ok())
                    .unwrap_or(0);
                (frame + self.shift, l)
            });
    }

    fn open() -> Option<Script> {
        let path = std::env::var_os("RC_INPUT")?;
        let file = std::fs::File::open(path).ok()?;
        let lines: Vec<String> = std::io::BufReader::new(file)
            .lines()
            .map_while(Result::ok)
            .collect();
        let mut s = Script {
            lines: lines.into_iter(),
            next: None,
            shift: 0,
            wait: None,
            pointer: None,
            source: SOURCE_MOUSE,
        };
        s.advance();
        Some(s)
    }

    /// The events of the lines due at `frame`.
    fn due(&mut self, frame: u32, shot: &mut Option<String>) -> Vec<host::Event> {
        let mut events = Vec::new();
        if let Some(path) = &self.wait {
            if !std::path::Path::new(path).exists() {
                return events;
            }
            eprintln!("RC_INPUT: {path} is there at frame {frame}");
            self.wait = None;
            self.shift += frame.saturating_sub(self.next.as_ref().map_or(frame, |n| n.0));
            self.advance();
        }
        while let Some((_, line)) = self.next.clone().filter(|n| n.0 <= frame) {
            let mut words = line.split_whitespace().skip(1);
            let what = words.next().unwrap_or("");
            let rest = line
                .split_once(what)
                .map_or("", |(_, r)| r.trim())
                .to_string();
            let mut number = || {
                words
                    .next()
                    .and_then(|w| match w.strip_prefix("0x") {
                        Some(h) => i32::from_str_radix(h, 16).ok(),
                        None => w.parse().ok(),
                    })
                    .unwrap_or(0)
            };
            let (a, b) = (number(), number());
            let mut e = host::Event::default();
            match what {
                "move" => {
                    (e.kind, e.x, e.y) = (host::EV_MOUSE_MOVE, a, b);
                    self.pointer = Some((a, b));
                }
                "down" | "up" | "wheel" => {
                    let (mut x, mut y) = self.pointer.unwrap_or_default();
                    if self.pointer.is_none() {
                        // SAFETY: two integers to fill.
                        (x, y) = crate::user32::input::mouse();
                    }
                    (e.x, e.y) = (x, y);
                    if what == "wheel" {
                        (e.kind, e.delta) = (host::EV_WHEEL, a * WHEEL_DELTA);
                    } else {
                        e.kind = host::EV_MOUSE_BUTTON;
                        (e.button, e.down) = (a, i32::from(what == "down"));
                    }
                }
                "key" | "keyup" => {
                    (e.kind, e.vk, e.down) = (host::EV_KEY, a, i32::from(what == "key"));
                }
                "focus" => (e.kind, e.down) = (host::EV_FOCUS, i32::from(a != 0)),
                "shot" => *shot = Some(rest),
                // The settings menu, as F12 opens it (RC_UI_SCRIPT drives it).
                "menu" => {
                    rc_platform::request_menu();
                }
                "wait" if !rest.is_empty() => {
                    self.wait = Some(rest);
                    return events; // the next frames check for it
                }
                "area" => host::area_set(a, b),
                // A finger through the platform's gestures.
                "fdown" => rc_platform::script_finger(1, a, b),
                "fmove" => rc_platform::script_finger(2, a, b),
                "fup" => rc_platform::script_finger(0, a, b),
                "touch" => self.source = SOURCE_TOUCH,
                "pen" => self.source = SOURCE_PEN,
                "mouse" => self.source = SOURCE_MOUSE,
                _ => eprintln!("RC_INPUT: cannot read \"{line}\""),
            }
            if matches!(
                e.kind,
                host::EV_MOUSE_MOVE | host::EV_MOUSE_BUTTON | host::EV_WHEEL
            ) {
                e.source = self.source;
            }
            if e.kind != 0 {
                events.push(e);
            }
            self.advance();
        }
        events
    }
}

/// The frames `RC_SCREENSHOT` asks for, and their files.
fn screenshots() -> &'static [(u32, String)] {
    static SHOTS: std::sync::OnceLock<Vec<(u32, String)>> = std::sync::OnceLock::new();
    SHOTS.get_or_init(|| {
        std::env::var("RC_SCREENSHOT")
            .unwrap_or_default()
            .split(',')
            .filter_map(|s| {
                let (frame, path) = s.split_once(':')?;
                Some((frame.parse().ok()?, path.to_string()))
            })
            .collect()
    })
}

/// Whether a screenshot of this frame is asked for.
pub fn screenshot_due(frame: u32) -> bool {
    lock(&STATE).shot.is_some() || screenshots().iter().any(|s| s.0 == frame)
}

fn screenshot(frame: u32, path: &str) {
    let ok = host::screenshot(path);
    if ok {
        eprintln!("screenshot of frame {frame}: {path}");
    } else {
        eprintln!("screenshot of frame {frame} failed: {path}");
    }
}

/// Frame `frame` has been presented (the desktop in user32 calls it too).
#[no_mangle]
pub extern "C" fn rc_present_hook(frame: u32) {
    presented(frame);
}

pub fn presented(frame: u32) {
    let shot = {
        let mut s = lock(&STATE);
        s.current = frame;
        s.shot.take()
    };
    if let Some(path) = shot {
        screenshot(frame, &path);
    }
    let events = {
        let mut s = lock(&STATE);
        let mut shot = None;
        let events = s
            .script
            .get_or_insert_with(Script::open)
            .as_mut()
            .map(|script| script.due(frame, &mut shot))
            .unwrap_or_default();
        if shot.is_some() {
            s.shot = shot;
        }
        events
    };
    for e in &events {
        // SAFETY: an event of the platform's layout.
        crate::user32::input::inject(*e);
    }
    for (_, path) in screenshots().iter().filter(|s| s.0 == frame) {
        screenshot(frame, path);
    }
    let end = std::env::var("RC_FRAMES").ok().and_then(|v| v.parse().ok());
    if end.is_some_and(|end: u32| frame >= end) {
        eprintln!("reached frame {frame}");
        rc_exit(0);
    }
}

/// `RC_RECORD`: the user's input as script lines, keyed to the frame it arrived after.
///
/// # Safety
/// `e` is an event of the platform.
#[no_mangle]
pub unsafe extern "C" fn rc_record_event(e: *const host::Event) {
    let e = *e;
    let mut s = lock(&STATE);
    let f = s.current + 1;
    let record = s.record.get_or_insert_with(|| {
        let path = std::env::var_os("RC_RECORD").filter(|p| !p.is_empty())?;
        std::fs::File::create(&path)
            .map_err(|_| eprintln!("RC_RECORD: cannot write {}", path.to_string_lossy()))
            .ok()
    });
    let Some(out) = record else {
        return;
    };
    let line = match e.kind {
        host::EV_MOUSE_MOVE => format!("{f} move {} {}", e.x, e.y),
        host::EV_MOUSE_BUTTON => {
            let what = if e.down != 0 { "down" } else { "up" };
            format!("{f} move {} {}\n{f} {what} {}", e.x, e.y, e.button)
        }
        host::EV_WHEEL => format!(
            "{f} move {} {}\n{f} wheel {}",
            e.x,
            e.y,
            e.delta / WHEEL_DELTA
        ),
        host::EV_KEY if e.repeat == 0 => {
            let what = if e.down != 0 { "key" } else { "keyup" };
            format!("{f} {what} {}", e.vk)
        }
        host::EV_FOCUS => format!("{f} focus {}", i32::from(e.down != 0)),
        _ => return,
    };
    let _ = writeln!(out, "{line}");
}
