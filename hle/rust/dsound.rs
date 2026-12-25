// SPDX-License-Identifier: MIT
//! DirectSound and DirectSound 8 on the platform's PCM streams.
//!
//! A secondary buffer is guest memory the program locks and fills, with a format, volume, pan
//! and frequency. While it plays, its bytes are fed into a platform stream from the play
//! position on: at every message pump and whenever the program asks where playback is, keeping
//! about 80 ms queued. The play cursor is the feed position less what is still queued, so a
//! program that streams into a looping buffer (writing behind the play cursor) is heard as it
//! wrote it. The primary buffer only takes a format; 3D buffers are plain buffers.
//!
//! COM objects: a guest block with the vtable and the host object's index.

use crate::api::*;
use crate::host;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard, OnceLock};

const COM: &str = "DSOUND_COM";
const DS_OK: u32 = 0;
const DSERR_INVALIDPARAM: u32 = 0x8007_0057;
const DSERR_NODRIVER: u32 = 0x8878_0078;

const CAPS_PRIMARYBUFFER: u32 = 1;
const PLAY_LOOPING: u32 = 1;
const STATUS_PLAYING: u32 = 1;
const STATUS_LOOPING: u32 = 4;
const LOCK_FROMWRITECURSOR: u32 = 1;
const LOCK_ENTIREBUFFER: u32 = 2;
/// The data1 of IID_IDirectSoundNotify.
const IID_NOTIFY: u32 = 0xb021_0783;
/// A buffer per sample: the C2-engine games create well over a thousand.
const OBJECTS: usize = 8192;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Device,
    Buffer,
    Notify,
}

struct Object {
    kind: Kind,
    refs: u32,
    guest: u32,
    primary: bool,
    /// Guest memory of the samples, shared by duplicates.
    data: u32,
    size: u32,
    rate: u32,
    channels: u32,
    bits: u32,
    align: u32,
    /// Playback rate (0: the format's).
    frequency: u32,
    /// Hundredths of a decibel, 0 to -10000.
    volume: i32,
    pan: i32,
    playing: bool,
    looping: bool,
    /// The next byte to feed.
    feed: u32,
    pcm: *mut host::Pcm,
    pcm_rate: u32,
}

// SAFETY: the platform's stream handles, used by one guest thread at a time.
unsafe impl Send for Object {}

/// Index 0 stays empty.
static OBJECT_TABLE: Mutex<Vec<Option<Object>>> = Mutex::new(Vec::new());

fn objects() -> MutexGuard<'static, Vec<Option<Object>>> {
    lock(&OBJECT_TABLE)
}

fn vtable(kind: Kind) -> u32 {
    static TABLES: [OnceLock<u32>; 3] = [const { OnceLock::new() }; 3];
    *TABLES[kind as usize].get_or_init(|| {
        let (name, methods): (&str, &[&str]) = match kind {
            Kind::Device => (
                "IDirectSound",
                &[
                    "QueryInterface",
                    "AddRef",
                    "Release",
                    "CreateSoundBuffer",
                    "GetCaps",
                    "DuplicateSoundBuffer",
                    "SetCooperativeLevel",
                    "Compact",
                    "GetSpeakerConfig",
                    "SetSpeakerConfig",
                    "Initialize",
                    "VerifyCertification",
                ],
            ),
            Kind::Buffer => (
                "IDirectSoundBuffer",
                &[
                    "QueryInterface",
                    "AddRef",
                    "Release",
                    "GetCaps",
                    "GetCurrentPosition",
                    "GetFormat",
                    "GetVolume",
                    "GetPan",
                    "GetFrequency",
                    "GetStatus",
                    "Initialize",
                    "Lock",
                    "Play",
                    "SetCurrentPosition",
                    "SetFormat",
                    "SetVolume",
                    "SetPan",
                    "SetFrequency",
                    "Stop",
                    "Unlock",
                    "Restore",
                    "SetFX",
                    "AcquireResources",
                    "GetObjectInPath",
                ],
            ),
            Kind::Notify => (
                "IDirectSoundNotify",
                &[
                    "QueryInterface",
                    "AddRef",
                    "Release",
                    "SetNotificationPositions",
                ],
            ),
        };
        com_vtable(COM, name, methods)
    })
}

/// A new object in the table; its index.
fn new_object(t: &mut Vec<Option<Object>>, kind: Kind, table: u32) -> usize {
    if t.is_empty() {
        t.push(None);
    }
    let i = match t.iter().skip(1).position(Option::is_none) {
        Some(i) => i + 1,
        None if t.len() < OBJECTS => {
            t.push(None);
            t.len() - 1
        }
        None => fatal("DirectSound: out of objects"),
    };
    let guest = vm::heap_alloc(0, 8, false);
    st32(guest, table);
    st32(guest + 4, i as u32);
    t[i] = Some(Object {
        kind,
        refs: 1,
        guest,
        primary: false,
        data: 0,
        size: 0,
        rate: 0,
        channels: 0,
        bits: 0,
        align: 0,
        frequency: 0,
        volume: 0,
        pan: 0,
        playing: false,
        looping: false,
        feed: 0,
        pcm: std::ptr::null_mut(),
        pcm_rate: 0,
    });
    i
}

fn index_of(this: u32) -> usize {
    if this != 0 {
        ld32(this + 4) as usize
    } else {
        0
    }
}

fn object(t: &mut [Option<Object>], this: u32) -> &mut Object {
    match t.get_mut(index_of(this)).and_then(Option::as_mut) {
        Some(o) => o,
        None => fatal(&format!("DirectSound: bad this pointer {this:#x}")),
    }
}

/// Run `f` on the object behind `this`.
fn with<R>(this: u32, f: impl FnOnce(&mut Object) -> R) -> R {
    f(object(&mut objects(), this))
}

impl Object {
    fn play_rate(&self) -> u32 {
        if self.frequency != 0 {
            self.frequency
        } else {
            self.rate
        }
    }

    fn gain(&self) -> f32 {
        if self.volume <= -10000 {
            0.0
        } else {
            10f32.powf(self.volume as f32 / 2000.0)
        }
    }

    fn queued(&self) -> u32 {
        if self.pcm.is_null() {
            0
        } else {
            // SAFETY: the object's stream.
            unsafe { host::pcm_queued(self.pcm) }
        }
    }

    /// Keep about 80 ms of a playing buffer queued in its stream.
    fn refill(&mut self) {
        if !self.playing || self.pcm.is_null() || self.size == 0 || self.align == 0 {
            return;
        }
        let mut want = self.play_rate() * self.align * 80 / 1000;
        want -= want % self.align;
        let mut queued = self.queued();
        while queued < want {
            let n = (want - queued).min(self.size - self.feed);
            // SAFETY: the buffer's samples in guest memory; the stream copies them.
            unsafe {
                host::pcm_put(
                    self.pcm,
                    bytes(self.data + self.feed, n as usize).as_ptr().cast(),
                    n,
                )
            };
            queued += n;
            self.feed += n;
            if self.feed >= self.size {
                if !self.looping {
                    self.playing = false; // the rest drains from the stream
                    break;
                }
                self.feed = 0;
            }
        }
    }

    /// Where playback is: the feed position less what is still queued.
    fn play_cursor(&self) -> u32 {
        if self.pcm.is_null() || self.size == 0 {
            return 0;
        }
        let q = self.queued() % self.size;
        (self.feed + self.size - q) % self.size
    }

    fn set_format(&mut self, wfx: u32) {
        self.channels = ld16(wfx + 2).into();
        self.rate = ld32(wfx + 4);
        self.bits = ld16(wfx + 14).into();
        self.align = ld16(wfx + 12).into();
        if self.align == 0 {
            self.align = self.channels * self.bits / 8;
        }
    }

    fn close_stream(&mut self) {
        if !self.pcm.is_null() {
            // SAFETY: the object's stream, freed once.
            unsafe { host::pcm_free(self.pcm) };
            self.pcm = std::ptr::null_mut();
        }
    }

    fn open_stream(&mut self) {
        let rate = self.play_rate();
        // SAFETY: no requirements; the handle is the object's.
        unsafe {
            self.pcm = host::pcm_open(rate as i32, self.channels as i32, self.bits as i32);
            self.pcm_rate = rate;
            if !self.pcm.is_null() {
                host::pcm_gain(self.pcm, self.gain());
            }
        }
    }

    fn clear_stream(&self) {
        if !self.pcm.is_null() {
            // SAFETY: the object's stream.
            unsafe { host::pcm_clear(self.pcm) };
        }
    }
}

unsafe extern "C" fn feed_all(_cpu: *mut Cpu) {
    for o in objects().iter_mut().flatten() {
        if o.kind == Kind::Buffer {
            o.refill();
        }
    }
}

stdcall! {
    fn create(c, _guid, result, _outer) {
        static AUDIO: AtomicBool = AtomicBool::new(false);
        static HOOKED: AtomicBool = AtomicBool::new(false);
        if !AUDIO.load(Relaxed) {
            AUDIO.store(host::audio_open(44100, 2), Relaxed);
        }
        if !AUDIO.load(Relaxed) {
            if result != 0 {
                st32(result, 0);
            }
            return DSERR_NODRIVER;
        }
        if !HOOKED.swap(true, Relaxed) {
            crate::user32::input::add_pump_hook(feed_all);
        }
        let table = vtable(Kind::Device);
        let mut t = objects();
        let i = new_object(&mut t, Kind::Device, table);
        st32(result, t[i].as_ref().map_or(0, |o| o.guest));
        DS_OK
    }
    // No devices listed; the default one is used.
    fn enumerate(c, _callback, _context) { 0 }

    fn query_interface(c, this, iid, result) {
        let buffer = with(this, |o| o.kind == Kind::Buffer);
        if buffer && ld32(iid) == IID_NOTIFY {
            let table = vtable(Kind::Notify);
            let mut t = objects();
            let i = new_object(&mut t, Kind::Notify, table);
            st32(result, t[i].as_ref().map_or(0, |o| o.guest));
            return DS_OK;
        }
        st32(result, with(this, |o| {
            o.refs += 1;
            o.guest
        }));
        DS_OK
    }
    fn add_ref(c, this) {
        with(this, |o| {
            o.refs += 1;
            o.refs
        })
    }
    fn release(c, this) {
        let mut t = objects();
        let o = object(&mut t, this);
        o.refs = o.refs.saturating_sub(1);
        let refs = o.refs;
        if refs == 0 && o.kind == Kind::Buffer {
            o.close_stream();
            t[index_of(this)] = None;
        }
        refs
    }
    // DSBUFFERDESC: size, flags, bytes, reserved, format.
    fn create_sound_buffer(c, _this, desc, result, _outer) {
        let (flags, size, wfx) = (ld32(desc + 4), ld32(desc + 8), ld32(desc + 16));
        let table = vtable(Kind::Buffer);
        let mut t = objects();
        let i = new_object(&mut t, Kind::Buffer, table);
        let Some(b) = t[i].as_mut() else {
            return DSERR_INVALIDPARAM;
        };
        b.primary = flags & CAPS_PRIMARYBUFFER != 0;
        if wfx != 0 {
            b.set_format(wfx);
        } else {
            (b.channels, b.rate, b.bits, b.align) = (2, 22050, 16, 4);
        }
        if !b.primary {
            if size == 0 || b.align == 0 || b.bits % 8 != 0 || b.channels == 0 {
                t[i] = None;
                return DSERR_INVALIDPARAM;
            }
            b.size = size - size % b.align;
            b.data = vm::heap_alloc(0, b.size, true);
        }
        st32(result, b.guest);
        DS_OK
    }
    // The same memory, its own playback.
    fn duplicate_sound_buffer(c, _this, original, result) {
        let table = vtable(Kind::Buffer);
        let mut t = objects();
        let source = t
            .get(index_of(original))
            .and_then(Option::as_ref)
            .filter(|o| o.kind == Kind::Buffer)
            .map(|o| {
                (o.data, o.size, o.rate, o.channels, o.bits, o.align, o.frequency, o.volume, o.pan)
            });
        let Some(source) = source else {
            return DSERR_INVALIDPARAM;
        };
        let i = new_object(&mut t, Kind::Buffer, table);
        if let Some(b) = t[i].as_mut() {
            (b.data, b.size, b.rate, b.channels, b.bits, b.align, b.frequency, b.volume, b.pan) =
                source;
            st32(result, b.guest);
        }
        DS_OK
    }
    // DSCAPS: a 16-bit stereo device mixing in software.
    fn get_caps(c, _this, caps) {
        let size = ld32(caps);
        if size > 4 {
            bytes(caps + 4, size as usize - 4).fill(0);
        }
        st32(caps + 4, 0x0f00 | 0x0400);
        st32(caps + 8, 100);
        st32(caps + 12, 100_000);
        st32(caps + 16, 1);
        DS_OK
    }
    fn get_speaker_config(c, _this, config) {
        st32(config, 4); // DSSPEAKER_STEREO
        DS_OK
    }
    fn ok1(c, _this) { DS_OK }
    fn ok2(c, _this, _a) { DS_OK }
    fn ok3(c, _this, _a, _b) { DS_OK }

    fn buffer_get_caps(c, this, caps) {
        let (primary, size) = with(this, |b| (b.primary, b.size));
        st32(caps + 4, if primary { CAPS_PRIMARYBUFFER } else { 0 });
        st32(caps + 8, size);
        st32(caps + 12, 0);
        st32(caps + 16, 0);
        DS_OK
    }
    fn get_current_position(c, this, play, write) {
        let (at, feed) = with(this, |b| {
            b.refill();
            (b.play_cursor(), if b.size != 0 { b.feed % b.size } else { 0 })
        });
        if play != 0 {
            st32(play, at);
        }
        if write != 0 {
            st32(write, feed);
        }
        DS_OK
    }
    fn get_format(c, this, wfx, capacity, written) {
        with(this, |b| {
            if wfx != 0 && capacity >= 16 {
                st16(wfx, 1);
                st16(wfx + 2, b.channels as u16);
                st32(wfx + 4, b.rate);
                st32(wfx + 8, b.rate * b.align);
                st16(wfx + 12, b.align as u16);
                st16(wfx + 14, b.bits as u16);
                if capacity >= 18 {
                    st16(wfx + 16, 0);
                }
            }
        });
        if written != 0 {
            st32(written, 18);
        }
        DS_OK
    }
    fn get_volume(c, this, out) {
        st32(out, with(this, |b| b.volume) as u32);
        DS_OK
    }
    fn get_pan(c, this, out) {
        st32(out, with(this, |b| b.pan) as u32);
        DS_OK
    }
    fn get_frequency(c, this, out) {
        st32(out, with(this, |b| b.play_rate()));
        DS_OK
    }
    fn get_status(c, this, out) {
        let status = with(this, |b| {
            b.refill();
            if !(b.playing || b.queued() > 0) {
                0
            } else if b.looping {
                STATUS_PLAYING | STATUS_LOOPING
            } else {
                STATUS_PLAYING
            }
        });
        st32(out, status);
        DS_OK
    }
    fn lock_buffer(c, this, offset, count, p1, n1, p2, n2, flags) {
        let (data, size, feed) = with(this, |b| (b.data, b.size, b.feed));
        if size == 0 {
            return DSERR_INVALIDPARAM;
        }
        let mut offset = if flags & LOCK_FROMWRITECURSOR != 0 { feed % size } else { offset };
        let n = if flags & LOCK_ENTIREBUFFER != 0 || count > size { size } else { count };
        offset %= size;
        let first = n.min(size - offset);
        st32(p1, data + offset);
        st32(n1, first);
        if p2 != 0 {
            st32(p2, if first < n { data } else { 0 });
        }
        if n2 != 0 {
            st32(n2, n - first);
        }
        DS_OK
    }
    fn unlock_buffer(c, _this, _p1, _n1, _p2, _n2) { DS_OK }
    fn play(c, this, _reserved, _priority, flags) {
        with(this, |b| {
            if b.primary {
                return;
            }
            b.looping = flags & PLAY_LOOPING != 0;
            if b.pcm.is_null() || b.pcm_rate != b.play_rate() {
                b.close_stream();
                b.open_stream();
            }
            if !b.pcm.is_null() {
                host::pcm_pause(b.pcm, false);
            }
            b.playing = true;
            b.refill();
        });
        DS_OK
    }
    fn stop(c, this) {
        with(this, |b| {
            if !b.pcm.is_null() {
                // What is queued has not played: back to where playback is.
                b.feed = b.play_cursor();
                b.clear_stream();
            }
            b.playing = false;
        });
        DS_OK
    }
    fn set_current_position(c, this, position) {
        with(this, |b| {
            if b.size != 0 && b.align != 0 {
                b.feed = (position % b.size) / b.align * b.align;
            }
            b.clear_stream();
            b.refill();
        });
        DS_OK
    }
    fn set_format(c, this, wfx) {
        with(this, |b| {
            if b.primary && wfx != 0 {
                b.set_format(wfx);
            }
        });
        DS_OK
    }
    fn set_volume(c, this, volume) {
        with(this, |b| {
            b.volume = volume as i32;
            if !b.pcm.is_null() {
                host::pcm_gain(b.pcm, b.gain());
            }
        });
        DS_OK
    }
    fn set_pan(c, this, pan) {
        with(this, |b| b.pan = pan as i32);
        DS_OK
    }
    // 0 is the format's.
    fn set_frequency(c, this, hz) {
        with(this, |b| {
            b.frequency = hz;
            if b.playing && !b.pcm.is_null() && b.pcm_rate != b.play_rate() {
                let at = b.play_cursor();
                b.close_stream();
                b.feed = at;
                b.open_stream();
                b.refill();
            }
        });
        DS_OK
    }
    // No events are signalled.
    fn set_notification_positions(c, _this, _count, _positions) { DS_OK }
}

#[no_mangle]
pub extern "C" fn rc_hle_dsound() {
    register(
        "DSOUND.dll",
        &[
            ("#1", create),
            ("DirectSoundCreate", create),
            ("#11", create),
            ("DirectSoundCreate8", create),
            ("#2", enumerate),
            ("DirectSoundEnumerateA", enumerate),
        ],
    );
    for interface in ["IDirectSound", "IDirectSoundBuffer", "IDirectSoundNotify"] {
        register(
            COM,
            &[
                (&format!("{interface}::QueryInterface"), query_interface),
                (&format!("{interface}::AddRef"), add_ref),
                (&format!("{interface}::Release"), release),
            ],
        );
    }
    register(
        COM,
        &[
            ("IDirectSound::CreateSoundBuffer", create_sound_buffer),
            ("IDirectSound::DuplicateSoundBuffer", duplicate_sound_buffer),
            ("IDirectSound::GetCaps", get_caps),
            ("IDirectSound::SetCooperativeLevel", ok3),
            ("IDirectSound::Compact", ok1),
            ("IDirectSound::GetSpeakerConfig", get_speaker_config),
            ("IDirectSound::SetSpeakerConfig", ok2),
            ("IDirectSound::Initialize", ok2),
            ("IDirectSoundBuffer::GetCaps", buffer_get_caps),
            (
                "IDirectSoundBuffer::GetCurrentPosition",
                get_current_position,
            ),
            ("IDirectSoundBuffer::GetFormat", get_format),
            ("IDirectSoundBuffer::GetVolume", get_volume),
            ("IDirectSoundBuffer::GetPan", get_pan),
            ("IDirectSoundBuffer::GetFrequency", get_frequency),
            ("IDirectSoundBuffer::GetStatus", get_status),
            ("IDirectSoundBuffer::Lock", lock_buffer),
            ("IDirectSoundBuffer::Unlock", unlock_buffer),
            ("IDirectSoundBuffer::Play", play),
            ("IDirectSoundBuffer::Stop", stop),
            (
                "IDirectSoundBuffer::SetCurrentPosition",
                set_current_position,
            ),
            ("IDirectSoundBuffer::SetFormat", set_format),
            ("IDirectSoundBuffer::SetVolume", set_volume),
            ("IDirectSoundBuffer::SetPan", set_pan),
            ("IDirectSoundBuffer::SetFrequency", set_frequency),
            ("IDirectSoundBuffer::Restore", ok1),
            (
                "IDirectSoundNotify::SetNotificationPositions",
                set_notification_positions,
            ),
        ],
    );
}
