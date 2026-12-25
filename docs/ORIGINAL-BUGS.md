# Bugs and quirks of the original games

Faults of the original programs that this project corrects, faults it leaves as they are, and what it had to live
with to run them. The code is translated as it is: a bug of a game is still there unless it is listed here as fixed.
Faults of this port are not listed here; they are in the [change log](../CHANGELOG.md). How the places were found is
in [RESEARCH.md](RESEARCH.md) ("Fixes, limits and comforts").

Most of what is fixed comes from [Basssiiie's cultures-saga-patches](https://github.com/Basssiiie/cultures-saga-patches)
(with Siguza, Mikulus and Tyrannica), written for the Saga's `GameSaga.exe`. Each was looked for in every program
this project runs. "From the code" means read there; **none of the faults below has been made to happen here**, and
no fix has been seen to prevent one in play.

## Overview

The four games on the Cultures 2 engine: Cultures 2, Northland, 8th Wonder of the World (also the Spanish build) and
the Saga. Cultures 1 is another engine; these faults were not looked for in it.

| # | Where | Fault | Found in | Fixed here? |
| --- | --- | --- | --- | --- |
| [1](#1-the-school-bug) | School | Time at school unlocks jobs and goods | all four | **fixed** |
| [2](#2-a-soldier-freezes-the-game) | Combat, "ignorant" mode | The game hangs when a target is in range but beyond a second, fixed limit | all four | **fixed** |
| [3](#3-a-marker-on-the-maps-border) | Computer players' signposts | Crash when one is set on the edge of the map | all four | **fixed** |
| [4](#4-two-carpenters-one-vehicle) | Vehicle building | The game hangs when one carpenter finishes what another just finished | all four | **fixed** |
| [5](#5-a-particle-off-the-map) | Drawing | Crash when a particle flies off the map | all four | **fixed** |
| [6](#6-the-host-has-no-control-after-loading) | Multiplayer | The host sometimes cannot act after loading a game | all four | **fixed** |
| [7](#7-the-music-in-multiplayer) | Multiplayer | The chosen music is replaced and its button is locked | all four | **fixed** |
| [8](#8-maps-and-saved-games-over-the-network) | Multiplayer | Sending a map or saved game to another player is slow and fragile | all four | **fixed** |
| [9](#9-directmusics-driver-releases-a-field-it-never-set) | Music driver | Releases a field it never wrote | Cultures 2 engine | **handled** |

## Bugs

### 1. The school bug

The functions that ask whether someone's education allows a job or a good also count the training counter of the
school: someone who sat there long enough may take jobs and make goods nobody taught them. **From the code.** Both
checks now answer no. This is the one fix that changes what a player can do; there is no switch for the old
behaviour.

### 2. A soldier freezes the game

A soldier in "ignorant" military mode is given a target inside the attack radius. The task that starts the attack
checks a second limit of 18 written into the code; between the two it starts over without end. **From the code.**
The limit is 30.

### 3. A marker on the map's border

On the border the marker is left half made, and what reads it next crashes. **From the code.** The check that leaves
early is taken out, so the marker is made whole.

### 4. Two carpenters, one vehicle

The carpenter who finds the vehicle finished by another goes on with a task that can never end. **From the code.**
The task now ends as failed, which is what its neighbouring branches do.

### 5. A particle off the map

The drawing looks up the map under each particle without asking whether it is on the map. In Northland, 8th Wonder
and the Saga that reads outside the map's memory; in Cultures 2 the lookup returns "nothing", which is then read.
**From the code.** A particle outside the map is given a place inside it for the lookup.

### 6. The host has no control after loading

What the other players send while a loaded game is set up is for tick 1; the host's command buffer starts at tick 0
and throws it away. **From the code.** The buffer starts at 1.

### 7. The music in multiplayer

Starting a match replaces the chosen music source and locks the DirectMusic button. **From the code.** Neither
happens now. For the button the fix differs from the community patch, which jumps to the end that answers "locked";
this one answers "not locked".

### 8. Maps and saved games over the network

Whoever joins without the map or saved game is sent it in pieces of 2 KiB, some of which may be lost. Following the
community patch: the messages of the transfer must arrive, the pieces are 20 KiB, the sender no longer holds a lock
over the file or spins without rest, and a message counts as lost after 7 seconds, not 3. **Tested** in Northland
only: a saved game of two players was sent to a second program that did not have it, arrived byte for byte, and both
played on. A player with the original program could probably not receive the larger pieces from this one.

### 9. DirectMusic's driver releases a field it never set

`gedx8musicdrv.dll` builds an object for each music segment on a heap of its own C runtime. When the segment's audio
path configuration cannot be had (none of the games' segments has one), its cleanup releases the audio path field at
offset `0x1C0`, which the constructor never wrote. On Windows the block holds zero or a pointer released earlier,
because nothing else uses that heap. With one allocator for all heaps the block could hold the `0xED` bytes the game
writes over freed buffers, and the program crashed. Handled: every `HeapCreate` heap keeps its freed blocks to
itself, as on Windows.

## Addresses

The first place each fix touches, by build (the manifests hold all of them, with the bytes expected there).

| Fix | Cultures 2 | Northland | 8th Wonder | 8th Wonder (ES) | Saga |
| --- | --- | --- | --- | --- | --- |
| 1 school | `0x427799` | `0x42a99a` | `0x42d912` | `0x42d0db` | `0x42d97d` |
| 2 attack radius | `0x45f149` | `0x466b91` | `0x46a982` | `0x46985e` | `0x46a156` |
| 3 marker | `0x40b081` | `0x40b412` | `0x40baa6` | `0x40b4b8` | `0x40baab` |
| 4 vehicle | `0x468176` | `0x47058f` | `0x4742d1` | `0x473236` | `0x473a7e` |
| 5 particle | `0x478d87` | `0x48258f` | `0x486917` | `0x4856c9` | `0x485ef7` |
| 6 host after loading | `0x4cc182` | `0x4daba9` | `0x4e1175` | `0x4df01d` | `0x4e097b` |
| 7 music | `0x4c3c5b` | `0x4d22ab` | `0x4d88bd` | `0x4d6834` | `0x4d7ba7` |
| 8 delivery | `0x4c819a` | `0x4d7115` | `0x4dd6a0` | `0x4db5a3` | `0x4dcefb` |

## Left as they are

- **`Game.exe` of the Saga asks for the CD.** The older of its two single-player programs looks for a CD drive and
  asks for the disc. It is not patched: no copy check is bypassed. `GameSaga.exe`, which the same release installs,
  has no such check, and is what `cultures` runs.
- **The Saga does not network with Northland or 8th Wonder.** Its readme says so.
- **The multiplayer programs (`GameMp.exe`, `Cultures2MP.exe`)** are not run by `cultures` (network games are in the
  single-player programs) and are not patched.

## Not taken from the community patch

- *Version check* (players must have version 99.6): it keeps players with and without the mod apart.
- *Multiplayer log*: appends to the log file instead of overwriting it; nothing a player sees.
- *Saved games with more tributes* get a new version number there, so that the original cannot read them. Here a
  saved game carries its table's length, and the program reads what fits, so no new number is needed.

Its limits and comforts are not faults: they are switches in the program's settings (the tab "Limits and comfort"),
all off unless chosen.

## Not traced

No mission has been played to its end here, so there may well be faults nobody has listed yet.
