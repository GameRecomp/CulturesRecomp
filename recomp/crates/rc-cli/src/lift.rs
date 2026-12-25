// SPDX-License-Identifier: MIT
//! Which files `recomp lift` takes from an installed folder.

use rc_manifest::{Manifest, Role, Treatment};
use std::fs;
use std::path::{Path, PathBuf};

/// `name` in `dir`, matched without case.
fn find_file(dir: &Path, name: &str) -> Option<PathBuf> {
    fs::read_dir(dir)
        .ok()?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .find(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.eq_ignore_ascii_case(name))
        })
}

/// The game and variant an installed folder holds, by the hash of an executable (the main one
/// first). DLLs only as a last resort: the same `binkw32.dll` ships with several games.
fn identify_dir<'a>(ms: &'a [Manifest], dir: &Path) -> Option<(&'a Manifest, String)> {
    let rank = |r: Role| match r {
        Role::Main => 0,
        Role::Library => 2,
        _ => 1,
    };
    for pass in 0..3 {
        for m in ms {
            for b in m.binaries.iter().filter(|b| rank(b.role) == pass) {
                let Some(p) = find_file(dir, &b.name) else {
                    continue;
                };
                let Ok(sha) = rc_manifest::sha256_file(&p) else {
                    continue;
                };
                if sha == b.sha256 {
                    if let Some(v) = b.variants.first() {
                        return Some((m, v.clone()));
                    }
                }
            }
        }
    }
    None
}

/// The binaries in an installed folder that the manifest lifts for its variant.
fn liftable_in(ms: &[Manifest], dir: &Path) -> Result<Vec<PathBuf>, String> {
    let (m, variant) = identify_dir(ms, dir)
        .ok_or_else(|| format!("{}: no known executable in it", dir.display()))?;
    let mut files: Vec<PathBuf> = Vec::new();
    for b in m
        .binaries
        .iter()
        .filter(|b| b.treatment == Treatment::Lift && b.variants.contains(&variant))
    {
        if let Some(p) = find_file(dir, &b.name) {
            if !files.contains(&p) {
                files.push(p);
            }
        }
    }
    if files.is_empty() {
        return Err(format!("{}: nothing to lift", dir.display()));
    }
    Ok(files)
}

/// The FILEs with every folder replaced by the binaries in it that the manifest lifts.
pub(crate) fn expand(games: &Path, paths: &[PathBuf]) -> Result<Vec<PathBuf>, String> {
    if !paths.iter().any(|p| p.is_dir()) {
        return Ok(paths.to_vec());
    }
    let ms = rc_manifest::load_dir(games).map_err(|e| e.to_string())?;
    let mut files = Vec::new();
    for p in paths {
        if p.is_dir() {
            files.extend(liftable_in(&ms, p)?);
        } else {
            files.push(p.clone());
        }
    }
    Ok(files)
}
