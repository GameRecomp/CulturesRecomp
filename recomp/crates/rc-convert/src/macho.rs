// SPDX-License-Identifier: MIT
//! The iPhone and iPad app: the games' native code written into the program itself. iOS runs no
//! code that a program was not signed with, so the program reserves a section for it,
//! `__TEXT,__rcode` (zeros), which the page fills; the tool that installs the app (AltStore,
//! Sideloadly) signs the program with the code in it.
//!
//! The section: `RCCODES\0`, the number of blobs (u32), an entry for each (its name, 64 bytes
//! padded with zeros; its offset in the section and its length, u32 each), then the blobs, each
//! at a multiple of 64 bytes. Numbers are little-endian. `rc_runtime::native::section_blob`
//! reads it.

use crate::Error;

const SEGMENT: &[u8] = b"__TEXT";
const SECTION: &[u8] = b"__rcode";
const MAGIC: &[u8; 8] = b"RCCODES\0";
const ENTRY: usize = 72;
const NAME: usize = 64;
const ALIGN: usize = 64;

/// The file offset and size of the section for the code in a 64-bit Mach-O program.
pub fn room(program: &[u8]) -> Option<(usize, usize)> {
    const MH_MAGIC_64: u32 = 0xfeed_facf;
    const LC_SEGMENT_64: u32 = 0x19;
    let bytes = |at: usize, n: usize| program.get(at..at.checked_add(n)?);
    let u32_at = |at: usize| Some(u32::from_le_bytes(bytes(at, 4)?.try_into().ok()?));
    let u64_at = |at: usize| Some(u64::from_le_bytes(bytes(at, 8)?.try_into().ok()?));
    let name = |at: usize| {
        let n = bytes(at, 16)?;
        n.split(|&b| b == 0).next()
    };
    if u32_at(0)? != MH_MAGIC_64 {
        return None;
    }
    let mut at = 32;
    for _ in 0..u32_at(16)? {
        let (command, size) = (u32_at(at)?, u32_at(at + 4)? as usize);
        if command == LC_SEGMENT_64 && name(at + 8)? == SEGMENT {
            for i in 0..u32_at(at + 64)? as usize {
                let section = at + 72 + i * 80;
                if name(section)? == SECTION {
                    let size = usize::try_from(u64_at(section + 40)?).ok()?;
                    let offset = u32_at(section + 48)? as usize;
                    return (offset.checked_add(size)? <= program.len()).then_some((offset, size));
                }
            }
        }
        if size == 0 {
            return None;
        }
        at += size;
    }
    None
}

/// What blobs of these sizes take of the section.
pub fn needed(sizes: impl ExactSizeIterator<Item = usize>) -> usize {
    let head = (12 + sizes.len() * ENTRY).next_multiple_of(ALIGN);
    head + sizes.map(|n| n.next_multiple_of(ALIGN)).sum::<usize>()
}

/// Write `blobs` (name and contents) into the program's section.
pub fn fill(program: &mut [u8], blobs: &[(String, Vec<u8>)]) -> Result<(), Error> {
    let (offset, size) = room(program).ok_or("the program has no room for the games' code")?;
    if needed(blobs.iter().map(|b| b.1.len())) > size {
        return Err("too much code for one app: choose fewer games".into());
    }
    let section = &mut program[offset..offset + size];
    section.fill(0);
    section[..8].copy_from_slice(MAGIC);
    section[8..12].copy_from_slice(&(blobs.len() as u32).to_le_bytes());
    let mut at = (12 + blobs.len() * ENTRY).next_multiple_of(ALIGN);
    for (i, (name, blob)) in blobs.iter().enumerate() {
        if name.len() > NAME {
            return Err(format!("{name}: too long a name for code"));
        }
        let entry = 12 + i * ENTRY;
        section[entry..entry + name.len()].copy_from_slice(name.as_bytes());
        let place = entry + NAME;
        section[place..place + 4].copy_from_slice(&(at as u32).to_le_bytes());
        section[place + 4..place + 8].copy_from_slice(&(blob.len() as u32).to_le_bytes());
        section[at..at + blob.len()].copy_from_slice(blob);
        at = (at + blob.len()).next_multiple_of(ALIGN);
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A program of one segment, whose only section is the one for the code.
    pub(crate) fn program(room: usize) -> Vec<u8> {
        let mut b = vec![0u8; 32 + 72 + 80];
        let mut put = |at: usize, data: &[u8]| b[at..at + data.len()].copy_from_slice(data);
        put(0, &0xfeed_facf_u32.to_le_bytes());
        put(16, &1u32.to_le_bytes());
        put(32, &0x19u32.to_le_bytes());
        put(36, &152u32.to_le_bytes());
        put(40, SEGMENT);
        put(32 + 64, &1u32.to_le_bytes());
        put(32 + 72, SECTION);
        put(32 + 72 + 16, SEGMENT);
        put(32 + 72 + 40, &(room as u64).to_le_bytes());
        put(32 + 72 + 48, &184u32.to_le_bytes());
        b.resize(184 + room, 0);
        b
    }

    #[test]
    fn the_code_goes_into_the_section() {
        let mut p = program(4096);
        assert_eq!(room(&p), Some((184, 4096)));
        let blobs = [
            ("a.bin".to_string(), vec![7u8; 100]),
            ("b.bin".to_string(), vec![9u8; 10]),
        ];
        fill(&mut p, &blobs).unwrap();
        assert_eq!(p.len(), 184 + 4096);
        let s = &p[184..];
        assert_eq!(&s[..12], b"RCCODES\0\x02\0\0\0");
        let u32_at = |at: usize| u32::from_le_bytes(s[at..at + 4].try_into().unwrap()) as usize;
        for (i, (name, blob)) in blobs.iter().enumerate() {
            let entry = 12 + i * ENTRY;
            assert_eq!(&s[entry..entry + name.len()], name.as_bytes());
            let (at, len) = (u32_at(entry + NAME), u32_at(entry + NAME + 4));
            assert_eq!(at % ALIGN, 0);
            assert_eq!(&s[at..at + len], &blob[..]);
        }
        let large = [("a.bin".to_string(), vec![1u8; 5000])];
        assert!(fill(&mut p, &large).is_err());
        assert_eq!(room(&[0; 64]), None);
    }
}
