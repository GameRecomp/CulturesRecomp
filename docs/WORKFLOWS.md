# Workflows

## Supplying the game files

Put your own copies into `orig/` (git-ignored). Either form works:

- the installers / ISO / zip as they are (`orig/setup_cultures_2.1.0.12.exe`, `orig/Cultures (Gold Edition).iso`,
  `orig/Cultures Saga.zip`, …)
- extracted installs in `orig/<game>/<variant>/` (e.g. `orig/cultures1/gog-en/Cultures.exe`)

Check what you have:

```sh
cargo run --release -- identify orig/
```

Every recognised file is printed with its game, variant and role. Unknown executables are reported as
`unknown`. If you have a build that is not in [TARGETS.md](TARGETS.md), open an issue with its **SHA-256 and
size only**. Do not attach the file.

## Extracting

`recomp extract` reads the installers, the Gold ISO and the Saga zip itself (no external tools). It recognises the
medium by its hash, unpacks it to `orig/<game>/<variant>/` and verifies every pinned binary:

```sh
recomp=target/release/recomp
$recomp extract orig/setup_cultures_2.1.0.12.exe           # → orig/cultures1/gog-en/
$recomp extract "orig/Cultures (Gold Edition).iso"         # → orig/cultures1/gold-de/
$recomp extract "orig/Cultures Saga.zip"                   # → orig/saga/retail-de/
$recomp extract --dest /some/dir orig/setup_northland_2.1.0.9.exe
$recomp extract --game eighthwonder orig/                 # the game from whichever of its media orig/ holds
$recomp list orig/setup_cultures2_2.1.0.10.exe              # just list the files
```

An unknown medium needs `--dest`. A destination that is already unpacked is left alone (only a missing
`registry-install.txt` is added); `--force` unpacks into it again. A GOG installer takes 10–20 s.

## Test material for code discovery (M2)

Discovery and lifting work on the extracted binaries. For Cultures 1:

```sh
$recomp extract orig/setup_cultures_2.1.0.12.exe           # gog-en: Cultures.exe, binkw32.dll, DPlayDLL.dll
$recomp extract orig/setup_cultures_german_2.1.0.12.exe    # gog-de
$recomp extract "orig/Cultures (Gold Edition).iso"         # gold-de (add-on build)
$recomp info --imports orig/cultures1/gog-en/Cultures.exe
```

Temporary inspection files belong in `build/` (git-ignored), never next to the sources.

## Finding the code

```sh
$recomp discover orig/cultures1/gog-en/Cultures.exe     # report + generated/cultures1/cultures.exe-gog-en/codemap.json
$recomp discover orig/cultures1/*/Cultures.exe          # several at once
$recomp discover -v --no-write orig/cultures1/gog-en/DPlayDLL.dll   # list unknown ranges, warnings, rejects
$recomp discover --no-relocs orig/cultures1/gog-en/binkw32.dll      # check the heuristics against the relocations
$recomp codediff orig/cultures1/gog-en/Cultures.exe orig/cultures1/gold-de/Cultures.exe
cargo test --release -p rc-cli -- --ignored                         # exit criterion: no unknown byte, no candidate left
```

The manifest supplies the per-build hints and, for `DPlayDLL.dll`, the rebased load address (`--base` overrides it).
`--out DIR` writes the code map elsewhere. `--verbose` adds what needs attention: `unknown` ranges, `warning`s
(conflicts on trusted paths), `rejected` candidates with the reason, unresolved indirect jumps, and `no-return?`
candidates. A candidate becomes a `no_return` hint in `[binary.discover]` only after checking the callee by hand; a
callee that does return (MSVC's x87 helpers) becomes a `returns` hint, so the candidate is no longer reported.
Ranges that analysis cannot classify become `data` or `seeds` hints. The code map and the report contain addresses and
counts only; neither the report nor anything derived from the code (disassembly, code bytes) goes into the repository,
issues or commits.

## Lifting and native code

```sh
$recomp lift orig/cultures1/gog-en                       # the installed folder's binaries, for this machine
$recomp lift --native wasm,arm64-linux orig/cultures1/gog-en/Cultures.exe   # other targets
```

The program does the same by itself on a game's first start and keeps the result in `<home>/code/`, keyed by its own
build and the binaries' hashes. `<home>` is the per-user folder (`CULTURES_HOME` overrides it).

## Differential tests

```sh
cargo run --release -p rc-difftest              # every instruction form the lifter models
cargo run --release -p rc-difftest -- --coverage orig/cultures1/gog-en/Cultures.exe
```

It needs `rustup target add i686-unknown-linux-gnu` and, for the WebAssembly back end, emcc and node (emsdk).

## Running a game

```sh
target/release/cultures                          # the start screen
target/release/cultures add PATH                 # installer, CD image, zip or installed folder
target/release/cultures add PATH --into DIR      # to ship with the program in DIR: unpacked and translated,
                                                 # offered there without "Remove" (CULTURES_BUNDLE=DIR to try)
target/release/cultures --game-dir orig/northland/gog-en [--exe Editor.exe] [--user-dir DIR]
target/release/cultures --check --game-dir …     # imports the HLE layer lacks
RC_TRACE=imports …                               # every API call
```

Scripted runs (`hle/rust/frames.rs`): `RC_INPUT=script.txt` (lines `FRAME move X Y`, `FRAME down|up BUTTON`,
`FRAME key|keyup VK`, `FRAME menu`), `RC_SCREENSHOT=300:a.bmp,600:b.bmp`, `RC_FRAMES=N`, `RC_CLOCK=virtual`,
`RC_UI_SCRIPT=ui.txt` for the menus (`N click X Y`, `N key escape|enter`, `N shot FILE`). With
`SDL_VIDEO_DRIVER=dummy SDL_AUDIO_DRIVER=dummy` nothing is shown or heard.

Reference pictures: `tools/refrun OUT` runs all five games from `orig/` and `tools/refedit OUT` the map editor, with
screenshots and their hashes. Compare `shots.sha256` with a run of the version before a change. Run them on an
idle machine: the animated menus can come out a frame cycle apart under load or in a debug build.

## Display settings

`config.json` in the program's folder, written on the first start and by the settings menu. The environment
overrides it for one run: `RC_RESOLUTION` (`window x1.5`, `screen`, `1920x1080`, `off`), `RC_FULLSCREEN`, `RC_SCALE`,
`RC_PIXELS` (`sharp`, `smooth`, `pixelart`), `RC_FPS`, `RC_HARDWARE_CURSOR`, `RC_SHOW_FPS` (`yes`: the rate in
the corner; `extended`: also where a frame's time goes). The settings menu opens with F12, and on the Cultures 2 engine also from the game's options window
("Recomp Options" on its "General" page; on Cultures 1 in a mission's main menu).

## Other systems

| System | Build |
|--------|-------|
| Linux, Windows, macOS | `cargo build --profile dist -p cultures --features vendored` on that system (`programs.yml`) |
| Android | `tools/build-android out.apk` (SDK, NDK, JDK, cargo-ndk) |
| iOS | `tools/build-ios out.ipa` on a Mac (Xcode, librsvg): the app without a game, for the web page |
| Browser | `tools/build-web SITE` (emsdk, wasm-bindgen 0.2.130); serve SITE with any static server |

`cargo check -p cultures --target T --features rc-platform/no-link` type-checks another system's code without its
libraries.

## Releases

1. Set the version in `Cargo.toml` (`workspace.package.version`) and update `CHANGELOG.md`.
2. Push a tag `vX.Y.Z`: `release.yml` builds every system (`programs.yml`) and makes the GitHub release.

## Web page

A game added in the browser can be downloaded from its card as a program with the game in it: the page takes
the system's program from the site (`downloads/`), translates the game's code for it, and writes the game from
the browser's storage beside it (`rc_convert::package`; `library/` and `code/`, on Android below `assets/`).
The code is named by the program's version and revision, so both must be built from the same clean checkout.
The Linux program is an AppImage (`tools/build-appimage`), the APK is signed again with a fixed key.
In the iPhone app the code goes into the program itself, into a section it keeps free for that (`rc_convert::macho`,
`ROOM` in `app/src/code.rs`); whoever installs the IPA signs it. Without a game it is of no use, so neither the page's
list of programs nor a release has it.

A push to `main` runs `pages.yml`: the program for every system, then the page with the browser version and those
downloads. A system that failed, or is `false` in `platforms.json`, is greyed out there; the page is published all
the same. "Re-run failed jobs" on the run builds what is missing and publishes the page (for a tag also the release)
again. Try the downloads locally with `tools/build-web SITE FOLDER_WITH_cultures-<system>_FILES`.

## Rust toolchain

```sh
cargo fmt --all --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo test -- --ignored        # tests that need your files in orig/
```

## Before committing

```sh
git config core.hooksPath tools/hooks     # once per clone: pre-commit (audit) + commit-msg
tools/audit.sh                            # what the pre-commit hook and CI run
```

## Adding a new variant or binary

1. Hash it: `recomp info <file>` prints the SHA-256 and the PE facts.
2. Add `[[variant]]` / `[[binary]]` entries to `games/<id>/game.toml`.
3. Add the rows to `docs/TARGETS.md`.
4. `cargo test` checks the manifest for consistency.
