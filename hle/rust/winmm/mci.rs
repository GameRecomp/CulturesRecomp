// SPDX-License-Identifier: MIT
//! MCI "cdaudio" and the mixer, for games that play their music from the CD.
//!
//! Track n plays `MUSIC/Track<nn>.ogg` (or .flac, .wav) from the install: the files GOG ships in
//! place of the CD's audio tracks. Track 1 is the data track. Without the files the drive has no
//! audio tracks and the game plays without music. A play with `MCI_NOTIFY` posts
//! `MM_MCINOTIFY` to the window when the track ends, as the CD driver does.
//!
//! The mixer has no devices, so code that would set the volume through it does without.

use crate::api::*;
use crate::c;
use rc_runtime::hostfs;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Mutex;

const MCI_OPEN: u32 = 0x803;
const MCI_CLOSE: u32 = 0x804;
const MCI_PLAY: u32 = 0x806;
const MCI_SEEK: u32 = 0x807;
const MCI_STOP: u32 = 0x808;
const MCI_PAUSE: u32 = 0x809;
const MCI_SET: u32 = 0x80d;
const MCI_STATUS: u32 = 0x814;
const MCI_RESUME: u32 = 0x855;

const MCI_NOTIFY: u32 = 0x1;
const MCI_FROM: u32 = 0x4;
const MCI_TO: u32 = 0x8;
const MCI_TRACK: u32 = 0x10;
const MCI_SET_TIME_FORMAT: u32 = 0x400;
const MCI_STATUS_ITEM: u32 = 0x100;
const MCI_OPEN_TYPE: u32 = 0x2000;
const MCI_OPEN_TYPE_ID: u32 = 0x1000;

const STATUS_LENGTH: u32 = 1;
const STATUS_POSITION: u32 = 2;
const STATUS_NUMBER_OF_TRACKS: u32 = 3;
const STATUS_MODE: u32 = 4;
const STATUS_MEDIA_PRESENT: u32 = 5;
const STATUS_TIME_FORMAT: u32 = 6;
const STATUS_READY: u32 = 7;
const STATUS_CURRENT_TRACK: u32 = 8;
const CDA_STATUS_TYPE_TRACK: u32 = 0x4001;
const CDA_TRACK_AUDIO: u32 = 1066;
const CDA_TRACK_OTHER: u32 = 1067;

const MODE_STOP: u32 = 525;
const MODE_PLAY: u32 = 526;
const MODE_PAUSE: u32 = 529;
const FORMAT_TMSF: u32 = 10;

const MMSYSERR_NODRIVER: u32 = 6;
const MCIERR_INVALID_DEVICE_ID: u32 = 257;
const MCIERR_UNRECOGNIZED_COMMAND: u32 = 261;
const MCIERR_OUTOFRANGE: u32 = 264;
const MCIERR_DEVICE_NOT_READY: u32 = 276;
const MMIOERR_CANNOTREAD: u32 = 263;
const MM_MCINOTIFY: u32 = 0x3b9;
const MCI_NOTIFY_SUCCESSFUL: u32 = 1;

const DEVICE_ID: u32 = 1;
const TRACKS: usize = 99;

struct Cd {
    open: bool,
    format: u32,
    /// Highest track number with a file (0: none).
    tracks: usize,
    present: [bool; TRACKS + 1],
    /// Milliseconds, 0 until known.
    length: [u32; TRACKS + 1],
    /// Track playing or paused, 0 for none.
    current: usize,
    /// Last track of the current play.
    to: usize,
    paused: bool,
    /// 0: no notification pending.
    notify_hwnd: u32,
    sound: *mut c::Sound,
    track: *mut c::Track,
}

// SAFETY: the platform's handles, used by one guest thread at a time.
unsafe impl Send for Cd {}

static CD: Mutex<Cd> = Mutex::new(Cd {
    open: false,
    format: 0,
    tracks: 0,
    present: [false; TRACKS + 1],
    length: [0; TRACKS + 1],
    current: 0,
    to: 0,
    paused: false,
    notify_hwnd: 0,
    sound: std::ptr::null_mut(),
    track: std::ptr::null_mut(),
});

/// The host path of track `n`'s file.
fn track_path(n: usize) -> Option<std::path::PathBuf> {
    let dir = game_dir()?;
    ["ogg", "flac", "wav"].iter().find_map(|ext| {
        let rel = format!("MUSIC/Track{n:02}.{ext}");
        let p = hostfs::path(&hostfs::resolve(dir, rel.as_bytes(), false)?);
        hostfs::stat(&p).is_some().then_some(p)
    })
}

fn load_track(n: usize) -> *mut c::Sound {
    match track_path(n).and_then(|p| std::fs::read(p).ok()) {
        // SAFETY: the platform copies the data.
        Some(d) => unsafe { c::rc_sound_load(d.as_ptr().cast(), d.len()) },
        None => std::ptr::null_mut(),
    }
}

impl Cd {
    /// A track's length in milliseconds (decoded once, when first asked for).
    fn length(&mut self, n: usize) -> u32 {
        if n < 1 || n > self.tracks || !self.present[n] {
            return 0;
        }
        if self.length[n] == 0 {
            let s = load_track(n);
            let ms = if s.is_null() {
                0
            } else {
                // SAFETY: a sound just loaded, freed once.
                unsafe {
                    let ms = c::rc_sound_ms(s);
                    c::rc_sound_free(s);
                    ms
                }
            };
            self.length[n] = ms.max(1);
        }
        self.length[n]
    }

    /// Which tracks exist. Decoding needs the audio device, which the game may open later
    /// (through Miles): open it now; the platform keeps the first opening.
    fn scan(&mut self) {
        self.tracks = 0;
        for n in 2..=TRACKS {
            self.present[n] = track_path(n).is_some();
            self.length[n] = 0;
            if self.present[n] {
                self.tracks = n;
            }
        }
        if self.tracks != 0 {
            self.present[1] = true;
            self.length[1] = 1; // the data track
                                // SAFETY: no requirements.
            unsafe { c::rc_audio_open(44100, 2) };
        }
    }

    fn stop(&mut self) {
        // SAFETY: the platform's handles, the sound freed once.
        unsafe {
            if !self.track.is_null() {
                c::rc_track_stop(self.track);
            }
            if !self.sound.is_null() {
                c::rc_sound_free(self.sound);
                self.sound = std::ptr::null_mut();
            }
        }
        self.current = 0;
        self.paused = false;
    }

    fn start(&mut self, n: usize) -> bool {
        self.stop();
        if n < 2 || n > self.tracks || !self.present[n] {
            return false;
        }
        // SAFETY: the platform's handles.
        unsafe {
            if self.track.is_null() {
                self.track = c::rc_track_new();
            }
            self.sound = load_track(n);
            if self.track.is_null()
                || self.sound.is_null()
                || !c::rc_track_play(self.track, self.sound, 1)
            {
                self.stop();
                return false;
            }
            c::rc_track_gain(self.track, 1.0);
        }
        self.current = n;
        true
    }

    fn pause(&mut self, paused: bool) {
        if self.current != 0 && !self.track.is_null() {
            // SAFETY: the platform's handle.
            unsafe { c::rc_track_pause(self.track, paused) };
            self.paused = paused;
        }
    }

    fn status(&mut self, flags: u32, item: u32, track: u32) -> Result<u32, u32> {
        Ok(match item {
            STATUS_NUMBER_OF_TRACKS => self.tracks as u32,
            STATUS_MEDIA_PRESENT | STATUS_READY => u32::from(self.tracks != 0),
            STATUS_MODE if self.current == 0 => MODE_STOP,
            STATUS_MODE if self.paused => MODE_PAUSE,
            STATUS_MODE => MODE_PLAY,
            STATUS_TIME_FORMAT => self.format,
            STATUS_CURRENT_TRACK => self.current.max(1) as u32,
            STATUS_LENGTH | STATUS_POSITION | CDA_STATUS_TYPE_TRACK => {
                let by_track = flags & MCI_TRACK != 0;
                let n = if by_track {
                    track as usize
                } else {
                    self.current
                };
                if by_track && (n < 1 || n > self.tracks) {
                    return Err(MCIERR_OUTOFRANGE);
                }
                if item == CDA_STATUS_TYPE_TRACK {
                    if n >= 2 && self.present[n] {
                        CDA_TRACK_AUDIO
                    } else {
                        CDA_TRACK_OTHER
                    }
                } else if item == STATUS_LENGTH {
                    let ms = if by_track {
                        self.length(n)
                    } else {
                        (1..=self.tracks).map(|k| self.length(k)).sum()
                    };
                    // TMSF lengths are MSF: minutes, seconds, frames (75 a second).
                    if self.format == FORMAT_TMSF {
                        (ms / 60000) | ((ms / 1000 % 60) << 8) | ((ms % 1000 * 75 / 1000) << 16)
                    } else {
                        ms
                    }
                } else if self.format == FORMAT_TMSF {
                    n.max(1) as u32
                } else {
                    0
                }
            }
            _ => return Err(MCIERR_UNRECOGNIZED_COMMAND),
        })
    }

    fn track_of(&self, position: u32) -> usize {
        if self.format == FORMAT_TMSF {
            (position & 0xff) as usize
        } else {
            0
        }
    }

    fn command(&mut self, message: u32, flags: u32, p: u32) -> u32 {
        match message {
            MCI_OPEN => {
                // Only the CD: by name ("cdaudio") or by MCI_DEVTYPE_CD_AUDIO (516).
                if flags & MCI_OPEN_TYPE != 0 {
                    let kind = ld32(p + 8);
                    let cd = if flags & MCI_OPEN_TYPE_ID != 0 {
                        kind & 0xffff == 516
                    } else {
                        cstr(kind).is_some_and(|s| s.eq_ignore_ascii_case(b"cdaudio"))
                    };
                    if !cd {
                        return MMSYSERR_NODRIVER;
                    }
                }
                if !self.open {
                    self.scan();
                    static HOOKED: AtomicBool = AtomicBool::new(false);
                    if !HOOKED.swap(true, Relaxed) {
                        // SAFETY: a hook with the signature asked for.
                        crate::user32::input::add_pump_hook(poll);
                    }
                }
                self.open = true;
                st32(p + 4, DEVICE_ID);
            }
            MCI_CLOSE => {
                self.stop();
                self.open = false;
            }
            MCI_SET => {
                if flags & MCI_SET_TIME_FORMAT != 0 {
                    self.format = ld32(p + 4);
                }
            }
            MCI_STATUS => {
                if flags & MCI_STATUS_ITEM == 0 {
                    return MCIERR_UNRECOGNIZED_COMMAND;
                }
                match self.status(flags, ld32(p + 8), ld32(p + 12)) {
                    Ok(v) => st32(p + 4, v),
                    Err(e) => return e,
                }
            }
            MCI_PLAY => return self.play(flags, p),
            MCI_STOP | MCI_SEEK => {
                self.stop();
                self.notify_hwnd = 0;
            }
            MCI_PAUSE => self.pause(true),
            MCI_RESUME => self.pause(false),
            _ => return MCIERR_UNRECOGNIZED_COMMAND,
        }
        0
    }

    fn play(&mut self, flags: u32, p: u32) -> u32 {
        let from = if flags & MCI_FROM != 0 {
            self.track_of(ld32(p + 4))
        } else if self.current != 0 {
            self.current
        } else {
            2
        };
        let mut to = if flags & MCI_TO != 0 {
            self.track_of(ld32(p + 8))
        } else {
            self.tracks
        }
        .max(from);
        // A play to the start of a track ends with the one before it (TMSF with 0:00:00).
        if flags & MCI_TO != 0 && ld32(p + 8) & 0xffff_ff00 == 0 && to > from {
            to -= 1;
        }
        if self.tracks == 0 {
            return MCIERR_DEVICE_NOT_READY;
        }
        let ok = self.start(from);
        if trace(c"sound") {
            eprintln!(
                "[sound] cd play {flags:#x} from {:#x} to {:#x} (tracks {from} to {to} of {}, format {}): {}",
                ld32(p + 4),
                ld32(p + 8),
                self.tracks,
                self.format,
                if ok { "playing" } else { "failed" }
            );
        }
        if !ok {
            return MCIERR_OUTOFRANGE;
        }
        self.to = to;
        self.notify_hwnd = if flags & MCI_NOTIFY != 0 { ld32(p) } else { 0 };
        0
    }
}

/// At every message pump: the next track of a play, or the notification at its end.
unsafe extern "C" fn poll(_cpu: *mut Cpu) {
    let hwnd = {
        let mut cd = lock(&CD);
        if cd.current == 0 || cd.paused || (!cd.track.is_null() && c::rc_track_playing(cd.track)) {
            return;
        }
        let next = cd.current + 1;
        if cd.current < cd.to && cd.start(next) {
            return;
        }
        cd.stop();
        std::mem::take(&mut cd.notify_hwnd)
    };
    if hwnd != 0 {
        crate::user32::input::post(hwnd, MM_MCINOTIFY, MCI_NOTIFY_SUCCESSFUL, DEVICE_ID);
    }
}

stdcall! {
    fn send_command(c, device, message, flags, params) {
        let mut cd = lock(&CD);
        if message != MCI_OPEN && (device != DEVICE_ID || !cd.open) {
            return MCIERR_INVALID_DEVICE_ID;
        }
        cd.command(message, flags, params)
    }
    fn get_error_string(c, error, buffer, length) {
        put_str(buffer, length, format!("MCI error {error}").as_bytes());
        1
    }
    fn mixer_get_num_devs(c) { 0 }
    fn nodriver1(c, _a) { MMSYSERR_NODRIVER }
    fn nodriver3(c, _a, _b, _d) { MMSYSERR_NODRIVER }
    fn nodriver5(c, _a, _b, _d, _e, _f) { MMSYSERR_NODRIVER }
    // mmio: these games import the RIFF reading functions but not mmioOpen, so no file is ever
    // open; every call reports an error.
    fn mmio_err2(c, _a, _b) { MMIOERR_CANNOTREAD }
    fn mmio_err3(c, _a, _b, _d) { MMIOERR_CANNOTREAD }
    fn mmio_err4(c, _a, _b, _d, _e) { MMIOERR_CANNOTREAD }
    fn mmio_seek(c, _a, _b, _d) { u32::MAX }
}

pub fn register_all() {
    register(
        "WINMM.dll",
        &[
            ("mmioClose", mmio_err2),
            ("mmioGetInfo", mmio_err3),
            ("mmioSetInfo", mmio_err3),
            ("mmioAdvance", mmio_err3),
            ("mmioDescend", mmio_err4),
            ("mmioSeek", mmio_seek),
            ("mciSendCommandA", send_command),
            ("mciGetErrorStringA", get_error_string),
            ("mixerGetNumDevs", mixer_get_num_devs),
            ("mixerOpen", nodriver5),
            ("mixerClose", nodriver1),
            ("mixerGetLineInfoA", nodriver3),
            ("mixerGetLineControlsA", nodriver3),
            ("mixerGetControlDetailsA", nodriver3),
            ("mixerSetControlDetails", nodriver3),
        ],
    );
}
