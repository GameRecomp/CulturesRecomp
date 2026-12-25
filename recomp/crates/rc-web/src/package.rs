// SPDX-License-Identifier: MIT
//! A stored game as a download for another system (in the worker): the program as the site has
//! it, the game's files from the browser's storage beside it, and the game's code translated
//! here for that system. See `rc_convert::package`.

use std::collections::HashMap;
use std::io::{self, Seek, SeekFrom, Write};

use rc_convert::code::{self, PROGRAMS};
use rc_convert::lift::{self, Program, manifests};
use rc_convert::package::Package;
use rc_emit_native::{Compiler, Options, Target};
use wasm_bindgen::JsValue;

use crate::js::{self, Result};
use crate::store::{self, Writer};
use crate::worker::progress;

/// The systems a package can be made for, and what their code is translated for.
pub fn target(system: &str) -> Option<Target> {
    match system {
        "windows-x86_64" => Some(Target::X64Windows),
        "linux-x86_64" => Some(Target::X64SysV),
        "linux-arm64" => Some(Target::Arm64Linux),
        // Its second library, for x86-64 devices, takes a second set of code.
        "android" => Some(Target::Arm64Linux),
        // The program on Windows on ARM takes the same code as on Linux on ARM.
        "windows-arm64" => Some(Target::Arm64Linux),
        _ => None,
    }
}

fn failed(e: impl std::fmt::Display) -> JsValue {
    JsValue::from_str(&e.to_string())
}

/// The package file, written in larger pieces (each is a round trip).
struct Output {
    writer: Writer,
    buffer: Vec<u8>,
    /// The next byte's place, and the file's size.
    at: u64,
    size: u64,
}

impl Write for Output {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.buffer.extend_from_slice(data);
        self.at += data.len() as u64;
        self.size = self.size.max(self.at);
        if self.buffer.len() >= 8 << 20 {
            self.flush()?;
        }
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.writer.append(&self.buffer).map_err(io::Error::other)?;
        self.buffer.clear();
        Ok(())
    }
}

impl Seek for Output {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.flush()?;
        let at = match to {
            SeekFrom::Start(at) => i128::from(at),
            SeekFrom::End(d) => i128::from(self.size) + i128::from(d),
            SeekFrom::Current(d) => i128::from(self.at) + i128::from(d),
        };
        self.at = u64::try_from(at).map_err(io::Error::other)?;
        self.writer.seek(self.at);
        Ok(self.at)
    }
}

fn compile(target: Target, p: &Program) -> Result<Vec<u8>> {
    let compiler = Compiler::new(target, Options::default())
        .map_err(failed)?
        .with_flag_use(lift::flag_use(p));
    let entries = p.functions.iter().map(|f| f.addr).collect();
    let n = p.functions.len() as u64;
    let mut all = Vec::with_capacity(p.functions.len());
    for f in &p.functions {
        all.push(compiler.compile(f, &entries).map_err(failed)?);
        if all.len() % 200 == 0 {
            progress("compile", all.len() as u64, n);
        }
    }
    rc_emit_native::link(target, &all, &p.modules).map_err(failed)
}

/// Make the package of the stored game `key` for `system`, from the program in `template`; the
/// name of the file in the downloads folder.
pub async fn make(key: &str, system: &str, template: &str) -> Result<String> {
    let target = target(system).ok_or_else(|| failed("no package for this system"))?;
    let response = js::ask(&js_sys::global(), "fetch", &[template.into()]).await?;
    if !js::get(&response, "ok").is_truthy() {
        return Err(failed(format!("{template}: not on this site")));
    }
    let template = store::bytes(&response).await?;

    let games = store::games().await?;
    let info = store::info(&games, key).await?;
    let top = store::dir(&games, key, false).await?;
    let game = store::dir(&top, "game", false).await?;
    let mut programs = HashMap::new();
    for (path, _) in &info.files {
        let lower = path.to_ascii_lowercase();
        if lower.ends_with(".exe") || lower.ends_with(".dll") {
            let data = store::bytes(&store::blob(&game, path).await?).await?;
            programs.insert(lower, data);
        }
    }
    let manifests = manifests().map_err(failed)?;
    let manifest = manifests
        .iter()
        .find(|m| m.game.id == info.id)
        .ok_or_else(|| failed("a game the page does not know"))?;

    store::clear_downloads().await?;
    let folder = store::downloads().await?;
    let end = if template.starts_with(b"\x7fELF") {
        "AppImage"
    } else if system == "android" {
        "apk"
    } else {
        "zip"
    };
    let name = format!("cultures-{key}-{system}.{end}");
    let handle = store::file(&folder, &name, true).await?;
    let access = js::ask(&handle, "createSyncAccessHandle", &[]).await?;
    let output = Output {
        writer: Writer::new(access),
        buffer: Vec::new(),
        at: 0,
        size: 0,
    };
    let mut package = Package::new(&template, output).map_err(failed)?;

    let targets = if package.is_apk() {
        vec![Target::Arm64Linux, Target::X64SysV]
    } else {
        vec![target]
    };
    // The code, one blob for each program the install has.
    let stamp = code::stamp(env!("CARGO_PKG_VERSION"), env!("RC_GIT_HASH"));
    for exe in PROGRAMS {
        let mut read = |n: &str| {
            programs
                .get(&n.replace('\\', "/").to_ascii_lowercase())
                .cloned()
        };
        let binaries = code::needed(manifest, exe, &mut read);
        if !code::holds(&binaries, exe) {
            continue;
        }
        let names: Vec<String> = targets
            .iter()
            .map(|t| code::name(&stamp, t.name(), &binaries))
            .collect();
        progress("lift", 0, 1);
        let lifted = code::lift(binaries, &info.id).map_err(failed)?;
        for (&target, blob_name) in targets.iter().zip(names) {
            let blob = compile(target, &lifted)?;
            package
                .file(&format!("code/{blob_name}"), &blob)
                .map_err(failed)?;
        }
    }

    // The game, as the program's library has it.
    let library = format!("library/{key}/game");
    for dir in &info.dirs {
        package.dir(&format!("{library}/{dir}")).map_err(failed)?;
    }
    let total: u64 = info.files.iter().map(|f| f.1).sum();
    let mut done = 0;
    for (path, size) in &info.files {
        let blob = store::blob(&game, path).await?;
        let data = store::bytes(&blob).await?;
        package
            .file(&format!("{library}/{path}"), &data)
            .map_err(failed)?;
        done += size;
        progress("package", done, total);
    }
    let mut output = package.finish().map_err(failed)?;
    output.flush().map_err(failed)?;
    output.writer.close();
    Ok(name)
}
