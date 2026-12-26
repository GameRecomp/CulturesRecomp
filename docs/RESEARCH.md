# Research

This file covers background on the series and what we learned from analysing the binaries. It includes
facts only, with their source. Open questions are marked **(open)**. Detailed notes on single
topics go into [`notes/`](notes/).

No disassembly, decompiled code or game text goes into this repository. See
[CONTRIBUTING.md](../CONTRIBUTING.md).

## The series

Source: German and English Wikipedia (series article *Cultures (Computerspielreihe)*,
*Cultures (video game)*, *Cultures 2: The Gates of Asgard*), plus the GOG installers themselves.

| Year | Title (DE)                              | Title (EN)                        | Kind       | Engine | In scope |
|------|-----------------------------------------|-----------------------------------|------------|--------|----------|
| 2000 | Cultures – Die Entdeckung Vinlands      | Cultures: Discovery of Vinland    | game       | C1     | yes      |
| 2001 | Die Rache des Regengottes               | (Revenge of the Rain God)         | add-on     | C1     | yes, via Gold |
| 2001 | Cultures Gold                           | —                                 | bundle: base + add-on + maps | C1 | yes (German ISO) |
| 2002 | Cultures 2 – Die Tore Asgards           | Cultures 2: The Gates of Asgard   | game       | C2     | yes      |
| 2002 | Reise nach Nordland                     | Cultures: Northland               | game (planned as C2 add-on) | C2 | yes |
| 2003 | Das Achte Weltwunder                    | Cultures: 8th Wonder of the World | game (planned as C2 add-on) | C2 | yes |
| 2003 | Die Abenteuerbox                        | —                                 | bundle: Northland + 8th Wonder | C2 | covered by its parts |
| 2003 | Cultures – Die Saga                     | —                                 | compilation: Northland + 8th Wonder + *Drachenland* campaign + community campaigns; Vinland on a 2nd CD | C2 (+C1 CD) | yes (German retail) |
| 2010 | Cultures Online                         | Cultures Online                   | Flash browser game, shut down 2018 | — | no |
| 2013 | —                                       | Northland + 8th Wonder (GOG bundle, Kalypso) | re-release | C2 | yes (the GOG installers) |
| 2014 | —                                       | Cultures: Discovery of Vinland (iOS) | port    | —      | no       |
| 2015 | —                                       | Northland, 8th Wonder (Steam, Daedalic) | re-release | C2 | not yet (builds not hashed) |

- Developer: Funatics (Oberhausen). Vinland was made with Joymania. The publishers were THQ and Phenomedia
  for C1, and JoWooD for C2. Northland and 8th Wonder were self-published in Germany after JoWooD ended
  the contract. GMX Media published the English versions.
- Runesoft made Mac and Linux ports of Northland (no multiplayer, no editor), and there is a Mac version of 8th Wonder.
  These ports could be a cross-check for behaviour. They are **not** targets.
- Wikipedia states that Vinland and Northland/8th Wonder use different engines. That is why
  *Die Saga* ships Vinland on a separate CD. Our binary analysis confirms this, and also shows that
  Cultures 2, Northland and 8th Wonder share one engine (see below).

## Editions

Exclusive content per edition (the overview table is in the README):

- **Die Rache des Regengottes** (add-on, 2001): a new campaign of seven single-player missions with branching
  mission flow, many new multiplayer maps (16 for up to 6 players per c3-net), and a mercenary system that
  hires warriors from allied tribes. Sources: Gameswelt announcement, c3-net.
- **Cultures Gold** (DE, 2002 per OGDB): base game + add-on + a few new maps. A shop listing (DB-KISS) names
  4 single-player and 3 multiplayer maps, including a Christmas map. That count is not confirmed independently **(open)**.
  Our ISO contains `Data_m/F2_*` and `M3_*` maps and the extra movies `Intro2.bik`/`Extro2.bik`.
- **Northland / 8th Wonder:** each ships a map editor. 8th Wonder adds the Egyptians, the earthquake effect
  and a revised editor (Wikipedia).
- **Die Abenteuerbox** (2003): Northland + 8th Wonder in one box, with no new content (Wikipedia).
- **Die Saga** (2003): see [below](#die-saga).
- **Re-releases:** GOG sells Cultures, Cultures 2, Northland and 8th Wonder (Northland + 8th Wonder also as a bundle,
  2013, Kalypso). Steam has Northland and 8th Wonder (2015, Daedalic). No re-release adds content.

Sources: [Wikipedia (de), Cultures (Computerspielreihe)](https://de.wikipedia.org/wiki/Cultures_(Computerspielreihe)),
[OGDB: Cultures Gold](https://ogdb.eu/index.php?gameid=56848&section=game),
[DB-KISS: Cultures Gold](https://www.db-kiss.de/games/details/428.html),
[Gameswelt: Die Rache des Regengottes](https://www.gameswelt.de/cultures/news/die-rache-des-regengottes-erscheint-im-april-2001-60496),
[c3-net: Rache des Regengottes](https://www.c3-net.de/games/show/11), [c3-net: Die Saga](https://www.c3-net.de/games/show/20),
[Steam bundle](https://store.steampowered.com/sub/63734/), [GOG DB bundle](https://www.gogdb.org/product/1207659199).

## Die Saga

The copy we have is the German retail release, as a zip of an installed directory. Findings:

- **Content:** Northland and 8th Wonder (intro movies `intro01.mpg`, `intro02.mpg`), the new **Drachenland**
  campaign (5 missions per Wikipedia; its own `intro.mpg`), and two community campaigns in
  `DataX/UserCampaigns/` with 22 + 6 = 28 missions (`.c2m`). It also has the map editor. `data0001.lib` is 306 MiB,
  more than either game alone. Cultures 1 was on a separate bonus CD, which is not part of this copy.
- **Multiplayer:** the readme says Saga players cannot play with owners of Northland or 8th Wonder.
- **Executables:** same C2 engine and same imports as Northland/8th Wonder (DirectDraw, DirectSound 8,
  DirectMusic via the identical `gedx8musicdrv.dll`, DirectPlay 8). There are two single-player builds:
  - `Game.exe`, built on Nov 5 2003. `Autorun.exe` starts it (registry key `SOFTWARE\Funatics\Saga`). It imports
    ten functions that `GameSaga.exe` does not: `IsBadCodePtr`, `IsBadReadPtr`, `IsBadWritePtr`,
    `SetUnhandledExceptionFilter`, `SetErrorMode`, `QueryPerformanceCounter`/`Frequency`, `GetTickCount`, `GetFileSize`
    and `GetForegroundWindow`. It also references `datax\extro.dat`, which is not installed. It is a disc check:
    run, it walks the drive letters with `GetDriveTypeA` looking for a CD drive and then shows "Bitte legen Sie die
    'Cultures Saga' CD in Ihr CD-Rom ein!" with OK, "Netzwerkspiel beitreten" and "Beenden". It is not patched
    (no licence or copy check is bypassed); `--exe Game.exe` shows that screen.
  - `GameSaga.exe`, built on Jul 18 2005. It has an intact MSVC Rich header, so it is a genuine Funatics build, probably from a later re-release
    or patch **(open)**. It lacks the extra imports above.
  - Both are lifted. `GameSaga.exe` is the manifest's `main` and what the shell runs; `Game.exe` is `alternate`.
- **Menus (`GameSaga.exe`):** "Einzelspieler" offers Tutorial, Freies Spiel, the "Nordland", "Weltwunder" and
  "Saga" campaigns, "Kunden Kampagnen" and loading a save. The "Saga" campaign is Drachenland: a map of the
  land with one mission to choose, then the difficulty. Its maps lie in `DataX/Libs/data0001.lib`
  (`data\maps\campaign_02_*` and `campaign_03_*`, 8 each, German briefings). "Kunden Kampagnen" reads
  `DataX/UserCampaigns/` and lists them as "'Yogi00' Kampagne" and "'Yogi01' Kampagne", with every map by name
  (umlauts included).
- **In game (scripted, 8000 frames each):** Drachenland's first mission ("Abenteuer im Drachenland": its opening
  scene, then the briefing) and Yogi00's first map ("Ein neuer Anfang") start and run without a trap.

## What the GOG Cultures 1 contains

The GOG *Cultures* (EN and DE) is the **base game only**. Its `Data_m/` is empty, and the executable
does not reference `Intro2.bik`/`Extro2.bik`. The German **Gold Edition** ISO contains the add-on
*Die Rache des Regengottes*: maps `F2_*`, `M3_*` in `Data_m/` and the extra movies `Intro2.bik` and
`Extro2.bik`. It is the only source of the add-on that we have, so `gold-de` is a first-class variant.

## Engine families

Both engines (and every Saga binary) were built with MSVC 6.0 (linker 6.0; Rich header build numbers in the 8xxx–9xxx range,
exact service packs **(open)**). They are C++, have no relocations, and use image base `0x400000`. No
executable is packed except the special case below. All `.text` entropies are ≈ 6.66.

| Feature          | C1 (`Cultures.exe`)                         | C2 (`Cultures2.exe`)                     | C2 (`Game.exe`, Northland / 8th Wonder / Saga) |
|------------------|---------------------------------------------|------------------------------------------|-----------------------------------------|
| `.text` size     | ~0.64 MiB                                   | ~0.90 MiB                                | ~0.92–0.94 MiB                          |
| Graphics         | DirectDraw (loaded at runtime via `LoadLibrary("DDRAW.DLL")`, `DirectDrawCreate`/`Ex`, QI `IDirectDraw2`), 16-bit surfaces | same code base | same |
| Input            | DirectInput (`DirectInputCreateA`)          | same                                     | same                                    |
| Sound            | Miles (`mss32.dll`) + `DSOUND` ordinal 1 (`DirectSoundCreate`) | Miles (`mss32.dll`)          | `DSOUND` ordinal 11 (`DirectSoundCreate8`), **no Miles** |
| Music            | Red Book CD audio via MCI (`mciSendCommandA`) | DirectMusic via `gedx8musicdrv.dll` (DLS + `.sgt` segments in `DataX/DM/`), and also MCI CD audio | DirectMusic via `gedx8musicdrv.dll` (`DataX/DM2/`) |
| Video            | Bink (`binkw32.dll`, `.bik`)                | Bink (`DataX/FMV/<lang>/*.bik`)          | **MPEG-1 program stream** (`DataX/FMV/<lang>/*.mpg`). Playback API **(open)**; candidates are DirectShow via `CoCreateInstance`, or MCI |
| Network          | DirectPlay 4 through Funatics' own `DPlayDLL.dll` (C++ class `DPLAYDLL_CLASS`, 64 exports) | DirectPlay 8 (`IDirectPlay8Peer` via COM) + Winsock (`WSOCK32`, `WS2_32` by ordinal) | DirectPlay 8 + `WSOCK32` |
| Archives         | `data_l/data.lib`, `data_m.lib`, `data_v.lib` | `DataX/Libs/data0001.lib`              | `DataX/Libs/data0001.lib`               |
| Config           | registry (`Reg*`), `game.ini`, `campaign.ini` | `cultures2.ini` (`set_language`), registry | `Game.ini`, registry              |
| Extra binaries   | —                                           | `Cultures2MP.exe` (multiplayer build)    | `GameMp.exe` (multiplayer build), `Editor.exe` (map editor; GDI, `COMCTL32`, `comdlg32`, `WINSPOOL`) |
| Other imports    | `VERSION`, `SHELL32` (`ShellExecuteA`), `ole32` (`CoCreateInstance` for DirectMusic etc.), `GDI32` palette/text | + `CoCreateGuid`, `ShellExecuteExA` | same |

All four C2-engine titles carry the same engine strings: the `CDPNet`/`CDPLogic` network layer, the AI task names
and `data\engine2d\inis\...`. Northland, 8th Wonder and the Saga are, technically, Cultures 2 with new data, an editor
and a different video/sound backend. **Consequence:** HLE modules, patches and knowledge are shared across the
four C2-engine titles. Function addresses differ per executable, so the manifests do not share them.

DirectX requirement strings: the C1 executable says "DirectX 7.0 required!" and detects the DX version.
`D3D8.DLL` appears as a string in all of them, probably only for version detection **(open)**. No
executable imports `d3d*` or `ddraw` statically.

Rendering constraint: all engines insist on 16-bit colour in windowed mode ("can only work with 8 or 16
bit bitmaps in window mode when desktop bitdepth is 16 bit"). The `ddraw` HLE therefore exposes a 16-bit
primary surface. The pixel format (565 vs 555) is chosen by the game from `DDPIXELFORMAT` **(open: which
formats each engine accepts)**.

## DLL base addresses

All middleware DLLs carry relocations (checked with `recomp info`); the executables do not.

| DLL | Game | Preferred base | Entry |
|-----|------|----------------|-------|
| `binkw32.dll` | cultures1 (GOG EN, Gold) | `0x10000000` | `0x1002c37c` |
| `binkw32.dll` | cultures1 (GOG DE, a different Bink build with sections `BINK`, `BINK32`, …) | `0x30000000` | `0x3002dac5` |
| `DPlayDLL.dll` | cultures1 | `0x10000000` | `0x1000b00e` |
| `Mss32.dll` | cultures1, cultures2 | `0x21100000` | `0x21134697` (C1) / `0x2112f6b5` (C2) |
| `Mp3dec.asi` | cultures1 | `0x26f00000` | `0x26f0a995` |
| `binkw32.dll` | cultures2 | `0x30000000` | `0x3002dac5` |
| `gedx8musicdrv.dll` | cultures2, northland, eighthwonder, saga | `0x10000000` | `0x100051c4` |

In Cultures 1 (GOG EN and Gold), `binkw32.dll` and `DPlayDLL.dll` collide, so one of them has to be rebased. On
Windows the loader would relocate the second one. Both `DPlayDLL.dll` builds now carry `base = 0x11000000` in the
manifest, and `recomp discover` works on the rebased image (the result agrees with the relocations, see below). `Mss32.dll` and `Mp3dec.asi` are HLE / not loaded, so they do not matter.

## Cultures 2 GOG executable

`Cultures2.exe` (GOG, identical in EN and DE) differs from every other binary:

- PE timestamp 2017-06-23, while the embedded build string is "Apr 11 2002 18:37:04", the same as `Cultures2MP.exe`.
- There is no Rich header. Import DLL names are lowercase, and there is a separate `.idata` section. `.text` has a page-aligned virtual size.
  The PE was rewritten by a tool.
- It has two extra sections, `.cms_t` (88 KiB, code-like entropy 6.4) and `.cms_d` (196 KiB).
- No direct `call`/`jmp rel32` from `.text` lands in `.cms_t`, and none goes back. There are 119 aligned 32-bit
  values in `.text` that fall into the `.cms_*` ranges. These could be data or indirect references.

Working hypothesis: GOG removed the original copy protection and left the protector's sections behind.
**(open)** Find out whether `.cms_t` is ever executed. If it is, it gets lifted like any other code.
If it is not, discovery excludes it. `Cultures2MP.exe`, which is untouched, is the control sample.

## Media formats

Findings from M1, verified by extracting every medium byte-identically against innoextract, unshield and unzip.

- **GOG installers (all 10):** Inno Setup data version `5.5.0 (u)`. The loader offset table (magic `rDlPtS…`,
  revision 1, CRC-32 valid) sits at file offset `0x3a7d4` in every installer. File data is embedded from `0x3b400`.
  The setup headers sit at the end of the exe. Header blocks use LZMA1. File chunks use **LZMA2** (header compression
  value 4). The GOG Galaxy helpers (`goggame-*.dll`, `webcache.zip`, …) are ordinary `{app}` files.
  Empty directories (`Data_m` in Cultures 1, `__support/app` in German Cultures 2) come from Inno directory entries.
- **Gold CD:** InstallShield 5 (header version `0x01005201`), one file group "Program Files". `DATA1.CAB` alone
  holds all 85 files (volume header: first file 0, last file 84). `DATA2.CAB` and `DATA3.CAB` (87 MB each,
  byte-identical, no InstallShield header) are filler, probably part of the CD's copy protection. The image uses the
  primary volume only (no Joliet). The long names that `isoinfo -R` shows come from Rock Ridge.
- **Saga zip:** stored entries (no compression), UTF-8 flagged names (`Österreich`, `Münzsammler`). Some local
  headers carry the name in another encoding than the central directory, so `unzip` warns. We use the central
  directory, as `unzip` does. Everything sits below one top-level folder `Cultures Saga/`.

## CD audio

- Cultures 1 plays music from Red Book CD tracks through MCI. GOG ships `MUSIC/Track02.ogg` … `Track16.ogg`
  and a replacement `winmm.dll` that redirects MCI CD commands to those files.
- Our `winmm` HLE does the same and maps CD track *n* to `MUSIC/TrackNN.{ogg,flac,wav}`.
- The Gold ISO has **no** audio tracks, because an ISO holds the data track only. The
  `gold-de` variant plays without music unless the user puts tracks into `MUSIC/` (ripped from their CD).
  The GOG music files cannot be shipped by us.
- C2 also contains a `CCDAudioManager`. Whether any C2-engine title uses CD audio in practice is **(open)**.

## Language handling

- C2 engine: the executable is language-neutral (`set_language N` in the ini, and per-language subfolders
  such as `FMV/Eng`). The single exception is the Spanish 8th Wonder `Game.exe`, which is an older build (2003-06-19).
- C1: the EN and DE GOG executables have different PE timestamps (2001-06 vs 2003-02) but identical Rich headers,
  and the Gold one is a third build. `recomp codediff` (M2) shows that EN and DE differ in **two functions** only
  (65 bytes of the whole file, plus strings); Gold differs in about 80 functions (see "Code discovery").

## File system behaviour to emulate

- Paths use backslashes and mixed case (`Data_FMV\Intro.bik` vs. the actual file `data_fmv/intro.bik`;
  the Spanish Northland ships `GAME.EXE`). The VFS has to be case-insensitive.
- Saves: `Save/` (C1), `Saves/` (C2 engine). The VFS redirects writes to a per-user directory, so the
  install directory can stay read-only.

## Code discovery (M2)

`recomp discover` results for the Cultures 1 binaries, with the manifest hints applied (addresses as in the manifest,
`DPlayDLL.dll` rebased to `0x11000000`). "Classified" is code + data + padding as a share of all code sections: every
byte of every C1 binary is classified. The DLL rows also hold when discovery ignores their relocations (`--no-relocs`):
then every fixup site lies inside an instruction or data, and every relocated pointer into code hits an instruction
start or data.

| Binary | Code bytes | Functions | No-return | Jump tables | Vtables | SEH scope tables | Classified |
|--------|-----------:|----------:|----------:|------------:|--------:|-----------------:|-----------:|
| `Cultures.exe` gog-en / gog-de | 669 844 | 3983 | 12 | 79 | 119 | 10 | 100 % |
| `Cultures.exe` gold-de | 673 780 | 3993 | 12 | 79 | 119 | 10 | 100 % |
| `binkw32.dll` gog-en / gold-de | 202 314 | 772 | 16 | 45 | 0 | 3 | 100 % |
| `binkw32.dll` gog-de | 211 590 (31 sections) | 753 | 16 | 46 | 0 | 3 | 100 % |
| `DPlayDLL.dll` gog-en | 66 290 | 347 | 18 | 48 | 0 | 14 | 100 % |
| `DPlayDLL.dll` gog-de / gold-de | 61 922 | 317 | 18 | 48 | 0 | 9 | 100 % |

What the last bytes were, and how each case is settled:

- **Text in `.text`:** the CRT's 8-byte `VC20XC00` marker in front of `__except_handler3` (every binary) and RAD's
  copyright notice in `binkw32.dll`, which has CR/LF in it and ends in `int3` padding or at the end of its section.
  Discovery now takes such a run of at least 8 printable characters as a string when it ends at a NUL, at padding, at
  known code or at the section end.
- **Unreferenced CRT code that runs into a second entry:** `strchr` in `DPlayDLL.dll` (nothing calls it, but
  `strstr` calls its second entry `__from_strstr_to_strchr`). Gap code may fall into a known function only when it
  starts at a 16-byte boundary after padding, where MSVC puts functions; elsewhere such a run is more likely data in
  front of the function (the `VC20XC00` case).
- **Unreferenced x87 error stubs in `binkw32.dll`** (about 60 bytes per build): no pointer or relocation leads to
  them, they are not aligned, and they run into shared tails. They are `seeds` in the manifest.
- **`no-return?` candidates:** the CRT's x87 argument loader (`0x49d8f5` GOG, `0x49e855` Gold, and one per
  `binkw32.dll` build) returns; the routine after each call to it is a second entry. These are `returns` hints. The
  CRT's `_exit` in `DPlayDLL.dll` (`0x1100b1f4` gog-en, `0x1100b143` gog-de/Gold) is a `no_return` hint, as in
  `Cultures.exe`.
- **Indirect jumps that stay unresolved** (3 in `Cultures.exe`, 2 or 6 in `binkw32.dll`, 4 in `DPlayDLL.dll`) are
  not `switch` tables and are dispatched at run time: the CRT's x87 dispatch through a per-function handler table
  (`jmp [ebx]`), a virtual tail call (`jmp [eax+0x30]`), the CRT's unwind/SEH helpers (`jmp eax`) and `longjmp`
  (`jmp [ebx+0x18]`), and in the gog-de `binkw32.dll` jumps through function pointers in `.data`. Their targets are
  all discovered through the tables and pointers that hold them.
- **FDIV stubs in `binkw32.dll`:** the CRT's Pentium FDIV workaround has 16 five-byte stubs ending in `int 6`. With
  relocations they are separate no-return entries; without, they decode as one run. Both are code either way.

Facts that the lifter (M3/M4) depends on:

- **No RTTI** in any C1 binary (no `.?AV` type descriptors; built without `/GR`). Vtables are found through the
  constructors' `mov [obj], offset vtable` stores into `.rdata` instead (119 in `Cultures.exe`, 1937 slots).
- **C++ EH is almost unused**: one `FuncInfo` (magic `0x19930520`) in `Cultures.exe`, one in `binkw32.dll`, three
  in `DPlayDLL.dll`. SEH (`__except_handler3` frames) appears in the CRT only.
- **Functions are packed** without alignment padding; padding (`int3`, `nop`, MSVC's multi-byte `lea` nops) only
  occurs inside the CRT's assembly routines and in RAD's code.
- **Data inside `.text`** is limited to `switch` jump tables (MSVC puts them after the function), their index byte
  tables, the CRT's hand-written `memcpy`/`memmove` tables, and a few bytes of CRT signature data. The tables of
  `memcpy`/`memmove` are indexed with negative or 1-based indices (`jmp [ecx*4 + table]` after `neg ecx`, or
  `[eax*4 + table - 4]`), so the address in the instruction is not where the table starts.
- **MMX is used**: 220 MMX instructions in `Cultures.exe` and about 4150 in `binkw32.dll` (Bink's decoder). There is no SSE,
  3DNow! or `cmov`. x87 is everywhere (about 1900 instructions in `Cultures.exe`). M4 therefore needs MMX, not only x87.
- **No-return functions:** the CRT's `_exit` (`doexit(code, 1, 0)`) cannot be proven no-return without
  constant propagation, so it is a manifest hint (`0x49cd22` GOG, `0x49dc82` Gold; `DPlayDLL.dll` likewise). The game's own fatal-error
  routine follows from it. Calls that fall straight into another function are reported as `no-return?`
  candidates, but they are not applied automatically: the CRT's x87 math routines (`sin` → `_CIsin` …) have a
  second entry right after a returning call. Each candidate is settled by a `no_return` or a `returns` hint.
- **Indirect control flow:** about 720 indirect calls (vtables, `mov esi, [IAT]; call esi`) and 3 unresolved
  indirect jumps in `Cultures.exe`. 214 of its 230 imports are called directly through the IAT.
- **Build differences (research question 5):** GOG EN vs DE: 3981 of 3983 functions identical. GOG vs Gold: 98.1 % of
  the functions (91.4 % of the code bytes) are identical up to addresses. About 77 functions changed and 10 more
  were added in Gold (the add-on). Function addresses differ between GOG and Gold, so the manifests keep per-build
  hints. The German GOG release also ships other library builds than EN/Gold: its `binkw32.dll` shares only 54 %
  of its functions with the EN one, and its `DPlayDLL.dll` (identical to Gold's) 82 %.
- **C2 engine (first look, not yet a target):** the same discovery classifies 99.99 % of `Cultures2MP.exe` and
  99.91 % of Northland's `Game.exe` with no hints. GOG's rewritten `Cultures2.exe` marks every section as
  plain data (no execute or code flag); discovery then treats the entry point's section as code and reaches 99.68 %.
  No path from the discovered `.text` code leaves `.text` (so none enters `.cms_t`), which supports the
  hypothesis that `.cms_t` is dead (research question 1, still **(open)**).

- False pointers block real code: a constant or data value that points into the middle of an instruction can decode
  as a plausible function before the code around it is found, and then every candidate that would cover those bytes
  is rejected ("instruction overlaps known bytes"). Seen in the Saga's `Editor.exe` (0x434470), the German 8th Wonder
  `Editor.exe` (0x43464d, 0x49206c; 1.4 % of its code) and Cultures 2 (0x42b9a0, which hid a message handler the first
  mission calls). The general rule: when a pass rejects candidates because of a function that only a pointer led to
  and that begins inside, or covers, the failing instruction, discovery runs again with those pointers left out, and
  keeps the second result only if it classifies more of the code. All three reach 100 % without hints; no other
  binary changes.
- `int3` as the first instruction rejects a candidate (padding is no function), but only at its entry: the C2-engine
  builds have assertions that branch onto an `int3`, and rejecting those runs lost one or two real functions in every
  C2-engine binary.
- A `switch` bound may be compared through a register that holds a constant: `push 14; pop esi; cmp eax, esi; ja …`
  before a byte index table. Bound detection now follows `mov reg, n` and `push n; pop reg`; this found a 731-byte
  function in every C2-engine `Game.exe`/`GameMp.exe`/`GameSaga.exe`.
- What stays unknown in the C2-engine games is dead code: an unreferenced CRT x87 helper (Northland `Game.exe`, 51
  bytes) and, in the Spanish 8th Wonder, the body of the CD check behind GOG's patch (`xor eax, eax; inc eax; ret`
  written over its first bytes).

## Lifting (M3)

`recomp lift` results for the Cultures 1 binaries (with the manifest hints):

| Binary | Functions (label entries) | Instructions | Trapping instructions | C |
|--------|--------------------------:|-------------:|----------------------:|--:|
| `Cultures.exe` gog-en / gog-de | 3991 (8) | 221 344 | 237 | 42 MB |
| `Cultures.exe` gold-de | 4006 (13) | 221 424 | 237 | 42 MB |
| `binkw32.dll` gog-en / gold-de | 774 (2) | 60 038 | 4162 | 11 MB |
| `binkw32.dll` gog-de | 755 (2) | 61 926 | 4163 | 11 MB |
| `DPlayDLL.dll` gog-en | 350 (3) | 21 815 | 0 | 4 MB |
| `DPlayDLL.dll` gog-de / gold-de | 320 (3) | 20 249 | 0 | 4 MB |

- Every integer, string and x87 instruction is modelled. The traps in `Cultures.exe` are MMX (about 220), the 16
  `int 6` of the CRT's FDIV stubs and one `int3`; in `binkw32.dll` almost all are MMX.
- **MMX detection:** `Cultures.exe` has one `cpuid` (`0x48fb46`, in the function at `0x48fb20`): it tests EDX bit 23,
  caches the answer in two bytes at `0x4cf01c`/`0x4cf01d` and returns it, and its callers branch on it.
  `binkw32.dll` does the same in the function at `0x100167d0` (with the CPUID-support check through EFLAGS bit 21)
  and stores the answer at `0x10041b98`. The runtime's `cpuid` reports no MMX, so both probably take their
  non-MMX paths only (**(open)**, question 10: a trap at run time would show otherwise).
- Labels that need entries of their own are few: SEH filters and handlers and code pointers into function bodies.
  Most labels in the DLLs are relocated jump-table entries, which the lifted `switch` reaches.

## Resolutions

DirectDraw (`hle/ddraw`) lists common 4:3, 5:4 and widescreen sizes at 16 and 32 bits, no 8-bit ones: a game's list
then has each size once. `settings.ini`'s `resolution` (`window x1` to `x3`: the window's size divided by the factor;
`screen`, a fixed size or `off`) is what the game projects' patches give the games (`rc_plat_game_size`).

- **Cultures 1** (`games/cultures1/patch_resolution.c`, addresses for GOG EN/DE and Gold DE there). Every mode change
  goes through one function of the application object (GOG `0x462f21`, object `0x4bd878`): width, height, depth and
  a flag (1 skips the check against the mode table and the desktop); it does nothing for the current mode, and after
  the change the game lays itself out again. The mode table (0xb8 into the application object: count at +0xc,
  12-byte entries from +0x10, at most 80) is filled once from `EnumDisplayModes` and feeds both lists, the main
  menu's Graphic Options ("%d x %d ... %d") and a mission's "Screen resolutions" (a text from the game's files,
  "%d * %d pixel - %d bit color depth", formatted at `0x43d378`), whose entries change the mode at once. The
  registry's settings (an object at `0x4bcb88`: width +0x11, height +0x13, depth +0x15) are checked against the
  table, the desktop's size and its depth (only 8 bits pass otherwise), with stock sizes as fallbacks; a mission
  starts with them (`0x45201f`, after setting the dword at `0x4be1b0`, 1 while a mission plays). The patch puts
  "window" entries (width 0, height 1 to 5) first into the table, writes their labels, turns them into the
  window's size at the start of the mode change, keeps `settings.ini` and the settings object in step, and calls
  the mode change from the main loop (`0x497e4b`, between the messages and the frame) when the window's size has
  stayed different for 300 ms during a mission. Without registry settings (the Gold CD's installer writes none) the
  game never reads them, so the patch puts the choice into the object when a mission starts or the options page
  opens.
- **C2 engine** (`games/c2engine/patch_resolution.c`): the screen size comes from `game.ini` once, in the start-up
  function, which lays out the menus and the game screen for it; the only other use of `gfx_screen_width` writes
  `game.ini` back. The engine does change the size while running: its "Video" tab's list (hidden here) notes a
  size in the application object (`Game.exe` GOG EN: `0x401936`; wanted at +0x1c, depth +0x24, pending +0x18) and a
  function of the main loop (`0x401967`) applies it through `0x4017a7`, which lays a mission's interface out anew.
  A point there notes the window's size once it has rested for 300 ms (`app/src/patches/c2engine.rs`). The check of
  the mode against the list DirectDraw gave at the start (`0x474e96`) is answered with yes. Only in a mission (the
  application's first word 11 or 12): in the main menu (8) the engine's change leaves the menu without its buttons
  **(open)**, so there the picture is scaled until a mission starts.

## Fixes, limits and comforts

The faults ([ORIGINAL-BUGS.md](ORIGINAL-BUGS.md)), limits and comforts follow cultures-saga-patches, which gives file
offsets in `GameSaga.exe`. In the other builds each place was found by taking the function around it, looking for the
most similar function there (instructions with addresses masked) and aligning the two; the sites were then checked by
their form (the code patches also by their bytes, which the lifter verifies). Names and struct offsets (people:
`+0x10` player, `+0x18` job, `+0xB20` partner, `+0xB28` home) are the same in all builds; a person's size is `0xC58`
bytes (Saga, 8th Wonder) or `0xB88` (Northland, Cultures 2).

- A **fix** that is always on is a byte patch before lifting (`[binary.patch] code`), or a point where it needs the
  running game.
- A **limit or comfort** is a point (`app/src/patches/tweaks_table.rs`) whose handler exchanges the register, stack
  slot or flag the next instruction uses, so it can be switched off and holds any number. A loop's counter set just
  before the loop is changed at the loop's head, only the first time (`Arm`, `Counter`).
- Table limits (defaults): people 1000, houses 400, animals 500, map objects 2000, pathfinders 2000, path searches
  at once 2, missions 150 (Saga, 8th Wonder) or 100, tributes 40 or 10 (Cultures 2).
- **Saved games**: each chunk carries its length. The mission and tribute tables are written whole and read without
  skipping the rest of the chunk, so a table of another size is read through a buffer of the chunk's size. Checked in
  Cultures 2: games saved with large and with original limits load in both.
- **Temporary files**: the C library's `tmpnam` names a file in the drive's root; the games use it to pack a map or
  saved game for another player. Files in the root go to `Temp` in the user's directory.
- The assistant (8th Wonder, Saga) and the walking bonus of two tribes are not in Northland or Cultures 2.
- Start: `-game_pre_stuff_skip:1 -intro_skip:1` (Northland, 8th Wonder, Saga), `-skipintro` (Cultures 1). Cultures 2
  has only `intro_skip` and waits at its logos; the program presses Escape there.

## Upscaling, the wheel zoom and text fields

- Filters are shaders (`platform/rust/shaders/`, `gpu.rs`): the frame goes into a texture of ours, one or two passes
  draw into a texture of the renderer's (or one read back, for the wheel zoom), with the OpenGL context of SDL's
  `opengl` or `opengles2` renderer. With the `gpu` renderer (Vulkan, Metal, Direct3D 12) the same GLSL, translated by
  `platform/build.rs` (naga; DXIL with Microsoft's `dxc`), replaces the renderer's fragment shader while it copies a
  texture (`SDL_GPURenderState`, `gpu_sdl.rs`); SDL's own `vulkan`, `direct3d*` and `metal` renderers take no
  shaders, so a request for one is served by `gpu` on that interface. SDL puts the texture and sampler at set 2 (both
  binding 0) and uniforms at set 3 in SPIR-V, `t0/s0 space2`, `b0 space3` in HLSL, slot 0 each in Metal. SDL's GLES2 renderer enables its position attribute once and counts on it: a pass
  must leave it as it found it (the screen went black otherwise). Against the processor versions they replaced, on a
  game picture: at most 1 of 255 (FSR 3), xBR 0.04 % of pixels more at exactly twice the size (points on the edge
  lines). A frame of 480x320 enlarged and read back took 0.5 to 2 ms in a virtual machine.
- **Wheel zoom** (C2 engine): the map is drawn at its size, then one function enlarges its middle half to the whole,
  in place, once per zoom level (`while level < [view+0x78]`), before the interface. It is hooked in the five
  programs. The level goes from -1 to 1. 8th Wonder and the Saga call the functions that step it with "not in" (a
  stack argument; Northland passes "in"): points at their entries change it. Cultures 1: level 0 or 1 at +0x6c of the
  view (1 is the enlarged one), taken from the wheel only with "MouseWheel Usage" 1 in the registry (0, the
  perspective, as installed), wheel down zooming in.
- **Text fields** (C2 engine): one class (key handler with Backspace, Enter, Esc, End); it measures the text up to
  the caret each time it is drawn, with the field's top and height already on the stack. Cultures 1: widgets of the
  class `GUI_INPUT` keep their rectangle at `+4`..`+0x10`.
- **Pointer**: X11 (in the virtual machine tried) shows system pointers over 64 pixels garbled.

## Graphics sets and colour depth

There is one set of textures in each game (C1 `textures1`, C2 engine `data\engine2d\bin\textures`), no higher-resolution
one. Detail: C1 `Graphic Detail Level` 0 is "High" (the GOG and the default value), C2 `engine_lod` 2 is "High". The C2
engine draws in 16 bits unless its command line says `-gfx_screen_depth:32`, which the program passes: the same art with
many more shades (a mission frame 42,800 colours instead of 5,100). C1 offers 8 and 16 bits; the program uses 16.

## Dragging the map (touch, pen)

Where the places are, per build, is in `app/src/patches/touch.rs`. Cultures 2 engine: the map is a widget whose view
object (at +0x30) holds the camera (+0x944/+0x948 in Northland, +0x928 in Cultures 2, +0x94c in the others) and has a
`move(dx, dy)` that keeps within the map; a left press sets a flag at +0x1f4 of the widget, from which the selection
frame is drawn; +0x78 of the view is the wheel's zoom. Cultures 1: one widget with the camera at +0x178/+0x17c, its
`scroll(dx, dy)` (`0x40f195` in the GOG builds) and the frame flag at +0x1d0.

## The sprite blitter

`draw(sprite, picture, x, y, palette)`, a method of a sprite set (`ecx`): `0x4615b2` Northland, `0x459aaa` Cultures 2,
`0x46534f` 8th Wonder, `0x46427f` its Spanish build, `0x464b77` the Saga; two register allocations of one source. A
set has the first sprite's number (+4), the count (+8), 24-byte entries (+0x24: kind, x, y, w, h, first line), the
run data (+0x28) and a table of line starts (+0x2c: `x << 22 | offset`, `0xffffffff` for an empty line). A line is
runs ending in 0: with bit 7 set that many pixels are skipped, else that many pairs of palette index and opacity `a`
follow. Each channel becomes `(under * (256 - a) + colour * a) >> 8`. Lines that start left of the picture, and all
lines of a sprite beyond its right edge, are clipped pixel by pixel and leave the fourth byte 0; the rest are written
as they are (four channels). `app/src/patches/sprites.rs` draws the 32-bit case; 16 bits stays the game's.

**Shadows** (kind 2): `0x496f45` Northland, `0x48bdc5` Cultures 2, `0x49b930` 8th Wonder, `0x49a3cb` Spanish,
`0x49ac25` Saga. Same set, lines and clipping; a run has no data. Each pixel `p` under it becomes
`((g | r << 8) << 8) | (b + (b + r) / 16)` with `r = ((p >> 15) & 0x1fffe) / 3` (the fourth byte counts in),
`g = ((p >> 7) & 0x1fe) / 3`, `b = 2 * (p & 0xff) / 3`, the game dividing with `div`.

## Where the time goes in a mission

Sampled with `perf` in scripted missions on the real clock (2272 x 1166, 32-bit; Northland, Cultures 2, 8th Wonder,
Saga), shares of the processor time:

- 30 to 50 %: one game function, the blitter that draws sprites with transparency, pixel by pixel in MMX
  (`0x4615b2` Northland, `0x459aaa` Cultures 2, `0x46534f` 8th Wonder, `0x464b77` Saga). Its MMX is translated to
  vector instructions inline; what is left is the work itself. Since replaced by ours ("The sprite blitter").
- 23 to 32 %: the game's copies of whole pictures and map layers (`rep movsd`, run as the host's `memmove`).
- 4 to 13 %: ours, comparing the picture with the one shown (to skip an unchanged one), converting and uploading.

Cultures 1 (16-bit) needs much less: under half a core, mostly copies, the conversion and the comparison. The virtual
clock of scripted runs is no use for this: the game loop then runs unpaced and 98 % of its pictures repeat. The
time of a run varies by about 10 %. 16-bit is not cheaper (a Northland run took longer with it).

A later round (the same mission, the sprites ours): a game draws its whole picture in every pass of its loop, changed
or not, and its copies of it are now the largest share (about 30 %, the host's `memmove`); our blitter follows (20 to
33 %, waiting for memory more than computing: four pixels at once with SSE2 gained 2 to 3 % of the run and was not
kept), then comparing the picture (6 to 10 %) and the shadow blitter `0x496f45` (5 to 7 %, the game's). An unchanged
picture is not shown, which the FPS display did not count: its times per frame were several times too large while
nothing moved, and the frame limit did not hold, so the loop ran unbraked **(both fixed)**.

**In a browser** (Saga mission, Firefox, profiled with `MOZ_PROFILER_STARTUP`): every MMX instruction was a call into
the runtime, a fifth of the time in two drawing functions of the game (`0x466511`, `0x49ea7b`); they are vector
instructions now (`rc-emit-wasm`, checked against the processor by the difftest, which needs `emsdk`'s `node`). Left:
the translated code, our sprite blitter, comparing and copying pictures.

## Fixed pictures and movies on a wide screen

- The C2 engine draws its loading screen, the pictures before the main menu and a text screen (800 x 600 bitmaps)
  with one software stretch onto a bitmap of the screen's size; the main menu's background uses it too. Points at
  the other calls (`app/src/patches/pictures.rs`, found by the function's first instructions, all builds) have the
  next frame shown in the bitmap's proportions. The title picture is presented once more while the menu loads,
  without being drawn: the view stays while the frame does.
- The movies are 640 x 480. Measured over the files (`ffmpeg`, 4 frames a second): Cultures 2's and Northland's are
  640 x 360 between black bars (some scenes full), 8th Wonder's intro 640 x 400, Cultures 1's full. The bars are
  found frame by frame (`movie_bars`, platform/rust/video.rs). Cultures 2's movies have not been watched in the
  program since.

## Cultures 1 in 16-bit colour

Cultures 1 runs its menus in 16-bit modes and a mission in the mode of its settings (`Screen Resolution X/Y`,
`Screen Color Depth`; the GOG installer writes 1024x768x8). Without settings, as after the Gold CD's installer
(its `RegisterCultures.exe` only creates `HKLM\SOFTWARE\Funatics\Cultures`), a mission stays at 800x600x16. In
16-bit modes the players' sprites (buildings, settlers, ships) are drawn by an MMX routine (0x487e70) that first asks
CPUID for MMX (0x48fb20) and draws nothing without it; terrain, trees and animals use other code. The runtime's CPU
reported no MMX, so buildings were missing. It reports MMX now (a Pentium II): MMX is lifted and checked against the
real CPU, and Bink's intro frames come out bit-identical with and without it.

## Installer registry entries

Inno installers write registry values as part of the installation. The GOG installers write their own bookkeeping
(`HKLM\SOFTWARE\GOG.com\Games\<id>`) and compatibility flags; Cultures 1's writes its default settings under
`HKLM\SOFTWARE\Funatics\Cultures` (game path, volumes, resolution, mouse, …); Cultures 2's writes the serial number
GOG ships with the game (`HKCU\Software\Funatics\Cultures2\SerialNumber`). Without it Cultures 2 asks for a serial,
which a GOG player has never seen. `rc-media` reads the `[Registry]` entries of an Inno 5.5.0 installer (after the
files, icons and INI entries of the setup header), `recomp extract` writes them as `registry-install.txt` into the
unpacked folder (entries guarded by a `Check:` function and deleting entries left out; `{app}` stays and becomes the
guest installation folder when the runtime loads the file). The serial stays on the player's machine with the rest of
the unpacked game.

With them Cultures 1 starts as after a GOG installation: 1024x768 (its built-in default without the entries is
800x600), full volume, and the network defaults of `DPlayDLL` (`HKLM\SOFTWARE\Funatics\DPlayDLL\Cultures`).

## Start-up (M5)

What `Cultures.exe` (GOG EN) does before its first frame, as `RC_TRACE=imports` shows it:

- The C runtime starts three times (the executable and the two lifted DLLs, whose `DllMain` runs first).
- **DirectX check**: `DirectDrawCreate` + `QueryInterface`, then `CoCreateInstance(CLSID_DirectMusic,
  IID_IDirectMusic2)` and `LoadLibraryA("DINPUT.DLL")`. If either fails, it shows "DirectX 7.0 required!" and quits.
  DirectMusic is not used otherwise: the object is released at once.
- It probes `D3D8.DLL` with `LoadLibraryA` (research question 6: only a probe so far) and the DirectPlay lobby class
  (`CoCreateInstance`, for lobby-started network games); both may be missing.
- It scans the drive letters with `GetDriveTypeA` (looking for the CD), opens the CD with MCI (`cdaudio`) and asks for
  its tracks, and reads `HKLM` keys (none exist in a fresh registry; it goes on with defaults).
- Display: DirectDraw 4 (`DirectDrawCreateEx`, `EnumDisplayModes`), exclusive mode at 640 x 480; mouse and keyboard
  through DirectInput, cursors from `.cur`/`.ani` files (`LoadCursorFromFileA`), sound through Miles' quick API,
  Bink's sound through Miles streams (`BinkOpenMiles`).

## DirectMusic music (M10/M11)

The C2-engine games' music driver (`gedx8musicdrv.dll`, lifted) loads segments (`DataX/DM/*.sgt`, `DataX/DM2/*.sgt`)
through the loader's search directory and plays them on the performance; bands name their DLS collections there by
file (`012.dls`, ...). Measured on all segments of Cultures 2, Northland and the Saga:

- Tracks: tempo, time signature, pattern (`DMPT`, by far the most), band, plain MIDI sequence, and in four Northland
  segments a chord track.
- About 90 % of pattern notes use the "purpleized" play mode (chord and scale intervals from the chord root), the rest
  are fixed to the key; none are plain fixed MIDI. Without a chord track the default chord applies (C major 7 on the
  C major scale). A music value of octave *o* lands in MIDI octave *o − 1*: that way 12 % of notes fall outside the
  key ranges of the instruments they play on (mostly low bass notes), against 40 % an octave higher, and the drum
  parts land on the kit's keys.
- About 95 % of band instruments reference the games' own DLS collections; the rest set only volume or pan, or would
  need the General MIDI set, which is not shipped (they stay silent).
- The DLS files are level 1 with simple articulation (volume envelope only); wave attenuation is in 1/655360 dB.

The driver plays a segment through an object (0x1C8 bytes, from its own C runtime's heap) that it first builds on
the segment's own audio path: `IDirectMusicSegment8::GetAudioPathConfig`, then `CreateAudioPath`. None of the
games' segments has an audio path configuration (no `DMAP` chunk; checked on all 32 of Northland), so that fails, as
on Windows, and the driver falls back to `CreateStandardAudioPath`. On the failing path its cleanup releases the
audio path field at offset 0x1C0, which the constructor never set: it relies on the block being zero or holding a
pointer it released before. That holds on Windows, where the driver's C runtime has a heap of its own. With one
allocator for every heap it once got a block the game had filled with 0xED before freeing it (`Game.exe` scrubs some
buffers that way) and crashed on `0xedededed`. The runtime therefore keeps the freed blocks of each `HeapCreate`
heap apart (`rc_heap_alloc_in`); HLE DirectMusic objects are never freed, so a stale pointer's `Release` is harmless.

## DirectPlay (M12)

Cultures 1 plays its network games through `DPlayDLL.dll` (Funatics' wrapper, lifted) on DirectPlay 4 (ANSI
interfaces) and the lobby object (`IDirectPlayLobby3A`), which it uses only to build and read addresses. What the
wrapper relies on, found while making two recompiled programs play each other:

- It registers itself with the lobby and asks for lobby settings at start; "not lobbied" is the answer.
- It treats a non-zero result of the lobby's `Release` as an error code: the reference count must be real.
- Joining: the player types the host's address; the wrapper builds a compound address (service provider, INet
  string) and calls `InitializeConnection` with it, then `EnumSessions` with `ASYNC | RETURNSTATUS`. The game
  expects `DPERR_CONNECTING` first and polls every 3 s of game time (`Connecting` → `Sessions` screen); the session
  only shows if its current player count is non-zero.
- `CreatePlayer` passes an event that DirectPlay must set when a message arrives: the wrapper's receive thread waits
  on it. `EnumPlayers` must flag local and remote players (`DPENUMPLAYERS_LOCAL`/`_REMOTE`): the wrapper takes the
  local one as its own player.
- Player data (`SetPlayerData`, 16 bytes) is read by every machine, so it travels with the player and its changes
  (`DPSYS_SETPLAYERORGROUPDATA`).
- `GetMessageQueue` is asked for the send queue (flag 1); it must be empty, or the game holds its messages back.
- In the match, every machine sends to every other in lockstep (the counts stay equal).

The C2 engine (`CDPNet` in `Game.exe`) uses DirectPlay 8's peer interface (`hle/dplay/dpnet.c`):

- It converts the player and session names with `MultiByteToWideChar(..., -1, buffer, length)`: the length
  excludes the terminator, so the call fails, but Windows has filled the (zeroed) buffer first, and the game uses
  it. Our kernel32 now fills before failing too.
- The session name carries the version (`Northland Game - Player - V1.04`); the game lists only its own version.
- `EnumHosts` runs without end (count and timeout `INFINITE`, retry 0) until the player picks a host; the
  responses' sender address is duplicated and passed to `Connect`.
- After `Connect` the game asks each player's `GetConnectionInfo` often (the latency shown in the lobby) and
  `ReturnBuffer`s every received buffer it kept (`DPNSUCCESS_PENDING` from the handler).
- In the mission the engine sends far less than Cultures 1 (under 200 messages in a few minutes of two players).

Our wire protocol is our own (two recompiled programs talk to each other, not to Windows' DirectPlay): a UDP query on
port 47624 (broadcast, 127.0.0.1, `$RC_DPLAY_HOST`, the typed address) answered with the session, and one TCP
connection per client to the host, which relays.

- Lockstep and the clock: with `RC_CLOCK=virtual` a frame takes no real time, but the turns of a network game wait
  for the other side's messages in real time (`net_ms`). Two programs then render hundreds of thousands of frames
  while the game advances only a few minutes (216,000 frames: about 2,500 messages). Long network tests therefore run
  on the real clock: an hour gave about 30,000 messages each way, roughly 8 per second.

## GameMp.exe (M12)

Northland, 8th Wonder and the Saga ship `GameMp.exe` next to `Game.exe`: the same game with TriNodE's network
library ("Flownet", 1996–1999, on Winsock; `WS2_32` and `WSOCK32`) for the publisher's internet lobby. A
`lobby.exe` started it; it reads `lobby\flownet.ini`, `lobby\internet.ini` and `lobby\lobby_config.ini`, logs on to a
game server ("LOGMEON", "RegisterGame") and relays chat. No install here contains the lobby or those files, the
binary holds no server address, and the service has been shut down. Multiplayer without it is `Game.exe`'s
DirectPlay 8 (LAN and direct IP), which runs on our network. `GameMp.exe` lifts and all 190 imports are covered.

Cultures 2 is different: its install has the lobby (`Lobby\Lobby.exe` with `Flownet.ini` and `internet.ini`, which
names `lobby.cultures2.de`), and `Lobby.exe` starts `Cultures2.exe -TinCat`. `Cultures2.exe` and `Cultures2MP.exe`
both contain the lobby library; they differ in the copy protection: `Cultures2.exe` has the sections `.cms_t` and
`.cms_d` and the protection's strings (`sintf32.dll` in the system folder, `Config Manager\Enum` device keys),
`Cultures2MP.exe` has none of them. Same version and build date (six minutes apart); both ask for the serial.

## Editors (M13)

- Northland's `Editor.exe` is MFC 4.2 linked statically (window classes `AfxWnd42s`, `AfxFrameOrView42s`, …). It
  does not import `ddraw.dll`; that is how the runtime tells an editor from a game and starts the desktop instead of
  the game window.
- The loading dialog runs on an MFC UI thread, while the main thread sends it messages. So `SendMessage` to a
  window of another thread must be handled by the owner thread at its next message call. Message queues are per
  thread, and so are timers and hooks; a hook installed for one thread must not see another thread's windows
  (MFC subclasses every new window from its CBT hook, and the other thread's state is null there).
- MFC asks `DllGetVersion` of `comctl32` (4.71 is enough).
- The map view ("XWinG") paints through a DIB section on a window DC and moves its scroll bars from `WM_PAINT`.
  `SetScrollPos` must only redraw the frame there; invalidating the client again paints for ever.
- Windows that are not visible with all their parents receive no `WM_PAINT`: the view of a hidden frame paints
  before its document exists otherwise.

- The editors walk folders with `SetCurrentDirectoryA` and `_findfirst("*.*")`. With a current directory that
  never changes, that walk recurses for ever (it ran out of find handles). kernel32 keeps a real current
  directory now (inside the installation folder); relative paths start from it.
- The map view keeps one window DC for its whole life. Its visible region has to follow the windows (a dialog
  over the view and gone again), so window DCs recompute origin and region when the window tree has changed.
- A new map is all "EDGE" texture, which is black; terrain shows once it is painted.
- The editor saves `<name>.c2e` (its own format) and exports `<name>.c2m` next to it. The game lists `.c2m` files
  of `UserMaps\` in the installation folder under Free Play → "User Maps"; a map without a title is shown as
  "currentusermap" with its size in the game's units (a 100x100 editor map is "50 * 50"). Without units of the
  player, all of the map stays unexplored (black).
- `IsDialogMessage` has to translate the keys it passes on (it replaces `TranslateMessage` in dialog loops),
  or edit fields in dialogs get no characters.
- The Saga's `Editor.exe`: a data value that points into the middle of an instruction (0x434470) decoded as a
  function before the code around it was found, and blocked it (an indirect call to 0x44848b then hit code
  that was never lifted). The manifest seeds 0x434338 and 0x44848b; afterwards discovery classifies the whole
  section with that false function gone. **(open)** a general rule: a candidate from data that a code
  immediate or call contradicts later should give way.

## In the browser (M14)

- The web shell runs guest threads on one JavaScript thread: a switch is a JSPI suspension resumed in a
  microtask, and the browser gets its turn only when the runtime yields (`rc_web_poll`, at most every 16 ms,
  in polling calls and in the scheduler). Cultures 2's Miles streaming thread polls `WaitForMultipleObjects`
  with a zero timeout in a loop; that wait returned without yielding, which natively costs nothing but froze
  the page about 20 s in (once its audio ran). A zero-timeout wait now counts as a poll.
- The game's files lie in the browser's private storage (OPFS) and are read block by block, asynchronously;
  only `rc_host_fread` fetches them first. Plain stdio reads of game files fail there with EIO: advapi32's
  `registry-install.txt` (without it Cultures 1 found no settings key and chose 800 × 600), file mapping and
  pl_mpeg's movie reader now read through it.
- The static data of the shell (HLE tables, the DLS synth) needs more than 64 MB of initial memory: 128 MB.
- Speed: Cultures 1's scripted 3000 frames take 34 s in headless Chrome (about 90 frames a second with the
  virtual clock); converting an installer in the page takes 27–45 s.
- The Saga, which only exists on CD, is converted from a zip of its installed copy: `rc_media::open_reader` takes a
  zip or an Inno installer from any reader, and the zip reader streams to a sink like the installer. The browser's
  module holds one program, the manifest's `main`; for the Saga that had been `Game.exe` while the shell runs
  `GameSaga.exe` (first in `EXES`), and the game stopped at `GameSaga.exe`'s entry point (0x4e687e, "not a lifted
  function"). `GameSaga.exe` is now `main`.
- **(open)** Touch input on Android and in mobile browsers; audio latency of the ScriptProcessor path.

## Open questions (summary)

1. Is `.cms_t` in the GOG `Cultures2.exe` executed? Not up to the serial prompt (the entry point is in `.text`, and a
   jump into `.cms_t` would stop the lifted program). `Cultures2MP.exe` is the same version (built six minutes
   later) without `.cms_t`, `.cms_d` and the protection's strings, and asks for the serial the same way: a
   fallback should `.cms_t` turn out to run later ("GameMp.exe").
2. ~~How do Northland and 8th Wonder play MPEG-1: DirectShow, MCI or their own decoder?~~ DirectShow: they create a
   filter graph (`CLSID_FilterGraph`, `IID_IGraphBuilder`), as does the Saga.
3. Which DirectDraw interfaces and pixel formats does each engine use exactly?
4. Does `gedx8musicdrv.dll` use the DirectMusic *synth* (DLS) or only segment playback, and which interfaces?
5. ~~How much code differs between the three C1 executables?~~ Answered in M2: EN/DE differ in 2 functions, Gold in about 80 (see "Code discovery").
6. What do the `D3D8.DLL` references do?
7. Do the `*MP.exe` builds differ in more than networking? (Single-player builds also contain `CDPNet`.) For
   Northland, 8th Wonder and the Saga: they add the internet lobby's library, nothing else that matters ("GameMp.exe").
   `Cultures2MP.exe` is not a multiplayer build: it is `Cultures2.exe` without the copy protection; both contain
   the lobby library, and Cultures 2's `Lobby\Lobby.exe` starts `Cultures2.exe -TinCat` ("GameMp.exe").
8. Saga: ~~is the extra code in `Game.exe` a disc check~~ yes (it looks for a CD drive and asks for the disc; not
   patched, `GameSaga.exe` runs instead). Where `GameSaga.exe` (2005) comes from is still **(open)**.
9. ~~Where is the Drachenland campaign stored, and is it selectable from the main menu?~~ In `data0001.lib`
   (`data\maps\campaign_0[23]_*`); the menu offers it as "'Saga' Kampagne" ("Die Saga").
10. Are the MMX paths of `Cultures.exe` and `binkw32.dll` dead when `cpuid` reports no MMX? (See "Lifting".) Cultures 1 ran
    its menus and a scenario without reaching one. The C2 engine executes MMX without asking (`emms` at `0x45c2e9`), so
    M10 needs MMX in the lifter, which it now has (all forms difftested), so the question no longer blocks anything.
