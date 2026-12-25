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
- [x] Runtime in Rust (`runtime/rust/`, with the runtime tests)
- [x] HLE in Rust (`hle/rust/`): all modules; `tools/refedit` (editor scenes) is pixel-identical to the C build.
  Direct3D 7 dropped: no binary of the games holds a Direct3D interface ID. MPEG decoder `mpeg/` from
  TheStingRecomp. A two-program match and sound by ear are not yet tried.
- [x] Platform in Rust on the `sdl3-sys` crates (`platform/rust/`): window, input, audio, text, settings.
  The null backend went with the C (headless runs use SDL's dummy driver).
- [x] One program (`app/`, `cultures`): `add` (GOG installer, zip or folder), `list`, `--game-dir`; each
  program is lifted and compiled on first use and cached. All five games give the reference pictures.
- [x] Remove the C sources, CMake, the C emitter and the packages; the difftest runs the native back end
  (its harness and 32-bit reference stay C: the only C left, development only)
- [x] Start menu in the window (egui through SDL3 geometry): added games by language, play or editor,
  add (file dialog or drop) and remove
- [x] Scaling filter: sharp, pixel art (SDL's), smooth
- [x] Settings menu over the running game (F12, gamepad Guide or Start+Back, three-finger tap) and
  `config.json`. `RC_UI_SCRIPT` drives the menus in tests.
- [x] Widescreen and native resolution in the menu (seen at 1280x720 in Northland; Cultures 1 applies it
  in the scenario, not yet looked at)
- [x] Gamepad: left stick pointer, right stick and pad scroll, A/B click (buttons tested with synthetic
  events; sticks not tried on a device)
- [x] Touch: long press right click, two-finger scroll, pinch zoom, on-screen keyboard from the menu
  (tested with synthetic events; not tried on a touch screen)
- [ ] Targets: Linux/Windows x86-64 and ARM64, macOS, Android, iOS, Switch (open: translated code where no
      program may make code executable)
  - So far: `cargo check --features rc-platform/no-link` passes for Windows (x86-64, ARM64), macOS,
    Android and iOS; nothing but Linux and the browser has been built or run. Next: a Windows build with
    llvm-mingw run under Wine, then the Android package (gone with the C build, not yet restored).
- [x] Web in Rust: the page and its worker (`rc-web`) add a game from its installer or zip and lift it in
  the browser; the player is `cultures` built with Emscripten (`tools/build-web`). Seen in Firefox 158:
  adding, playing the start of Cultures 1 and Northland, the settings menu. Not tried: the Saga zip,
  saving across visits, sound, touch.
- [ ] CI, Pages, releases, changelog, version 1.0
- [ ] Docs: README, DEVELOPMENT, ARCHITECTURE, CLAUDE.md, ORIGINAL-BUGS

## Observations

- The reference pictures are not perfectly repeatable where sound is involved: one run in several differed at the
  Saga's frame 1200 and matched when repeated. Suspected (not shown): DirectSound's play position follows the
  host's real audio queue, on the virtual clock too.
