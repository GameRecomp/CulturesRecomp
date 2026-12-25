// SPDX-License-Identifier: MIT
//! Segments played through a small DLS synthesizer into a platform PCM stream.
//!
//! Each note plays from the region of the instrument for its key and velocity: the wave
//! resampled from its unity note, looped where it has a loop, with the instrument's attack,
//! decay, sustain and release, velocity and channel volume squared, and pan.

use super::dls::{Envelope, Instrument, Wave};
use super::segment::{Event, Kind, Segment, CHANNELS, PPQ};
use crate::c;
use std::sync::Arc;

const RATE: u32 = 44100;
const VOICES: usize = 64;
const PLAYING: usize = 8;
const BLOCK: usize = 256;

#[derive(Clone)]
struct Channel {
    instrument: Option<Arc<Instrument>>,
    transpose: i32,
    volume: u8,
    pan: u8,
    expression: u8,
}

const SILENT_CHANNEL: Channel = Channel {
    instrument: None,
    transpose: 0,
    volume: 100,
    pan: 64,
    expression: 127,
};

#[derive(PartialEq, Clone, Copy)]
enum Stage {
    Attack,
    Decay,
    Sustain,
    Release,
}

struct Voice {
    wave: Wave,
    envelope: Envelope,
    channel: u8,
    key: u8,
    /// The segment it plays for.
    owner: usize,
    position: f64,
    step: f64,
    gain: f32,
    level: f32,
    stage: Stage,
    on: bool,
}

struct Play {
    segment: usize,
    secondary: bool,
    /// Music time within the segment.
    tick: f64,
    /// Next event.
    next: usize,
    repeats_left: u32,
}

pub struct Player {
    channels: Vec<Channel>,
    voices: Vec<Voice>,
    playing: Vec<Play>,
    out: *mut c::Pcm,
    master: f32,
    /// Notes played, the ones no instrument region covered, and the loudest sample (traces).
    pub notes: u32,
    pub missed: u32,
    pub peak: f32,
}

// SAFETY: the platform's stream, used by one guest thread at a time.
unsafe impl Send for Player {}

fn bpm_at(s: &Segment, tick: f64) -> f64 {
    s.tempos
        .iter()
        .take_while(|t| f64::from(t.0) <= tick)
        .last()
        .map_or(120.0, |t| t.1)
}

impl Player {
    pub const fn new() -> Self {
        Player {
            channels: Vec::new(),
            voices: Vec::new(),
            playing: Vec::new(),
            out: std::ptr::null_mut(),
            master: 1.0,
            notes: 0,
            missed: 0,
            peak: 0.0,
        }
    }

    fn note_on(&mut self, owner: usize, e: &Event, key: u8, velocity: u8) {
        let channel = &self.channels[usize::from(e.channel)];
        let note = i32::from(key) + channel.transpose;
        let Some(instrument) = channel.instrument.clone() else {
            return;
        };
        if !(0..=127).contains(&note) {
            return;
        }
        self.notes += 1;
        let Some(region) = instrument
            .region_for(note, velocity)
            .filter(|r| !r.wave.pcm.is_empty())
        else {
            self.missed += 1;
            return;
        };
        let wave = region.wave.clone();
        let semitones = f64::from(note - wave.unity) + f64::from(wave.fine) / 100.0;
        let v = f32::from(velocity) / 127.0;
        let attack = instrument.envelope.attack > 0.001;
        let voice = Voice {
            step: 2f64.powf(semitones / 12.0) * f64::from(wave.rate) / f64::from(RATE),
            gain: v * v * wave.gain,
            level: if attack { 0.0 } else { 1.0 },
            stage: if attack { Stage::Attack } else { Stage::Decay },
            envelope: instrument.envelope,
            wave,
            channel: e.channel,
            key,
            owner,
            position: 0.0,
            on: true,
        };
        if let Some(free) = self.voices.iter_mut().find(|v| !v.on) {
            *free = voice;
        } else if self.voices.len() < VOICES {
            self.voices.push(voice);
        } else {
            // Steal a released one, else the first.
            let i = self
                .voices
                .iter()
                .position(|v| v.stage == Stage::Release)
                .unwrap_or(0);
            self.voices[i] = voice;
        }
    }

    fn apply(&mut self, owner: usize, e: &Event) {
        let ch = usize::from(e.channel);
        match &e.kind {
            Kind::NoteOn { key, velocity } => self.note_on(owner, e, *key, *velocity),
            Kind::NoteOff { key } => {
                for v in &mut self.voices {
                    if v.on && v.owner == owner && v.channel == e.channel && v.key == *key {
                        v.stage = Stage::Release;
                    }
                }
            }
            Kind::Instrument {
                instrument,
                transpose,
                volume,
                pan,
            } => {
                let c = &mut self.channels[ch];
                if instrument.is_some() {
                    c.instrument.clone_from(instrument);
                }
                c.transpose = (*transpose).into();
                c.volume = volume.unwrap_or(c.volume);
                c.pan = pan.unwrap_or(c.pan);
            }
            Kind::Volume(v) => self.channels[ch].volume = *v,
            Kind::Pan(v) => self.channels[ch].pan = *v,
            Kind::Expression(v) => self.channels[ch].expression = *v,
        }
    }

    /// Advance a playing segment by `n` samples, firing its events. False when it has ended.
    fn advance(&mut self, segments: &[Segment], i: usize, n: usize) -> bool {
        let play = &mut self.playing[i];
        let (index, s) = (play.segment, &segments[play.segment]);
        play.tick += n as f64 * bpm_at(s, play.tick) * f64::from(PPQ) / 60.0 / f64::from(RATE);
        loop {
            loop {
                let play = &mut self.playing[i];
                let Some(e) = s
                    .events
                    .get(play.next)
                    .filter(|e| f64::from(e.tick) <= play.tick)
                else {
                    break;
                };
                play.next += 1;
                self.apply(index, e);
            }
            let play = &mut self.playing[i];
            let loop_end = if s.loop_end != 0 {
                s.loop_end
            } else {
                s.length
            };
            if play.tick < f64::from(loop_end) {
                return true;
            }
            if play.repeats_left == 0 {
                return play.tick < f64::from(s.length);
            }
            if play.repeats_left != u32::MAX {
                play.repeats_left -= 1;
            }
            let loop_start = if s.loop_end != 0 { s.loop_start } else { 0 };
            if loop_end <= loop_start {
                return false;
            }
            play.tick -= f64::from(loop_end - loop_start);
            play.next = s.events.partition_point(|e| e.tick < loop_start);
        }
    }

    fn render(&mut self) -> [i16; 2 * BLOCK] {
        let mut mix = [0f32; 2 * BLOCK];
        let per = 1.0 / RATE as f32;
        for v in self.voices.iter_mut().filter(|v| v.on) {
            let c = &self.channels[usize::from(v.channel)];
            let cv = f32::from(c.volume) / 127.0;
            let ex = f32::from(c.expression) / 127.0;
            let g = v.gain * cv * cv * ex * ex * self.master;
            let pan = f32::from(c.pan) / 127.0;
            #[allow(clippy::approx_constant)]
            let angle = pan * 1.570_796_3f32;
            let (left, right) = (g * angle.cos(), g * angle.sin());
            let e = v.envelope;
            let frames = v.wave.pcm.len();
            for out in mix.as_chunks_mut::<2>().0 {
                match v.stage {
                    Stage::Attack => {
                        v.level += per / e.attack.max(0.001);
                        if v.level >= 1.0 {
                            v.level = 1.0;
                            v.stage = Stage::Decay;
                        }
                    }
                    Stage::Decay => {
                        if e.decay > 0.001 && v.level > e.sustain {
                            v.level -= per / e.decay;
                        }
                        if v.level <= e.sustain || e.decay <= 0.001 {
                            if e.sustain > 0.0 {
                                v.level = e.sustain.min(1.0);
                            }
                            v.stage = Stage::Sustain;
                        }
                    }
                    Stage::Release => {
                        v.level -= per / e.release.max(0.005);
                        if v.level <= 0.0 {
                            v.on = false;
                            break;
                        }
                    }
                    Stage::Sustain => {}
                }
                let i = v.position as usize;
                if (i + 1 >= frames && v.wave.looped.is_none()) || i >= frames {
                    v.on = false;
                    break;
                }
                let frac = (v.position - i as f64) as f32;
                let a = f32::from(v.wave.pcm[i]);
                let b = v.wave.pcm.get(i + 1).map_or(a, |&b| b.into());
                let sample = (a + (b - a) * frac) * v.level;
                out[0] += sample * left;
                out[1] += sample * right;
                v.position += v.step;
                if let Some((start, len)) = v.wave.looped {
                    if v.position >= f64::from(start + len) {
                        v.position -= f64::from(len);
                    }
                }
            }
        }
        mix.map(|s| {
            let s = s * 0.5;
            self.peak = self.peak.max(s.abs());
            s.clamp(-32768.0, 32767.0) as i16
        })
    }

    /// Render what is due (at every message pump).
    pub fn pump(&mut self, segments: &[Segment]) {
        if self.out.is_null() || self.playing.is_empty() {
            return;
        }
        // About 120 ms queued.
        // SAFETY: the player's stream.
        while unsafe { c::rc_pcm_queued(self.out) } < RATE * 4 * 120 / 1000 {
            let mut i = 0;
            while i < self.playing.len() {
                if self.advance(segments, i, BLOCK) {
                    i += 1;
                } else {
                    let s = self.playing[i].segment;
                    self.stop(Some(s));
                }
            }
            let block = self.render();
            // SAFETY: the stream copies the block.
            unsafe {
                c::rc_pcm_put(self.out, block.as_ptr().cast(), size_of_val(&block) as u32);
            }
            if self.playing.is_empty() {
                break;
            }
        }
    }

    /// Play a segment now: a primary one replaces the primary playing, secondary ones play
    /// over it.
    pub fn play(&mut self, segments: &[Segment], segment: usize, secondary: bool) {
        if self.out.is_null() {
            // SAFETY: no requirements.
            unsafe {
                if c::rc_audio_open(RATE as i32, 2) {
                    self.out = c::rc_pcm_open(RATE as i32, 2, 16);
                }
            }
            self.channels = vec![SILENT_CHANNEL; CHANNELS];
        }
        if !secondary {
            let primary: Vec<usize> = self
                .playing
                .iter()
                .filter(|p| !p.secondary)
                .map(|p| p.segment)
                .collect();
            for s in primary {
                self.stop(Some(s));
            }
        }
        self.stop(Some(segment));
        if self.playing.len() == PLAYING {
            let first = self.playing[0].segment;
            self.stop(Some(first));
        }
        self.playing.push(Play {
            segment,
            secondary,
            tick: 0.0,
            next: 0,
            repeats_left: segments[segment].repeats,
        });
        // Events at time 0 (bands) at once.
        self.advance(segments, self.playing.len() - 1, 0);
    }

    /// Stop a segment (`None`: everything).
    pub fn stop(&mut self, segment: Option<usize>) {
        let mut i = 0;
        while i < self.playing.len() {
            let s = self.playing[i].segment;
            if segment.is_none_or(|x| x == s) {
                for v in self.voices.iter_mut().filter(|v| v.on && v.owner == s) {
                    v.stage = Stage::Release;
                }
                self.playing.swap_remove(i);
            } else {
                i += 1;
            }
        }
    }

    pub fn is_playing(&self, segment: usize) -> bool {
        self.playing.iter().any(|p| p.segment == segment)
    }

    /// Master volume in hundredths of a decibel (0 full, -10000 silent).
    pub fn set_volume(&mut self, hundredths: i32) {
        self.master = if hundredths <= -10000 {
            0.0
        } else {
            10f32.powf(hundredths as f32 / 2000.0)
        };
    }
}
