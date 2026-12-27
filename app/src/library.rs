// SPDX-License-Identifier: MIT
//! The games there are to play, one for each game and language. Those prepared with the program
//! lie in `library/` beside it (`cultures add PATH --into DIR`) and stay; those added from the
//! program lie in its own folder and can be removed.
//!
//! The games and their languages share most of their files. A file unpacked here is kept once, in
//! `store/` by its hash, and every install that has it is a hard link to it; games only ever
//! write into the user directory. Removing an install removes its links, then what no other
//! install lists. Where the file system has no hard links, each install keeps its own copy.

use std::fs;
use std::io::{BufReader, Write};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use rc_convert::install::Install;
use rc_convert::{language, lift};

use crate::code;

/// Where the program keeps what it makes: `$CULTURES_HOME`, else the platform's per-user data
/// directory.
pub fn home() -> PathBuf {
    std::env::var_os("CULTURES_HOME")
        .map(PathBuf::from)
        .or_else(|| rc_platform::host::user_dir("culturesrecomp", "cultures"))
        .unwrap_or_else(|| PathBuf::from("cultures-data"))
}

#[cfg(not(any(target_os = "emscripten", target_os = "ios")))]
pub fn code_cache() -> PathBuf {
    home().join("code")
}

/// Copy what a package brought (listed in `list`: a line per file, its size and path; folders
/// end in `/`) below `to`, with `copy`; nothing where that list was copied before.
#[cfg(any(target_os = "android", test))]
fn unpack(
    list: &str,
    to: &Path,
    copy: &mut dyn FnMut(&str, &Path) -> std::io::Result<()>,
) -> std::io::Result<()> {
    let done = to.join("files.txt");
    if fs::read_to_string(&done).is_ok_and(|d| d == list) {
        return Ok(());
    }
    // Another game, or a copy that was cut short.
    let _ = fs::remove_dir_all(to);
    for line in list.lines() {
        let Some((size, path)) = line.split_once(' ') else {
            continue;
        };
        if path.split('/').any(|p| p == ".." || p.contains('\\')) || path.starts_with('/') {
            return Err(std::io::Error::other(format!(
                "{path}: not below the package"
            )));
        }
        let at = to.join(path);
        if path.ends_with('/') {
            fs::create_dir_all(&at)?;
            continue;
        }
        if let Some(folder) = at.parent() {
            fs::create_dir_all(folder)?;
        }
        copy(path, &at)?;
        if size.parse() != Ok(fs::metadata(&at)?.len()) {
            return Err(std::io::Error::other(format!("{path}: cut short")));
        }
    }
    fs::write(done, list)
}

/// On Android, the game that came in the package is copied out of it before the first start.
#[cfg(target_os = "android")]
pub fn unpack_package() {
    let Some(to) = bundle() else {
        return;
    };
    let temp = to.with_extension("list");
    let _ = fs::create_dir_all(home());
    let listed =
        rc_platform::host::copy_asset("files.txt", &temp).and_then(|()| fs::read_to_string(&temp));
    let _ = fs::remove_file(&temp);
    // A package without a game has no list.
    if let Ok(list) = listed {
        if let Err(e) = unpack(&list, &to, &mut rc_platform::host::copy_asset) {
            eprintln!("cultures: the game in the package: {e}");
        }
    }
}

/// Where games prepared with the program lie: `$CULTURES_BUNDLE`, else the program's folder
/// (on Android, where the package's was copied to; on iOS that is the app itself).
pub fn bundle() -> Option<PathBuf> {
    #[cfg(target_os = "android")]
    return Some(home().join("bundle"));
    #[cfg(not(target_os = "android"))]
    std::env::var_os("CULTURES_BUNDLE")
        .map(PathBuf::from)
        .or_else(|| Some(std::env::current_exe().ok()?.parent()?.to_path_buf()))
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
    /// Prepared with the program: not to be removed.
    pub bundled: bool,
}

/// The entries in `base`'s library. An install added from a folder is a `path` file naming it.
fn entries(base: &Path, bundled: bool) -> Vec<Entry> {
    fs::read_dir(base.join("library"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            let (game, variant) = name.split_once('-')?;
            if name.ends_with(".part") {
                return None;
            }
            let dir = match fs::read_to_string(e.path().join("path")) {
                Ok(p) => PathBuf::from(p.trim_end_matches(['\n', '\r'])),
                Err(_) => e.path().join("game"),
            };
            dir.is_dir().then(|| Entry {
                game: game.to_string(),
                variant: variant.to_string(),
                dir,
                bundled,
                name: name.clone(),
            })
        })
        .collect()
}

/// Every entry, by name: the program's own first, where both have one.
pub fn list() -> Vec<Entry> {
    let mut out = bundle().map_or_else(Vec::new, |b| entries(&b, true));
    for e in entries(&home(), false) {
        if !out.iter().any(|b| b.name == e.name) {
            out.push(e);
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// Where the choice of a game's language is kept.
fn choice_file(game: &str) -> PathBuf {
    home().join("choice").join(game)
}

/// Which of a game's installs to play: the one chosen before, else one in a language the
/// system prefers, else in English, else the first.
pub fn preferred<'a>(game: &str, installs: &'a [Entry], languages: &[String]) -> Option<&'a Entry> {
    let of_game = || installs.iter().filter(|e| e.game == game);
    let chosen = fs::read_to_string(choice_file(game)).unwrap_or_default();
    let speaks = |e: &&Entry, code: &str| e.variant.rsplit('-').next() == Some(code);
    of_game()
        .find(|e| e.name == chosen.trim())
        .or_else(|| {
            languages
                .iter()
                .map(String::as_str)
                .chain(["en"])
                .find_map(|code| of_game().find(|e| speaks(e, code)))
        })
        .or_else(|| of_game().next())
}

/// Remember the user's choice of a game's install.
pub fn choose(entry: &Entry) -> Result<(), String> {
    let at = choice_file(&entry.game);
    at.parent()
        .map_or(Ok(()), fs::create_dir_all)
        .and_then(|()| fs::write(&at, &entry.name))
        .map_err(|e| format!("{}: {e}", at.display()))
}

/// An entry by its name, or the preferred one of a game.
pub fn find(name: &str, languages: &[String]) -> Option<Entry> {
    let all = list();
    let exact = all.iter().find(|e| e.name == name);
    exact.or_else(|| preferred(name, &all, languages)).cloned()
}

/// Smaller files are not worth a link.
const SHARED_FROM: u64 = 64 << 10;

/// The list of an install's shared files, by hash, beside its folder.
const OBJECTS: &str = "objects";

/// Make `file`, just written with these contents, a link to the stored copy, or the stored copy
/// a link to it. A file system that cannot link leaves it as it is.
fn share(store: &Path, hash: &str, file: &Path) -> std::io::Result<()> {
    let object = store.join(hash);
    let size = fs::metadata(file)?.len();
    if fs::metadata(&object).is_ok_and(|m| m.len() == size) {
        let linked = file.with_extension("shared");
        if fs::hard_link(&object, &linked).is_ok() {
            fs::rename(&linked, file)?;
        }
    } else {
        fs::create_dir_all(store)?;
        let _ = fs::remove_file(&object);
        let _ = fs::hard_link(file, &object);
    }
    Ok(())
}

/// Delete the stored files that no install in `base` lists. The installs keep their links, so
/// this cannot take anything from them.
fn collect_garbage(base: &Path) {
    let used: std::collections::BTreeSet<String> = fs::read_dir(base.join("library"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| fs::read_to_string(e.path().join(OBJECTS)).ok())
        .flat_map(|list| list.lines().map(str::to_string).collect::<Vec<_>>())
        .collect();
    for e in fs::read_dir(base.join("store"))
        .into_iter()
        .flatten()
        .flatten()
    {
        if e.file_name().to_str().is_some_and(|n| !used.contains(n)) {
            let _ = fs::remove_file(e.path());
        }
    }
}

/// Writes an installer's files into a folder, sharing what another install has.
struct FileSink<'a> {
    root: &'a Path,
    store: PathBuf,
    file: Option<(PathBuf, fs::File, Sha256)>,
    objects: String,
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
        // A file of this name from before may be a link: never write into it.
        let _ = fs::remove_file(&path);
        let file = fs::File::create(&path)?;
        self.file = Some((path, file, Sha256::new()));
        Ok(())
    }
    fn write(&mut self, data: &[u8]) -> rc_media::Result<()> {
        if let Some((_, f, hash)) = &mut self.file {
            f.write_all(data)?;
            hash.update(data);
        }
        self.done += data.len() as u64;
        if self.done - self.shown >= 4 << 20 {
            self.shown = self.done;
            (self.progress)(self.done, self.total);
        }
        Ok(())
    }
    fn end(&mut self) -> rc_media::Result<()> {
        if let Some((path, file, hash)) = self.file.take() {
            let shared = file.metadata()?.len() >= SHARED_FROM;
            drop(file);
            if shared {
                let hash: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
                share(&self.store, &hash, &path)?;
                self.objects.push_str(&hash);
                self.objects.push('\n');
            }
        }
        Ok(())
    }
}

/// Add a game from a GOG installer, a CD image, a zip of an installed copy, or an installed
/// folder (which stays where it is) to the library in `base`. `progress` hears the bytes done
/// and to do.
pub fn add(
    base: &Path,
    source: &Path,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<Entry, String> {
    let root = base.join("library");
    let name;
    let io = |e: std::io::Error| e.to_string();
    if source.is_dir() {
        let source = source.canonicalize().map_err(io)?;
        let id = code::identify(&source)?;
        let variant = language::variant(&id.manifest, id.variant, info_file(&source).as_deref());
        name = format!("{}-{variant}", id.manifest.game.id);
        let at = root.join(&name);
        fs::create_dir_all(&at).map_err(io)?;
        let text = source.to_str().ok_or("the folder's name is not Unicode")?;
        fs::write(at.join("path"), text).map_err(io)?;
    } else {
        let file = fs::File::open(source).map_err(|e| format!("{}: {e}", source.display()))?;
        let manifests = lift::manifests()?;
        let mut install = Install::open(Box::new(BufReader::new(file)), &manifests)?;
        name = format!("{}-{}", install.manifest.game.id, install.variant);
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
            store: base.join("store"),
            file: None,
            objects: String::new(),
            done: 0,
            total: files.iter().map(|f| f.1).sum(),
            shown: 0,
            progress,
        };
        install.files(&mut sink)?;
        fs::write(part.join(OBJECTS), &sink.objects).map_err(io)?;
        let at = root.join(&name);
        if at.exists() {
            fs::remove_dir_all(&at).map_err(io)?;
        }
        fs::rename(&part, &at).map_err(io)?;
        collect_garbage(base);
    }
    entries(base, false)
        .into_iter()
        .find(|e| e.name == name)
        .ok_or_else(|| "nothing was added".to_string())
}

/// An installed folder's `goggame-*.info`.
pub fn info_file(dir: &Path) -> Option<Vec<u8>> {
    let found = fs::read_dir(dir)
        .ok()?
        .flatten()
        .find(|e| language::is_info_file(&e.file_name().to_string_lossy()))?;
    rc_runtime::hostfs::read(&found.path()).ok()
}

/// Take a game out of the library. The files of a game added from a folder stay.
#[cfg(not(target_os = "emscripten"))]
pub fn remove(name: &str) -> Result<(), String> {
    let at = home().join("library").join(name);
    fs::remove_dir_all(&at).map_err(|e| format!("{}: {e}", at.display()))?;
    collect_garbage(&home());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_files_outlive_the_installs_that_go() {
        let base = std::env::temp_dir().join(format!("cultures-store-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let store = base.join("store");
        for (install, list) in [("a-gog-en", "same\nonly\n"), ("a-gog-de", "same\n")] {
            let at = base.join("library").join(install);
            fs::create_dir_all(at.join("game")).unwrap();
            fs::write(at.join(OBJECTS), list).unwrap();
            fs::write(at.join("game/big"), "contents").unwrap();
            share(&store, "same", &at.join("game/big")).unwrap();
        }
        let only = base.join("library/a-gog-en/game/more");
        fs::write(&only, "english").unwrap();
        share(&store, "only", &only).unwrap();

        fs::remove_dir_all(base.join("library/a-gog-en")).unwrap();
        collect_garbage(&base);
        assert!(store.join("same").is_file());
        assert!(!store.join("only").exists());
        let kept = fs::read_to_string(base.join("library/a-gog-de/game/big")).unwrap();
        assert_eq!(kept, "contents");
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn a_package_is_unpacked_once() {
        let to = std::env::temp_dir().join(format!("cultures-unpack-{}", std::process::id()));
        let _ = fs::remove_dir_all(&to);
        let list = "0 library/a/game/empty/\n4 code/x.bin\n";
        let mut copies = 0;
        let mut copy = |_: &str, at: &Path| {
            copies += 1;
            fs::write(at, "code")
        };
        unpack(list, &to, &mut copy).unwrap();
        unpack(list, &to, &mut copy).unwrap();
        assert_eq!(copies, 1);
        assert!(to.join("library/a/game/empty").is_dir());
        assert!(unpack("4 ../out\n", &to, &mut |_, _| Ok(())).is_err());
        let _ = fs::remove_dir_all(&to);
    }

    #[test]
    fn the_chosen_language_else_the_systems_else_english() {
        let entry = |variant: &str| Entry {
            name: format!("test-game-{variant}"),
            game: "test-game-without-a-choice".into(),
            variant: variant.into(),
            dir: PathBuf::new(),
            bundled: false,
        };
        let all = [entry("gog-de"), entry("gog-en"), entry("gog-es")];
        let pick = |languages: &[&str]| {
            let languages: Vec<String> = languages.iter().map(|l| l.to_string()).collect();
            preferred("test-game-without-a-choice", &all, &languages).map(|e| e.variant.clone())
        };
        assert_eq!(pick(&["es", "de"]).as_deref(), Some("gog-es"));
        assert_eq!(pick(&["fr"]).as_deref(), Some("gog-en"));
        assert_eq!(pick(&[]).as_deref(), Some("gog-en"));
    }
}
