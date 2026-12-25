// SPDX-License-Identifier: MIT
//! Sound on SDL3_mixer: sounds decoded from memory, played on tracks with volume, speed, loops
//! and pause, and streams of raw PCM the caller feeds.

use crate::state::Global;
use crate::video::error;
use sdl3_mixer_sys::mixer::*;
use sdl3_sys::everything::*;
use std::ptr::{null_mut, NonNull};

static MIXER: Global<usize> = Global::new(0);

fn mixer() -> *mut MIX_Mixer {
    *MIXER.get() as *mut MIX_Mixer
}

/// Open the output. False if there is no sound device.
pub fn open(rate: i32, channels: i32) -> bool {
    if !mixer().is_null() {
        return true;
    }
    // SAFETY: SDL's and the mixer's start.
    unsafe {
        if !SDL_InitSubSystem(SDL_INIT_AUDIO) || !MIX_Init() {
            eprintln!("audio: {}", error());
            return false;
        }
        let spec = SDL_AudioSpec {
            format: SDL_AUDIO_S16,
            channels: if channels > 0 { channels } else { 2 },
            freq: if rate > 0 { rate } else { 22050 },
        };
        let m = MIX_CreateMixerDevice(SDL_AUDIO_DEVICE_DEFAULT_PLAYBACK, &spec);
        if m.is_null() {
            eprintln!("audio: {}", error());
            return false;
        }
        *MIXER.get() = m as usize;
    }
    true
}

/// A sound, decoded.
pub struct Sound(NonNull<MIX_Audio>);

impl Sound {
    /// Decode a sound from memory (copied).
    pub fn load(data: &[u8]) -> Option<Sound> {
        if mixer().is_null() {
            return None;
        }
        // SAFETY: the data lives during the call, and predecoding copies it.
        unsafe {
            let io = SDL_IOFromConstMem(data.as_ptr().cast(), data.len());
            if io.is_null() {
                return None;
            }
            NonNull::new(MIX_LoadAudio_IO(mixer(), io, true, true)).map(Sound)
        }
    }

    /// How long it plays once, in milliseconds (0 if unknown).
    pub fn ms(&self) -> u32 {
        let mut spec = SDL_AudioSpec {
            format: SDL_AUDIO_S16,
            channels: 0,
            freq: 0,
        };
        // SAFETY: our audio.
        unsafe {
            let frames = MIX_GetAudioDuration(self.0.as_ptr());
            if frames <= 0 || !MIX_GetAudioFormat(self.0.as_ptr(), &mut spec) || spec.freq <= 0 {
                return 0;
            }
            (frames * 1000 / i64::from(spec.freq)) as u32
        }
    }
}

impl Drop for Sound {
    fn drop(&mut self) {
        // SAFETY: our audio; the mixer keeps it while a track still uses it.
        unsafe { MIX_DestroyAudio(self.0.as_ptr()) };
    }
}

/// A voice that plays one sound at a time.
pub struct Track {
    track: NonNull<MIX_Track>,
    paused: bool,
}

impl Track {
    pub fn new() -> Option<Track> {
        if mixer().is_null() {
            return None;
        }
        // SAFETY: our mixer.
        NonNull::new(unsafe { MIX_CreateTrack(mixer()) }).map(|track| Track {
            track,
            paused: false,
        })
    }

    /// Play a sound; loops: 0 forever, 1 once, n times.
    pub fn play(&mut self, sound: &Sound, loops: i32) -> bool {
        let t = self.track.as_ptr();
        // SAFETY: our track and audio.
        unsafe {
            if !MIX_SetTrackAudio(t, sound.0.as_ptr()) {
                return false;
            }
            // Miles counts plays (0: forever); the mixer counts repeats (-1: forever).
            MIX_SetTrackLoops(t, if loops == 0 { -1 } else { loops - 1 });
            self.paused = false;
            MIX_PlayTrack(t, SDL_PropertiesID(0))
        }
    }

    pub fn stop(&mut self) {
        // SAFETY: our track.
        unsafe { MIX_StopTrack(self.track.as_ptr(), 0) };
    }

    pub fn pause(&mut self, paused: bool) {
        if self.paused != paused {
            self.paused = paused;
            // SAFETY: our track.
            unsafe {
                if paused {
                    MIX_PauseTrack(self.track.as_ptr());
                } else {
                    MIX_ResumeTrack(self.track.as_ptr());
                }
            }
        }
    }

    pub fn playing(&self) -> bool {
        // SAFETY: our track.
        self.paused || unsafe { MIX_TrackPlaying(self.track.as_ptr()) }
    }

    /// 0.0 to 1.0 (and above).
    pub fn gain(&mut self, gain: f32) {
        // SAFETY: our track.
        unsafe { MIX_SetTrackGain(self.track.as_ptr(), gain) };
    }

    /// Playback speed relative to the sound's own rate.
    pub fn speed(&mut self, ratio: f32) {
        if ratio > 0.0 {
            // SAFETY: our track.
            unsafe { MIX_SetTrackFrequencyRatio(self.track.as_ptr(), ratio) };
        }
    }
}

impl Drop for Track {
    fn drop(&mut self) {
        // SAFETY: our track.
        unsafe { MIX_DestroyTrack(self.track.as_ptr()) };
    }
}

/// A stream of raw PCM.
pub struct Pcm {
    stream: *mut SDL_AudioStream,
    track: *mut MIX_Track,
    paused: bool,
}

impl Pcm {
    /// 8-bit samples are unsigned, 16-bit signed, as in WAV.
    pub fn open(rate: i32, channels: i32, bits: i32) -> Option<Pcm> {
        if mixer().is_null() {
            return None;
        }
        let spec = SDL_AudioSpec {
            format: if bits == 8 {
                SDL_AUDIO_U8
            } else {
                SDL_AUDIO_S16
            },
            channels,
            freq: rate,
        };
        let mut p = Pcm {
            stream: null_mut(),
            track: null_mut(),
            paused: false,
        };
        // SAFETY: a stream and a track of ours; dropping `p` frees what was made.
        unsafe {
            p.stream = SDL_CreateAudioStream(&spec, &spec);
            p.track = MIX_CreateTrack(mixer());
            let ready = !p.stream.is_null()
                && !p.track.is_null()
                && MIX_SetTrackAudioStream(p.track, p.stream)
                && MIX_PlayTrack(p.track, SDL_PropertiesID(0));
            ready.then_some(p)
        }
    }

    pub fn put(&mut self, data: &[u8]) {
        if data.is_empty() {
            return;
        }
        // SAFETY: our stream and track.
        unsafe {
            SDL_PutAudioStreamData(self.stream, data.as_ptr().cast(), data.len() as i32);
            // A track whose stream ran dry stops; start it again.
            if !self.paused && !MIX_TrackPlaying(self.track) {
                MIX_PlayTrack(self.track, SDL_PropertiesID(0));
            }
        }
    }

    /// Bytes queued and not yet played.
    pub fn queued(&self) -> u32 {
        // SAFETY: our stream.
        unsafe { SDL_GetAudioStreamQueued(self.stream) }.max(0) as u32
    }

    pub fn pause(&mut self, paused: bool) {
        if self.paused == paused {
            return;
        }
        self.paused = paused;
        // SAFETY: our track.
        unsafe {
            if paused {
                MIX_PauseTrack(self.track);
            } else if MIX_TrackPlaying(self.track) || MIX_TrackPaused(self.track) {
                MIX_ResumeTrack(self.track);
            } else {
                // It ran dry (or never had data) and stopped.
                MIX_PlayTrack(self.track, SDL_PropertiesID(0));
            }
        }
    }

    pub fn gain(&mut self, gain: f32) {
        // SAFETY: our track.
        unsafe { MIX_SetTrackGain(self.track, gain) };
    }

    pub fn clear(&mut self) {
        // SAFETY: our stream.
        unsafe { SDL_ClearAudioStream(self.stream) };
    }
}

impl Drop for Pcm {
    fn drop(&mut self) {
        // SAFETY: ours, or null.
        unsafe {
            if !self.track.is_null() {
                MIX_DestroyTrack(self.track);
            }
            if !self.stream.is_null() {
                SDL_DestroyAudioStream(self.stream);
            }
        }
    }
}
