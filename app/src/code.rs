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

#[cfg(target_os = "ios")]
pub use compiled::in_program;
#[cfg(not(target_os = "emscripten"))]
pub use compiled::native;

#[cfg(not(target_os = "emscripten"))]
mod compiled {
    use std::collections::BTreeSet;
    use std::path::Path;
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

    use rc_convert::code as shared;
    use rc_convert::lift::{self, Program};
    use rc_emit_native::{Compiled, Compiler, Options, Target};

    use super::{Identity, read};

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
            return shared::stamp(env!("CARGO_PKG_VERSION"), hash);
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

    /// The binaries running `exe` of the install in `dir` needs, and the name of their code.
    fn wanted(
        dir: &Path,
        id: &Identity,
        exe: &str,
    ) -> Result<(Vec<shared::Loaded>, String), String> {
        let binaries = shared::needed(&id.manifest, exe, &mut |name| read(dir, name));
        if !shared::holds(&binaries, exe) {
            return Err(format!(
                "{exe} of {} is not a build the program knows",
                dir.display()
            ));
        }
        let host = Target::host().ok_or("no native code for this machine")?;
        let name = shared::name(&build_stamp(), host.name(), &binaries);
        Ok((binaries, name))
    }

    /// The room for the games' code in the iPhone's program, which the web page fills
    /// (`rc_convert::macho`): iOS runs no code that a program was not signed with. A game takes
    /// 6 to 8 MB, its multiplayer as much again.
    #[cfg(target_os = "ios")]
    const ROOM: usize = 64 << 20;

    #[cfg(target_os = "ios")]
    #[repr(C, align(16384))]
    struct Room([u8; ROOM]);

    #[cfg(target_os = "ios")]
    #[used]
    #[unsafe(link_section = "__TEXT,__rcode,regular,pure_instructions")]
    static CODE: Room = Room([0; ROOM]);

    /// The code for running `exe` that the page wrote into the program.
    #[cfg(target_os = "ios")]
    pub fn in_program(dir: &Path, id: &Identity, exe: &str) -> Result<&'static [u8], String> {
        let (_, name) = wanted(dir, id, exe)?;
        // The compiler must not take the section for the zeros it is built with.
        let room: &'static Room = std::hint::black_box(&CODE);
        rc_runtime::native::section_blob(&room.0, &name)
            .ok_or_else(|| format!("this app has no code for {exe}: make it anew on the web page"))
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
        let (binaries, name) = wanted(dir, id, exe)?;
        let file = cache.join(&name);
        for place in bundled.map(|b| b.join(&name)).iter().chain([&file]) {
            if let Ok(blob) = std::fs::read(place) {
                return Ok(blob);
            }
        }
        eprintln!("preparing {exe} (once) ...");
        let start = std::time::Instant::now();
        let lifted = shared::lift(binaries, &id.manifest.game.id).map_err(|e| e.to_string())?;
        let blob = compile(&lifted)?;
        eprintln!("prepared in {:.1} s", start.elapsed().as_secs_f32());
        // Written whole or not at all; without the file the next start compiles again.
        let part = file.with_extension("part");
        let _ = std::fs::create_dir_all(cache)
            .and_then(|()| std::fs::write(&part, &blob))
            .and_then(|()| std::fs::rename(&part, &file));
        Ok(blob)
    }
}
