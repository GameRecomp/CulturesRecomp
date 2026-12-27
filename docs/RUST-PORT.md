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
  (its harness and 32-bit reference followed on 2026-12-25: no C is left but the four-line placeholder CMake
  needs for its editor target, `cmake/stand-in.c`)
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
- [x] Targets (reference pictures of all five games, `tools/refrun`):
  - Linux x86-64: pixel-identical. Also built on a fresh Ubuntu 22.04 with vendored SDL3, as the release job does.
  - Windows x86-64 (llvm-mingw build, run under Wine): pixel-identical. The release builds with MSVC: not run.
  - Linux ARM64 (cross-built, run under qemu): pixel-identical, but for 8th Wonder's and the Saga's animated menus,
    which come out a cycle apart, exactly as in a slow x86-64 debug build.
  - Windows ARM64: builds and links (llvm-mingw); never run.
  - macOS: the code type-checks (`--features rc-platform/no-link`); never built (no Apple SDK here) or run.
  - Android: `SDL_main`, adding from the file dialog and `tools/build-android` are written; the code
    type-checks. **Never built or run**. It is built in CI only, not on the maintainer's machine (2026-12-25).
  - iOS and Switch: not part of this port (the maintainer, 2026-12-25). iOS came with 1.0.1, built in CI only and
    never run on a device.
- [x] Web in Rust: the page and its worker (`rc-web`) add a game from its installer or zip and lift it in
  the browser; the player is `cultures` built with Emscripten (`tools/build-web`). Seen in Firefox 158:
  adding, playing the start of Cultures 1 and Northland, the settings menu. Not tried: the Saga zip,
  saving across visits, sound, touch.
- [x] CI, Pages, releases, changelog, version 1.0: `ci.yml`, `release.yml`, `pages.yml`, `CHANGELOG.md`.
  First run on GitHub (2026-12-25, the merge into `main`): audit and Linux pass; Windows failed in one path
  test (fixed, not yet run again); Android failed after compiling (SDL's Java sources were not found,
  fixed, the steps after it have never run); macOS got no runner. The workflows were
  then changed (`programs.yml`, downloads on the web page).
- [x] Downloads with the game from the web page (2026-12-25). Windows: packed in headless Firefox, started under
      Wine without translating anything. Linux: the AppImage runtime unpacks it, the program starts the same way
      (not mounted through FUSE on a desktop). Android: the package is written and signed; never installed. Run in containers by hand: the Linux steps of
  `ci.yml` on Ubuntu 24.04 (all pass), the Linux x86-64 release build on 22.04, the build of `pages.yml`.
- [x] Docs: README, DEVELOPMENT, ARCHITECTURE, WORKFLOWS, CONTRIBUTING, CLAUDE.md, ORIGINAL-BUGS

## Observations

- Scripted runs once depended on the machine's speed: DirectSound's and the music player's play position
  followed the host's audio queue, so the animated menus of 8th Wonder and the Saga came out at another point of
  their cycle in a debug build, under emulation or on a busy machine. On the virtual clock sound is now counted
  as played by virtual time; a release and a debug build run side by side give identical pictures.
- Wine in a container needs a UTF-8 locale (`LANG=C.UTF-8`), else the Saga's `08_Österreich.c2m` is not found.

## Speed (2026-12-25)

A Northland mission, 9000 frames on the virtual clock (x86-64 Linux): 135 s of processor time before, 38 s
now (about 4 ms a frame). Measured with `RC_PROFILE` and `tools/profile-report`.

- MMX was a call into the runtime for each instruction: 60 % of the time. Now vector instructions (2.8 times as
  fast overall).
- `rep movs`/`rep stos` (the game's `memcpy`) copy blocks in the runtime.
- A conditional jump right after its `cmp`, `test` or arithmetic compares the values itself (9 %).
- Left: about 85 % is in the translated game code, chiefly two software alpha-blending loops. The arithmetic
  translates almost one to one; what is not optimal there is register pressure (nearly half the instructions
  touch the stack, the guest memory's base address among them). Flags stored at returns and calls make little
  difference.

Second round, all five games, each in a mission (12000 frames from the start on the virtual clock, processor time):

| Game | before | after |
|------|-------:|------:|
| Cultures 1 | 31.9 s | 31.9 s |
| Cultures 2 | 83.1 s | 69.8 s |
| Northland | 60.5 s | 51.7 s |
| 8th Wonder | 58.6 s | 50.6 s |
| Saga | 55.5 s | 48.9 s |

- MMX registers are variables in vector registers, not loaded from and stored into the CPU state by every
  instruction; 64-bit logic and shifts on them stay there. The C2 engine's blitters gain 12 to 16%.
- Cultures 1 is little changed by this: its mission is one integer palette blitter (a third of the time), and
  its own `memcpy`.
- Tried and dropped: swapping the targets of negated jumps (no measurable gain).

Third round (same missions):

| Game | before | after |
|------|-------:|------:|
| Cultures 1 | 31.9 s | 31.7 s |
| Cultures 2 | 69.8 s | 66.2 s |
| Northland | 51.7 s | 48.1 s |
| 8th Wonder | 50.6 s | 47.3 s |
| Saga | 48.9 s | 45.2 s |

- `rc_ir::flags`: an analysis of the whole program finds the flags read after calls; functions store only those
  at returns, so the others are mostly never computed. Switching flags off altogether was 4 to 7% faster but
  wrong (Cultures 2 drew something else): some functions do return flags.
- The frame is shown without an extra copy and converted by arithmetic instead of a table (about 2%).
- First start of a game (lifting and compiling) 1.7 to 2.8 s, later starts 0.1 s.
- Left: the translated game code (80 to 85%) and the game's own `memcpy`.

