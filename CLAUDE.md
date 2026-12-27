# CulturesRecomp – orientation for a new working session

Static recompilation of the *Cultures* games (Funatics): their x86 code translated to native code (Cranelift) or
WebAssembly on the player's machine, running on a runtime and Win32/DirectX replacement of our own on SDL3, all in
Rust, in one program (`cultures`). Modelled on TropicoRecomp. Start here, then read `docs/PLAN.md` (milestones, checklists, decision log).

## State (2026-12-25)

The rewrite in Rust is done (`docs/RUST-PORT.md`): one program for all five games with a start screen, lifting on
first use, a web version, settings menu, gamepad and touch. All five start and run; the C build's reference pictures
are matched by the Linux build, the Windows build (under Wine) and the ARM64 build (under qemu). Open: a mission
played through by hand in each game, game speed, sound by ear, the builds on real hardware, Android never run, CI
never run (nothing pushed). Milestones and history: `docs/PLAN.md`.

## Commands

```sh
cargo fmt --all && cargo clippy --all-targets -- -D warnings && cargo test
cargo build --release
target/release/cultures --game-dir orig/cultures1/gog-en      # or `add` an installer, then by name
target/release/cultures --check --game-dir …                  # imports the HLE layer lacks
tools/refrun build/ref/new     # reference pictures of the games; tools/refedit: of the map editor
cargo run --release -p rc-difftest                            # lifted code vs the real CPU
cargo run --release -- discover -v orig/cultures1/gog-en/Cultures.exe      # recomp, the tools
tools/build-web build/site     # the web version (emsdk)
tools/build-ios out.ipa        # the iPhone app without a game (a Mac; CI)
tools/audit.sh
RC_TRACE=imports …             # every API call
SDL_VIDEO_DRIVER=dummy RC_CLOCK=virtual RC_INPUT=script.txt RC_SCREENSHOT=300:a.bmp RC_FRAMES=310 …   # scripted
```

The reference pictures in `build/ref/c` and `build/ref/ed-c` came from the last C build (git-ignored).

Facts that matter (details in `docs/RESEARCH.md`, "Code discovery", "Lifting", "Start-up"):

- No executable has relocations (image base `0x400000`); lifted DLLs are rebased to the manifest `base` by the
  recompiler and by the loader (C1 `DPlayDLL.dll` → `0x11000000`).
- Imports bind to the lifted DLLs' exports or to reserved addresses that the dispatcher sends to HLE functions; an
  unimplemented one stops with its name. COM vtables hold reserved addresses named after the methods.
- Lifted code traps only on `int 6` (CRT FDIV stubs) and `int3`. A trap or an unknown dispatch target is fatal and
  names the address.
- HLE functions are written with `stdcall!`; guest threads run one at a time.
- Every read of a game file goes through `rc_runtime::hostfs` (in a browser it fetches the bytes first).
- Derived code belongs in `generated/<game>/…` or the program's own folder. Function addresses may appear in
  manifests and docs; disassembly or lifted code never goes into the repo, issues or commits.

## Layout

```
app/                       the program `cultures` (start screen, library, shell, patches)
recomp/crates/rc-pe        PE32 parser
recomp/crates/rc-manifest  games/*/game.toml
recomp/crates/rc-media     installers / ISO / InstallShield / zip readers
recomp/crates/rc-discover  code discovery
recomp/crates/rc-ir, rc-x86               the lifter (shared with the sister projects)
recomp/crates/rc-emit-native, rc-emit-wasm  IR → machine code / WebAssembly
recomp/crates/rc-convert   installer → files and programs (program, CLI, web)
recomp/crates/rc-web       the web page and its worker
recomp/crates/rc-cli       `recomp`
recomp/crates/rc-difftest  translated code against the real CPU (tools/difftest)
runtime/                   memory, CPU, x87, dispatch, imports, loader, threads, host files
hle/                       the Win32 DLLs; frames.rs = scripted input and screenshots
platform/                  SDL3: window, input, sound, text, settings, menus
mpeg/                      MPEG-1 video and MP2 audio decoder
games/<id>/game.toml       manifests
web/, android/, tools/     page files, Android manifest and activity, scripts
docs/                      PLAN, ARCHITECTURE, TARGETS, RESEARCH, WORKFLOWS, DEVELOPMENT, RUST-PORT, ORIGINAL-BUGS
orig/                      the user's game media (git-ignored)
```

## Conventions

- **Share code between the games as much as possible.** One recompiler, one runtime, one HLE layer and one
  platform layer serve all five games and both engines. Per-game or per-build differences belong in the manifest
  (`games/<id>/game.toml`: hashes, bases, discovery hints, later patches) or in a small, clearly named game module,
  never in a copy of shared code. Before writing something game-specific, check whether a general rule or an
  existing module covers it, and prefer generalising that. Discovery and lifting rules must hold for every target,
  not just the one at hand (check the other binaries in `orig/` when changing them).
- Docs, code and comments in English (the maintainer writes in German).
- Commits: author **and** committer `TerminShock <357108427+TerminShock@users.noreply.github.com>` (as in the
  initial commit), e.g. `GIT_COMMITTER_NAME=… GIT_COMMITTER_EMAIL=… git commit --author="TerminShock <…>"`.
  Commit messages describe the change only: no AI tools, models, sessions or attribution trailers
  (`tools/hooks/commit-msg` enforces it). Commit only when asked; nothing is pushed so far.
- Hooks are enabled with `git config core.hooksPath tools/hooks`.
- Every source file starts with `SPDX-License-Identifier: MIT`; no absolute home paths; no game files
  (`tools/audit.sh`). See `CONTRIBUTING.md`.
- New builds or media: pin them by hash in `games/<id>/game.toml` and `docs/TARGETS.md` first.
- Keep the docs current: tick checklist items in `docs/PLAN.md`, add findings to `docs/RESEARCH.md`
  (mark unknowns **(open)**), add decisions to the decision log.
- Keep `CHANGELOG.md` honest: what was run, and what was not.
