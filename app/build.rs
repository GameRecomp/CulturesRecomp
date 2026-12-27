// SPDX-License-Identifier: MIT
//! The revision the program was built from, for the window's title.

use std::path::PathBuf;
use std::process::Command;

use resvg::{tiny_skia, usvg};

/// The side of an icon in pixels (src/games.rs).
const ICON: u32 = 256;

/// iOS: a larger stack for the main thread, which is the game's (lifted functions keep many
/// locals; the system gives 1 MiB), and clang's runtime library, which SDL's Objective-C needs
/// for its `@available` and Rust does not link.
fn ios() {
    println!("cargo:rustc-link-arg-bins=-Wl,-stack_size,0x1000000");
    let found = Command::new("xcrun")
        .args(["clang", "--print-resource-dir"])
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|dir| PathBuf::from(dir.trim()).join("lib/darwin/libclang_rt.ios.a"))
        .filter(|file| file.is_file());
    match found {
        Some(file) => println!("cargo:rustc-link-arg-bins={}", file.display()),
        None => println!("cargo:warning=no libclang_rt.ios.a beside clang: SDL may not link"),
    }
}

/// The icons as straight-alpha RGBA, for the start menu and the window.
fn icons() {
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap_or_default());
    for id in [
        "cultures1",
        "cultures2",
        "northland",
        "eighthwonder",
        "saga",
    ] {
        let source = format!("../tools/icons/{id}.svg");
        println!("cargo:rerun-if-changed={source}");
        let svg = std::fs::read(&source).expect(&source);
        let tree = usvg::Tree::from_data(&svg, &usvg::Options::default()).expect(&source);
        let mut pixmap = tiny_skia::Pixmap::new(ICON, ICON).expect("an icon");
        let scale = ICON as f32 / tree.size().width();
        resvg::render(
            &tree,
            tiny_skia::Transform::from_scale(scale, scale),
            &mut pixmap.as_mut(),
        );
        let rgba: Vec<u8> = pixmap
            .pixels()
            .iter()
            .flat_map(|p| {
                let c = p.demultiply();
                [c.red(), c.green(), c.blue(), c.alpha()]
            })
            .collect();
        std::fs::write(out.join(format!("{id}.rgba")), rgba).expect("the icon's pixels");
    }
}

fn main() {
    icons();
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
    match std::env::var("CARGO_CFG_TARGET_OS").as_deref() {
        Ok("emscripten") => emscripten(),
        Ok("ios") => ios(),
        _ => {}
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
