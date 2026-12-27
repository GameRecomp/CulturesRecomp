<p align="center">
  <img src="tools/icons/cultures1.svg" width="96" alt="Cultures icon">
  <img src="tools/icons/cultures2.svg" width="96" alt="Cultures 2 icon">
  <img src="tools/icons/northland.svg" width="96" alt="Northland icon">
  <img src="tools/icons/eighthwonder.svg" width="96" alt="8th Wonder icon">
  <img src="tools/icons/saga.svg" width="96" alt="Saga icon">
</p>

# CulturesRecomp

**Play your own copy of a Cultures game on today's systems**, as one native program or right in your browser.

## 👉 [**Play in the browser: gamerecomp.github.io/CulturesRecomp**](https://gamerecomp.github.io/CulturesRecomp/) 👈

CulturesRecomp is an unofficial project that rebuilds the *Cultures* games by Funatics as native programs for
today's systems, from your own copy: no emulator, no Wine, no DOSBox. The game's own code is translated ahead of
time ("static recompilation") and runs on a small replacement for the parts of Windows and DirectX it uses.

> Unofficial fan project. Not affiliated with Funatics, THQ Nordic, JoWooD or GOG.
> This repository contains **no game code and no game data**, and it never will: you bring the game.

## The games

| | Game | What you need |
|-|------|---------------|
| <img src="tools/icons/cultures1.svg" width="32" alt=""> | **Cultures: Discovery of Vinland** (Die Entdeckung Vinlands) | the GOG installer, English or German (`setup_cultures_2.1.0.12.exe`) |
| <img src="tools/icons/cultures2.svg" width="32" alt=""> | **Cultures 2: The Gates of Asgard** (Die Tore Asgards) | the GOG installer, English or German (`setup_cultures2_2.1.0.10.exe`) |
| <img src="tools/icons/northland.svg" width="32" alt=""> | **Cultures: Northland** (Reise nach Nordland) | the GOG installer, English, German or Spanish (`setup_northland_2.1.0.9.exe`) |
| <img src="tools/icons/eighthwonder.svg" width="32" alt=""> | **Cultures: 8th Wonder of the World** (Das Achte Weltwunder) | the GOG installer, English, German or Spanish (`setup_8th_wonder_2.1.0.9.exe`) |
| <img src="tools/icons/saga.svg" width="32" alt=""> | **Cultures – Die Saga** (German) | a zip of the folder the game was installed to from its CD (`Game.exe` and `DataX` in it) |

The German *Cultures Gold* CD (with the add-on *Die Rache des Regengottes*) can be added from its image. Steam copies are not supported yet.

## How to play

### The program

1. Download `cultures` for your system from the [releases](https://github.com/GameRecomp/CulturesRecomp/releases/latest)
   and unpack it: Windows, Linux (x86-64 and ARM64 each), macOS (Apple silicon and Intel), or the Android `.apk`.
2. Start it. The start screen shows the five games.
3. **Add** a game: its GOG installer, the *Cultures Gold* CD image, a zip, or an installed folder (also by dropping
   it onto the window).
4. Press **Play**. The first start translates the game's code and takes a few seconds; later starts do not.

The web page can also hand you a game as a download that needs no browser: Windows (zip), Linux (AppImage) or
Android (APK), with your game and its translated code inside.

**iPhone and iPad:** the web page is the only way, as iOS runs no code made on the device. Add your game there, take
"iPhone, iPad" on its card, and install the `.ipa` with [AltStore](https://altstore.io/) or
[Sideloadly](https://sideloadly.io/). This is new and has not been tried on a device yet.

A game added in several languages offers each on its card; your system's language is preselected, else English,
and your choice is remembered. Files the installs have in common are stored once.

On Linux the program uses the system's fonts (`fonts-liberation` or DejaVu). macOS may ask you to allow a program
from an unidentified developer.

From a terminal:

```sh
cultures add setup_northland_2.1.0.9.exe   # add a game
cultures list                              # what was added
cultures northland                         # play it
cultures --game-dir /path/to/an/install    # play a folder without adding it
```

### In the browser

Open the [page](https://gamerecomp.github.io/CulturesRecomp/), add your installer (or the Saga zip) and play. The
game is translated and kept in your browser; nothing is uploaded. It needs a browser with WebAssembly stack
switching (JSPI): current Chrome, Edge or Firefox.

## Playing

### Controls

The games keep their own mouse and keyboard controls. The program adds:

| Keyboard and mouse | |
|-|-|
| Settings menu | **F12**, or "Recomp Options" in the game's options |
| Full screen | **Alt+Enter** |
| Screenshot (PNG) | **Print** or **F11** |
| Scroll the map | arrow keys; in the four later games also dragging with the middle button |
| Mouse wheel | zoom the map in and out (Cultures 1's mission menu can set it to the perspective instead) |

| Touch | |
|-|-|
| Tap | left click |
| Drag on the map | move the map; after a flick it glides on |
| Drag elsewhere (window, list, minimap) | drag with the left button |
| Hold (0.6 s), then drag | draw a selection frame |
| Hold, then lift | right click |
| Two fingers dragged | move the map |
| Two fingers pinched | mouse wheel |
| Tap on a text field | the system's on-screen keyboard |

A pen works like a finger. It also moves the pointer without touching, and with its button held a drag draws a frame
at once. "Touch gestures" in the settings turns holding and two-finger dragging off.

| Gamepad | |
|-|-|
| Left stick | pointer |
| A / B | left / right click |
| X / Y | space / enter |
| Right stick, d-pad | scroll (arrow keys) |
| Shoulder buttons | mouse wheel |
| Start | Escape |
| Guide, or Start + Back | settings menu |

### Settings

The map editors (the start screen's "Editor" button; not on Android and iOS) take the same resolution and filters.

The menu sets the resolution (the window's or the screen's size, larger figures at ×1.5 to ×3, fixed sizes including
widescreen), how the picture is scaled (pixel exact,
smooth, bicubic, Lanczos, xBR, FSR, scanlines, CRT; all but the first two are shaders on the graphics card), a frame
limit and the mouse pointer. It is stored in `config.json` in the program's folder (Linux `~/.local/share/culturesrecomp/cultures/`,
Windows `%APPDATA%\culturesrecomp\cultures\`). Saved games are in `culturesrecomp/<game>/` beside it (iOS: the app's folder in the Files app).

Faults of the original games that the program corrects are listed in [docs/ORIGINAL-BUGS.md](docs/ORIGINAL-BUGS.md);
code of others is named in [THIRD-PARTY.md](THIRD-PARTY.md).
The settings' tab "Limits and comfort" raises the games' limits and adds conveniences; all of it is off until chosen.

## State

All five games start and run: intros, menus, campaigns, sound and music, saving, LAN games, and the map editors of
Northland, 8th Wonder and the Saga. It is young software: no campaign has been played to its end by hand, and
several builds have not been run on real hardware. What has and has not been tried: [CHANGELOG.md](CHANGELOG.md).
Reports are welcome as [issues](https://github.com/GameRecomp/CulturesRecomp/issues).

## For developers

How it works, how to build it from source and the project's documentation:
[**docs/DEVELOPMENT.md**](docs/DEVELOPMENT.md).

## License

[MIT](LICENSE) applies to the code in this repository. The games themselves are the property of their
rights holders. Buy them (for example on GOG) to use this project.
