// SPDX-License-Identifier: MIT
//! RIFF chunks, as DLS collections and DirectMusic segments use them.

pub fn u16_at(b: &[u8], at: usize) -> u16 {
    b.get(at..at + 2)
        .map_or(0, |s| u16::from_le_bytes([s[0], s[1]]))
}

pub fn u32_at(b: &[u8], at: usize) -> u32 {
    b.get(at..at + 4)
        .map_or(0, |s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

/// The chunks of `data`: (id, body). A body that overruns is cut.
pub fn chunks(data: &[u8]) -> impl Iterator<Item = ([u8; 4], &[u8])> {
    let mut at = 0;
    std::iter::from_fn(move || {
        let head = data.get(at..at + 8)?;
        let id = [head[0], head[1], head[2], head[3]];
        let n = (u32_at(head, 4) as usize).min(data.len() - at - 8);
        let body = &data[at + 8..at + 8 + n];
        at += 8 + n + (n & 1);
        Some((id, body))
    })
}

/// A `LIST`'s (or `RIFF`'s) type and contents.
pub fn list_of(body: &[u8]) -> Option<([u8; 4], &[u8])> {
    let (t, inner) = body.split_at_checked(4)?;
    Some(([t[0], t[1], t[2], t[3]], inner))
}

/// The `LIST` chunks of `data`: (type, contents).
pub fn lists(data: &[u8]) -> impl Iterator<Item = ([u8; 4], &[u8])> {
    chunks(data)
        .filter(|c| &c.0 == b"LIST")
        .filter_map(|c| list_of(c.1))
}
