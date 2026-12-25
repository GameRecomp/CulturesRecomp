// SPDX-License-Identifier: MIT
//! The games the user has added: unpacked from their installers into the program's own folder,
//! one for each game and language.

use std::fs;
use std::io::{BufReader, Write};
use std::path::{Path, PathBuf};

use rc_convert::install::Install;
use rc_convert::lift;

use crate::code;

/// Where the program keeps what it makes: `$CULTURES_HOME`, else the platform's per-user data
/// directory.
pub fn home() -> PathBuf {
    std::env::var_os("CULTURES_HOME")
        .map(PathBuf::from)
        .or_else(|| rc_platform::host::user_dir("culturesrecomp", "cultures"))
        .unwrap_or_else(|| PathBuf::from("cultures-data"))
}

#[cfg(not(target_os = "emscripten"))]
pub fn code_cache() -> PathBuf {
    home().join("code")
}

/// A game in the library.
#[derive(Clone)]
pub struct Entry {
    /// "northland-gog-de"
    pub name: String,
    pub game: String,
    pub variant: String,
    /// The install's files.
    pub dir: PathBuf,
}

/// The entries, by name. An install added from a folder is a `path` file naming it.
pub fn list() -> Vec<Entry> {
    let root = home().join("library");
    let mut out: Vec<Entry> = fs::read_dir(&root)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            let (game, variant) = name.split_once('-')?;
            let dir = match fs::read_to_string(e.path().join("path")) {
                Ok(p) => PathBuf::from(p.trim_end_matches(['\n', '\r'])),
                Err(_) => e.path().join("game"),
            };
            dir.is_dir().then(|| Entry {
                game: game.to_string(),
                variant: variant.to_string(),
                dir,
                name: name.clone(),
            })
        })
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// An entry by its name, or the first of a game.
pub fn find(name: &str) -> Option<Entry> {
    let all = list();
    let exact = all.iter().find(|e| e.name == name);
    exact
        .or_else(|| all.iter().find(|e| e.game == name))
        .cloned()
}

/// Writes an installer's files into a folder.
struct FileSink<'a> {
    root: &'a Path,
    file: Option<fs::File>,
    done: u64,
    total: u64,
    shown: u64,
    progress: &'a mut dyn FnMut(u64, u64),
}

impl FileSink<'_> {
    /// The path of an entry below the root; refused if it leads out of it.
    fn path(&self, name: &str) -> rc_media::Result<PathBuf> {
        let parts: Vec<&str> = name.split(['/', '\\']).filter(|p| !p.is_empty()).collect();
        if parts
            .iter()
            .any(|p| *p == ".." || *p == "." || p.contains(':'))
        {
            return Err(std::io::Error::other(format!("unsafe file name {name:?}")).into());
        }
        Ok(parts.iter().fold(self.root.to_path_buf(), |d, p| d.join(p)))
    }
}

impl rc_media::Sink for FileSink<'_> {
    fn dir(&mut self, path: &str) -> rc_media::Result<()> {
        fs::create_dir_all(self.path(path)?)?;
        Ok(())
    }
    fn begin(&mut self, path: &str, _size: u64) -> rc_media::Result<()> {
        let path = self.path(path)?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        self.file = Some(fs::File::create(path)?);
        Ok(())
    }
    fn write(&mut self, data: &[u8]) -> rc_media::Result<()> {
        if let Some(f) = &mut self.file {
            f.write_all(data)?;
        }
        self.done += data.len() as u64;
        if self.done - self.shown >= 4 << 20 {
            self.shown = self.done;
            (self.progress)(self.done, self.total);
        }
        Ok(())
    }
    fn end(&mut self) -> rc_media::Result<()> {
        self.file = None;
        Ok(())
    }
}

/// Add a game from a GOG installer, a zip of an installed copy, or an installed folder (which
/// stays where it is). `progress` hears the bytes done and to do.
pub fn add(source: &Path, progress: &mut dyn FnMut(u64, u64)) -> Result<Entry, String> {
    let root = home().join("library");
    let io = |e: std::io::Error| e.to_string();
    if source.is_dir() {
        let source = source.canonicalize().map_err(io)?;
        let id = code::identify(&source)?;
        let name = format!("{}-{}", id.manifest.game.id, id.variant);
        let at = root.join(&name);
        fs::create_dir_all(&at).map_err(io)?;
        let text = source.to_str().ok_or("the folder's name is not Unicode")?;
        fs::write(at.join("path"), text).map_err(io)?;
    } else {
        let file = fs::File::open(source).map_err(|e| format!("{}: {e}", source.display()))?;
        let manifests = lift::manifests()?;
        let mut install = Install::open(Box::new(BufReader::new(file)), &manifests)?;
        let name = format!("{}-{}", install.manifest.game.id, install.variant);
        let (_, files) = install.plan();
        // Unpacked beside its place and moved there when it is whole.
        let part = root.join(format!("{name}.part"));
        if part.exists() {
            fs::remove_dir_all(&part).map_err(io)?;
        }
        let game = part.join("game");
        fs::create_dir_all(&game).map_err(io)?;
        let mut sink = FileSink {
            root: &game,
            file: None,
            done: 0,
            total: files.iter().map(|f| f.1).sum(),
            shown: 0,
            progress,
        };
        install.files(&mut sink)?;
        let at = root.join(&name);
        if at.exists() {
            fs::remove_dir_all(&at).map_err(io)?;
        }
        fs::rename(&part, &at).map_err(io)?;
    }
    list()
        .into_iter()
        .max_by_key(|e| {
            let changed = fs::metadata(root.join(&e.name)).and_then(|m| m.modified());
            changed.ok()
        })
        .ok_or_else(|| "nothing was added".to_string())
}

/// Take a game out of the library. The files of a game added from a folder stay.
#[cfg(not(target_os = "emscripten"))]
pub fn remove(name: &str) -> Result<(), String> {
    let at = home().join("library").join(name);
    fs::remove_dir_all(&at).map_err(|e| format!("{}: {e}", at.display()))
}
