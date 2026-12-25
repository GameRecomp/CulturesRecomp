// SPDX-License-Identifier: MIT
//! A DirectMusic segment (RIFF `DMSG`) as a sorted list of events in music time (768 ticks a
//! quarter note), from its tracks:
//!
//! - tempo (`tetr`): ticks to samples;
//! - band (`DMBT`): per performance channel, an instrument of a DLS collection the band names by
//!   file (the games' own .dls files), with volume, pan and transpose;
//! - pattern (`DMPT`): notes on a grid, per part and variation, repeated over the segment's
//!   length; a variation is picked at random for each repetition, as DirectMusic does by
//!   default. The games' patterns use the fixed play mode only: a note's music value is its
//!   MIDI key (chord and scale mapping are not modelled);
//! - sequence (`seqt`): MIDI notes and controllers (volume, expression, pan).
//!
//! Chord, time-signature and other tracks change nothing here.

use super::dls::{Collection, Instrument};
use super::riff::{chunks, list_of, u16_at, u32_at};
use std::sync::Arc;

pub const PPQ: u32 = 768;
pub const CHANNELS: usize = 128;

/// Collections a band refers to by file name are looked up through this.
pub type Collections<'a> = dyn FnMut(&[u8]) -> Option<Arc<Collection>> + 'a;

pub enum Kind {
    NoteOn {
        key: u8,
        velocity: u8,
    },
    NoteOff {
        key: u8,
    },
    Instrument {
        instrument: Option<Arc<Instrument>>,
        transpose: i8,
        volume: Option<u8>,
        pan: Option<u8>,
    },
    Volume(u8),
    Pan(u8),
    Expression(u8),
}

pub struct Event {
    pub tick: u32,
    pub channel: u8,
    pub kind: Kind,
}

#[derive(Default)]
pub struct Segment {
    pub events: Vec<Event>,
    /// (tick, beats a minute).
    pub tempos: Vec<(u32, f64)>,
    pub length: u32,
    /// 0xffffffff: forever.
    pub repeats: u32,
    pub loop_start: u32,
    pub loop_end: u32,
}

/// A wide (UTF-16) string as ASCII.
fn ascii(b: &[u8]) -> Vec<u8> {
    b.as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes(*c))
        .take_while(|&c| c != 0)
        .map(|c| if c < 0x80 { c as u8 } else { b'_' })
        .collect()
}

/// The default chord DirectMusic uses without a chord track: C major 7 on the C major scale. A
/// music value of octave o lands in MIDI octave o - 1 (measured on the games' own segments
/// against the key ranges of their DLS instruments).
const CHORD_ROOT: i32 = -12;
const CHORD_PATTERN: u32 = 0x891;
const SCALE_PATTERN: u32 = 0xab5;

/// A pattern note's music value as a MIDI key (`MusicToMIDI` for one chord).
fn music_to_midi(v: u16, mode: u8) -> i32 {
    if mode <= 1 {
        return v.into(); // fixed, fixed to the key (C)
    }
    let v = i32::from(v);
    let (octave, chord_pos, scale_pos) = ((v >> 12) & 0xf, (v >> 8) & 0xf, (v >> 4) & 0xf);
    let mut accidental = v & 0xf;
    if accidental > 7 {
        accidental -= 16;
    }
    let tones: Vec<i32> = (0..24).filter(|i| CHORD_PATTERN >> i & 1 != 0).collect();
    let mut note = 12 * octave + if mode & 0x2 != 0 { CHORD_ROOT } else { 0 };
    if mode & 0x8 != 0 {
        let n = tones.len() as i32;
        note += tones[(chord_pos % n) as usize] + 12 * (chord_pos / n);
    }
    if mode & 0x4 != 0 {
        // Steps up the scale.
        for _ in 0..scale_pos {
            note += 1;
            while SCALE_PATTERN >> (note - CHORD_ROOT).rem_euclid(12) & 1 == 0 {
                note += 1;
            }
        }
    }
    note + accidental
}

struct Part<'a> {
    guid: &'a [u8],
    mode: u8,
    beats: u8,
    beat: u8,
    grids: u16,
    measures: u16,
    notes: &'a [u8],
}

/// The random numbers that pick pattern variations.
pub struct Variations(u32);

impl Default for Variations {
    fn default() -> Self {
        Variations(0x2545_f491)
    }
}

impl Variations {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }
}

struct Loader<'a, 'b> {
    segment: Segment,
    collections: &'a mut Collections<'b>,
    random: &'a mut Variations,
}

impl Loader<'_, '_> {
    fn add(&mut self, tick: u32, channel: u8, kind: Kind) {
        self.segment.events.push(Event {
            tick,
            channel,
            kind,
        });
    }

    fn band_instrument(&mut self, inner: &[u8], time: u32) {
        let mut bins: &[u8] = &[];
        let mut file = Vec::new();
        for (id, b) in chunks(inner) {
            if &id == b"bins" {
                bins = b;
            } else if &id == b"LIST" {
                if let Some((_, list)) = list_of(b).filter(|l| &l.0 == b"DMRF") {
                    for (id, b) in chunks(list) {
                        if &id == b"file" {
                            file = ascii(b);
                        }
                    }
                }
            }
        }
        if bins.len() < 36 {
            return;
        }
        let (patch, channel, flags) = (u32_at(bins, 0), u32_at(bins, 24), u32_at(bins, 28));
        let instrument = (flags & 0x1 != 0 && !file.is_empty())
            .then(|| {
                // DMUS_IO_INST_PATCH
                let base = file.rsplit(|&b| b == b'\\').next().unwrap_or(&file);
                (self.collections)(base)?.find(patch).cloned()
            })
            .flatten();
        let kind = Kind::Instrument {
            instrument,
            volume: (flags & 0x40 != 0 && bins[33] <= 127).then_some(bins[33]),
            pan: (flags & 0x20 != 0 && bins[32] <= 127).then_some(bins[32]),
            transpose: if flags & 0x80 != 0 {
                u16_at(bins, 34) as i8
            } else {
                0
            },
        };
        self.add(time, (channel as usize % CHANNELS) as u8, kind);
    }

    /// Walk the RIFF/LIST structure for bands: LIST lbnd (bdih/bd2h, RIFF DMBD > LIST lbil >
    /// LIST lbin).
    fn bands(&mut self, inner: &[u8], mut time: u32) {
        for (id, b) in chunks(inner) {
            if (&id == b"bdih" || &id == b"bd2h") && b.len() >= 4 {
                time = u32_at(b, 0);
            } else if &id == b"LIST" || &id == b"RIFF" {
                match list_of(b) {
                    Some((t, list)) if &t == b"lbin" => self.band_instrument(list, time),
                    Some((_, list)) => self.bands(list, time),
                    None => {}
                }
            }
        }
    }

    fn sequence(&mut self, inner: &[u8]) {
        for (id, b) in chunks(inner) {
            if &id != b"evtl" || b.len() < 4 {
                continue;
            }
            let size = u32_at(b, 0) as usize;
            if size < 17 {
                continue;
            }
            for e in b[4..].chunks_exact(size) {
                let tick = u32_at(e, 0).wrapping_add(u16_at(e, 12) as i16 as u32);
                let duration = u32_at(e, 4).max(1);
                let channel = (u32_at(e, 8) as usize % CHANNELS) as u8;
                let (status, d1, d2) = (e[14] & 0xf0, e[15], e[16]);
                if status == 0x90 && d2 != 0 {
                    self.add(
                        tick,
                        channel,
                        Kind::NoteOn {
                            key: d1,
                            velocity: d2,
                        },
                    );
                    self.add(
                        tick.wrapping_add(duration),
                        channel,
                        Kind::NoteOff { key: d1 },
                    );
                } else if status == 0xb0 {
                    match d1 {
                        7 => self.add(tick, channel, Kind::Volume(d2)),
                        10 => self.add(tick, channel, Kind::Pan(d2)),
                        11 => self.add(tick, channel, Kind::Expression(d2)),
                        _ => {}
                    }
                }
            }
        }
    }

    fn pattern(&mut self, inner: &[u8]) {
        let mut parts: Vec<Part> = Vec::new();
        let mut references: Vec<(&[u8], u32)> = Vec::new();
        let (mut beats, mut beat, mut grids, mut measures) = (4, 4, 4, 1);
        for (id, b) in chunks(inner) {
            if &id == b"ptnh" && b.len() >= 10 {
                (beats, beat) = (b[0], b[1]);
                grids = u16_at(b, 2);
                measures = u16_at(b, 8);
            } else if let Some((kind, list)) = (&id == b"LIST").then(|| list_of(b)).flatten() {
                if &kind == b"part" && parts.len() < 32 {
                    let mut header: Option<&[u8]> = None;
                    let mut notes: &[u8] = &[];
                    for (id, b) in chunks(list) {
                        if &id == b"prth" && b.len() > 150 {
                            header = Some(b);
                        } else if &id == b"note" {
                            notes = b;
                        }
                    }
                    if let Some(h) = header {
                        parts.push(Part {
                            beats: h[0],
                            beat: h[1],
                            grids: u16_at(h, 2),
                            guid: &h[132..148],
                            measures: u16_at(h, 148),
                            mode: h[150],
                            notes,
                        });
                    }
                } else if &kind == b"pref" {
                    for (id, b) in chunks(list) {
                        if &id == b"prfc" && b.len() >= 28 && references.len() < 32 {
                            references.push((&b[..16], u32_at(b, 24)));
                        }
                    }
                }
            }
        }
        for (guid, channel) in references {
            let Some(p) = parts.iter().find(|p| p.guid == guid) else {
                continue;
            };
            if p.notes.len() < 4 {
                continue;
            }
            let part_beats = if p.beats != 0 { p.beats } else { beats };
            let part_beat = if p.beat != 0 { p.beat } else { beat };
            let part_grids = if p.grids != 0 { p.grids } else { grids };
            let part_measures = if p.measures != 0 {
                p.measures
            } else {
                measures
            };
            let beat_ticks = PPQ * 4 / u32::from(if part_beat != 0 { part_beat } else { 4 });
            let length = u32::from(part_measures) * u32::from(part_beats) * beat_ticks;
            let size = u32_at(p.notes, 0) as usize;
            if length == 0 || size < 20 {
                continue;
            }
            let notes = || p.notes[4..].chunks_exact(size);
            // The variations that have notes.
            let used = notes().fold(0, |u, e| u | u32_at(e, 4));
            let choices: Vec<u32> = (0..32).filter(|v| used & (1 << v) != 0).collect();
            if choices.is_empty() {
                continue;
            }
            let channel = (channel as usize % CHANNELS) as u8;
            let g = u32::from(if part_grids != 0 { part_grids } else { 4 });
            for start in (0..self.segment.length).step_by(length as usize) {
                // A variation at random among those used.
                let variation = 1 << choices[self.random.next() as usize % choices.len()];
                for e in notes() {
                    if u32_at(e, 4) & variation == 0 {
                        continue;
                    }
                    let (grid, duration) = (u32_at(e, 0), u32_at(e, 8).max(1));
                    let offset = u16_at(e, 12) as i16;
                    let mode = if size > 21 && e[21] != 16 {
                        e[21]
                    } else {
                        p.mode
                    };
                    let midi = music_to_midi(u16_at(e, 14), mode);
                    let velocity = e[16];
                    let t = i64::from(start)
                        + i64::from(grid / g) * i64::from(beat_ticks)
                        + i64::from(grid % g) * i64::from(beat_ticks) / i64::from(g)
                        + i64::from(offset);
                    if t < 0 || t >= i64::from(self.segment.length) || !(0..=127).contains(&midi) {
                        continue;
                    }
                    let (tick, key) = (t as u32, midi as u8);
                    self.add(tick, channel, Kind::NoteOn { key, velocity });
                    self.add(tick.wrapping_add(duration), channel, Kind::NoteOff { key });
                }
            }
        }
    }

    fn tracks(&mut self, inner: &[u8]) {
        for (id, b) in chunks(inner) {
            if &id == b"tetr" && b.len() >= 4 {
                let size = u32_at(b, 0) as usize;
                if size < 12 {
                    continue;
                }
                for t in b[4..].chunks_exact(size) {
                    let mut bpm = [0; 8];
                    bpm.copy_from_slice(&t[4..12]);
                    let bpm = f64::from_le_bytes(bpm);
                    if bpm > 0.0 {
                        self.segment.tempos.push((u32_at(t, 0), bpm));
                    }
                }
            } else if &id == b"seqt" {
                self.sequence(b);
            } else if &id == b"RIFF" || &id == b"LIST" {
                match list_of(b) {
                    Some((t, list)) if &t == b"DMBT" => self.bands(list, 0),
                    Some((t, list)) if &t == b"pttn" => self.pattern(list),
                    Some((_, list)) => self.tracks(list),
                    None => {}
                }
            }
        }
    }
}

impl Segment {
    /// Parse a segment file; `None` if it is not one.
    pub fn load(
        data: &[u8],
        collections: &mut Collections,
        random: &mut Variations,
    ) -> Option<Segment> {
        if data.len() < 12 || &data[..4] != b"RIFF" || &data[8..12] != b"DMSG" {
            return None;
        }
        let mut segment = Segment::default();
        for (id, b) in chunks(&data[12..]) {
            if &id == b"segh" && b.len() >= 20 {
                segment.repeats = u32_at(b, 0);
                segment.length = u32_at(b, 4);
                segment.loop_start = u32_at(b, 12);
                segment.loop_end = u32_at(b, 16);
            }
        }
        if segment.length == 0 {
            segment.length = 4 * PPQ;
        }
        let mut loader = Loader {
            segment,
            collections,
            random,
        };
        for (id, b) in chunks(&data[12..]) {
            if &id == b"LIST" {
                if let Some((_, list)) = list_of(b).filter(|l| &l.0 == b"trkl") {
                    loader.tracks(list);
                }
            }
        }
        let mut segment = loader.segment;
        // At the same time: instruments, then note offs, then the rest.
        segment.events.sort_by_key(|e| {
            let order = match e.kind {
                Kind::Instrument { .. } => 0,
                Kind::NoteOff { .. } => 1,
                _ => 2,
            };
            (e.tick, order)
        });
        Some(segment)
    }
}
