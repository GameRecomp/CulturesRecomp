// SPDX-License-Identifier: MIT
//! Resources of the loaded executable: the three-level directory (type, name, language) as the
//! image holds it in guest memory.

use crate::mem::{ld16, ld32};

/// How an entry is chosen in a directory.
#[derive(Clone, Copy)]
pub enum Key<'a> {
    Id(u32),
    /// Ignoring case.
    Name(&'a [u8]),
    First,
}

/// Whether the counted UTF-16 string at `at` is `name`.
fn name_is(at: u32, name: &[u8]) -> bool {
    usize::from(ld16(at)) == name.len()
        && name.iter().zip((0..).step_by(2)).all(|(&want, i)| {
            u8::try_from(ld16(at + 2 + i)).is_ok_and(|c| c.eq_ignore_ascii_case(&want))
        })
}

/// The offset field of the entry chosen in the directory at `dir` (offsets from `root`).
fn find(root: u32, dir: u32, key: Key) -> Option<u32> {
    let count = u32::from(ld16(dir + 12)) + u32::from(ld16(dir + 14));
    (0..count).map(|i| dir + 16 + 8 * i).find_map(|e| {
        let k = ld32(e);
        let hit = match key {
            Key::Name(n) => k & 0x8000_0000 != 0 && name_is(root + (k & 0x7fff_ffff), n),
            Key::Id(id) => k & 0x8000_0000 == 0 && k == id,
            Key::First => true,
        };
        hit.then(|| ld32(e + 4))
    })
}

/// The guest address and size of a resource of the image at `base`, in any language.
pub fn find_resource(base: u32, kind: u32, key: Key) -> Option<(u32, u32)> {
    let pe = base + ld32(base + 0x3c);
    let rva = ld32(pe + 24 + 96 + 2 * 8);
    if rva == 0 {
        return None;
    }
    let root = base + rva;
    let sub = |e: u32| (e & 0x8000_0000 != 0).then_some(root + (e & 0x7fff_ffff));
    let types = sub(find(root, root, Key::Id(kind))?)?;
    let names = sub(find(root, types, key)?)?;
    let e = find(root, names, Key::First)?;
    if e == 0 || e & 0x8000_0000 != 0 {
        return None;
    }
    Some((base + ld32(root + e), ld32(root + e + 4)))
}
