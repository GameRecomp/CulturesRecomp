// SPDX-License-Identifier: MIT
//! For Emscripten: how the harness is linked, to be run by Node.

fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("emscripten") {
        return;
    }
    let root = std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default();
    let flags = [
        // As the runtime is built (.cargo/config.toml).
        "-fwasm-exceptions".to_string(),
        "-sENVIRONMENT=node".to_string(),
        "-sNODERAWFS=1".to_string(),
        "-sALLOW_MEMORY_GROWTH=1".to_string(),
        "-sMAXIMUM_MEMORY=4GB".to_string(),
        "-sALLOW_TABLE_GROWTH=1".to_string(),
        "-sEXIT_RUNTIME=1".to_string(),
        "-sEXPORTED_FUNCTIONS=_main,_malloc".to_string(),
        format!("--js-library={root}/../../../runtime/web/library_rc.js"),
        format!("--js-library={root}/../../../tools/difftest/library_harness.js"),
    ];
    println!("cargo:rerun-if-changed=../../../tools/difftest/library_harness.js");
    for f in flags {
        println!("cargo:rustc-link-arg-bins={f}");
    }
}
