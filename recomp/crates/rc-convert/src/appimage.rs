// SPDX-License-Identifier: MIT
//! AppImages: a small program (the AppImage project's runtime), which mounts the SquashFS image
//! behind it and starts `AppRun` in there. After PkmnChannelRecomp's writer, with folders.
//!
//! The image is written as it comes, with nothing compressed, so that a large game need not be
//! in memory: the superblock's place, the files' data, the table of inodes, the folders' lists
//! and the table of owners; the superblock is filled in at the end. Tables are in blocks of 8 KiB
//! at most, each after its length (the top bit: not compressed).

use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, HashMap};
use std::io::{self, Seek, SeekFrom, Write};

use sha2::{Digest, Sha256};

const MAGIC: u32 = 0x7371_7368;
const SUPER: u64 = 96;
const BLOCK_LOG: u16 = 17;
const BLOCK: u64 = 1 << BLOCK_LOG;
const META: usize = 8192;
/// Nothing is compressed, no fragments, no extended attributes.
const FLAGS: u16 = 0x0001 | 0x0002 | 0x0008 | 0x0010 | 0x0100 | 0x0200 | 0x0800;
const NONE: u64 = u64::MAX;
/// In a data block's size: it is not compressed.
const PLAIN: u32 = 1 << 24;
const FOLDER: u16 = 1;
const FILE: u16 = 2;
/// A file's inode with room for a place beyond 4 GiB.
const LONG_FILE: u16 = 9;
/// A folder's inode with room for a long list.
const LONG_FOLDER: u16 = 8;
/// Entries behind one head of a folder's list.
const RUN: u32 = 256;

enum Node {
    File { mode: u16, at: u64, size: u32 },
    Folder(BTreeMap<String, Node>),
}

/// A table in its blocks.
#[derive(Default)]
struct Table {
    out: Vec<u8>,
    block: Vec<u8>,
}

impl Table {
    /// Where the next byte will be: its block's place in the table, and its own in the block.
    fn place(&self) -> (u32, u16) {
        (self.out.len() as u32, self.block.len() as u16)
    }

    fn push(&mut self, mut data: &[u8]) {
        while !data.is_empty() {
            let n = (META - self.block.len()).min(data.len());
            self.block.extend(&data[..n]);
            data = &data[n..];
            if self.block.len() == META {
                self.flush();
            }
        }
    }

    fn flush(&mut self) {
        if !self.block.is_empty() {
            self.out
                .extend((self.block.len() as u16 | 0x8000).to_le_bytes());
            self.out.append(&mut self.block);
        }
    }

    fn end(mut self) -> Vec<u8> {
        self.flush();
        self.out
    }
}

fn too_big() -> io::Error {
    io::Error::other("the image would exceed 4 GiB")
}

fn u32_of(n: u64) -> io::Result<u32> {
    u32::try_from(n).map_err(|_| too_big())
}

/// What every inode begins with: kind, mode, the owner and group (the first of the table), no
/// time, its number.
fn inode(kind: u16, mode: u16, number: u32) -> Vec<u8> {
    let mut out = Vec::new();
    for v in [kind, mode, 0, 0, 0, 0] {
        out.extend(v.to_le_bytes());
    }
    out.extend(number.to_le_bytes());
    out
}

/// Where an inode was written, for its folder's list.
struct Written {
    block: u32,
    offset: u16,
    number: u32,
    kind: u16,
}

#[derive(Default)]
struct Tables {
    inodes: Table,
    lists: Table,
    numbers: u32,
    /// Files from here on take the long inode.
    far: u64,
}

impl Tables {
    fn count(node: &Node) -> u32 {
        match node {
            Node::File { .. } => 1,
            Node::Folder(entries) => 1 + entries.values().map(Self::count).sum::<u32>(),
        }
    }

    /// Write `node` and all below it; `parent` is its folder's number.
    fn node(&mut self, node: &Node, parent: u32) -> io::Result<Written> {
        match node {
            &Node::File { mode, at, size } => {
                self.numbers += 1;
                let (block, offset) = self.inodes.place();
                let far = at >= self.far;
                let mut out = inode(if far { LONG_FILE } else { FILE }, mode, self.numbers);
                // Where its data begins and its size, no fragment, then the sizes of its blocks.
                if far {
                    out.extend(at.to_le_bytes());
                    out.extend(u64::from(size).to_le_bytes());
                    out.extend(0u64.to_le_bytes()); // no holes
                    for v in [1, u32::MAX, 0, u32::MAX] {
                        out.extend(v.to_le_bytes());
                    }
                } else {
                    for v in [at as u32, u32::MAX, 0, size] {
                        out.extend(v.to_le_bytes());
                    }
                }
                let mut left = u64::from(size);
                while left > 0 {
                    let n = left.min(BLOCK);
                    out.extend((n as u32 | PLAIN).to_le_bytes());
                    left -= n;
                }
                self.inodes.push(&out);
                Ok(Written {
                    block,
                    offset,
                    number: self.numbers,
                    kind: FILE,
                })
            }
            Node::Folder(entries) => {
                // A folder's number comes before those below it, which name it as theirs.
                self.numbers += 1;
                let number = self.numbers;
                let below = entries
                    .iter()
                    .map(|(name, n)| Ok((name, self.node(n, number)?)))
                    .collect::<io::Result<Vec<_>>>()?;
                let mut list = Vec::new();
                let mut run: Option<(u32, u32, usize, u32)> = None;
                for (name, child) in &below {
                    // One head for entries whose inodes share a block and have numbers near.
                    let fits = run.is_some_and(|(block, first, _, count)| {
                        block == child.block
                            && count < RUN
                            && i16::try_from(i64::from(child.number) - i64::from(first)).is_ok()
                    });
                    if !fits {
                        run = Some((child.block, child.number, list.len(), 0));
                        for v in [0, child.block, child.number] {
                            list.extend(v.to_le_bytes());
                        }
                    }
                    let Some((_, first, head, count)) = run.as_mut() else {
                        continue;
                    };
                    // The head holds the number of its entries, less one.
                    list[*head..*head + 4].copy_from_slice(&count.to_le_bytes());
                    *count += 1;
                    list.extend(child.offset.to_le_bytes());
                    list.extend(
                        ((i64::from(child.number) - i64::from(*first)) as i16).to_le_bytes(),
                    );
                    list.extend(child.kind.to_le_bytes());
                    list.extend((name.len() as u16 - 1).to_le_bytes());
                    list.extend(name.bytes());
                }
                let (list_block, list_offset) = self.lists.place();
                self.lists.push(&list);
                let (block, offset) = self.inodes.place();
                let folders = below.iter().filter(|b| b.1.kind == FOLDER).count() as u32;
                let mut out = inode(LONG_FOLDER, 0o755, number);
                // Links, the list's size and three, its block, the folder above, no index, its
                // place in the block, no attributes.
                out.extend((2 + folders).to_le_bytes());
                out.extend(u32_of(list.len() as u64 + 3)?.to_le_bytes());
                out.extend(list_block.to_le_bytes());
                out.extend(parent.to_le_bytes());
                out.extend(0u16.to_le_bytes());
                out.extend(list_offset.to_le_bytes());
                out.extend(u32::MAX.to_le_bytes());
                self.inodes.push(&out);
                Ok(Written {
                    block,
                    offset,
                    number,
                    kind: FOLDER,
                })
            }
        }
    }
}

/// Writes an AppImage to `out`.
pub struct AppImageWriter<W: Write + Seek> {
    out: W,
    /// The image's start in the file: the runtime's size.
    start: u64,
    /// Bytes of the image so far.
    pos: u64,
    root: BTreeMap<String, Node>,
    /// Where each content already is: files the installs share are stored once.
    stored: HashMap<[u8; 32], u64>,
    far: u64,
}

impl<W: Write + Seek> AppImageWriter<W> {
    pub fn new(runtime: &[u8], mut out: W) -> io::Result<Self> {
        out.write_all(runtime)?;
        out.write_all(&[0; SUPER as usize])?;
        Ok(AppImageWriter {
            out,
            start: runtime.len() as u64,
            pos: SUPER,
            root: BTreeMap::new(),
            stored: HashMap::new(),
            far: u64::from(u32::MAX),
        })
    }

    /// The folder of `path`'s names, made where missing.
    fn folder<'a>(
        mut at: &'a mut BTreeMap<String, Node>,
        path: &str,
    ) -> io::Result<&'a mut BTreeMap<String, Node>> {
        for name in path.split('/').filter(|n| !n.is_empty()) {
            let next = at
                .entry(name.to_string())
                .or_insert_with(|| Node::Folder(BTreeMap::new()));
            at = match next {
                Node::Folder(entries) => entries,
                Node::File { .. } => return Err(io::Error::other(format!("{path}: a file"))),
            };
        }
        Ok(at)
    }

    /// A folder, which may stay empty.
    pub fn dir(&mut self, path: &str) -> io::Result<()> {
        Self::folder(&mut self.root, path).map(|_| ())
    }

    pub fn file(&mut self, path: &str, mode: u16, data: &[u8]) -> io::Result<()> {
        let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
        let size = u32_of(data.len() as u64)?;
        let at = match self.stored.entry(Sha256::digest(data).into()) {
            Entry::Occupied(e) => *e.get(),
            Entry::Vacant(e) => {
                let at = *e.insert(self.pos);
                self.out.write_all(data)?;
                self.pos += data.len() as u64;
                at
            }
        };
        Self::folder(&mut self.root, folder)?
            .insert(name.to_string(), Node::File { mode, at, size });
        Ok(())
    }

    /// Write the tables and the superblock; returns the output.
    pub fn finish(mut self) -> io::Result<W> {
        let root = Node::Folder(std::mem::take(&mut self.root));
        let count = Tables::count(&root);
        let mut tables = Tables {
            far: self.far,
            ..Tables::default()
        };
        // The root's folder above is none: one past the last number.
        let root = tables.node(&root, count + 1)?;
        let inode_table = self.pos;
        let mut after = tables.inodes.end();
        let list_table = inode_table + after.len() as u64;
        after.extend(tables.lists.end());
        let mut owners = Table::default();
        owners.push(&0u32.to_le_bytes());
        let owner_block = inode_table + after.len() as u64;
        after.extend(owners.end());
        let owner_table = inode_table + after.len() as u64;
        after.extend(owner_block.to_le_bytes());
        let end = inode_table + after.len() as u64;
        after.resize(after.len() + (end.next_multiple_of(4096) - end) as usize, 0);
        self.out.write_all(&after)?;

        let mut head = Vec::new();
        for v in [MAGIC, count, 0, BLOCK as u32, 0] {
            head.extend(v.to_le_bytes());
        }
        // A compressor that is not used, one owner, version 4.0.
        for v in [1, BLOCK_LOG, FLAGS, 1, 4, 0] {
            head.extend(v.to_le_bytes());
        }
        let root = u64::from(root.block) << 16 | u64::from(root.offset);
        for v in [
            root,
            end,
            owner_table,
            NONE,
            inode_table,
            list_table,
            NONE,
            NONE,
        ] {
            head.extend(v.to_le_bytes());
        }
        self.out.seek(SeekFrom::Start(self.start))?;
        self.out.write_all(&head)?;
        self.out.seek(SeekFrom::End(0))?;
        self.out.flush()?;
        Ok(self.out)
    }
}

/// A file of an AppImage's top folder.
pub struct File {
    pub name: String,
    pub mode: u16,
    pub data: Vec<u8>,
}

/// An AppImage written here with files only in its top folder (a template): its runtime and
/// its files.
pub fn open(image: &[u8]) -> Option<(&[u8], Vec<File>)> {
    let half = |b: &[u8], at: usize| Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?));
    let word = |b: &[u8], at: usize| Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?));
    let long = |b: &[u8], at: usize| Some(u64::from_le_bytes(b.get(at..at + 8)?.try_into().ok()?));
    // The runtime is a program, which ends with the table of its sections.
    if image.get(..4)? != b"\x7fELF" {
        return None;
    }
    let sections = usize::from(half(image, 0x3a)?) * usize::from(half(image, 0x3c)?);
    let (runtime, all) = image.split_at_checked(long(image, 0x28)? as usize + sections)?;
    if word(all, 0)? != MAGIC || half(all, 24)? & 3 != 3 {
        return None;
    }
    let table = |from: u64, to: u64| {
        let mut rest = all.get(from as usize..to as usize)?;
        let mut out = Vec::new();
        while rest.len() > 2 {
            let n = usize::from(half(rest, 0)? & 0x7fff);
            out.extend(rest.get(2..2 + n)?);
            rest = &rest[2 + n..];
        }
        Some(out)
    };
    let (inodes_at, lists_at) = (long(all, 64)?, long(all, 72)?);
    let inodes = table(inodes_at, lists_at)?;
    let lists = table(lists_at, long(all, long(all, 48)? as usize)?)?;
    // (Each block has its length before it in the image, but not here.)
    let place = |block: u64, offset: usize| block as usize / (META + 2) * META + offset;
    let root = long(all, 32)?;
    let node = inodes.get(place(root >> 16, (root & 0xffff) as usize)..)?;
    let size = word(node, 20)?.checked_sub(3)? as usize;
    let start = place(u64::from(word(node, 24)?), usize::from(half(node, 34)?));
    let list = lists.get(start..start + size)?;
    let (mut files, mut at) = (Vec::new(), 0);
    while at < list.len() {
        let (count, block) = (word(list, at)? + 1, word(list, at + 4)?);
        at += 12;
        for _ in 0..count {
            let offset = usize::from(half(list, at)?);
            let kind = half(list, at + 4)?;
            let n = usize::from(half(list, at + 6)?) + 1;
            let name = String::from_utf8(list.get(at + 8..at + 8 + n)?.to_vec()).ok()?;
            at += 8 + n;
            if kind != FILE {
                continue;
            }
            let node = inodes.get(place(u64::from(block), offset)..)?;
            let (from, size) = (word(node, 16)? as usize, word(node, 28)? as usize);
            files.push(File {
                name,
                mode: half(node, 2)?,
                data: all.get(from..from + size)?.to_vec(),
            });
        }
    }
    Some((runtime, files))
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    /// A program that only says where it ends.
    fn runtime() -> Vec<u8> {
        let mut r = vec![0; 200];
        r[..4].copy_from_slice(b"\x7fELF");
        r[0x28..0x30].copy_from_slice(&72u64.to_le_bytes());
        r[0x3a..0x3c].copy_from_slice(&64u16.to_le_bytes());
        r[0x3c..0x3e].copy_from_slice(&2u16.to_le_bytes());
        r
    }

    #[test]
    fn a_tree_is_written() {
        let large: Vec<u8> = (0..300_000).map(|i| (i % 251) as u8).collect();
        let mut w = AppImageWriter::new(&runtime(), Cursor::new(Vec::new())).unwrap();
        // As if 4 GiB were 200 000 bytes.
        w.far = 200_000;
        w.file("AppRun", 0o755, b"program").unwrap();
        w.file("library/a/game/large.bin", 0o644, &large).unwrap();
        w.dir("library/a/game/empty").unwrap();
        let size = w.pos;
        w.file("library/b/game/large.bin", 0o644, &large).unwrap();
        assert_eq!(w.pos, size);
        // Enough files for several blocks of inodes and heads of lists.
        for i in 0..700 {
            w.file(&format!("library/many/{i:04}"), 0o644, &[i as u8; 3])
                .unwrap();
        }
        let image = w.finish().unwrap().into_inner();
        let (r, files) = open(&image).unwrap();
        assert_eq!(r, runtime());
        assert_eq!(files.len(), 1);
        assert_eq!(
            (files[0].name.as_str(), files[0].mode, &files[0].data[..]),
            ("AppRun", 0o755, &b"program"[..])
        );
        // What others make of it, where there is who can.
        let folder = std::env::temp_dir().join(format!("cultures-sqfs-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("image"), &image[200..]).unwrap();
        let run = std::process::Command::new("unsquashfs")
            .args(["-no-xattrs", "-d"])
            .arg(folder.join("out"))
            .arg(folder.join("image"))
            .output();
        if let Ok(run) = run {
            let said = String::from_utf8_lossy(&run.stderr);
            assert!(run.status.success(), "{said}");
            let out = folder.join("out");
            assert!(std::fs::read(out.join("library/a/game/large.bin")).unwrap() == large);
            assert!(out.join("library/a/game/empty").is_dir());
            assert!(std::fs::read(out.join("library/b/game/large.bin")).unwrap() == large);
            assert_eq!(
                std::fs::read_dir(out.join("library/many")).unwrap().count(),
                700
            );
            assert_eq!(
                std::fs::read(out.join("library/many/0699")).unwrap(),
                [187; 3]
            );
        }
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
