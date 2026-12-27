// SPDX-License-Identifier: MIT
//! egui on SDL3: a modal screen drawn over the last frame (the settings menu, the start menu),
//! with SDL's renderer drawing egui's triangles.
//!
//! For scripted tests `RC_UI_SCRIPT` names a file of lines `N click X Y`, `N key escape|enter`
//! and `N shot PATH`, N counting the screen's frames.

use crate::words;
use std::collections::HashMap;
use std::ffi::CStr;
use std::sync::OnceLock;

use egui::{Color32, Pos2, RawInput, Rect, TextureId, Vec2};
use sdl3_sys::everything::*;

use crate::video::{error, frame_coordinates, render_last, video};

pub use egui;

/// The languages the system prefers, as two-letter codes, the most wanted first.
pub fn languages() -> Vec<String> {
    let mut n = 0;
    let mut out = Vec::new();
    // SAFETY: SDL's list of `n` locales, freed after reading.
    unsafe {
        let list = SDL_GetPreferredLocales(&mut n);
        if list.is_null() {
            return out;
        }
        for i in 0..n.max(0) as usize {
            let language = (*list.add(i)).as_ref().map(|l| l.language);
            if let Some(p) = language.filter(|p| !p.is_null()) {
                out.push(CStr::from_ptr(p).to_string_lossy().to_ascii_lowercase());
            }
        }
        SDL_free(list.cast());
    }
    out
}

/// The running game's language, once one runs.
static GAME_LANGUAGE: OnceLock<String> = OnceLock::new();

/// Speak the language of the game from now on ("de", "es", ...).
pub fn speak(code: &str) {
    let _ = GAME_LANGUAGE.set(code.to_string());
}

/// The language spoken: the running game's, else the one the system prefers.
fn language() -> &'static str {
    static SYSTEM: OnceLock<String> = OnceLock::new();
    GAME_LANGUAGE.get().unwrap_or_else(|| {
        SYSTEM.get_or_init(|| languages().into_iter().next().unwrap_or_default())
    })
}

pub fn german() -> bool {
    language() == "de"
}

/// The text in the language spoken; `english` also where there is no word for it.
pub fn tr(english: &'static str, deutsch: &'static str) -> &'static str {
    let column = match language() {
        "de" => return deutsch,
        "es" => 1,
        "fr" => 2,
        "it" => 3,
        "pl" => 4,
        _ => return english,
    };
    words::WORDS
        .iter()
        .find(|row| row[0] == english)
        .map_or(english, |row| row[column])
}

struct Screen {
    ctx: egui::Context,
    textures: HashMap<TextureId, (*mut SDL_Texture, [usize; 2])>,
    /// Points to window pixels.
    scale: f32,
    events: Vec<egui::Event>,
    dropped: Vec<egui::DroppedFile>,
    pointer: Pos2,
}

struct Script {
    lines: Vec<(u64, String)>,
}

impl Script {
    fn open() -> Script {
        let text = std::env::var_os("RC_UI_SCRIPT")
            .and_then(|p| std::fs::read_to_string(p).ok())
            .unwrap_or_default();
        let lines = text
            .lines()
            .filter_map(|l| {
                let (n, rest) = l.trim().split_once(' ')?;
                Some((n.parse().ok()?, rest.to_string()))
            })
            .collect();
        Script { lines }
    }
}

fn key_of(k: SDL_Keycode) -> Option<egui::Key> {
    use egui::Key;
    Some(match k {
        SDLK_ESCAPE | SDLK_AC_BACK => Key::Escape,
        SDLK_RETURN | SDLK_KP_ENTER => Key::Enter,
        SDLK_TAB => Key::Tab,
        SDLK_BACKSPACE => Key::Backspace,
        SDLK_DELETE => Key::Delete,
        SDLK_UP => Key::ArrowUp,
        SDLK_DOWN => Key::ArrowDown,
        SDLK_LEFT => Key::ArrowLeft,
        SDLK_RIGHT => Key::ArrowRight,
        SDLK_SPACE => Key::Space,
        _ => return None,
    })
}

impl Screen {
    fn button(&mut self, pressed: bool, button: egui::PointerButton) {
        self.events.push(egui::Event::PointerButton {
            pos: self.pointer,
            button,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }

    fn key(&mut self, key: egui::Key, pressed: bool) {
        self.events.push(egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        });
    }

    fn moved(&mut self, x: f32, y: f32) {
        // The mouse is in window points; egui draws in window pixels / scale.
        // SAFETY: our window.
        let density = unsafe { SDL_GetWindowPixelDensity(video().window) }.max(1.0);
        self.pointer = Pos2::new(x * density / self.scale, y * density / self.scale);
        self.events.push(egui::Event::PointerMoved(self.pointer));
    }

    /// Returns true when the window is to be closed.
    fn event(&mut self, ev: &SDL_Event) -> bool {
        // SAFETY: each arm reads the union's member its event type names.
        unsafe {
            match SDL_EventType(ev.r#type) {
                SDL_EVENT_QUIT => return true,
                SDL_EVENT_MOUSE_MOTION => self.moved(ev.motion.x, ev.motion.y),
                SDL_EVENT_MOUSE_BUTTON_DOWN | SDL_EVENT_MOUSE_BUTTON_UP => {
                    self.moved(ev.button.x, ev.button.y);
                    let which = match i32::from(ev.button.button) {
                        SDL_BUTTON_RIGHT => egui::PointerButton::Secondary,
                        _ => egui::PointerButton::Primary,
                    };
                    self.button(ev.button.down, which);
                }
                SDL_EVENT_MOUSE_WHEEL => self.events.push(egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Line,
                    delta: Vec2::new(ev.wheel.x, ev.wheel.y),
                    modifiers: egui::Modifiers::NONE,
                }),
                SDL_EVENT_KEY_DOWN | SDL_EVENT_KEY_UP => {
                    if let Some(k) = key_of(ev.key.key) {
                        self.key(k, ev.key.down);
                    }
                }
                SDL_EVENT_TEXT_INPUT => {
                    let t = ev.text.text;
                    if !t.is_null() {
                        let text = CStr::from_ptr(t).to_string_lossy().into_owned();
                        self.events.push(egui::Event::Text(text));
                    }
                }
                SDL_EVENT_DROP_FILE => {
                    let path = ev.drop.data;
                    if !path.is_null() {
                        let path = CStr::from_ptr(path).to_string_lossy().into_owned();
                        self.dropped.push(egui::DroppedFile {
                            path: Some(path.into()),
                            ..Default::default()
                        });
                    }
                }
                SDL_EVENT_GAMEPAD_BUTTON_DOWN | SDL_EVENT_GAMEPAD_BUTTON_UP => {
                    let down = ev.gbutton.down;
                    let key = match SDL_GamepadButton(i32::from(ev.gbutton.button)) {
                        SDL_GAMEPAD_BUTTON_DPAD_UP => Some(egui::Key::ArrowUp),
                        SDL_GAMEPAD_BUTTON_DPAD_DOWN => Some(egui::Key::ArrowDown),
                        SDL_GAMEPAD_BUTTON_DPAD_LEFT => Some(egui::Key::ArrowLeft),
                        SDL_GAMEPAD_BUTTON_DPAD_RIGHT => Some(egui::Key::ArrowRight),
                        SDL_GAMEPAD_BUTTON_SOUTH => Some(egui::Key::Space),
                        SDL_GAMEPAD_BUTTON_EAST => Some(egui::Key::Escape),
                        _ => None,
                    };
                    if let Some(k) = key {
                        self.key(k, down);
                    }
                }
                _ => {}
            }
        }
        false
    }

    fn upload(&mut self, delta: &egui::TexturesDelta) {
        let renderer = video().renderer;
        for (id, change) in &delta.set {
            let egui::ImageData::Color(image) = &change.image;
            let [w, h] = image.size;
            let pixels: Vec<u8> = image.pixels.iter().flat_map(|c| c.to_array()).collect();
            // SAFETY: our renderer and textures; the pixels are w * h of four bytes.
            unsafe {
                if change.pos.is_none() {
                    let t = SDL_CreateTexture(
                        renderer,
                        SDL_PIXELFORMAT_ABGR8888,
                        SDL_TEXTUREACCESS_STATIC,
                        w as i32,
                        h as i32,
                    );
                    SDL_SetTextureBlendMode(t, SDL_BLENDMODE_BLEND_PREMULTIPLIED);
                    if let Some((old, _)) = self.textures.insert(*id, (t, [w, h])) {
                        SDL_DestroyTexture(old);
                    }
                }
                if let Some(&(t, _)) = self.textures.get(id) {
                    let [x, y] = change.pos.unwrap_or([0, 0]);
                    let r = SDL_Rect {
                        x: x as i32,
                        y: y as i32,
                        w: w as i32,
                        h: h as i32,
                    };
                    SDL_UpdateTexture(t, &r, pixels.as_ptr().cast(), w as i32 * 4);
                }
            }
        }
    }

    fn draw(&self, meshes: &[egui::ClippedPrimitive]) {
        let renderer = video().renderer;
        let s = self.scale;
        for m in meshes {
            let egui::epaint::Primitive::Mesh(mesh) = &m.primitive else {
                continue;
            };
            let Some(&(texture, _)) = self.textures.get(&mesh.texture_id) else {
                continue;
            };
            let vertices: Vec<SDL_Vertex> = mesh
                .vertices
                .iter()
                .map(|v| {
                    let c = |x: u8| f32::from(x) / 255.0;
                    SDL_Vertex {
                        position: SDL_FPoint {
                            x: v.pos.x * s,
                            y: v.pos.y * s,
                        },
                        color: SDL_FColor {
                            r: c(v.color.r()),
                            g: c(v.color.g()),
                            b: c(v.color.b()),
                            a: c(v.color.a()),
                        },
                        tex_coord: SDL_FPoint {
                            x: v.uv.x,
                            y: v.uv.y,
                        },
                    }
                })
                .collect();
            let r = m.clip_rect;
            let clip = SDL_Rect {
                x: (r.min.x * s) as i32,
                y: (r.min.y * s) as i32,
                w: (r.width() * s).ceil() as i32,
                h: (r.height() * s).ceil() as i32,
            };
            // SAFETY: indices of this mesh, which are within its vertices.
            unsafe {
                SDL_SetRenderClipRect(renderer, &clip);
                SDL_RenderGeometry(
                    renderer,
                    texture,
                    vertices.as_ptr(),
                    vertices.len() as i32,
                    mesh.indices.as_ptr().cast(),
                    mesh.indices.len() as i32,
                );
            }
        }
        // SAFETY: our renderer.
        unsafe { SDL_SetRenderClipRect(renderer, std::ptr::null()) };
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        for (t, _) in self.textures.values() {
            // SAFETY: a texture of ours.
            unsafe { SDL_DestroyTexture(*t) };
        }
    }
}

/// How a screen ended.
#[derive(PartialEq)]
pub enum End {
    /// `frame` asked for it.
    Done,
    /// The window was closed.
    Quit,
}

/// Show a screen until `frame` returns true (or the window is closed). `dim` darkens the frame
/// behind it.
pub fn run(dim: bool, mut frame: impl FnMut(&egui::Context) -> bool) -> End {
    let v = video();
    if v.window.is_null() || v.renderer.is_null() {
        return End::Done;
    }
    let window = v.window;
    let renderer = v.renderer;
    let ctx = egui::Context::default();
    ctx.all_styles_mut(|s| {
        s.spacing.button_padding = Vec2::new(14.0, 8.0);
        s.spacing.item_spacing = Vec2::new(10.0, 8.0);
        for font in s.text_styles.values_mut() {
            font.size *= 1.25;
        }
    });
    let mut screen = Screen {
        ctx,
        textures: HashMap::new(),
        scale: 1.0,
        events: Vec::new(),
        dropped: Vec::new(),
        pointer: Pos2::ZERO,
    };
    let mut script = Script::open();
    let mut count = 0u64;
    frame_coordinates(false);
    // SAFETY: our window; the cursor is shown while the screen is.
    let had_cursor = unsafe {
        let had = SDL_CursorVisible();
        SDL_ShowCursor();
        // (iOS would show its keyboard over the menu, which has nothing to type into.)
        if !cfg!(target_os = "ios") {
            SDL_StartTextInput(window);
        }
        had
    };
    let end = loop {
        count += 1;
        let mut ev = SDL_Event::default();
        let mut quit = false;
        // SAFETY: an event to fill.
        while unsafe { SDL_PollEvent(&mut ev) } {
            #[cfg(target_os = "ios")]
            crate::host::background::wait();
            quit |= screen.event(&ev);
        }
        if quit {
            break End::Quit;
        }
        let (mut w, mut h) = (0, 0);
        // SAFETY: our renderer.
        unsafe { SDL_GetRenderOutputSize(renderer, &mut w, &mut h) };
        screen.scale = (h as f32 / 640.0).min(w as f32 / 800.0).max(0.75);
        let mut shot = None;
        for (_, line) in script.lines.extract_if(.., |l| l.0 == count) {
            let mut words = line.split_whitespace();
            match words.next() {
                Some("click") => {
                    let mut n = || {
                        words
                            .next()
                            .and_then(|w| w.parse::<f32>().ok())
                            .unwrap_or(0.0)
                    };
                    screen.pointer = Pos2::new(n() / screen.scale, n() / screen.scale);
                    screen
                        .events
                        .push(egui::Event::PointerMoved(screen.pointer));
                    screen.button(true, egui::PointerButton::Primary);
                    screen.button(false, egui::PointerButton::Primary);
                }
                Some("key") => {
                    let k = match words.next() {
                        Some("enter") => egui::Key::Enter,
                        _ => egui::Key::Escape,
                    };
                    screen.key(k, true);
                    screen.key(k, false);
                }
                Some("shot") => shot = words.next().map(str::to_string),
                _ => eprintln!("RC_UI_SCRIPT: cannot read \"{line}\""),
            }
        }
        let size = Vec2::new(w as f32, h as f32) / screen.scale;
        let mut input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
            events: std::mem::take(&mut screen.events),
            focused: true,
            dropped_files: std::mem::take(&mut screen.dropped),
            ..RawInput::default()
        };
        // SAFETY: no requirements.
        input.time = Some(unsafe { SDL_GetTicks() } as f64 / 1000.0);
        input
            .viewports
            .entry(egui::ViewportId::ROOT)
            .or_default()
            .native_pixels_per_point = Some(screen.scale);
        screen.ctx.set_pixels_per_point(screen.scale);
        let mut done = false;
        let ctx = screen.ctx.clone();
        let output = ctx.run(input, |ctx| {
            if dim {
                let area = ctx.content_rect();
                let painter = ctx.layer_painter(egui::LayerId::background());
                painter.rect_filled(area, 0.0, Color32::from_black_alpha(160));
            }
            done = frame(ctx);
        });
        screen.upload(&output.textures_delta);
        let meshes = screen
            .ctx
            .tessellate(output.shapes, output.pixels_per_point);
        // SAFETY: our renderer.
        unsafe {
            SDL_SetRenderDrawColor(renderer, 18, 24, 32, 255);
            SDL_RenderClear(renderer);
        }
        if dim {
            frame_coordinates(true);
            render_last();
            frame_coordinates(false);
        }
        screen.draw(&meshes);
        if let Some(path) = shot {
            screenshot(&path);
        }
        // SAFETY: our renderer.
        unsafe {
            if !SDL_RenderPresent(renderer) {
                eprintln!("{}", error());
            }
        }
        wait();
        if done {
            break End::Done;
        }
    };
    // SAFETY: our window.
    unsafe {
        SDL_StopTextInput(window);
        if !had_cursor {
            SDL_HideCursor();
        }
    }
    frame_coordinates(true);
    end
}

/// Between two frames of a screen; in a browser the page gets its turn.
fn wait() {
    #[cfg(target_os = "emscripten")]
    {
        extern "C" {
            fn rc_web_sleep(ms: u32);
        }
        // SAFETY: the player's function (runtime/web/library_rc.js).
        unsafe { rc_web_sleep(8) }
    }
    #[cfg(not(target_os = "emscripten"))]
    // SAFETY: no requirements.
    unsafe {
        SDL_Delay(8)
    };
}

/// What the renderer holds, to a BMP file.
fn screenshot(path: &str) {
    let Ok(path) = std::ffi::CString::new(path) else {
        return;
    };
    // SAFETY: the surface read back is freed here.
    unsafe {
        let s = SDL_RenderReadPixels(video().renderer, std::ptr::null());
        if !s.is_null() {
            SDL_SaveBMP(s, path.as_ptr());
            SDL_DestroySurface(s);
        }
    }
}
