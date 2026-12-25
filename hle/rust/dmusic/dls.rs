// SPDX-License-Identifier: MIT
//! DLS collections: what DirectMusic's synthesizer plays from.
//!
//! A collection holds instruments (bank and program), each with regions (key and velocity
//! ranges) that link to waves in the pool. A region's wave sample chunk (`wsmp`) gives the
//! unity note, fine tune, attenuation and loop, overriding the wave's own. Articulation
//! (`art1`, `art2`) gives the volume envelope; other modulation is not modelled.

use super::riff::{chunks, list_of, lists, u16_at, u32_at};
use std::sync::Arc;

#[derive(Clone)]
pub struct Wave {
    /// Mono 16-bit samples.
    pub pcm: Arc<[i16]>,
    pub rate: u32,
    /// MIDI note at which it plays at its own rate.
    pub unity: i32,
    /// Cents.
    pub fine: i32,
    /// From the attenuation.
    pub gain: f32,
    /// (start, length).
    pub looped: Option<(u32, u32)>,
}

pub struct Region {
    pub keys: (u8, u8),
    pub velocities: (u8, u8),
    /// The wave with the region's own sample settings applied.
    pub wave: Wave,
}

#[derive(Clone, Copy)]
pub struct Envelope {
    /// Seconds, and the sustain level 0..1.
    pub attack: f32,
    pub decay: f32,
    pub sustain: f32,
    pub release: f32,
}

pub struct Instrument {
    /// DLS `ulBank`: drum flag, CC0 << 8, CC32.
    pub bank: u32,
    pub program: u32,
    pub regions: Vec<Region>,
    pub envelope: Envelope,
}

impl Instrument {
    pub fn region_for(&self, key: i32, velocity: u8) -> Option<&Region> {
        self.regions.iter().find(|r| {
            key >= r.keys.0.into()
                && key <= r.keys.1.into()
                && velocity >= r.velocities.0
                && velocity <= r.velocities.1
        })
    }
}

#[derive(Default)]
pub struct Collection {
    pub instruments: Vec<Arc<Instrument>>,
}

#[derive(Clone, Copy)]
struct SampleSettings {
    unity: u16,
    fine: i16,
    gain: f32,
    looped: Option<(u32, u32)>,
}

fn sample_settings(b: &[u8]) -> Option<SampleSettings> {
    if b.len() < 20 {
        return None;
    }
    let size = u32_at(b, 0) as usize;
    let attenuation = u32_at(b, 8) as i32; // relative gain units: 1/655360 dB
    let looped = (u32_at(b, 16) != 0 && size + 16 <= b.len())
        .then(|| (u32_at(b, size + 8), u32_at(b, size + 12)));
    Some(SampleSettings {
        unity: u16_at(b, 4),
        fine: u16_at(b, 6) as i16,
        gain: 10f32.powf(attenuation as f32 / 655360.0 / 20.0),
        looped,
    })
}

struct PoolWave {
    pcm: Option<Arc<[i16]>>,
    rate: u32,
    settings: Option<SampleSettings>,
    /// Within the pool list, for the cue table.
    offset: usize,
}

fn parse_wave(inner: &[u8], offset: usize) -> PoolWave {
    let mut w = PoolWave {
        pcm: None,
        rate: 0,
        settings: None,
        offset,
    };
    let (mut channels, mut bits) = (1, 16);
    for (id, b) in chunks(inner) {
        match &id {
            b"fmt " if b.len() >= 16 => {
                channels = usize::from(u16_at(b, 2));
                w.rate = u32_at(b, 4);
                bits = usize::from(u16_at(b, 14));
            }
            b"wsmp" => w.settings = sample_settings(b),
            b"data" => {
                let frame = channels * (bits / 8);
                if frame != 0 {
                    // The first channel.
                    w.pcm = Some(
                        b.chunks_exact(frame)
                            .map(|s| {
                                if bits == 8 {
                                    (i16::from(s[0]) - 128) * 256
                                } else {
                                    u16_at(s, 0) as i16
                                }
                            })
                            .collect(),
                    );
                }
            }
            _ => {}
        }
    }
    w
}

/// Volume envelope from connection blocks (DLS 1 `art1`, DLS 2 `art2`).
fn parse_articulation(b: &[u8], envelope: &mut Envelope) {
    if b.len() < 8 {
        return;
    }
    let (size, n) = (u32_at(b, 0) as usize, u32_at(b, 4) as usize);
    for i in 0..n {
        let at = size + 12 * i;
        if at + 12 > b.len() {
            break;
        }
        let (source, control, destination) = (u16_at(b, at), u16_at(b, at + 2), u16_at(b, at + 4));
        let scale = u32_at(b, at + 8) as i32;
        if source != 0 || control != 0 {
            continue; // modulated by something: not modelled
        }
        let seconds = if scale == i32::MIN {
            0.0
        } else {
            2f32.powf(scale as f32 / (1200.0 * 65536.0))
        };
        match destination {
            0x206 => envelope.attack = seconds,
            0x207 => envelope.decay = seconds,
            0x209 => envelope.release = seconds,
            0x20a => envelope.sustain = scale as f32 / 65536.0 / 1000.0,
            _ => {}
        }
    }
}

struct RawRegion {
    keys: (u8, u8),
    velocities: (u8, u8),
    settings: Option<SampleSettings>,
    wave_index: usize,
}

fn parse_region(inner: &[u8]) -> RawRegion {
    let mut r = RawRegion {
        keys: (0, 127),
        velocities: (0, 127),
        settings: None,
        wave_index: 0,
    };
    for (id, b) in chunks(inner) {
        match &id {
            b"rgnh" if b.len() >= 8 => {
                r.keys = (u16_at(b, 0) as u8, u16_at(b, 2) as u8);
                r.velocities = (u16_at(b, 4) as u8, u16_at(b, 6) as u8);
                if r.velocities.1 == 0 {
                    r.velocities.1 = 127;
                }
            }
            b"wsmp" => r.settings = sample_settings(b),
            b"wlnk" if b.len() >= 12 => r.wave_index = u32_at(b, 8) as usize,
            _ => {}
        }
    }
    r
}

struct RawInstrument {
    bank: u32,
    program: u32,
    envelope: Envelope,
    regions: Vec<RawRegion>,
}

fn parse_instrument(inner: &[u8]) -> RawInstrument {
    let mut i = RawInstrument {
        bank: 0,
        program: 0,
        envelope: Envelope {
            attack: 0.0,
            decay: 0.0,
            sustain: 1.0,
            release: 0.05,
        },
        regions: Vec::new(),
    };
    for (id, b) in chunks(inner) {
        if &id == b"insh" && b.len() >= 12 {
            i.bank = u32_at(b, 4);
            i.program = u32_at(b, 8);
        } else if let Some((kind, list)) = (&id == b"LIST").then(|| list_of(b)).flatten() {
            match &kind {
                b"lrgn" => i.regions.extend(
                    lists(list)
                        .filter(|l| &l.0 == b"rgn " || &l.0 == b"rgn2")
                        .map(|l| parse_region(l.1)),
                ),
                b"lart" | b"lar2" => {
                    for (id, b) in chunks(list) {
                        if &id == b"art1" || &id == b"art2" {
                            parse_articulation(b, &mut i.envelope);
                        }
                    }
                }
                _ => {}
            }
        }
    }
    i
}

impl Collection {
    /// Parse a collection from memory; `None` if it is not one.
    pub fn load(data: &[u8]) -> Option<Collection> {
        if data.len() < 12 || &data[..4] != b"RIFF" || &data[8..12] != b"DLS " {
            return None;
        }
        let end = (u32_at(data, 4) as usize + 8).min(data.len()).max(12);
        let mut instruments = Vec::new();
        let mut waves = Vec::new();
        let mut cues: Vec<u32> = Vec::new();
        for (id, b) in chunks(&data[12..end]) {
            if &id == b"ptbl" && b.len() >= 8 {
                let size = u32_at(b, 0) as usize;
                let n = (u32_at(b, 4) as usize).min(b.len() / 4);
                cues = (0..n).map(|i| u32_at(b, size + 4 * i)).collect();
            } else if let Some((kind, list)) = (&id == b"LIST").then(|| list_of(b)).flatten() {
                // Offsets in the cue table count from the start of the pool's list data.
                let mut offset = 0;
                for (id, inner) in chunks(list) {
                    let at = offset;
                    offset += 8 + inner.len() + (inner.len() & 1);
                    let Some((t, inner)) = (&id == b"LIST").then(|| list_of(inner)).flatten()
                    else {
                        continue;
                    };
                    if &kind == b"lins" && &t == b"ins " {
                        instruments.push(parse_instrument(inner));
                    } else if &kind == b"wvpl" && &t == b"wave" {
                        waves.push(parse_wave(inner, at));
                    }
                }
            }
        }
        let instruments = instruments
            .into_iter()
            .map(|i| {
                let regions = i.regions.iter().filter_map(|r| {
                    // The wave by its cue (offset in the pool), else by its index.
                    let w = cues
                        .get(r.wave_index)
                        .and_then(|&cue| waves.iter().find(|w| w.offset == cue as usize))
                        .or_else(|| waves.get(r.wave_index))?;
                    let pcm = w.pcm.clone()?;
                    let settings = r.settings.or(w.settings);
                    let frames = pcm.len() as u64;
                    Some(Region {
                        keys: r.keys,
                        velocities: r.velocities,
                        wave: Wave {
                            pcm,
                            rate: if w.rate != 0 { w.rate } else { 22050 },
                            unity: settings.map_or(60, |s| s.unity.into()),
                            fine: settings.map_or(0, |s| s.fine.into()),
                            gain: settings.map_or(1.0, |s| s.gain),
                            looped: settings.and_then(|s| s.looped).filter(|&(start, len)| {
                                len > 0 && u64::from(start) + u64::from(len) <= frames
                            }),
                        },
                    })
                });
                Arc::new(Instrument {
                    bank: i.bank,
                    program: i.program,
                    regions: regions.collect(),
                    envelope: i.envelope,
                })
            })
            .collect();
        Some(Collection { instruments })
    }

    /// The instrument for a DirectMusic patch (MSB << 16 | LSB << 8 | program, 0x80000000 for
    /// drums).
    pub fn find(&self, patch: u32) -> Option<&Arc<Instrument>> {
        let drum = patch & 0x8000_0000;
        let bank = drum | ((patch >> 16) & 0x7f) << 8 | ((patch >> 8) & 0x7f);
        let program = patch & 0x7f;
        let same = || {
            self.instruments
                .iter()
                .filter(move |i| i.program & 0x7f == program)
        };
        same()
            .find(|i| i.bank == bank)
            .or_else(|| same().find(|i| i.bank & 0x8000_0000 == drum))
    }
}
