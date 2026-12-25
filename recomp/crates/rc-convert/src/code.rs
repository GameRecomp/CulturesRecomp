// SPDX-License-Identifier: MIT
//! The native code of one program of an install: what it is made of, and the name it is kept
//! under. The program (on first use) and the web page (for a package) both make it, and must
//! agree on the name.

use std::collections::BTreeSet;

use rc_manifest::{Binary, Manifest, Role, Treatment, sha256_hex};

use crate::Error;
use crate::lift::{self, Program};

/// The programs of an install that are played: the game, its multiplayer and its editor, as far
/// as the install has them.
pub const PROGRAMS: [&str; 6] = [
    "Cultures.exe",
    "Cultures2.exe",
    "Cultures2MP.exe",
    "Game.exe",
    "GameMp.exe",
    "Editor.exe",
];

/// A binary of an install with its contents.
pub type Loaded = (Binary, Vec<u8>);

/// The binaries that running `exe` needs: it and the DLLs lifted with it, each the build of
/// that name the install has (by its hash). `read(name)` returns a file of the install.
pub fn needed(
    manifest: &Manifest,
    exe: &str,
    read: &mut dyn FnMut(&str) -> Option<Vec<u8>>,
) -> Vec<Loaded> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for b in &manifest.binaries {
        let wanted = matches!(b.role, Role::Library) || b.name.eq_ignore_ascii_case(exe);
        if b.treatment != Treatment::Lift || !wanted {
            continue;
        }
        let Some(data) = read(&b.name) else {
            continue;
        };
        if sha256_hex(&data) == b.sha256 && seen.insert(b.name.to_ascii_lowercase()) {
            out.push((b.clone(), data));
        }
    }
    out
}

/// Whether `binaries` hold `exe` itself.
pub fn holds(binaries: &[Loaded], exe: &str) -> bool {
    binaries.iter().any(|b| b.0.name.eq_ignore_ascii_case(exe))
}

/// What names a clean build of the program: its version and the revision it was built from.
pub fn stamp(version: &str, revision: &str) -> String {
    format!("{version}/{revision}")
}

/// The file name of the code made of `binaries` for `target` (rc-emit-native's name of it) by
/// the program built as `stamp`.
pub fn name(stamp: &str, target: &str, binaries: &[Loaded]) -> String {
    let mut key = format!("{stamp}/{target}");
    for b in binaries {
        key.push_str(&b.0.sha256);
    }
    format!("{}.bin", &sha256_hex(key.as_bytes())[..32])
}

/// Lift the binaries of one program.
pub fn lift(binaries: Vec<Loaded>, game: &str) -> Result<Program, Error> {
    let manifests = lift::manifests()?;
    let mut loaded = Vec::new();
    for (b, data) in binaries {
        let known = lift::find(&manifests, &b.sha256, &|g| g == game);
        let mut l = lift::load(&data, &b.name, known, None, true)?;
        // The multiplayer and editor builds are programs of their own here.
        let not_library = l
            .known
            .as_mut()
            .filter(|k| !matches!(k.binary.role, Role::Library));
        if let Some(k) = not_library {
            k.binary.role = Role::Main;
        }
        loaded.push(l);
    }
    lift::programs(&loaded)?
        .pop()
        .ok_or_else(|| "nothing to lift".into())
}
