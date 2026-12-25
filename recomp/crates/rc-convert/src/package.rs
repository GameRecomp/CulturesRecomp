// SPDX-License-Identifier: MIT
//! A download of the program with a game in it: the program as CI built it for a system (the
//! template, without any game), and beside it the game as the program looks for one prepared
//! with it (`library/<name>/game/` and `code/`).

use std::io::{self, Write};

use crate::Error;
use crate::zip::{ZipWriter, read_stored};

/// A zip being written from a template zip: the template's files, then what is added beside
/// the program.
pub struct Package<W: Write> {
    zip: ZipWriter<W>,
    /// The program's folder in the zip, ending in `/` ("" for its root).
    folder: String,
}

fn io_error(e: io::Error) -> Error {
    e.to_string()
}

impl<W: Write> Package<W> {
    pub fn new(template: &[u8], out: W) -> Result<Package<W>, Error> {
        let entries = read_stored(template)?;
        let folder = entries
            .iter()
            .filter(|e| !e.is_dir)
            .find_map(|e| {
                let (folder, name) = e.name.rsplit_once('/').unwrap_or(("", &e.name));
                matches!(name, "cultures.exe" | "cultures").then(|| folder.to_string())
            })
            .ok_or("the template does not hold the program")?;
        let folder = if folder.is_empty() {
            folder
        } else {
            format!("{folder}/")
        };
        let mut zip = ZipWriter::new(out);
        for e in &entries {
            if e.is_dir {
                zip.dir(&e.name).map_err(io_error)?;
            } else {
                zip.file(&e.name, e.mode, &e.data).map_err(io_error)?;
            }
        }
        Ok(Package { zip, folder })
    }

    /// An empty folder beside the program.
    pub fn dir(&mut self, path: &str) -> Result<(), Error> {
        let path = format!("{}{path}", self.folder);
        self.zip.dir(&path).map_err(io_error)
    }

    /// A file beside the program, whole.
    pub fn file(&mut self, path: &str, data: &[u8]) -> Result<(), Error> {
        let path = format!("{}{path}", self.folder);
        self.zip.file(&path, 0o644, data).map_err(io_error)
    }

    pub fn finish(self) -> Result<W, Error> {
        self.zip.finish().map_err(io_error)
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
        let mut p = Package::new(&template, Vec::new()).unwrap();
        p.dir("library/northland-gog-en/game/empty").unwrap();
        p.file("code/x.bin", b"code").unwrap();
        let zip = p.finish().unwrap();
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
}
