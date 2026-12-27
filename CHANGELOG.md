# Changelog

## 1.0.1 (2026-12-27)

- **iPhone and iPad** (new): the web page hands you an added game as an app (`.ipa`), with its translated code inside.
  Install it with AltStore or Sideloadly, which sign it with your Apple ID. iOS runs no code made on the device, so
  games cannot be added in the app itself, and one app holds as much code as fits in 64 MB (about four games with their
  multiplayer programs). The map editors are not offered there. Saved games are in the app's folder in the Files app.
  **Not yet run on a device.**
- In the browser, a game could stop with a full stack: a loop that other code jumps into was split into several
  functions, and every round of it took stack. Such loops are in the music of Cultures 2, Northland, 8th Wonder and the
  Saga, in the network library of Cultures 1, in the Saga's game program and in the map editors. The code of added games
  is translated anew once.
- In the browser, a game's thread that ended in the middle of its code, and the end of the program, could stop the game
  with an error.

## 1.0.0 (2026-12-26)

The five games (Cultures, Cultures 2, Northland, 8th Wonder of the World, the Saga), recompiled and played from
your own copy. Nothing of the games is included or downloaded. Since 0.1.0 the project has been rewritten in Rust.

### One program

- `cultures`: a start screen with all five games. Add a game from its GOG installer, the Gold CD image, a zip or an
  installed folder; its code is translated on the first start. No C compiler is needed.
- A game can be added in several languages; the system's is preselected, else English. Files two installs share are
  stored once.
- In the browser: the game is added and translated on your machine; nothing is uploaded. The web page also offers
  each added game, or all of them, as a download ready to play (zip for Windows, AppImage for Linux, APK for
  Android), and the program alone for each system.
- Games can be prepared to ship with the program (`cultures add PATH --into DIR`); those cannot be removed.

### Display

- Cultures 2, Northland, 8th Wonder and the Saga: in a mission the resolution follows the window, the screen or the
  browser's page. They draw in 32-bit colour (`-- -gfx_screen_depth:16` for the old way).
- Scaling filters: pixel exact, smooth, bicubic, Lanczos, xBR, AMD FSR 1.0, scanlines, CRT. They are shaders on the
  graphics card: OpenGL, OpenGL ES and WebGL, and Vulkan, Metal and Direct3D 12 through SDL's `gpu` renderer
  (`SDL_RENDER_DRIVER=vulkan`, `metal`, `direct3d12`). Without a graphics card only pixel exact and smooth are
  offered. Direct3D needs Microsoft's `dxc` when the program is built (a Windows SDK has it).
- On a wide screen the pictures before the main menu and the loading screen keep their shape; movies are shown
  without the black bars built into them.
- The mouse wheel zooms in in every game (8th Wonder and the Saga only zoomed out). Cultures 1's wheel is set to
  zoom once (its own setting was the perspective); turned up it zooms in, as in the others.
- The frames per second can be shown, in an extended form also where the time of a frame goes.

### Controls

- Settings menu in the game (F12, gamepad Guide, or "Recomp Options" in the game's options): full screen,
  resolution, scaling, frame limit, pointer, gamepad, touch gestures, back to the start screen. It speaks the game's
  language (English, German, Spanish, French, Italian, Polish). All controls are listed in the README.
- Touch and pen: a drag moves the map and glides on after a flick; hold, then drag, draws a selection frame; hold and
  lift right-clicks; two fingers move the map and pinch turns the wheel. The pen also hovers, and draws a frame at
  once with its button held. A tap on a text field opens the on-screen keyboard.
- Gamepad control.
- The intro and logos can be skipped, the pointer can be 1x to 4x (under X11 3x and 4x only with Vulkan), and Print
  or F11 writes the game's picture as PNG.

### The games

- Cultures 2, Northland, 8th Wonder and the Saga: six faults of the originals and the multiplayer music and map
  transfer are fixed ([docs/ORIGINAL-BUGS.md](docs/ORIGINAL-BUGS.md)). Resuming a saved multiplayer game whose other
  player does not have it no longer fails.
- A second tab of the settings, "Limits and comfort", for those four games, all off until chosen: larger limits
  (people, houses, animals, map objects, pathfinders, missions, tributes), walls next to obstacles, farther sight,
  switchable list filters, selection keys, the assistant's extras and no walking bonus for two tribes. From the next
  start.
- Cultures 1: resizing the window in a mission froze the game; the first start of the Gold CD version drew the game's
  own pointer and ignored its settings. Both fixed.

### Map editors (Northland, 8th Wonder, Saga)

- Dialogs were hidden under the main window (new map, player characteristics and others), so the editor seemed to
  hang. Fixed.
- The editor takes the game's resolution and scaling filters and follows the window; its main window always fills
  it. Drawing the map view is faster.
- Not offered on Android: opening the editor crashed the app on a device, and the cause is not found yet.

### Speed

- Much less processor time in missions: MMX as vector instructions (in the browser too), the drawing of sprites and
  their shadows in Rust (the same pixels as the games' own functions, compared for millions of them), and the frame
  limit now also holds while the picture does not change.

### What has been run, and what not

Run, mostly with scripted input, on Linux in a virtual machine: intros, menus and missions of all five games, the
map editors, saving and loading, the filters with OpenGL, OpenGL ES and Vulkan, and missions of the Saga in Firefox.

Not yet:

- No mission has been played to its end by hand. Game speed has not been measured against the original.
- Sound and music by ear; a match between two players since the rewrite; saved games in the browser.
- The Windows, macOS and ARM64 builds have not been run by hand. Metal and Direct3D have never run, nor the
  filters on a graphics card outside a virtual machine.
- The fixes for Android have not been tried on a device; touch and pen not on real hardware.
- The Spanish 8th Wonder was not run after the latest changes. Walls, sight, speed, the assistant's window and some
  keys of "Limits and comfort" have not been tried in play.
- Network games only work between copies of this project, not with the original Windows games.

Open: in Cultures 1 the view after loading a saved game is not where it was when saving (not known whether the
original does the same).
