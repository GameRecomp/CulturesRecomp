// SPDX-License-Identifier: MIT
//! The platform (C, `platform/include/rc/`) and the parts of the HLE layer still in C.

use rc_runtime::cpu::Cpu;
use std::ffi::{c_char, c_void};

/// `rc_event` of `rc/platform.h`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Event {
    pub kind: i32,
    pub x: i32,
    pub y: i32,
    pub button: i32,
    pub down: i32,
    pub delta: i32,
    pub vk: i32,
    pub scancode: i32,
    pub extended: i32,
    pub repeat: i32,
    pub source: i32,
}

pub const EV_MOUSE_MOVE: i32 = 1;
pub const EV_MOUSE_BUTTON: i32 = 2;
pub const EV_WHEEL: i32 = 3;
pub const EV_KEY: i32 = 4;
pub const EV_FOCUS: i32 = 5;

#[repr(C)]
pub struct Sound {
    _private: [u8; 0],
}
#[repr(C)]
pub struct Track {
    _private: [u8; 0],
}
#[repr(C)]
pub struct Pcm {
    _private: [u8; 0],
}

extern "C" {
    pub fn rc_audio_open(rate: i32, channels: i32) -> bool;
    pub fn rc_sound_load(data: *const c_void, size: usize) -> *mut Sound;
    pub fn rc_sound_free(s: *mut Sound);
    pub fn rc_sound_ms(s: *const Sound) -> u32;
    pub fn rc_track_new() -> *mut Track;
    pub fn rc_track_free(t: *mut Track);
    pub fn rc_track_speed(t: *mut Track, ratio: f32);
    pub fn rc_track_play(t: *mut Track, s: *mut Sound, loops: i32) -> bool;
    pub fn rc_track_stop(t: *mut Track);
    pub fn rc_track_pause(t: *mut Track, paused: bool);
    pub fn rc_track_playing(t: *mut Track) -> bool;
    pub fn rc_track_gain(t: *mut Track, gain: f32);
    pub fn rc_pcm_open(rate: i32, channels: i32, bits: i32) -> *mut Pcm;
    pub fn rc_pcm_free(p: *mut Pcm);
    pub fn rc_pcm_put(p: *mut Pcm, data: *const c_void, size: u32);
    pub fn rc_pcm_queued(p: *mut Pcm) -> u32;
    pub fn rc_pcm_pause(p: *mut Pcm, paused: bool);
    pub fn rc_pcm_gain(p: *mut Pcm, gain: f32);
    pub fn rc_pcm_clear(p: *mut Pcm);

    pub fn rc_plat_present(pixels: *const u32, width: i32, height: i32, pitch: i32);
    pub fn rc_plat_display_get() -> Display;
    pub fn rc_plat_game_size(width: *mut i32, height: *mut i32) -> bool;
    pub fn rc_plat_area_set(width: i32, height: i32);
    pub fn rc_plat_screenshot(path: *const c_char) -> bool;

    // gdi32
    pub fn rc_gdi_surface_dc(
        pixels: u32,
        w: u32,
        h: u32,
        pitch: u32,
        bpp: u32,
        rmask: u32,
        gmask: u32,
        bmask: u32,
        palette: *const u32,
    ) -> u32;
    pub fn rc_gdi_release_surface_dc(hdc: u32);

    // user32
    pub fn rc_window_resize(hwnd: u32, width: i32, height: i32);
    pub fn rc_main_window() -> u32;
    pub fn rc_inject_event(e: *const Event);
    pub fn rc_input_mouse(x: *mut i32, y: *mut i32);
    pub fn rc_post_message(hwnd: u32, message: u32, wparam: u32, lparam: u32);
    pub fn rc_add_input_observer(f: unsafe extern "C" fn(*const Event));
    pub fn rc_pump_events();
    pub fn rc_add_pump_hook(f: unsafe extern "C" fn(*mut Cpu));
}

/// A COM class `CoCreateInstance` can make: the guest interface pointer for `iid`, or 0.
pub type ComCreate = unsafe extern "C" fn(*mut Cpu, u32) -> u32;

/// `rc_display` of `rc/platform.h`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Display {
    pub scale: i32,
    pub smooth: bool,
    pub fullscreen: bool,
    pub game_w: i32,
    pub game_h: i32,
    pub max_fps: i32,
    pub game_scale: i32,
    pub hardware_cursor: bool,
}
