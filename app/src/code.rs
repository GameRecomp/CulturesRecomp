// SPDX-License-Identifier: MIT
//! The native code of an install: lifted and compiled here on first use (Cranelift), and kept
//! for the next start.

use std::path::{Path, PathBuf};

use rc_convert::lift;
use rc_manifest::Manifest;
use rc_runtime::hostfs;

/// A file of an install, whatever the case of its name.
pub fn install_file(dir: &Path, name: &str) -> Option<PathBuf> {
    let root = dir.as_os_str().as_encoded_bytes();
    let path = hostfs::path(&hostfs::resolve(root, name.as_bytes(), false)?);
    path.is_file().then_some(path)
}

pub fn read(dir: &Path, name: &str) -> Option<Vec<u8>> {
    hostfs::read(&install_file(dir, name)?).ok()
}

/// Which game and build an install is.
pub struct Identity {
    pub manifest: Manifest,
    pub variant: String,
}

pub fn identify(dir: &Path) -> Result<Identity, String> {
    let manifests = lift::manifests()?;
    let (manifest, variant) = lift::identify(&manifests, &mut |name| read(dir, name))
        .ok_or_else(|| format!("no executable of a known build in {}", dir.display()))?;
    Ok(Identity {
        manifest: manifest.clone(),
        variant,
    })
}

#[cfg(not(target_os = "emscripten"))]
pub use compiled::native;

#[cfg(not(target_os = "emscripten"))]
mod compiled {
    use std::collections::BTreeSet;
    use std::path::Path;
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

    use rc_convert::lift::{self, Program};
    use rc_emit_native::{Compiled, Compiler, Options, Target};
    use rc_manifest::{Role, Treatment, sha256_hex};

    use super::{Identity, read};

    /// The binaries of an install that running `exe` needs: it and the DLLs lifted with it.
    fn needed(dir: &Path, id: &Identity, exe: &str) -> Vec<(rc_manifest::Binary, Vec<u8>)> {
        let mut seen = BTreeSet::new();
        let mut out = Vec::new();
        for b in &id.manifest.binaries {
            let wanted = matches!(b.role, Role::Library) || b.name.eq_ignore_ascii_case(exe);
            if b.treatment != Treatment::Lift || !wanted {
                continue;
            }
            // The build of this name the install has: by its hash.
            let Some(data) = read(dir, &b.name) else {
                continue;
            };
            if sha256_hex(&data) == b.sha256 && seen.insert(b.name.to_ascii_lowercase()) {
                out.push((b.clone(), data));
            }
        }
        out
    }

    /// Lift the program `exe` of an install.
    fn lift_program(
        binaries: Vec<(rc_manifest::Binary, Vec<u8>)>,
        game: &str,
    ) -> Result<Program, String> {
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
            .ok_or_else(|| "nothing to lift".to_string())
    }

    /// Compile a program for this machine, on all its cores.
    fn compile(p: &Program) -> Result<Vec<u8>, String> {
        let target = Target::host().ok_or("no native code for this machine")?;
        let compiler = Compiler::new(target, Options::default())
            .map_err(|e| e.to_string())?
            .with_flag_use(lift::flag_use(p));
        let entries: BTreeSet<u32> = p.functions.iter().map(|f| f.addr).collect();
        let n = p.functions.len();
        let threads = std::thread::available_parallelism().map_or(1, |t| t.get());
        let chunk = n.div_ceil(threads * 8).max(1);
        let next = AtomicUsize::new(0);
        let mut parts: Vec<(usize, Vec<Compiled>)> = std::thread::scope(|s| {
            let workers: Vec<_> = (0..threads)
                .map(|_| {
                    s.spawn(|| {
                        let mut out = Vec::new();
                        loop {
                            let at = next.fetch_add(chunk, Relaxed);
                            if at >= n {
                                return Ok(out);
                            }
                            let part = p.functions[at..(at + chunk).min(n)]
                                .iter()
                                .map(|f| compiler.compile(f, &entries).map_err(|e| e.to_string()))
                                .collect::<Result<Vec<_>, _>>()?;
                            out.push((at, part));
                        }
                    })
                })
                .collect();
            workers
                .into_iter()
                .map(|w| {
                    w.join()
                        .unwrap_or_else(|_| Err("a compiler thread failed".to_string()))
                })
                .collect::<Result<Vec<_>, String>>()
        })?
        .into_iter()
        .flatten()
        .collect();
        parts.sort_by_key(|p| p.0);
        let all: Vec<Compiled> = parts.into_iter().flat_map(|p| p.1).collect();
        rc_emit_native::link(target, &all, &p.modules).map_err(|e| e.to_string())
    }

    /// The program's own build, so that a new one compiles anew. A build of uncommitted
    /// sources has its file's time in it; any other is the same wherever it is copied, so that
    /// code prepared with it stays good.
    fn build_stamp() -> String {
        let hash = env!("RC_GIT_HASH");
        if !hash.ends_with("-dirty") && hash != "unknown" {
            return format!("{}/{hash}", env!("CARGO_PKG_VERSION"));
        }
        let file = std::env::current_exe().and_then(std::fs::metadata);
        let (len, time) = file.map_or((0, None), |m| (m.len(), m.modified().ok()));
        let time = time
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |t| t.as_nanos());
        format!(
            "{}/{}/{len}/{time}",
            env!("CARGO_PKG_VERSION"),
            env!("RC_GIT_HASH")
        )
    }

    /// The native code for running `exe` of the install in `dir`, from `cache` or made now.
    /// `bundled` holds code prepared with the program, `cache` what is made here.
    pub fn native(
        dir: &Path,
        id: &Identity,
        exe: &str,
        cache: &Path,
        bundled: Option<&Path>,
    ) -> Result<Vec<u8>, String> {
        let binaries = needed(dir, id, exe);
        if !binaries.iter().any(|b| b.0.name.eq_ignore_ascii_case(exe)) {
            return Err(format!(
                "{exe} of {} is not a build the program knows",
                dir.display()
            ));
        }
        let mut key = build_stamp();
        for b in &binaries {
            key.push_str(&b.0.sha256);
        }
        let name = format!("{}.bin", &sha256_hex(key.as_bytes())[..32]);
        let file = cache.join(&name);
        for place in bundled.map(|b| b.join(&name)).iter().chain([&file]) {
            if let Ok(blob) = std::fs::read(place) {
                return Ok(blob);
            }
        }
        eprintln!("preparing {exe} (once) ...");
        let start = std::time::Instant::now();
        let blob = compile(&lift_program(binaries, &id.manifest.game.id)?)?;
        eprintln!("prepared in {:.1} s", start.elapsed().as_secs_f32());
        // Written whole or not at all; without the file the next start compiles again.
        let part = file.with_extension("part");
        let _ = std::fs::create_dir_all(cache)
            .and_then(|()| std::fs::write(&part, &blob))
            .and_then(|()| std::fs::rename(&part, &file));
        Ok(blob)
    }
}
