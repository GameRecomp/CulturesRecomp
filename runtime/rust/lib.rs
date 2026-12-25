// SPDX-License-Identifier: MIT
//! The runtime lifted code runs on, module by module taking over from the C one. While C code is
//! left (docs/RUST-PORT.md), [`ffi`] offers it the functions its headers (`runtime/include/rc/`)
//! declare.

pub mod clock;
pub mod cpu;
pub mod dispatch;
pub mod fault;
#[cfg(not(test))]
pub mod ffi;
pub mod hostfs;
pub mod imports;
pub mod log;
pub mod mem;
pub mod mmx;
pub mod native;
pub mod process;
pub mod profile;
pub mod resource;
pub mod thread;
pub mod timing;
pub mod vm;
pub mod x87;

/// The SHA-256 of `data` as 64 lower-case hex digits (the manifests pin binaries by it).
pub fn sha256_hex(data: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn sha256_of_abc() {
        assert_eq!(
            super::sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
#[cfg(test)]
mod runtime_tests;
