// SPDX-License-Identifier: MIT
//! The host side (crate rc-platform) as the modules use it: sound objects as handles that may
//! be null, and calls that fill integers.

use rc_platform::audio as platform;
use rc_runtime::clock;
use rc_runtime::cpu::Cpu;
use std::path::Path;

pub use rc_platform::audio::{Sound, Track};
pub use rc_platform::{
    area, area_set, cursor_image, cursor_system, cursor_visible, display_get, poll, show, title,
    window, Event, EV_FOCUS, EV_KEY, EV_MOUSE_BUTTON, EV_MOUSE_MOVE, EV_QUIT, EV_WHEEL,
};

/// A COM class `CoCreateInstance` can make: the guest interface pointer for `iid`, or 0.
pub type ComCreate = unsafe extern "C" fn(*mut Cpu, u32) -> u32;

fn handle<T>(v: Option<T>) -> *mut T {
    v.map_or(std::ptr::null_mut(), |v| Box::into_raw(Box::new(v)))
}

/// # Safety
/// `p` is null or from [`handle`], and not used again.
unsafe fn release<T>(p: *mut T) {
    if !p.is_null() {
        drop(Box::from_raw(p));
    }
}

pub fn audio_open(rate: i32, channels: i32) -> bool {
    rc_platform::audio::open(rate, channels)
}

pub fn sound_load(data: &[u8]) -> *mut Sound {
    handle(Sound::load(data))
}

/// A stream of samples. On the virtual clock it is counted as played as virtual time passes and
/// never reaches the device: a scripted run then takes the same course on any machine.
pub struct Pcm {
    out: platform::Pcm,
    byte_rate: u64,
    queued: u32,
    since: u64,
    paused: bool,
}

impl Pcm {
    fn play_out(&mut self) {
        let now = clock::peek_ms();
        if !self.paused && now > self.since {
            let played = (now - self.since) * self.byte_rate / 1000;
            self.queued = self
                .queued
                .saturating_sub(played.min(u32::MAX.into()) as u32);
        }
        self.since = now;
    }
}

/// # Safety
/// Each of these takes null or a handle of ours that has not been freed.
pub unsafe fn sound_free(s: *mut Sound) {
    release(s);
}
pub unsafe fn sound_ms(s: *const Sound) -> u32 {
    s.as_ref().map_or(0, Sound::ms)
}
pub fn track_new() -> *mut Track {
    handle(Track::new())
}
pub unsafe fn track_free(t: *mut Track) {
    release(t);
}
pub unsafe fn track_play(t: *mut Track, s: *mut Sound, loops: i32) -> bool {
    match (t.as_mut(), s.as_ref()) {
        (Some(t), Some(s)) => t.play(s, loops),
        _ => false,
    }
}
pub unsafe fn track_stop(t: *mut Track) {
    if let Some(t) = t.as_mut() {
        t.stop();
    }
}
pub unsafe fn track_pause(t: *mut Track, paused: bool) {
    if let Some(t) = t.as_mut() {
        t.pause(paused);
    }
}
pub unsafe fn track_playing(t: *mut Track) -> bool {
    t.as_ref().is_some_and(Track::playing)
}
pub unsafe fn track_gain(t: *mut Track, gain: f32) {
    if let Some(t) = t.as_mut() {
        t.gain(gain);
    }
}
pub unsafe fn track_speed(t: *mut Track, ratio: f32) {
    if let Some(t) = t.as_mut() {
        t.speed(ratio);
    }
}
pub fn pcm_open(rate: i32, channels: i32, bits: i32) -> *mut Pcm {
    let byte_rate = u64::try_from(rate * channels * (bits / 8)).unwrap_or(0);
    handle(platform::Pcm::open(rate, channels, bits).map(|out| Pcm {
        out,
        byte_rate,
        queued: 0,
        since: clock::peek_ms(),
        paused: false,
    }))
}
pub unsafe fn pcm_free(p: *mut Pcm) {
    release(p);
}
pub unsafe fn pcm_put(p: *mut Pcm, data: *const std::ffi::c_void, size: u32) {
    if let Some(p) = p.as_mut() {
        if !data.is_null() {
            if clock::is_virtual() {
                p.play_out();
                p.queued = p.queued.saturating_add(size);
            } else {
                p.out
                    .put(std::slice::from_raw_parts(data.cast(), size as usize));
            }
        }
    }
}
pub unsafe fn pcm_queued(p: *mut Pcm) -> u32 {
    p.as_mut().map_or(0, |p| {
        if clock::is_virtual() {
            p.play_out();
            p.queued
        } else {
            p.out.queued()
        }
    })
}
pub unsafe fn pcm_pause(p: *mut Pcm, paused: bool) {
    if let Some(p) = p.as_mut() {
        p.play_out();
        p.paused = paused;
        p.out.pause(paused);
    }
}
pub unsafe fn pcm_gain(p: *mut Pcm, gain: f32) {
    if let Some(p) = p.as_mut() {
        p.out.gain(gain);
    }
}
pub unsafe fn pcm_clear(p: *mut Pcm) {
    if let Some(p) = p.as_mut() {
        p.queued = 0;
        p.out.clear();
    }
}

/// # Safety
/// `pixels` has `(height - 1) * pitch + width` pixels.
pub unsafe fn present(pixels: *const u32, width: i32, height: i32, pitch: i32) {
    if pixels.is_null() || width <= 0 || height <= 0 || pitch < width {
        return;
    }
    let n = (height as usize - 1) * pitch as usize + width as usize;
    rc_platform::present(std::slice::from_raw_parts(pixels, n), width, height, pitch);
}

/// The resolution of the settings into `width` and `height`; false for the game's own.
pub fn game_size(width: &mut i32, height: &mut i32) -> bool {
    match rc_platform::game_size() {
        Some(size) => {
            (*width, *height) = size;
            true
        }
        None => false,
    }
}

pub fn screenshot(path: &str) -> bool {
    rc_platform::screenshot(Path::new(path))
}
