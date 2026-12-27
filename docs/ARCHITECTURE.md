# Architecture

## Overview

```
 your game files          on the player's machine (rc-convert)                    one program (app/, `cultures`)
 ───────────────          ──────────────────────────────────────────              ──────────────────────────────
 GOG installer ─┐
 zip            ├─ add ─► install ─► load ─► discover ─► lift ─► Cranelift ─────► + runtime/ + hle/ + platform/
 installed dir ─┘         rc-media   rc-pe   rc-discover rc-x86  (browser:        games by SHA-256, patches
                                      ▲                           WebAssembly)
                               games/<game>/game.toml (hashes, seeds, patches)
```

Each pinned executable (and each DLL marked `lift`) is translated into native code the first time it runs, and the
result is cached. The program holds the runtime (guest memory, dispatcher) and the replacements for every imported
API. At run time the game reads its own data files. We never convert or redistribute assets.

## Pipeline (recomp/)

| Stage       | Crate          | Job |
|-------------|----------------|-----|
| identify    | `rc-manifest`  | Load `games/*/game.toml`, match files by SHA-256 against all variants. |
| load        | `rc-pe`        | Parse the PE: sections, imports (by name and ordinal), exports, relocations, Rich header. Refuse any binary whose hash is not in a manifest. |
| extract     | `rc-media`     | Read GOG Inno Setup 5.5 installers (own LZMA1/LZMA2 decoder), ISO 9660 images, InstallShield 5 cabinets and zip archives of installed copies (the Saga) without third-party tools. Every file is checked (SHA-1, CRC-32 or the manifest hash). |
| discover    | `rc-discover` | Build the code map (`recomp discover`), because **no executable has relocations**. Recursive descent from the entry point, exports and manifest seeds, with `call`/`jmp [IAT]` imports and `switch` jump tables (bounded by `cmp`/`ja` or `and`, with index byte tables). Then candidates, each trial-decoded in a transaction that rolls back on implausible code: immediates and data constants that point into code (for DLLs exactly the relocated values), vtables from constructor stores (C1 has no RTTI), SEH scope tables and C++ EH `FuncInfo`. Then gap filling (padding, strings, unreferenced code). No-return functions are a fixed point over whole runs. Output: functions with byte ranges, labels, jump tables, vtables, data/padding/dead/unknown ranges, imports called, CPU features and the coverage report. DLLs can be rebased first (manifest `base`). `recomp codediff` compares two builds function by function. |
| lift        | `rc-x86` → `rc-ir` | Decode with `iced-x86` and turn each instruction into IR statements plus one terminator, using discovery's per-instruction `Flow` (import slots and jump tables already resolved). Integer, string, x87 (fast mode) and MMX instructions are modelled (MMX as 64-bit registers of their own and lane functions in `rc/mmx.h`); unmodelled ones (SSE) become named traps, not build failures. Labels that the program takes as values (SEH handlers, code pointers into a function) get an entry of their own: the owner's body lifted again, entered at the label. Shared with TropicoRecomp. |
| emit        | `rc-emit-native`, `rc-emit-wasm` | IR → machine code (Cranelift; x86-64 System V and Windows, ARM64 Linux and Apple) in a blob with its function table, or a WebAssembly module for the browser. Shared with the sister projects. |
| verify      | `rc-difftest` (dev only) | Every instruction form the lifter models, plus string-instruction and whole-program fixtures, run from random states on the real CPU in 32-bit mode (`tools/difftest/ref32.rs`, without a C library, built for i686) and as translated code on the runtime (`rc-difftest-harness`), natively and, with emcc and node, as WebAssembly. `--coverage EXE` checks that every form a binary uses is tested. |
| convert     | `rc-convert`   | From bytes: installer or zip → files, and the programs of its binaries (manifests built in). Used by the program, the CLI and the web page. |
| CLI         | `rc-cli` (`recomp`) | `identify`, `info`, `list`, `extract`, `discover`, `codediff`, `lift`. |

## Runtime model (runtime/)

`runtime/`, `hle/` and `platform/` are Rust crates, ported from TropicoRecomp's C and our additions to it.

- **Start-up** (`app/src/shell.rs` → `rc_runtime::process::run`): the program identifies the install by its
  executable's hash, translates that executable and the DLLs lifted with it (or takes them from the cache), sets the
  game's patches up, maps the DLLs (relocated to their manifest `base`) and the executable, binds imports to the DLLs'
  exports or to HLE, sets up stack, TIB and PEB, runs each `DllMain` and calls the entry point.
- **Guest memory**: a 4 GiB reservation (on 64-bit hosts) with a virtual-memory and heap layer (`rc/vm.h`). Guest
  address `a` is host base + `a`. Image base `0x400000` is fixed, since there are
  no relocations, so the game's own addresses are used as they are.
- **CPU state**: `Cpu` (`runtime/rust/cpu.rs`) holds the eight GPRs (`r[8]`, also named
  `eax`…`edi` for hand-written code), one byte per arithmetic flag plus `df`, the x87 in the fast mode (`x87.rs`:
  host doubles, top, control/status/tag words) and the `fs` base (TEB). Translated functions take a pointer to it and keep
  registers and flags in locals inside a function. They write them back at calls, returns and indirect transfers.
  `cpuid` reports a fixed P6-class CPU without MMX or SSE, and `rdtsc` a 1 GHz counter.
- **Stack**: the guest stack lives in guest memory, so `esp` is a real guest pointer. Calling conventions
  (`stdcall`, `cdecl`, `thiscall`) therefore need no special handling.
- **Calls**: direct calls are calls; transfers to another function's entry are tail calls. Indirect calls and
  jumps (vtables, function pointers, the indirect jumps discovery leaves to run time) go through
  the dispatcher: patches first, then the sorted tables of the lifted binaries, then the reserved import
  addresses. An unknown target is a fatal error that names the address, and gets fixed in the manifest. A trap
  (`rc_trap`) names the instruction and its address.
- **PE loader** (`runtime/rust/process.rs`): maps headers and sections of an exe or DLL and binds every import slot.
  The executables have no relocations and always load at `0x400000`. The lifted DLLs do have relocations, and two of
  them collide (C1: `binkw32.dll` and `DPlayDLL.dll` both prefer `0x10000000`). Each lifted DLL that collides gets a
  fixed base in the manifest (`DPlayDLL.dll`: `0x11000000`); the recompiler applies its relocations before discovery
  and lifting, and the loader applies the same ones when it maps the DLL there.
- **HLE**: every imported function has the same signature as lifted code (`fn(*mut Cpu)`, written with the `stdcall!` macro). It reads its
  arguments from the guest stack and pops them (`stdcall`). Every import gets a reserved guest address, so
  `call [IAT]` lands in the dispatcher, which calls the registered HLE function, or stops with
  `unimplemented import dll!Name` if there is none. `--check` lists what is missing without running the game, and
  `RC_TRACE=imports` logs every call.
- **COM**: DirectX interfaces are COM objects that live in guest memory. Their vtables hold reserved import
  addresses named after the methods (`IDirectDraw::Blt`), so the game's own vtable calls work unchanged and a missing
  method stops with its name. `CoCreateInstance` makes the classes HLE modules register (`rc_com_register`).
- **x87**: a fast mode on host doubles first. An exact 80-bit mode is added only if a game depends on it (both engines
  are MSVC 6 builds that set 53-bit precision in places **(to verify)**).
- **Threads**: the games use few threads (audio, network). They are modelled as cooperative fibers first,
  and switch to real threads only if needed.

## HLE layer (hle/)

Modules of `hle/rust/`, one per Windows DLL. Every module is shared by all games.

| Module      | Backed by                      | Needed by | Notes |
|-------------|--------------------------------|-----------|-------|
| `kernel32`  | libc / POSIX / Win32           | all       | VFS (case-insensitive, `\` → `/`, save redirection), heap, time, threads, TLS, `GetPrivateProfile*` |
| `user32`    | platform (SDL3)                | all       | games: one window, message queue from host input, cursors (`.cur`), `MessageBox`; programs without DirectDraw (editors): a desktop framebuffer (`RC_DESKTOP=WxH`) with a window tree, per-thread queues, hooks, menus, dialogs and the standard controls |
| `gdi32`     | platform + SDL3_ttf            | all       | object table (brushes, pens, fonts, bitmaps, DIB sections, palettes, regions), DCs with clipping, ROP3 blits, lines and shapes, text |
| `advapi32`  | per-user registry file         | all       | `Reg*` on the program's own registry: what the installer wrote (`registry-install.txt` in the game folder, from `recomp extract`), then `registry.txt` in the user directory |
| `ole32`     | runtime                        | all       | `CoInitialize`/`CoCreateInstance` → the COM classes HLE modules register (`rc_com_register`), `CoCreateGuid` |
| `version`, `shell32` | runtime               | all       | version info of our own modules, `ShellExecute` → host browser or no-op (now: no-op, reports success) |
| `ddraw`     | platform framebuffer           | all       | DirectDraw 1/2/4/7 COM, 16-bit surfaces, software blits, page flipping → SDL texture |
| `dinput`    | platform input                 | all       | DirectInput (keyboard, mouse), state and buffered data |
| `dsound`    | SDL3 audio                     | c1, northland, eighthwonder, saga | DirectSound / DirectSound8 buffers fed into the platform's PCM streams |
| `mss32`     | dsound HLE / SDL3 audio        | c1, c2    | Miles reimplementation: samples, streams, MP3 (`Mp3dec.asi` is not loaded) |
| `winmm`     | runtime clock + audio          | all       | `timeGetTime`, mixer API stubs, **MCI CD audio → `MUSIC/TrackNN.*`** |
| `dmusic`    | DLS synth + segment player     | c2, northland, eighthwonder, saga | DirectMusic Performance/Loader/Segment as used by `gedx8musicdrv.dll` segments (pattern, sequence, band, tempo tracks) through our own DLS synthesizer |
| `dshow`    | MPEG-1 decoder (`mpeg/`, a port of pl_mpeg)  | northland, eighthwonder, saga | multimedia streams into DirectDraw surfaces (what the games use), and the filter graph |
| `dplay`     | sockets (TCP + UDP discovery)  | c1 (DirectPlay 4 under `DPlayDLL.dll`) | TCP/IP provider, host-relayed sessions, the lobby's address functions; `net.c` is the network both use |
| `dpnet`     | the same network (`net.c`)     | c2 engine (DirectPlay 8) | peer and address objects; everything reaches the game as handler messages at the message pump |
| `wsock32`, `ws2_32` | host sockets           | c2 engine | by ordinal (now: offline, `WSAStartup` works, no sockets) |
| `comctl32`  | user32 controls                | editors   | tool bar, status bar, progress bar, track bar, tool tips |
| `comdlg32`  | user32 dialogs + host files    | editors   | open and save dialogs of our own: the program's installation folder (user directory over the game's), its file types, guest paths back |
| `winspool`  | –                              | editors   | no printers |

Lifted instead of reimplemented: `binkw32.dll` (Bink 1 video), `DPlayDLL.dll` and `gedx8musicdrv.dll`.
These are game-side code with a narrow API below them, so lifting them is less work and more faithful than
reimplementing them.

## Platform layer (platform/)

The crate `rc-platform` on the `sdl3-sys` crates: window and frame upload, input (mouse, keyboard, gamepad, touch),
text, audio, settings (`config.json`), and the menus (egui, drawn with SDL's renderer). Nothing above it calls SDL.
Scripted runs (`RC_INPUT`, `RC_SCREENSHOT`, `RC_FRAMES`, `RC_CLOCK=virtual`) are in `hle/rust/frames.rs`,
`RC_UI_SCRIPT` drives the menus.

## Games

| Where | Purpose |
|-------|---------|
| `games/<id>/game.toml` | Manifest: variants (installers, media), pinned binaries with role, treatment and (for colliding DLLs) `base`; per binary a `[binary.discover]` table with seeds, no-return functions, data ranges and jump tables. |
| `app/src/games.rs` | What the program knows beyond it: title, icon, executables, patches. |
| `app/src/patches/` | Hooks at guest addresses (resolutions, the mouse pointer), one module per engine. |
| `tools/icons/<id>.svg` | The game's icon, drawn for this project. |

## The browser

`rc-web` (wasm32-unknown-unknown) is the page and its worker: the worker adds a game (rc-convert), stores it in the
origin's private file system and compiles its code to WebAssembly. The player is `cultures` built for Emscripten; it
links the game's module into its memory and function table, reads the files in blocks
(`runtime/web/library_rc.js`) and runs guest threads with JSPI. `tools/build-web` assembles the site.

## Generated code (generated/, git-ignored)

`recomp discover` writes `generated/<game>/<binary>-<variant>/codemap.json`, `recomp lift` the native code into
`generated/<game>/native/`. The program keeps its own translations in its user folder (`code/`). All of it is
derived from copyrighted code, so it is **never committed**, never uploaded and never put into issues.

## Repository layout

```
.github/workflows/   CI: audit, fmt/clippy/test/difftest (Linux, Windows, macOS); releases; the web page
app/                 the program `cultures`: start screen, library, start of a game, patches
android/             manifest and activity of the Android app (tools/build-android; iOS: tools/build-ios)
docs/                PLAN, ARCHITECTURE, TARGETS, RESEARCH, WORKFLOWS, RUST-PORT, ORIGINAL-BUGS
games/               one directory per game: game.toml
hle/                 Win32/DirectX/middleware replacements
mpeg/                MPEG-1 video and MP2 audio decoder
platform/            SDL3: window, input, sound, text, settings, menus
recomp/crates/       the recompiler, its CLI, the difftest and the web page
runtime/             guest memory, CPU state, dispatcher, loader, threads
tools/               audit.sh, git hooks, build and test scripts, the games' icons
web/                 the page's HTML, CSS and start script
orig/                YOUR game files (git-ignored)
generated/           derived from your game files (git-ignored)
```
