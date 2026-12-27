// SPDX-License-Identifier: MIT
//! A download of the program with a game in it: the program as CI built it for a system (the
//! template, without any game), and beside it the game as the program looks for one prepared
//! with it (`library/<name>/game/` and `code/`). In an Android package that is below `assets/`,
//! with `assets/files.txt` listing it (a line per file, its size and path; folders end in `/`),
//! which the app copies out on its first start. In an iPhone app (an IPA) the game lies beside the
//! program too, but its code goes into the program ([`macho`]).

use std::io::{self, Seek, Write};

use crate::Error;
use crate::apk::{self, ApkKey, Chunked};
use crate::appimage::{self, AppImageWriter};
use crate::macho;
use crate::zip::{ZipWriter, read_stored};

/// Room is left for the directory and the signature.
const APK_LIMIT: u64 = (4 << 30) - (64 << 20);

/// The names the program has in a template.
const PROGRAM: [&str; 3] = ["cultures.exe", "cultures", "AppRun"];

enum Kind<W: Write + Seek> {
    /// The program's folder in the zip, ending in `/` ("" for its root).
    Zip(ZipWriter<W>, String),
    AppImage(AppImageWriter<W>),
    /// With the list of what was added.
    Apk(ZipWriter<Chunked<W>>, String),
    Ipa(Ipa<W>),
}

/// An iPhone app: its program is written last, with the code in it.
struct Ipa<W: Write + Seek> {
    zip: ZipWriter<W>,
    /// The app's folder in the zip, ending in `/`.
    folder: String,
    program: Vec<u8>,
    /// The program's room for code.
    room: usize,
    code: Vec<(String, Vec<u8>)>,
}

/// A download being written from a template: the template's files, then what is added beside
/// the program. A template is a zip, an AppImage, an APK (signed anew, with the key of this
/// converter) or an IPA (signed by whoever installs it).
pub struct Package<W: Write + Seek> {
    kind: Kind<W>,
}

fn io_error(e: io::Error) -> Error {
    e.to_string()
}

impl<W: Write + Seek> Package<W> {
    pub fn new(template: &[u8], out: W) -> Result<Package<W>, Error> {
        if template.starts_with(b"\x7fELF") {
            let (runtime, files) =
                appimage::open(template).ok_or("the template is no AppImage of ours")?;
            if !files.iter().any(|f| PROGRAM.contains(&f.name.as_str())) {
                return Err("the template does not hold the program".into());
            }
            let mut image = AppImageWriter::new(runtime, out).map_err(io_error)?;
            for f in &files {
                image.file(&f.name, f.mode, &f.data).map_err(io_error)?;
            }
            return Ok(Package {
                kind: Kind::AppImage(image),
            });
        }
        let entries = read_stored(template)?;
        if entries.iter().any(|e| e.name == "AndroidManifest.xml") {
            let mut zip = ZipWriter::new(Chunked::new(out));
            for e in entries.iter().filter(|e| !e.is_dir) {
                // The old signature's files go; native libraries page-aligned, the rest to 4
                // bytes, as zipalign does.
                if e.name.starts_with("META-INF/") {
                    continue;
                }
                let align = if e.name.ends_with(".so") { 4096 } else { 4 };
                zip.file_aligned(&e.name, e.mode, &e.data, align)
                    .map_err(io_error)?;
            }
            return Ok(Package {
                kind: Kind::Apk(zip, String::new()),
            });
        }
        let folder = entries
            .iter()
            .filter(|e| !e.is_dir)
            .find_map(|e| {
                let (folder, name) = e.name.rsplit_once('/').unwrap_or(("", &e.name));
                PROGRAM.contains(&name).then(|| folder.to_string())
            })
            .ok_or("the template does not hold the program")?;
        let folder = if folder.is_empty() {
            folder
        } else {
            format!("{folder}/")
        };
        let mut zip = ZipWriter::new(out);
        if folder.starts_with("Payload/") {
            let mut program = Vec::new();
            for e in entries.iter().filter(|e| !e.is_dir) {
                if e.name.strip_prefix(&folder) == Some("cultures") {
                    program = e.data.to_vec();
                } else {
                    zip.file(&e.name, e.mode, &e.data).map_err(io_error)?;
                }
            }
            let (_, room) =
                macho::room(&program).ok_or("the template's program has no room for code")?;
            return Ok(Package {
                kind: Kind::Ipa(Ipa {
                    zip,
                    folder,
                    program,
                    room,
                    code: Vec::new(),
                }),
            });
        }
        for e in &entries {
            if e.is_dir {
                zip.dir(&e.name).map_err(io_error)?;
            } else {
                zip.file(&e.name, e.mode, &e.data).map_err(io_error)?;
            }
        }
        Ok(Package {
            kind: Kind::Zip(zip, folder),
        })
    }

    /// Whether the template is an Android package, which runs on two kinds of processor.
    pub fn is_apk(&self) -> bool {
        matches!(self.kind, Kind::Apk(..))
    }

    /// Whether the template is an iPhone app.
    pub fn is_ipa(&self) -> bool {
        matches!(self.kind, Kind::Ipa(..))
    }

    /// An empty folder beside the program.
    pub fn dir(&mut self, path: &str) -> Result<(), Error> {
        match &mut self.kind {
            Kind::Zip(zip, folder) => zip.dir(&format!("{folder}{path}")),
            Kind::AppImage(image) => image.dir(path),
            Kind::Apk(_, list) => {
                list.push_str(&format!("0 {path}/\n"));
                Ok(())
            }
            Kind::Ipa(app) => app.zip.dir(&format!("{}{path}", app.folder)),
        }
        .map_err(io_error)
    }

    /// A file beside the program, whole.
    pub fn file(&mut self, path: &str, data: &[u8]) -> Result<(), Error> {
        match &mut self.kind {
            Kind::Zip(zip, folder) => zip.file(&format!("{folder}{path}"), 0o644, data),
            Kind::AppImage(image) => image.file(path, 0o644, data),
            Kind::Apk(zip, list) => {
                // Android reads no package beyond 4 GiB.
                if zip.position() + data.len() as u64 >= APK_LIMIT {
                    return Err("too much for one Android app: choose fewer games".into());
                }
                list.push_str(&format!("{} {path}\n", data.len()));
                zip.file_aligned(&format!("assets/{path}"), 0o644, data, 4)
            }
            Kind::Ipa(app) => match path.strip_prefix("code/") {
                Some(name) => {
                    app.code.push((name.to_string(), data.to_vec()));
                    if macho::needed(app.code.iter().map(|c| c.1.len())) > app.room {
                        return Err("too much code for one app: choose fewer games".into());
                    }
                    Ok(())
                }
                None => app.zip.file(&format!("{}{path}", app.folder), 0o644, data),
            },
        }
        .map_err(io_error)
    }

    pub fn finish(self) -> Result<W, Error> {
        match self.kind {
            Kind::Zip(zip, _) => zip.finish(),
            Kind::AppImage(image) => image.finish(),
            Kind::Apk(mut zip, list) => zip
                .file_aligned("assets/files.txt", 0o644, list.as_bytes(), 4)
                .and_then(|()| apk::finish(zip, &ApkKey::builtin())),
            Kind::Ipa(mut app) => {
                macho::fill(&mut app.program, &app.code)?;
                let name = format!("{}cultures", app.folder);
                app.zip
                    .file(&name, 0o755, &app.program)
                    .and_then(|()| app.zip.finish())
            }
        }
        .map_err(io_error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_game_goes_beside_the_program() {
        let mut template = ZipWriter::new(Vec::new());
        template.dir("cultures-windows/").unwrap();
        template
            .file("cultures-windows/cultures.exe", 0o755, b"program")
            .unwrap();
        let template = template.finish().unwrap();
        let mut p = Package::new(&template, std::io::Cursor::new(Vec::new())).unwrap();
        p.dir("library/northland-gog-en/game/empty").unwrap();
        p.file("code/x.bin", b"code").unwrap();
        let zip = p.finish().unwrap().into_inner();
        let names: Vec<String> = read_stored(&zip)
            .unwrap()
            .into_iter()
            .map(|e| e.name)
            .collect();
        assert_eq!(
            names,
            [
                "cultures-windows/",
                "cultures-windows/cultures.exe",
                "cultures-windows/library/northland-gog-en/game/empty/",
                "cultures-windows/code/x.bin",
            ]
        );
    }

    #[test]
    fn an_iphone_app_has_the_code_in_its_program() {
        let shell = macho::tests::program(4096);
        let mut template = ZipWriter::new(Vec::new());
        template
            .file("Payload/Cultures.app/cultures", 0o755, &shell)
            .unwrap();
        template
            .file("Payload/Cultures.app/Info.plist", 0o644, b"about")
            .unwrap();
        let template = template.finish().unwrap();
        let mut p = Package::new(&template, std::io::Cursor::new(Vec::new())).unwrap();
        assert!(p.is_ipa());
        p.file("code/x.bin", b"code").unwrap();
        p.file("library/a/game/x", b"game").unwrap();
        assert!(p.file("code/y.bin", &[0; 5000]).is_err());
        let mut p = Package::new(&template, std::io::Cursor::new(Vec::new())).unwrap();
        p.file("code/x.bin", b"code").unwrap();
        p.file("library/a/game/x", b"game").unwrap();
        let ipa = p.finish().unwrap().into_inner();
        let entries = read_stored(&ipa).unwrap();
        let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "Payload/Cultures.app/Info.plist",
                "Payload/Cultures.app/library/a/game/x",
                "Payload/Cultures.app/cultures",
            ]
        );
        let mut program = shell;
        macho::fill(&mut program, &[("x.bin".into(), b"code".to_vec())]).unwrap();
        assert_eq!(entries[2].data[..], program[..]);
    }

    #[test]
    fn an_apk_gets_the_game_as_assets_and_a_signature() {
        let mut template = ZipWriter::new(Vec::new());
        template
            .file("AndroidManifest.xml", 0o644, b"manifest")
            .unwrap();
        template.file("META-INF/OLD.RSA", 0o644, b"old").unwrap();
        template
            .file("lib/arm64-v8a/libmain.so", 0o755, b"program")
            .unwrap();
        let template = template.finish().unwrap();
        let mut p = Package::new(&template, std::io::Cursor::new(Vec::new())).unwrap();
        assert!(p.is_apk());
        p.dir("library/a/game/empty").unwrap();
        p.file("code/x.bin", b"code").unwrap();
        let apk = p.finish().unwrap().into_inner();
        crate::apk::verify(&mut std::io::Cursor::new(&apk)).unwrap();
        let entries = read_stored(&apk).unwrap();
        let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "AndroidManifest.xml",
                "lib/arm64-v8a/libmain.so",
                "assets/code/x.bin",
                "assets/files.txt",
            ]
        );
        assert_eq!(
            &entries[3].data[..],
            b"0 library/a/game/empty/\n4 code/x.bin\n"
        );
    }
}
