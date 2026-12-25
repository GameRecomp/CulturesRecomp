// SPDX-License-Identifier: MIT
//! The worker: what takes long or needs synchronous file access. It is asked
//! `{kind: "add", file}` or `{kind: "update", key}` and answers `{type: "progress", ...}` and
//! then `{type: "done", text}` or `{type: "error", text}`.

use std::collections::HashMap;
use std::io::{self, Read, Seek, SeekFrom};

use js_sys::Uint8Array;
use rc_convert::install::Install;
use rc_convert::lift::{Program, compile_wasm, lift_install, manifests};
use rc_convert::rc_manifest::Role;
use rc_convert::rc_media;
use wasm_bindgen::JsValue;

use crate::js::{self, Result};
use crate::store::{self, Info, Writer};

/// The version of the generated code: a stored game with another one is compiled again.
pub const CODE_VERSION: &str = env!("RC_CODE_VERSION");

const BLOCK: u64 = 4 << 20;

/// A `File` of the page, read in blocks with `FileReaderSync`.
struct BlobReader {
    reader: JsValue,
    blob: JsValue,
    size: u64,
    pos: u64,
    block: Vec<u8>,
    block_at: u64,
}

impl BlobReader {
    fn new(blob: JsValue) -> Result<BlobReader> {
        Ok(BlobReader {
            reader: js::new("FileReaderSync", &[])?,
            size: js::get(&blob, "size").as_f64().unwrap_or(0.0) as u64,
            blob,
            pos: 0,
            block: Vec::new(),
            block_at: 0,
        })
    }

    fn fill(&mut self, at: u64) -> Result<()> {
        let start = at - at % BLOCK;
        let end = self.size.min(start + BLOCK);
        let range = [(start as f64).into(), (end as f64).into()];
        let slice = js::call(&self.blob, "slice", &range)?;
        let buffer = js::call(&self.reader, "readAsArrayBuffer", &[slice])?;
        self.block = Uint8Array::new(&buffer).to_vec();
        self.block_at = start;
        if self.block.len() as u64 != end - start {
            return Err(JsValue::from_str("short read"));
        }
        Ok(())
    }
}

impl Read for BlobReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.pos >= self.size {
            return Ok(0);
        }
        let inside =
            self.pos >= self.block_at && self.pos < self.block_at + self.block.len() as u64;
        if !inside {
            self.fill(self.pos).map_err(|e| {
                io::Error::other(format!("reading the installer: {}", js::message(&e)))
            })?;
        }
        let at = (self.pos - self.block_at) as usize;
        let n = buf.len().min(self.block.len() - at);
        buf[..n].copy_from_slice(&self.block[at..at + n]);
        self.pos += n as u64;
        Ok(n)
    }
}

impl Seek for BlobReader {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let p = match to {
            SeekFrom::Start(p) => i128::from(p),
            SeekFrom::End(d) => i128::from(self.size) + i128::from(d),
            SeekFrom::Current(d) => i128::from(self.pos) + i128::from(d),
        };
        if p < 0 {
            return Err(io::Error::other("seek before the start"));
        }
        self.pos = p as u64;
        Ok(self.pos)
    }
}

fn post(members: &[(&str, JsValue)]) {
    let _ = js::call(&js_sys::global(), "postMessage", &[js::object(members)]);
}

pub(crate) fn progress(stage: &str, done: u64, total: u64) {
    post(&[
        ("type", "progress".into()),
        ("stage", stage.into()),
        ("done", (done as f64).into()),
        ("total", (total as f64).into()),
    ]);
}

/// The game's files into the access handles opened for them; writes are collected into larger
/// pieces (each is a round trip, and some browsers are slow with many small ones).
struct Sink {
    handles: HashMap<String, Writer>,
    current: String,
    buffer: Vec<u8>,
    written: u64,
    total: u64,
}

const PIECE: usize = 8 << 20;

fn media(e: String) -> rc_media::Error {
    rc_media::Error::Io(io::Error::other(e))
}

impl Sink {
    fn flush(&mut self) -> rc_media::Result<()> {
        let writer = self
            .handles
            .get_mut(&self.current)
            .ok_or_else(|| media(format!("unexpected file {}", self.current)))?;
        writer.append(&self.buffer).map_err(media)?;
        self.written += self.buffer.len() as u64;
        self.buffer.clear();
        progress("files", self.written, self.total);
        Ok(())
    }
}

impl rc_media::Sink for Sink {
    fn dir(&mut self, _path: &str) -> rc_media::Result<()> {
        Ok(())
    }

    fn begin(&mut self, path: &str, _size: u64) -> rc_media::Result<()> {
        self.current = path.to_string();
        self.buffer.clear();
        let writer = self
            .handles
            .get_mut(path)
            .ok_or_else(|| media(format!("unexpected file {path}")))?;
        writer.begin().map_err(media)
    }

    fn write(&mut self, data: &[u8]) -> rc_media::Result<()> {
        self.buffer.extend_from_slice(data);
        if self.buffer.len() >= PIECE {
            self.flush()?;
        }
        Ok(())
    }

    fn end(&mut self) -> rc_media::Result<()> {
        self.flush()
    }
}

/// The WebAssembly module of the main program (the player runs one program).
fn module(programs: &[Program]) -> Result<Vec<u8>> {
    let p = programs.first().ok_or("no program to compile")?;
    let n = p.functions.len() as u64;
    let mut done = 0;
    let module = compile_wasm(p, &mut |k| {
        done += k as u64;
        if done.is_multiple_of(200) {
            progress("compile", done, n);
        }
    })?;
    progress("compile", n, n);
    Ok(module)
}

/// Add the game in `file` (the page's `File`) to the storage.
async fn add(file: JsValue) -> Result<String> {
    let manifests = manifests()?;
    progress("identify", 0, 1);
    let mut install = Install::open(Box::new(BlobReader::new(file)?), &manifests)?;
    let id = install.manifest.game.id.clone();
    let title = install.manifest.game.title.clone();
    let variant = install.variant.clone();
    let key = format!("{id}-{variant}");
    let (dirs, files) = install.plan();

    progress("lift", 0, 1);
    let programs = install.programs(&manifests)?;
    let code = module(&programs)?;
    drop(programs);

    let games = store::games().await?;
    let _ = store::remove(&key).await;
    let top = store::dir(&games, &key, true).await?;
    let game = store::dir(&top, "game", true).await?;
    for d in &dirs {
        let (at, name) = store::parent_of(&game, d).await?;
        store::dir(&at, name, true).await?;
    }
    // Every file is created and opened first: the files are written synchronously, and opening
    // is not.
    let mut handles = HashMap::new();
    for (path, _) in &files {
        if handles.contains_key(path) {
            continue;
        }
        let (at, name) = store::parent_of(&game, path).await?;
        let handle = store::file(&at, name, true).await?;
        let access = js::ask(&handle, "createSyncAccessHandle", &[]).await?;
        handles.insert(path.clone(), Writer::new(access));
    }
    let mut sink = Sink {
        handles,
        current: String::new(),
        buffer: Vec::new(),
        written: 0,
        total: files.iter().map(|f| f.1).sum(),
    };
    let done = install.files(&mut sink);
    sink.handles.values_mut().for_each(Writer::close);
    done?;

    store::write(&top, "code.wasm", &code).await?;
    let info = Info {
        key,
        id,
        title: title.clone(),
        variant,
        code_version: CODE_VERSION.to_string(),
        dirs,
        files,
    };
    write_info(&top, &info).await?;
    Ok(title)
}

async fn write_info(top: &JsValue, info: &Info) -> Result<()> {
    let text = serde_json::to_vec(info).map_err(|e| JsValue::from_str(&e.to_string()))?;
    store::write(top, "info.json", &text).await
}

/// Compile a stored game's code again from its stored programs.
async fn update(key: &str) -> Result<String> {
    let games = store::games().await?;
    let mut info = store::info(&games, key).await?;
    let top = store::dir(&games, key, false).await?;
    let game = store::dir(&top, "game", false).await?;
    // The executables and DLLs, which is all the code is made from.
    let mut files = HashMap::new();
    for (path, _) in &info.files {
        let lower = path.to_ascii_lowercase();
        if lower.ends_with(".exe") || lower.ends_with(".dll") {
            let data = store::bytes(&store::blob(&game, path).await?).await?;
            files.insert(lower, data);
        }
    }
    progress("lift", 0, 1);
    let manifests = manifests()?;
    let mut read = |name: &str| {
        files
            .get(&name.replace('\\', "/").to_ascii_lowercase())
            .cloned()
    };
    let (id, variant, mut programs) = lift_install(&manifests, &mut read)?;
    let main = manifests
        .iter()
        .find(|m| m.game.id == id)
        .and_then(|m| {
            m.binaries
                .iter()
                .find(|b| matches!(b.role, Role::Main) && b.variants.contains(&variant))
        })
        .map(|b| b.name.to_ascii_lowercase());
    programs.sort_by_key(|p| Some(p.exe.to_ascii_lowercase()) != main);
    store::write(&top, "code.wasm", &module(&programs)?).await?;
    info.code_version = CODE_VERSION.to_string();
    write_info(&top, &info).await?;
    Ok(info.title)
}

async fn answer(request: JsValue) {
    let done = match js::get(&request, "kind").as_string().as_deref() {
        Some("add") => add(js::get(&request, "file")).await,
        Some("update") => update(&js::get(&request, "key").as_string().unwrap_or_default()).await,
        Some("package") => {
            let text = |k: &str| js::get(&request, k).as_string().unwrap_or_default();
            let keys: Vec<String> = text("keys").split(',').map(str::to_string).collect();
            crate::package::make(&keys, &text("system"), &text("template")).await
        }
        _ => Err(JsValue::from_str("an unknown request")),
    };
    let (kind, text) = match done {
        Ok(text) => ("done", text),
        Err(e) => ("error", js::message(&e)),
    };
    post(&[("type", kind.into()), ("text", text.into())]);
}

pub fn listen() {
    js::listen(&js_sys::global(), "message", |event| {
        wasm_bindgen_futures::spawn_local(answer(js::get(&event, "data")));
    });
    // The page asks only once it has heard this.
    post(&[("type", "ready".into())]);
}
