// SPDX-License-Identifier: MIT
//! Host files, looked up the way Windows would: without regard to case.

use std::fs;
use std::path::Path;

/// (is a directory, size), if `path` exists.
pub fn stat(path: &Path) -> Option<(bool, u64)> {
    fs::metadata(path).ok().map(|m| (m.is_dir(), m.len()))
}

/// The entries of a directory: name, whether a directory, size. In the host's order.
pub fn list(dir: &Path) -> Option<impl Iterator<Item = (std::ffi::OsString, bool, u64)>> {
    let entries = fs::read_dir(dir).ok()?;
    Some(entries.filter_map(Result::ok).map(|e| {
        let (is_dir, size) = stat(&e.path()).unwrap_or((false, 0));
        (e.file_name(), is_dir, size)
    }))
}

/// A host path of bytes as the guest or a C caller has them.
#[cfg(unix)]
pub fn path(bytes: &[u8]) -> std::path::PathBuf {
    use std::os::unix::ffi::OsStrExt;
    std::ffi::OsStr::from_bytes(bytes).into()
}

#[cfg(not(unix))]
pub fn path(bytes: &[u8]) -> std::path::PathBuf {
    String::from_utf8_lossy(bytes).into_owned().into()
}

/// Resolve `rel` (components separated by `/` or `\`) under `root`, matching each component
/// without regard to case. With `create_missing`, components that do not exist are kept as
/// given (and directories before the last are created). `None` if a component other than the
/// last is missing (or cannot be created).
pub fn resolve(root: &[u8], rel: &[u8], create_missing: bool) -> Option<Vec<u8>> {
    let mut out = root.to_vec();
    let mut parts = rel
        .split(|&b| b == b'/' || b == b'\\')
        .filter(|p| !p.is_empty())
        .peekable();
    while let Some(comp) = parts.next() {
        let last = parts.peek().is_none();
        let join = |name: &[u8]| [&out, &b"/"[..], name].concat();
        let mut cand = join(comp);
        if stat(&path(&cand)).is_none() {
            let found = list(&path(&out)).and_then(|mut l| {
                l.find_map(|(n, ..)| {
                    let n = n.into_encoded_bytes();
                    n.eq_ignore_ascii_case(comp).then_some(n)
                })
            });
            if let Some(name) = found {
                cand = join(&name);
            } else if !last && (!create_missing || fs::create_dir(path(&cand)).is_err()) {
                return None;
            }
        }
        out = cand;
    }
    Some(out)
}

/// In a browser a game file's bytes are fetched from its storage before they are read: the next
/// `len` bytes from `pos` of `file`. Every read of a game file asks first.
pub fn prefetch(_file: &std::fs::File, _pos: u64, _len: u64) {
    #[cfg(target_os = "emscripten")]
    {
        use std::os::fd::AsRawFd;
        extern "C" {
            fn rc_web_prefetch(fd: i32, pos: u32, len: u32);
        }
        // SAFETY: the file's own descriptor.
        unsafe { rc_web_prefetch(_file.as_raw_fd(), _pos as u32, _len as u32) };
    }
}

/// A whole game or user file.
pub fn read(path: &Path) -> std::io::Result<Vec<u8>> {
    let mut f = std::fs::File::open(path)?;
    let len = f.metadata()?.len();
    prefetch(&f, 0, len);
    let mut data = Vec::with_capacity(len as usize);
    std::io::Read::read_to_end(&mut f, &mut data)?;
    Ok(data)
}

#[cfg(test)]
mod tests {
    #[test]
    fn resolves_without_case() {
        let dir = std::env::temp_dir().join(format!("rc-hostfs-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("Data")).unwrap();
        let root = dir.to_str().unwrap();
        // A file system that ignores case itself (Windows, macOS) finds the name as asked.
        let found = super::resolve(root.as_bytes(), b"data\\New.txt", false);
        let found = found.map(|p| String::from_utf8_lossy(&p).into_owned());
        let expected = format!("{root}/Data/New.txt");
        if dir.join("DATA").is_dir() {
            assert!(found.is_some_and(|p| p.eq_ignore_ascii_case(&expected)));
        } else {
            assert_eq!(found, Some(expected));
        }
        assert_eq!(super::resolve(root.as_bytes(), b"no/such", false), None);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
