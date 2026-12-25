// SPDX-License-Identifier: MIT
//! The revision the program was built from, for the window's title.

use std::process::Command;

fn main() {
    let hash = Command::new("git")
        .args(["describe", "--always", "--dirty"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_else(|| "unknown".into());
    println!("cargo:rustc-env=RC_GIT_HASH={hash}");
    println!("cargo:rerun-if-changed=../.git/HEAD");
    println!("cargo:rerun-if-changed=../.git/index");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("emscripten") {
        emscripten();
    }
}

/// The browser's player: an ES module (createGame) that the page starts after it has loaded the
/// game's code (rcLoadCode) and mounted its files. The game owns its loop, so main runs on JSPI
/// and gives the browser its turn.
fn emscripten() {
    let dir = std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default();
    let library = format!("{dir}/../runtime/web/library_rc.js");
    println!("cargo:rerun-if-changed={library}");
    let flags = [
        "-sJSPI=1",
        "-sJSPI_EXPORTS=['main','rc_web_thread_entry']",
        "-sALLOW_MEMORY_GROWTH=1",
        "-sMAXIMUM_MEMORY=4GB",
        "-sALLOW_TABLE_GROWTH=1",
        "-sSTACK_SIZE=8MB",
        "-sINITIAL_MEMORY=128MB",
        "-sMODULARIZE=1",
        "-sEXPORT_ES6=1",
        "-sEXPORT_NAME=createGame",
        "-sENVIRONMENT=web",
        "-sINVOKE_RUN=0",
        "-sEXIT_RUNTIME=0",
        "-sFORCE_FILESYSTEM=1",
        "-sEXPORTED_FUNCTIONS=['_main','_malloc','_free','_rc_web_thread_entry','_rc_wasm_helpers','_rc_wasm_register']",
        "-sEXPORTED_RUNTIME_METHODS=['FS','IDBFS','ENV','callMain','HEAPU8','HEAPU32','addRunDependency','removeRunDependency']",
        "-sDEFAULT_LIBRARY_FUNCS_TO_INCLUDE=['$rcLoadCode','$rcGameFS']",
        "-lidbfs.js",
    ];
    println!("cargo:rustc-link-arg-bins=--js-library={library}");
    for f in flags {
        println!("cargo:rustc-link-arg-bins={f}");
    }
}
