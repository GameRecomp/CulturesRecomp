// SPDX-License-Identifier: MIT
//! The games stored in the origin's private file system: `games/<key>/` with `info.json`
//! (written last: it marks a complete game), `code.wasm` and the game's files below `game/`.

use js_sys::{AsyncIterator, Uint8Array};
use serde::{Deserialize, Serialize};
use wasm_bindgen::{JsCast, JsValue};

use crate::js::{self, Result};

#[derive(Serialize, Deserialize, Clone)]
pub struct Info {
    /// The directory's name: the game and its variant.
    pub key: String,
    pub id: String,
    pub title: String,
    pub variant: String,
    /// The version of the generator of the code.
    pub code_version: String,
    pub dirs: Vec<String>,
    pub files: Vec<(String, u64)>,
}

fn create() -> JsValue {
    js::object(&[("create", true.into())])
}

pub async fn games() -> Result {
    let storage = js::get(&js::global("navigator"), "storage");
    let root = js::ask(&storage, "getDirectory", &[]).await?;
    js::ask(&root, "getDirectoryHandle", &["games".into(), create()]).await
}

pub async fn dir(parent: &JsValue, name: &str, make: bool) -> Result {
    let options = js::object(&[("create", make.into())]);
    js::ask(parent, "getDirectoryHandle", &[name.into(), options]).await
}

pub async fn file(parent: &JsValue, name: &str, make: bool) -> Result {
    let options = js::object(&[("create", make.into())]);
    js::ask(parent, "getFileHandle", &[name.into(), options]).await
}

/// The directory of `path` (slash-separated) below `top`, and the path's last name.
pub async fn parent_of<'a>(top: &JsValue, path: &'a str) -> Result<(JsValue, &'a str)> {
    let mut at = top.clone();
    let mut parts = path.split('/').peekable();
    let mut name = "";
    while let Some(p) = parts.next() {
        if parts.peek().is_some() {
            at = dir(&at, p, true).await?;
        } else {
            name = p;
        }
    }
    Ok((at, name))
}

/// The `Blob` of a stored file.
pub async fn blob(top: &JsValue, path: &str) -> Result {
    let (at, name) = parent_of(top, path).await?;
    let handle = file(&at, name, false).await?;
    js::ask(&handle, "getFile", &[]).await
}

pub async fn bytes(blob: &JsValue) -> Result<Vec<u8>> {
    let buffer = js::ask(blob, "arrayBuffer", &[]).await?;
    Ok(Uint8Array::new(&buffer).to_vec())
}

/// Replace a file (in the worker, which has synchronous access handles).
pub async fn write(parent: &JsValue, name: &str, data: &[u8]) -> Result<()> {
    let handle = file(parent, name, true).await?;
    let access = js::ask(&handle, "createSyncAccessHandle", &[]).await?;
    let done = Writer::new(access).replace(data);
    done.map_err(|e| JsValue::from_str(&e))
}

const NO_ROOM: &str = "the browser has no room left for the game";

/// A synchronous access handle being filled.
pub struct Writer {
    access: JsValue,
    at: u64,
}

impl Writer {
    pub fn new(access: JsValue) -> Writer {
        Writer { access, at: 0 }
    }

    /// The next write goes to `at`.
    pub fn seek(&mut self, at: u64) {
        self.at = at;
    }

    pub fn begin(&mut self) -> std::result::Result<(), String> {
        self.at = 0;
        js::call(&self.access, "truncate", &[0.into()])
            .map(|_| ())
            .map_err(|e| js::message(&e))
    }

    pub fn append(&mut self, data: &[u8]) -> std::result::Result<(), String> {
        let array = Uint8Array::from(data);
        let mut done = 0;
        while done < data.len() {
            let options = js::object(&[("at", (self.at as f64).into())]);
            let rest = array.subarray(done as u32, data.len() as u32);
            let n = js::call(&self.access, "write", &[rest.into(), options])
                .map_err(|e| js::message(&e))?
                .as_f64()
                .unwrap_or(0.0) as usize;
            // A full quota shows as a write that stores nothing.
            if n == 0 {
                return Err(NO_ROOM.into());
            }
            done += n;
            self.at += n as u64;
        }
        Ok(())
    }

    fn replace(mut self, data: &[u8]) -> std::result::Result<(), String> {
        let done = self.begin().and_then(|()| self.append(data));
        self.close();
        done
    }

    pub fn close(&mut self) {
        let _ = js::call(&self.access, "flush", &[]);
        let _ = js::call(&self.access, "close", &[]);
    }
}

/// A handle left open would keep its file locked: whatever fails, it is closed.
impl Drop for Writer {
    fn drop(&mut self) {
        self.close();
    }
}

/// The folder of the packages made for downloading; only the newest is kept.
pub async fn downloads() -> Result {
    let storage = js::get(&js::global("navigator"), "storage");
    let root = js::ask(&storage, "getDirectory", &[]).await?;
    js::ask(&root, "getDirectoryHandle", &["downloads".into(), create()]).await
}

/// Delete the packages of before.
pub async fn clear_downloads() -> Result<()> {
    let storage = js::get(&js::global("navigator"), "storage");
    let root = js::ask(&storage, "getDirectory", &[]).await?;
    let options = js::object(&[("recursive", true.into())]);
    // There may be none.
    let _ = js::ask(&root, "removeEntry", &["downloads".into(), options]).await;
    Ok(())
}

/// The complete games among those with the ids `known`, by title. The storage belongs to the whole
/// origin: another converter's page on the same host keeps its games in the same place.
pub async fn list(known: &[&str]) -> Result<Vec<Info>> {
    let games = games().await?;
    let names: AsyncIterator = js::call(&games, "keys", &[])?.unchecked_into();
    let mut out = Vec::new();
    loop {
        let step = js::wait(names.next()?.into()).await?;
        if js::get(&step, "done").is_truthy() {
            break;
        }
        let Some(key) = js::get(&step, "value").as_string() else {
            continue;
        };
        if let Ok(info) = info(&games, &key).await
            && known.contains(&info.id.as_str())
        {
            out.push(info);
        }
    }
    out.sort_by(|a, b| (&a.title, &a.variant).cmp(&(&b.title, &b.variant)));
    Ok(out)
}

pub async fn info(games: &JsValue, key: &str) -> Result<Info> {
    let top = dir(games, key, false).await?;
    let data = bytes(&blob(&top, "info.json").await?).await?;
    serde_json::from_slice(&data).map_err(|e| JsValue::from_str(&e.to_string()))
}

pub async fn remove(key: &str) -> Result<()> {
    let games = games().await?;
    let options = js::object(&[("recursive", true.into())]);
    js::ask(&games, "removeEntry", &[key.into(), options]).await?;
    Ok(())
}
