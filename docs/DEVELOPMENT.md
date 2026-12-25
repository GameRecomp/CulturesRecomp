# CulturesRecomp for developers

How the project works and how to build it from source. Players start with the [README](../README.md).

CulturesRecomp is a **static recompilation** of the *Cultures* series by Funatics. It translates the original
32-bit x86 Windows executables into native code (Cranelift) or WebAssembly, on the player's machine. That code runs on a small runtime that reimplements the Win32, DirectX and middleware APIs the games
call, on top of SDL3. There are two engines: *C1* is the engine of the first game, *C2* the Cultures 2 engine,
which Northland, 8th Wonder and the Saga reuse. Every executable we support is pinned by SHA-256 in
[`TARGETS.md`](TARGETS.md) and `games/<id>/game.toml`; any other build is refused.

## Editions at a glance

| Edition | Year | What it contains | Exclusive content | Here |
|---------|------|------------------|-------------------|------|
| Cultures – Die Entdeckung Vinlands (retail CD) | 2000 | base game | — | via GOG / Gold |
| Die Rache des Regengottes (add-on) | 2001 | needs the base game | new campaign (7 missions, branching), 16 multiplayer maps, mercenaries from allied tribes | via Gold |
| **Cultures Gold** (DE) | 2002 | base + add-on | a few extra maps (a shop listing says 4 single-player and 3 multiplayer, including a Christmas map) | ✅ `cultures1/gold-de` |
| **Cultures** (GOG) | — | base game only (no add-on) | music as OGG instead of CD audio | ✅ `cultures1/gog-en`, `gog-de` |
| **Cultures 2 – Die Tore Asgards** (retail, GOG) | 2002 | base game | — (no add-on was released) | ✅ `cultures2/gog-*` |
| **Reise nach Nordland / Northland** (retail, GOG, Steam) | 2002 | game + map editor | — | ✅ `northland/gog-*` |
| **Das Achte Weltwunder / 8th Wonder** (retail, GOG, Steam) | 2003 | game + map editor | Egyptians, earthquakes, revised editor | ✅ `eighthwonder/gog-*` |
| Die Abenteuerbox | 2003 | Northland + 8th Wonder | — | covered by its parts |
| **Cultures – Die Saga** (DE) | 2003 | Northland + 8th Wonder campaigns in one menu, editor; Vinland on a bonus CD | **Drachenland** campaign (5 missions), 28 community missions in two campaigns (22 + 6); a 2005 build `GameSaga.exe`; multiplayer only with other Saga copies | ✅ `saga/retail-de` |
| Steam / GOG bundle "Northland + 8th Wonder" | 2013/2015 | both games | — | GOG ✅, Steam builds not yet hashed |
| Mac/Linux ports (Runesoft), iOS Vinland (2014), Cultures Online (2010, Flash) | — | ports / other games | — | out of scope |

Sources and details are in [`RESEARCH.md`](RESEARCH.md#editions).

## Status

Everything of our own is Rust: recompiler, runtime, HLE, platform, the program and the web page. No C is left
but a placeholder CMake needs (`cmake/stand-in.c`). What works and what has not been tried is in the [changelog](../CHANGELOG.md); the rewrite
from C is in [`RUST-PORT.md`](RUST-PORT.md); the roadmap in [`PLAN.md`](PLAN.md).

## Quick start

Requirements: Rust (rustup; `rust-toolchain.toml` picks the version) and SDL3, SDL3_ttf and SDL3_mixer (with
Vorbis) as pkg-config finds them, or `--features cultures/vendored`, which builds them from their sources (then
CMake and, on Linux, the packages of `tools/ci-linux-deps`).

```sh
cargo build --release
cargo test
target/release/cultures add orig/setup_northland_2.1.0.9.exe   # or --game-dir an unpacked folder
target/release/cultures northland

# The recompiler's tools
target/release/recomp identify orig/
target/release/recomp extract orig/setup_cultures_2.1.0.12.exe # → orig/cultures1/gog-en/
target/release/recomp discover -v orig/cultures1/gog-en/Cultures.exe
target/release/recomp lift orig/cultures1/gog-en               # → generated/…, never committed
cargo run --release -p rc-difftest                             # lifted code against the real CPU
```

**VS Code:** F5 builds and debugs the program (`.vscode/`, with the C/C++ extension's gdb), and CMake Tools offers
the target `cultures` (`CMakeLists.txt` hands Cargo's program to CMake).

Put your own game files in `orig/` (git-ignored). Read [`WORKFLOWS.md`](WORKFLOWS.md) for the details.

## Documentation

| File                                           | Contents                                                |
|------------------------------------------------|---------------------------------------------------------|
| [`PLAN.md`](PLAN.md)                 | Goals, milestones, order of work, risks, decision log   |
| [`ARCHITECTURE.md`](ARCHITECTURE.md) | Pipeline, runtime model, HLE layer, repository layout   |
| [`TARGETS.md`](TARGETS.md)           | Every supported installer and binary, with hashes       |
| [`RESEARCH.md`](RESEARCH.md)         | Series history and findings from analysing the binaries |
| [`WORKFLOWS.md`](WORKFLOWS.md)       | Day-to-day commands: extract, identify, lift, build, debug |
| [`RUST-PORT.md`](RUST-PORT.md)       | The rewrite in Rust and what was checked                 |
| [`ORIGINAL-BUGS.md`](ORIGINAL-BUGS.md) | Faults of the original games and what was done about them |
| [`CHANGELOG.md`](../CHANGELOG.md)     | Releases: what works, what has not been tried            |
| [`CONTRIBUTING.md`](../CONTRIBUTING.md)           | Rules, especially regarding copyrighted material        |
| [`CLAUDE.md`](../CLAUDE.md)                       | Short orientation for a new working session: state, conventions, next steps |

