// SPDX-License-Identifier: MIT
//! Miles Sound System: the "quick" API (samples from memory), streams (music and speech from
//! files) and streamed samples (`HSAMPLE`, what Bink plays its sound through), on the
//! platform's mixer.
//!
//! Handles are small guest blocks, since Miles' handles are pointers. A stream's data is read
//! whole when it opens: through the file callbacks the game installed
//! (`AIL_set_file_callbacks`: its files may be inside its archives), or else from the virtual
//! file system. Callbacks run from the message pump, where there is a guest CPU to call them.

use crate::api::*;
use crate::c;
use rc_runtime::{clock, imports, process};
use std::ffi::CString;
use std::sync::{Mutex, MutexGuard};

/// Cultures 2 loads about 1100 samples at start.
const VOICES: usize = 4096;
const SAMPLES: usize = 32;

const SMP_DONE: i32 = 2;
const SMP_PLAYING: i32 = 4;
const SMP_STOPPED: i32 = 8;

/// A quick sample or a stream.
struct Voice {
    /// The handle the game holds.
    guest: u32,
    sound: *mut c::Sound,
    track: *mut c::Track,
    started: bool,
    /// Streams: called when playback ends.
    callback: u32,
    ended_reported: bool,
    is_stream: bool,
}

/// An `HSAMPLE`: the caller fills two buffers in turn and the data goes into a PCM stream, or
/// gives a whole sound at once, which plays on a track.
struct Sample {
    guest: u32,
    pcm: *mut c::Pcm,
    /// Bit 0: 16 bits, bit 1: stereo.
    format: u32,
    rate: u32,
    volume: f32,
    status: i32,
    next_buffer: u32,
    last_len: u32,
    user: [u32; 8],
    /// End-of-buffer callback.
    eob: u32,
    /// Lengths of the buffers loaded and not played.
    pending: [u32; 2],
    npending: usize,
    /// The last length loaded into buffer 0 and 1, and which was loaded last.
    buf_len: [u32; 2],
    newest: Option<usize>,
    /// On the virtual clock: bytes not yet played, and when that was.
    vqueued: u32,
    vtime: u64,
    sound: *mut c::Sound,
    track: *mut c::Track,
    /// 0 forever.
    loops: i32,
    /// End-of-sample callback.
    eos: u32,
    /// On the virtual clock a whole sound ends by that clock: when it started (or resumed)
    /// and how much of it was left.
    vstart: u64,
    vleft: u64,
    pan: f32,
}

struct Miles {
    voices: Vec<Voice>,
    samples: Vec<Sample>,
    audio: bool,
    /// The driver handle.
    digital: u32,
    redist: u32,
    last_error: u32,
    file_open: u32,
    file_close: u32,
    file_read: u32,
}

// SAFETY: the platform's handles, used by one guest thread at a time.
unsafe impl Send for Miles {}

static MILES: Mutex<Miles> = Mutex::new(Miles {
    voices: Vec::new(),
    samples: Vec::new(),
    audio: false,
    digital: 0,
    redist: 0,
    last_error: 0,
    file_open: 0,
    file_close: 0,
    file_read: 0,
});

fn miles() -> MutexGuard<'static, Miles> {
    lock(&MILES)
}

fn load_sound(data: &[u8]) -> *mut c::Sound {
    // SAFETY: the platform copies the data.
    unsafe { c::rc_sound_load(data.as_ptr().cast(), data.len()) }
}

fn track_playing(t: *mut c::Track) -> bool {
    // SAFETY: a track of a live handle.
    !t.is_null() && unsafe { c::rc_track_playing(t) }
}

impl Miles {
    fn open_audio(&mut self, rate: u32, channels: u32) {
        if !self.audio {
            let rate = if rate != 0 { rate } else { 22050 };
            // SAFETY: no requirements.
            self.audio =
                unsafe { c::rc_audio_open(rate as i32, if channels == 1 { 1 } else { 2 }) };
            if self.audio && self.digital == 0 {
                self.digital = vm::heap_alloc(0, 64, true);
            }
        }
    }

    fn voice(&mut self, h: u32) -> Option<&mut Voice> {
        self.voices.iter_mut().find(|v| v.guest == h)
    }

    /// A handle on `sound`; 0 if there is no room.
    fn new_voice(&mut self, sound: *mut c::Sound, is_stream: bool) -> u32 {
        if self.voices.len() == VOICES {
            return 0;
        }
        let guest = vm::heap_alloc(0, 16, true);
        self.voices.push(Voice {
            guest,
            sound,
            // SAFETY: no requirements.
            track: unsafe { c::rc_track_new() },
            started: false,
            callback: 0,
            ended_reported: false,
            is_stream,
        });
        guest
    }

    fn free_voice(&mut self, h: u32) {
        let Some(i) = self.voices.iter().position(|v| v.guest == h) else {
            return;
        };
        let v = self.voices.remove(i);
        // A copy (AIL_quick_copy) shares the sound.
        let shared = self.voices.iter().any(|o| o.sound == v.sound);
        // SAFETY: the voice's handles, freed once.
        unsafe {
            c::rc_track_free(v.track);
            if !shared {
                c::rc_sound_free(v.sound);
            }
        }
        vm::heap_free(v.guest);
    }

    fn sample(&mut self, h: u32) -> Option<&mut Sample> {
        self.samples.iter_mut().find(|s| s.guest == h)
    }
}

impl Sample {
    fn new(guest: u32) -> Self {
        Sample {
            guest,
            pcm: std::ptr::null_mut(),
            format: 1,
            rate: 22050,
            volume: 1.0,
            status: SMP_DONE,
            next_buffer: 0,
            last_len: 0,
            user: [0; 8],
            eob: 0,
            pending: [0; 2],
            npending: 0,
            buf_len: [0; 2],
            newest: None,
            vqueued: 0,
            vtime: 0,
            sound: std::ptr::null_mut(),
            track: std::ptr::null_mut(),
            loops: 1,
            eos: 0,
            vstart: 0,
            vleft: 0,
            pan: 0.5,
        }
    }

    fn close_stream(&mut self) {
        if !self.pcm.is_null() {
            // SAFETY: the sample's stream, freed once.
            unsafe { c::rc_pcm_free(self.pcm) };
            self.pcm = std::ptr::null_mut();
        }
    }

    /// Leave whole-sound mode.
    fn drop_sound(&mut self) {
        // SAFETY: the sample's handles, the sound freed once.
        unsafe {
            if !self.track.is_null() {
                c::rc_track_stop(self.track);
            }
            if !self.sound.is_null() {
                c::rc_sound_free(self.sound);
                self.sound = std::ptr::null_mut();
            }
        }
    }

    fn need_track(&mut self) {
        if self.track.is_null() {
            // SAFETY: no requirements.
            self.track = unsafe { c::rc_track_new() };
        }
    }

    fn set_gain(&self) {
        // SAFETY: the sample's handles.
        unsafe {
            if !self.pcm.is_null() {
                c::rc_pcm_gain(self.pcm, self.volume);
            }
            if !self.track.is_null() {
                c::rc_track_gain(self.track, self.volume);
            }
        }
    }

    /// The PCM stream for the current format, made when first needed.
    fn stream(&mut self, audio: bool) -> *mut c::Pcm {
        if self.pcm.is_null() && audio {
            let channels = if self.format & 2 != 0 { 2 } else { 1 };
            let bits = if self.format & 1 != 0 { 16 } else { 8 };
            // SAFETY: no requirements; the handle is the sample's.
            unsafe {
                self.pcm = c::rc_pcm_open(self.rate as i32, channels, bits);
                if !self.pcm.is_null() {
                    c::rc_pcm_gain(self.pcm, self.volume);
                    c::rc_pcm_pause(self.pcm, self.status != SMP_PLAYING);
                }
            }
        }
        self.pcm
    }

    fn pause_stream(&mut self, paused: bool, audio: bool) {
        let p = if paused { self.pcm } else { self.stream(audio) };
        if !p.is_null() {
            // SAFETY: the sample's stream.
            unsafe { c::rc_pcm_pause(p, paused) };
        }
    }

    fn byte_rate(&self) -> u32 {
        self.rate
            * if self.format & 1 != 0 { 2 } else { 1 }
            * if self.format & 2 != 0 { 2 } else { 1 }
    }

    /// Bytes loaded and not yet played. On the virtual clock the sound is counted as played as
    /// virtual time passes and never reaches the device, so that picture and sound keep to the
    /// same clock.
    fn queued(&mut self, audio: bool) -> u32 {
        if !clock::is_virtual() {
            return if audio && !self.pcm.is_null() {
                // SAFETY: the sample's stream.
                unsafe { c::rc_pcm_queued(self.pcm) }
            } else {
                0
            };
        }
        let now = clock::peek_ms();
        if self.status == SMP_PLAYING && now > self.vtime {
            let played = (now - self.vtime) * u64::from(self.byte_rate()) / 1000;
            self.vqueued = self
                .vqueued
                .saturating_sub(played.min(u32::MAX.into()) as u32);
        }
        self.vtime = now;
        self.vqueued
    }

    /// Whether a whole sound is still playing: by the device, or on the virtual clock by its
    /// length.
    fn sound_playing(&self) -> bool {
        if !clock::is_virtual() {
            return track_playing(self.track);
        }
        if self.status != SMP_PLAYING {
            return self.status == SMP_STOPPED;
        }
        self.loops == 0 || clock::peek_ms() - self.vstart < self.vleft
    }

    fn whole_sound_over(&self) -> bool {
        !self.sound.is_null() && self.status == SMP_PLAYING && !self.sound_playing()
    }
}

/// A whole sound has played out: done, and its end-of-sample callback, once. Whoever sees it
/// first says so (the pump, or the game asking for the status): Miles calls the callback as the
/// sound ends, so a game that sees it done has had the callback, and may count on that.
unsafe fn sound_ended(cpu: *mut Cpu, h: u32) {
    let eos = {
        let mut m = miles();
        let Some(s) = m.sample(h) else {
            return;
        };
        s.status = SMP_DONE;
        s.eos
    };
    if eos != 0 {
        imports::call_guest(cpu, eos, &[h]);
    }
}

/// Read a whole file through the game's callbacks.
unsafe fn read_with_callbacks(cpu: *mut Cpu, name: &[u8]) -> Option<Vec<u8>> {
    let (open, close, read) = {
        let m = miles();
        (m.file_open, m.file_close, m.file_read)
    };
    let hbuf = vm::heap_alloc(0, 4, true);
    let nbuf = process::alloc(name.len() as u32 + 1);
    put_str(nbuf, name.len() as u32 + 1, name);
    let ok = imports::call_guest(cpu, open, &[nbuf, hbuf]);
    let h = ld32(hbuf);
    vm::heap_free(hbuf);
    if ok == 0 {
        return None;
    }
    const CHUNK: u32 = 0x10000;
    let buf = vm::heap_alloc(0, CHUNK, false);
    let mut data = Vec::new();
    loop {
        let got = imports::call_guest(cpu, read, &[h, buf, CHUNK]);
        if got == 0 || got > CHUNK {
            break;
        }
        data.extend_from_slice(bytes(buf, got as usize));
        if got < CHUNK {
            break;
        }
    }
    vm::heap_free(buf);
    imports::call_guest(cpu, close, &[h]);
    Some(data)
}

/// The whole file `name` of the virtual file system.
fn read_vfs(name: &[u8]) -> Option<Vec<u8>> {
    extern "C" {
        fn rc_vfs_read_head(
            guest_path: *const std::ffi::c_char,
            h: u32,
            buf: *mut u8,
            n: u32,
        ) -> std::ffi::c_long;
    }
    let name = CString::new(name).ok()?;
    let mut probe = [0u8];
    // SAFETY: a path and a buffer of the size given.
    unsafe {
        if rc_vfs_read_head(name.as_ptr(), 0, probe.as_mut_ptr(), 1) != 1 {
            return None;
        }
        let mut data = vec![0u8; 64 << 20];
        let r = rc_vfs_read_head(name.as_ptr(), 0, data.as_mut_ptr(), data.len() as u32);
        data.truncate(usize::try_from(r).ok()?);
        Some(data)
    }
}

/// Streams that have ended get their callback, once, from the pump.
unsafe extern "C" fn stream_pump(cpu: *mut Cpu) {
    let ended: Vec<(u32, u32)> = miles()
        .voices
        .iter_mut()
        .filter(|v| {
            v.is_stream
                && v.started
                && v.callback != 0
                && !v.ended_reported
                && !track_playing(v.track)
        })
        .map(|v| {
            v.ended_reported = true;
            (v.callback, v.guest)
        })
        .collect();
    for (callback, guest) in ended {
        imports::call_guest(cpu, callback, &[guest]);
    }
}

/// Report buffers that have played out to their end-of-buffer callbacks.
unsafe extern "C" fn sample_pump(cpu: *mut Cpu) {
    // A callback may load, release or allocate samples: look them up by handle.
    let playing: Vec<u32> = miles()
        .samples
        .iter()
        .filter(|s| s.status == SMP_PLAYING)
        .map(|s| s.guest)
        .collect();
    for h in playing {
        let (over, mut queued) = {
            let mut m = miles();
            let audio = m.audio;
            let Some(s) = m.sample(h) else {
                continue;
            };
            if !s.sound.is_null() {
                (s.whole_sound_over(), None)
            } else {
                (false, Some(s.queued(audio)))
            }
        };
        if over {
            sound_ended(cpu, h);
        }
        while let Some(q) = queued {
            let eob = {
                let mut m = miles();
                let Some(s) = m.sample(h) else {
                    break;
                };
                if s.npending == 0 || q > if s.npending == 2 { s.pending[1] } else { 0 } {
                    queued = None;
                    continue;
                }
                s.pending[0] = s.pending[1];
                s.npending -= 1;
                s.eob
            };
            if eob != 0 {
                imports::call_guest(cpu, eob, &[h]);
            }
        }
    }
}

/// A WAV file of raw PCM, so that the mixer reads it as a whole sound.
fn wav(pcm: &[u8], rate: u32, channels: u32, bits: u32) -> Vec<u8> {
    let block = channels * bits / 8;
    let mut w = Vec::with_capacity(pcm.len() + 44);
    w.extend_from_slice(b"RIFF");
    w.extend_from_slice(&(36 + pcm.len() as u32).to_le_bytes());
    w.extend_from_slice(b"WAVEfmt ");
    w.extend_from_slice(&16u32.to_le_bytes());
    w.extend_from_slice(&1u16.to_le_bytes());
    w.extend_from_slice(&(channels as u16).to_le_bytes());
    w.extend_from_slice(&rate.to_le_bytes());
    w.extend_from_slice(&(rate * block).to_le_bytes());
    w.extend_from_slice(&(block as u16).to_le_bytes());
    w.extend_from_slice(&(bits as u16).to_le_bytes());
    w.extend_from_slice(b"data");
    w.extend_from_slice(&(pcm.len() as u32).to_le_bytes());
    w.extend_from_slice(pcm);
    w
}

stdcall! {
    fn set_redist_directory(c, directory) {
        let new = if directory != 0 { process::alloc_str(cstr(directory).unwrap_or_default()) } else { 0 };
        let old = std::mem::replace(&mut miles().redist, new);
        if old != 0 { old } else { process::alloc_str(b"") }
    }
    fn startup(c) { 1 }
    fn shutdown(c) { 0 }
    fn last_error(c) {
        let mut m = miles();
        if m.last_error == 0 {
            m.last_error = process::alloc_str(if m.audio { b"" } else { b"no sound device" });
        }
        m.last_error
    }
    fn set_file_callbacks(c, open, close, _seek, read) {
        let mut m = miles();
        (m.file_open, m.file_close, m.file_read) = (open, close, read);
        0
    }
    fn quick_startup(c, use_digital, _use_midi, rate, _bits, channels) {
        let mut m = miles();
        if use_digital != 0 {
            m.open_audio(rate, channels);
        }
        if trace(c"sound") {
            eprintln!("[sound] quick startup at {rate} Hz: {}", if m.audio { "ok" } else { "no device" });
        }
        m.audio.into()
    }
    fn quick_shutdown(c) {
        let mut m = miles();
        while let Some(h) = m.voices.last().map(|v| v.guest) {
            m.free_voice(h);
        }
        0
    }
    fn quick_handles(c, digital, midi, library) {
        let v = miles().digital;
        for (p, v) in [(digital, v), (midi, 0), (library, 0)] {
            if p != 0 {
                st32(p, v);
            }
        }
        0
    }

    // ---- quick samples ----

    fn quick_load_mem(c, data, size) {
        let mut m = miles();
        let sound = if m.audio && data != 0 && size != 0 {
            load_sound(bytes(data, size as usize))
        } else {
            std::ptr::null_mut()
        };
        let h = if sound.is_null() { 0 } else { m.new_voice(sound, false) };
        if trace(c"sound") {
            let what = match (h != 0, !sound.is_null()) {
                (true, _) => "ok",
                (false, true) => "no handle left",
                _ => "not read",
            };
            eprintln!("[sound] quick load ({size} bytes): {what}, {} loaded", m.voices.len());
        }
        if h == 0 && !sound.is_null() {
            c::rc_sound_free(sound);
        }
        h
    }
    // A second handle on the same sample, to play it twice at once.
    fn quick_copy(c, h) {
        let mut m = miles();
        match m.voice(h).map(|v| v.sound) {
            Some(sound) => m.new_voice(sound, false),
            None => 0,
        }
    }
    fn quick_unload(c, h) {
        miles().free_voice(h);
        0
    }
    fn quick_play(c, h, loops) {
        match miles().voice(h) {
            Some(v) => {
                v.started = true;
                c::rc_track_play(v.track, v.sound, loops as i32).into()
            }
            None => 0,
        }
    }
    fn quick_halt(c, h) {
        if let Some(v) = miles().voice(h) {
            c::rc_track_stop(v.track);
        }
        0
    }
    // QSTAT_LOADED 1, QSTAT_PLAYING 2, QSTAT_DONE 3
    fn quick_status(c, h) {
        match miles().voice(h) {
            None => 3,
            Some(v) if track_playing(v.track) => 2,
            Some(v) if v.started => 3,
            Some(_) => 1,
        }
    }
    fn quick_set_volume(c, h, volume, _extravol) {
        if let Some(v) = miles().voice(h) {
            c::rc_track_gain(v.track, volume as f32 / 127.0);
        }
        0
    }
    // The speed is a sample rate; Miles samples of the time are 22 kHz.
    fn quick_set_speed(c, h, speed) {
        if let Some(v) = miles().voice(h) {
            if speed != 0 {
                c::rc_track_speed(v.track, speed as f32 / 22050.0);
            }
        }
        0
    }

    // ---- streams ----

    fn open_stream(cpu, _driver, name, _memory) {
        let (audio, callbacks) = {
            let m = miles();
            (m.audio, m.file_open != 0 && m.file_read != 0)
        };
        if !audio || name == 0 {
            return 0;
        }
        let name = cstr(name).unwrap_or_default().to_vec();
        let data = if callbacks { read_with_callbacks(cpu, &name) } else { read_vfs(&name) };
        let sound = match data.filter(|d| !d.is_empty()) {
            Some(d) => load_sound(&d),
            None => std::ptr::null_mut(),
        };
        let h = if sound.is_null() { 0 } else { miles().new_voice(sound, true) };
        if trace(c"sound") {
            let what = if h != 0 { "open" } else { "cannot be read" };
            eprintln!("[sound] stream {}: {what}", String::from_utf8_lossy(&name));
        }
        if h == 0 && !sound.is_null() {
            c::rc_sound_free(sound);
        }
        h
    }
    fn close_stream(c, h) {
        miles().free_voice(h);
        0
    }
    fn start_stream(c, h) {
        if let Some(v) = miles().voice(h) {
            c::rc_track_play(v.track, v.sound, 1);
            v.started = true;
            v.ended_reported = false;
        }
        0
    }
    fn pause_stream(c, h, paused) {
        if let Some(v) = miles().voice(h) {
            c::rc_track_pause(v.track, paused != 0);
        }
        0
    }
    fn set_stream_volume(c, h, volume) {
        if let Some(v) = miles().voice(h) {
            c::rc_track_gain(v.track, volume as f32 / 127.0);
        }
        0
    }
    fn register_stream_callback(c, h, callback) {
        miles().voice(h).map_or(0, |v| std::mem::replace(&mut v.callback, callback))
    }
    fn service_stream(c, _h, _fill) { 0 }

    // ---- streamed samples ----

    fn allocate_sample_handle(c, _driver) {
        let mut m = miles();
        if m.samples.len() == SAMPLES {
            return 0;
        }
        let guest = vm::heap_alloc(0, 64, true);
        m.samples.push(Sample::new(guest));
        guest
    }
    fn release_sample_handle(c, h) {
        let mut m = miles();
        let Some(i) = m.samples.iter().position(|s| s.guest == h) else {
            return 0;
        };
        let mut s = m.samples.remove(i);
        s.close_stream();
        s.drop_sound();
        if !s.track.is_null() {
            c::rc_track_free(s.track);
        }
        vm::heap_free(s.guest);
        0
    }
    fn init_sample(c, h) {
        if let Some(s) = miles().sample(h) {
            s.close_stream();
            s.drop_sound();
            // The handle's track, user data and virtual-clock times stay.
            let (track, user, vtime, vstart, vleft) = (s.track, s.user, s.vtime, s.vstart, s.vleft);
            *s = Sample { track, user, vtime, vstart, vleft, ..Sample::new(s.guest) };
        }
        0
    }
    fn set_sample_type(c, h, format, _flags) {
        if let Some(s) = miles().sample(h).filter(|s| s.format != format) {
            s.format = format;
            s.close_stream();
        }
        0
    }
    fn set_sample_playback_rate(c, h, rate) {
        if let Some(s) = miles().sample(h).filter(|s| s.rate != rate && rate != 0) {
            s.rate = rate;
            s.close_stream();
        }
        0
    }
    fn set_sample_volume(c, h, volume) {
        if let Some(s) = miles().sample(h) {
            s.volume = volume as f32 / 127.0;
            s.set_gain();
        }
        0
    }
    fn set_sample_pan(c, _h, _pan) { 0 }
    fn start_sample(c, h) {
        let mut m = miles();
        let audio = m.audio;
        let Some(s) = m.sample(h) else {
            return 0;
        };
        if !s.sound.is_null() {
            s.status = SMP_PLAYING;
            s.vstart = clock::peek_ms();
            s.vleft = u64::from(c::rc_sound_ms(s.sound)) * s.loops.max(1) as u64;
            c::rc_track_gain(s.track, s.volume);
            if !clock::is_virtual() {
                c::rc_track_play(s.track, s.sound, s.loops);
            }
        } else {
            s.queued(audio);
            s.status = SMP_PLAYING;
            s.pause_stream(false, audio);
        }
        0
    }
    fn stop_sample(c, h) {
        let mut m = miles();
        let audio = m.audio;
        let Some(s) = m.sample(h) else {
            return 0;
        };
        if !s.sound.is_null() {
            if s.status == SMP_PLAYING && clock::is_virtual() {
                s.vleft = s.vleft.saturating_sub(clock::peek_ms() - s.vstart);
            }
            s.status = SMP_STOPPED;
            c::rc_track_pause(s.track, true);
        } else {
            s.queued(audio);
            s.status = SMP_STOPPED;
            s.pause_stream(true, audio);
        }
        0
    }
    fn resume_sample(c, h) {
        let mut m = miles();
        let audio = m.audio;
        let Some(s) = m.sample(h) else {
            return 0;
        };
        if !s.sound.is_null() {
            s.status = SMP_PLAYING;
            s.vstart = clock::peek_ms();
            c::rc_track_pause(s.track, false);
        } else {
            s.queued(audio);
            s.status = SMP_PLAYING;
            s.pause_stream(false, audio);
        }
        0
    }
    fn end_sample(c, h) {
        if let Some(s) = miles().sample(h) {
            if !s.sound.is_null() {
                c::rc_track_stop(s.track);
            }
            s.status = SMP_DONE;
            s.npending = 0;
            s.vqueued = 0;
            if !s.pcm.is_null() {
                c::rc_pcm_clear(s.pcm);
            }
        }
        0
    }
    fn sample_status(cpu, h) {
        let over = miles().sample(h).is_some_and(|s| s.whole_sound_over());
        if over {
            sound_ended(cpu, h);
        }
        let mut m = miles();
        let audio = m.audio;
        let Some(s) = m.sample(h) else {
            return 1; // SMP_FREE
        };
        if s.status == SMP_PLAYING && s.queued(audio) == 0 && s.last_len != 0 {
            return SMP_DONE as u32; // everything loaded has been played
        }
        s.status as u32
    }
    // A buffer may be loaded while less than two buffers' worth is queued.
    fn sample_buffer_ready(c, h) {
        let mut m = miles();
        let audio = m.audio;
        let Some(s) = m.sample(h) else {
            return u32::MAX;
        };
        let queued = s.queued(audio);
        if s.last_len != 0 && queued >= 2 * s.last_len {
            return u32::MAX;
        }
        s.next_buffer
    }
    fn load_sample_buffer(c, h, buffer, data, len) {
        let mut m = miles();
        let audio = m.audio;
        let Some(s) = m.sample(h) else {
            return 0;
        };
        let buffer = (buffer & 1) as usize;
        if len != 0 {
            if clock::is_virtual() {
                s.queued(audio);
                s.vqueued += len;
            } else {
                let p = s.stream(audio);
                if !p.is_null() {
                    c::rc_pcm_put(p, bytes(data, len as usize).as_ptr().cast(), len);
                }
            }
            s.last_len = len;
            if s.npending == 2 {
                s.pending[0] += s.pending[1];
                s.npending = 1;
            }
            s.pending[s.npending] = len;
            s.npending += 1;
            // Loading into a sample that has finished starts it; a stopped (paused) one stays
            // stopped.
            if s.status == SMP_DONE {
                s.queued(audio);
                s.status = SMP_PLAYING;
                s.pause_stream(false, audio);
            }
        }
        s.buf_len[buffer] = len;
        s.newest = Some(buffer);
        s.next_buffer = buffer as u32 ^ 1;
        0
    }
    // About 1/8 s of sound, rounded to 1 KiB.
    fn minimum_sample_buffer_size(c, _driver, rate, format) {
        let size = rate / 8 * if format & 1 != 0 { 2 } else { 1 } * if format & 2 != 0 { 2 } else { 1 };
        (size + 1023) & !1023
    }
    // How far each buffer has played: the stream holds the newest buffer's data at its end and
    // the other's before it.
    fn sample_buffer_info(c, h, pos0, len0, pos1, len1) {
        let mut m = miles();
        let audio = m.audio;
        let mut info = [(0, 0); 2];
        if let Some(s) = m.sample(h) {
            let queued = s.queued(audio);
            for (k, i) in info.iter_mut().enumerate() {
                let len = s.buf_len[k];
                let newer = match s.newest {
                    Some(n) if n != k => s.buf_len[n],
                    Some(_) => 0,
                    None => 0,
                };
                let left = queued.saturating_sub(newer).min(len);
                *i = (len - left, len);
            }
        }
        for (p, v) in [(pos0, info[0].0), (len0, info[0].1), (pos1, info[1].0), (len1, info[1].1)] {
            if p != 0 {
                st32(p, v);
            }
        }
        0
    }
    fn sample_playback_rate(c, h) { miles().sample(h).map_or(0, |s| s.rate) }
    fn sample_volume(c, h) { miles().sample(h).map_or(0, |s| (s.volume * 127.0) as u32) }
    fn mem_alloc_lock(c, size) { vm::heap_alloc(0, size.max(1), false) }
    fn mem_free_lock(c, p) {
        if p != 0 {
            vm::heap_free(p);
        }
        0
    }
    fn set_sample_user_data(c, h, index, value) {
        if let Some(u) = miles().sample(h).and_then(|s| s.user.get_mut(index as usize)) {
            *u = value;
        }
        0
    }
    fn sample_user_data(c, h, index) {
        miles().sample(h).and_then(|s| s.user.get(index as usize).copied()).unwrap_or(0)
    }
    // A whole sound for the sample, from a file's image in memory (WAV, MP3).
    fn set_named_sample_file(c, h, suffix, image, size, _block) {
        let mut m = miles();
        let audio = m.audio;
        let Some(s) = m.sample(h).filter(|_| image != 0 && size != 0) else {
            return 0;
        };
        s.drop_sound();
        if audio {
            s.sound = load_sound(bytes(image, size as usize));
        }
        s.need_track();
        if trace(c"sound") {
            let what = if s.sound.is_null() { "not read" } else { "ok" };
            eprintln!("[sound] sample file ({}, {size} bytes): {what}", text(suffix));
        }
        s.status = SMP_DONE;
        u32::from(!s.sound.is_null() || !audio)
    }
    // Raw PCM in the sample's format (AIL_set_sample_type, its rate).
    fn set_sample_address(c, h, start, len) {
        let mut m = miles();
        let audio = m.audio;
        let Some(s) = m.sample(h) else {
            return 0;
        };
        s.drop_sound();
        s.need_track();
        if audio && start != 0 && len != 0 {
            let channels = if s.format & 2 != 0 { 2 } else { 1 };
            let bits = if s.format & 1 != 0 { 16 } else { 8 };
            s.sound = load_sound(&wav(bytes(start, len as usize), s.rate, channels, bits));
        }
        s.status = SMP_DONE;
        0
    }
    fn set_sample_loop_count(c, h, loops) {
        if let Some(s) = miles().sample(h) {
            s.loops = loops as i32;
        }
        0
    }
    fn register_eos_callback(c, h, callback) {
        miles().sample(h).map_or(0, |s| std::mem::replace(&mut s.eos, callback))
    }
    // Volume 0.0 to 1.0, pan 0.0 (left) to 1.0 (right); pan is kept only.
    fn set_sample_volume_pan(c, h, volume, pan) {
        if let Some(s) = miles().sample(h) {
            s.volume = f32::from_bits(volume).max(0.0);
            s.pan = f32::from_bits(pan);
            s.set_gain();
        }
        0
    }
    fn sample_volume_pan(c, h, volume, pan) {
        let (v, p) = miles().sample(h).map_or((1.0, 0.5), |s| (s.volume, s.pan));
        if volume != 0 {
            st32(volume, v.to_bits());
        }
        if pan != 0 {
            st32(pan, p.to_bits());
        }
        0
    }
    // The newer way to open the output.
    fn open_digital_driver(c, rate, _bits, channels, _flags) {
        let mut m = miles();
        m.open_audio(rate, channels);
        if trace(c"sound") {
            eprintln!("[sound] digital driver at {rate} Hz: {}", if m.audio { "ok" } else { "no device" });
        }
        if m.audio { m.digital } else { 0 }
    }
    // Giving the device up while in the background, and taking it back.
    fn digital_handle_release(c, _driver) { 1 }
    fn digital_handle_reacquire(c, _driver) { 1 }
    fn register_eob_callback(c, h, callback) {
        miles().sample(h).map_or(0, |s| std::mem::replace(&mut s.eob, callback))
    }
    // Preferences Bink reads: everything at its default (0).
    fn get_preference(c, _number) { 0 }
    // The output's latency in milliseconds.
    fn digital_latency(c, _driver) { if miles().audio { 50 } else { 0 } }
    fn serve(c) { 0 }
}

#[no_mangle]
pub extern "C" fn rc_hle_mss32() {
    register(
        "mss32.dll",
        &[
            ("_AIL_set_redist_directory@4", set_redist_directory),
            ("_AIL_startup@0", startup),
            ("_AIL_shutdown@0", shutdown),
            ("_AIL_last_error@0", last_error),
            ("_AIL_quick_startup@20", quick_startup),
            ("_AIL_quick_shutdown@0", quick_shutdown),
            ("_AIL_quick_handles@12", quick_handles),
            ("_AIL_quick_load_mem@8", quick_load_mem),
            ("_AIL_quick_unload@4", quick_unload),
            ("_AIL_quick_copy@4", quick_copy),
            ("_AIL_quick_play@8", quick_play),
            ("_AIL_quick_halt@4", quick_halt),
            ("_AIL_quick_status@4", quick_status),
            ("_AIL_quick_set_volume@12", quick_set_volume),
            ("_AIL_quick_set_speed@8", quick_set_speed),
            ("_AIL_set_file_callbacks@16", set_file_callbacks),
            ("_AIL_open_stream@12", open_stream),
            ("_AIL_close_stream@4", close_stream),
            ("_AIL_start_stream@4", start_stream),
            ("_AIL_pause_stream@8", pause_stream),
            ("_AIL_set_stream_volume@8", set_stream_volume),
            ("_AIL_register_stream_callback@8", register_stream_callback),
            ("_AIL_service_stream@8", service_stream),
            ("_AIL_auto_service_stream@8", service_stream),
            ("_AIL_allocate_sample_handle@4", allocate_sample_handle),
            ("_AIL_release_sample_handle@4", release_sample_handle),
            ("_AIL_init_sample@4", init_sample),
            ("_AIL_set_sample_type@12", set_sample_type),
            ("_AIL_set_sample_playback_rate@8", set_sample_playback_rate),
            ("_AIL_set_sample_volume@8", set_sample_volume),
            ("_AIL_set_sample_pan@8", set_sample_pan),
            ("_AIL_start_sample@4", start_sample),
            ("_AIL_stop_sample@4", stop_sample),
            ("_AIL_resume_sample@4", resume_sample),
            ("_AIL_end_sample@4", end_sample),
            ("_AIL_sample_status@4", sample_status),
            ("_AIL_sample_buffer_ready@4", sample_buffer_ready),
            ("_AIL_load_sample_buffer@16", load_sample_buffer),
            (
                "_AIL_minimum_sample_buffer_size@12",
                minimum_sample_buffer_size,
            ),
            ("_AIL_sample_buffer_info@20", sample_buffer_info),
            ("_AIL_sample_playback_rate@4", sample_playback_rate),
            ("_AIL_sample_volume@4", sample_volume),
            ("_AIL_mem_alloc_lock@4", mem_alloc_lock),
            ("_AIL_mem_free_lock@4", mem_free_lock),
            ("_AIL_set_sample_user_data@12", set_sample_user_data),
            ("_AIL_sample_user_data@8", sample_user_data),
            ("_AIL_register_EOB_callback@8", register_eob_callback),
            ("_AIL_set_named_sample_file@20", set_named_sample_file),
            ("_AIL_set_sample_address@12", set_sample_address),
            ("_AIL_set_sample_loop_count@8", set_sample_loop_count),
            ("_AIL_register_EOS_callback@8", register_eos_callback),
            ("_AIL_set_sample_volume_pan@12", set_sample_volume_pan),
            ("_AIL_sample_volume_pan@12", sample_volume_pan),
            ("_AIL_open_digital_driver@16", open_digital_driver),
            ("_AIL_digital_handle_release@4", digital_handle_release),
            ("_AIL_digital_handle_reacquire@4", digital_handle_reacquire),
            ("_AIL_get_preference@4", get_preference),
            ("_AIL_digital_latency@4", digital_latency),
            ("_AIL_serve@0", serve),
        ],
    );
    // SAFETY: hooks with the signature asked for.
    unsafe {
        c::rc_add_pump_hook(stream_pump);
        c::rc_add_pump_hook(sample_pump);
    }
}
