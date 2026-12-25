// SPDX-License-Identifier: MIT
//! The platform (C, `platform/include/rc/`) and the parts of the HLE layer still in C.

use rc_runtime::cpu::Cpu;
use std::ffi::{c_char, c_void};

/// `rc_event` of `rc/platform.h`.
#[repr(C)]
#[derive(Clone, Copy)]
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

    // kernel32
    pub fn rc_k32_guest_rel(input: *const c_char, rel: *mut c_char, cap: usize) -> bool;
    pub fn rc_k32_find_existing(
        rel: *const c_char,
        host: *mut c_char,
        is_dir: *mut bool,
        size: *mut u64,
    ) -> bool;
    pub fn rc_k32_set_event(handle: u32) -> bool;
    pub fn rc_com_register(clsid: *const c_char, create: ComCreate);

    // user32
    pub fn rc_post_message(hwnd: u32, message: u32, wparam: u32, lparam: u32);
    pub fn rc_add_input_observer(f: unsafe extern "C" fn(*const Event));
    pub fn rc_add_pump_hook(f: unsafe extern "C" fn(*mut Cpu));
}

/// A COM class `CoCreateInstance` can make: the guest interface pointer for `iid`, or 0.
pub type ComCreate = unsafe extern "C" fn(*mut Cpu, u32) -> u32;

/// The host file behind a guest path (the user directory's copy, else the game's).
pub fn guest_file(path: &[u8]) -> Option<std::path::PathBuf> {
    const MAX: usize = 1024;
    let path = std::ffi::CString::new(path).ok()?;
    let (mut rel, mut host) = ([0u8; MAX], [0u8; MAX]);
    // SAFETY: buffers of the size given.
    unsafe {
        if !rc_k32_guest_rel(path.as_ptr(), rel.as_mut_ptr().cast(), MAX)
            || !rc_k32_find_existing(
                rel.as_ptr().cast(),
                host.as_mut_ptr().cast(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        {
            return None;
        }
    }
    let n = host.iter().position(|&b| b == 0)?;
    Some(rc_runtime::hostfs::path(&host[..n]))
}
