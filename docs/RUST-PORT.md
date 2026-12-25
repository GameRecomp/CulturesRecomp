<!-- SPDX-License-Identifier: MIT -->

# Rust port

Agreed with the maintainer on 2026-12-25. Work happens on the branch `rust-port`, committed step by step.

## Decisions

- Our own code is Rust only: recompiler, runtime, HLE, platform, converter, web. SDL3 stays (through the `sdl3`
  crate); **no wgpu**, no Bevy.
- Game code is translated by Cranelift (native) and the WebAssembly back end only; the C emitter goes.
- **One program.** It starts with a choice of the games and languages that have been added; a game is added from
  inside the program (installer, ISO or zip), which extracts and lifts it locally. The browser does the same, in
  the page, with nothing uploaded. No per-game executables.
- No download from archive.org (Cultures is still sold).
- Only Linux can be tried locally; other systems are built where a cross toolchain allows, else left to CI.

## Order and state

- [x] Reference runs of the C build (`tools/refrun build/ref/c`): every later step is compared with them
- [x] Cranelift code gives the same pictures as the compiled C in all five games (`NATIVE=1 tools/refrun`)
- [x] Cargo workspace at the top, toolchain file, `dist` profile
- [ ] Runtime in Rust, module by module in `runtime/rust/`, the C ones removed as they go (C interface in
      `ffi.rs`, gone with the last C caller)
  - [x] SHA-256, clock, guest memory, VM and heap, resources, x87
  - [x] imports, dispatch, host files, PE loader, threads, native code, fault reports
  - Left in C: `log.c` (variadic, shared with the C code) and `game.c` (goes into the one program)
  - The web and Android builds pass cargo the target; not yet tried there
- [ ] HLE in Rust, module by module in `hle/rust/` (crate `rc-hle`, the static library the C code links)
  - [x] dplay (DirectPlay 4 and 8 on our network; the network layer has a test, a two-program match is not yet tried)
  - [x] dmusic (DLS synth and segment player)
  - [x] advapi32, dinput, dsound, mss32, shell32, winsock, winmm (with CD audio)
  - [x] kernel32 (with ole32 and VERSION.dll)
  - [x] ddraw, dshow (MPEG decoder `mpeg/` from TheStingRecomp; the intro movie seen playing), scripted runs
  - [x] gdi32, user32, comctl32, comdlg32 (`tools/refedit`: editor scenes, pixel-identical to the C build);
    the HLE layer is Rust only
  - Dropped: the Direct3D 7 module; no binary of the games holds a Direct3D interface ID
  - [ ] user32, gdi32, ddraw, dinput, dsound, mss32, winmm, advapi32, shell32, ole32
      (base: TheStingRecomp); ours to port: dplay + wsock, dmusic + DLS synth, dshow, comctl32, comdlg32, the
      editors' desktop, the per-game patches, scripted runs (`frames.c`)
- [ ] Platform in Rust on `sdl3`: window, input, audio, text, settings, null backend
- [ ] One program: library of added games and languages, start menu, adding a game (extract and lift)
- [ ] Remove the C sources, CMake, the C emitter and the difftest's C reference
- [ ] Scaling filter choice (what SDL3 offers itself)
- [ ] In-game settings menu (egui drawn through SDL3 geometry) and `config.json`
- [ ] Widescreen and native resolution as menu options
- [ ] Gamepad
- [ ] Touch gestures and on-screen keyboard
- [ ] Targets: Linux/Windows x86-64 and ARM64, macOS, Android, iOS, Switch (open: translated code where no
      program may make code executable)
- [ ] Web player and converter in Rust
- [ ] CI, Pages, releases, changelog, version 1.0
- [ ] Docs: README, DEVELOPMENT, ARCHITECTURE, CLAUDE.md, ORIGINAL-BUGS

## Observations

- The reference pictures are not perfectly repeatable where sound is involved: one run in several differed at the
  Saga's frame 1200 and matched when repeated. Suspected (not shown): DirectSound's play position follows the
  host's real audio queue, on the virtual clock too.
