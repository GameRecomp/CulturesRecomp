# Changelog

## 1.0.0 (not yet released)

The five games (Cultures, Cultures 2, Northland, 8th Wonder of the World, the Saga), recompiled and played from
your own copy. Nothing of the games is included or downloaded.

### One program

- Map editors: the main window always fills the area; it can no longer be dragged away, leaving the blue desktop.
- Map editors: their area takes the game resolution of the settings (the window's size, or divided by the factor
  chosen) and follows the window, so the scaling filters apply to them too. Run in scripts in the Northland, 8th
  Wonder and Saga editors: new map, painting, objects, buildings, overview map, save and load, resizing.
- Map editors: dialogs were painted over by the main window and could not be seen (new map, player characteristics,
  the about box and others), so the editor seemed to hang. Windows now stay above the window that owns them. The
  editor's copies of its view are made row by row instead of pixel by pixel. The reference pictures of the about box
  from the C build show the old fault and differ now.
- The function that draws the sprites' shadows is ours too (three divisions a pixel in the game's code, above all
  slow in a browser): a scripted Saga mission ran in a fifth less time. Compared with the game's own function for 5
  million shadows in Cultures 2, Northland, 8th Wonder and the Saga, without a different pixel.
- In the browser the games' MMX instructions are translated to WebAssembly vector instructions; each was a call into
  the runtime. A Saga mission in Firefox took about 17 ms of game code a pass instead of 21 to 37. Games added before
  are translated again when they are next played.
- Missions use much less processor time (Northland at 2272x1166 in scripted runs: 55 % of a core instead of all of
  one, and about 59 pictures a second instead of 45): the frame limit holds for pictures that are no different from
  the last one too (the game ran unbraked over those), and a 32-bit picture is compared and copied once. The FPS
  display counts all of the game's frames, with a line for those shown: its times per frame looked several times
  larger while nothing moved.
- The mouse wheel zooms in in every game. 8th Wonder and the Saga only zoomed out. Cultures 1 comes set to change the
  perspective with the wheel: it is set to zoom once (a later choice in the game's options stays), and the wheel
  turned up zooms in as in the others. Run in scripted missions (the Spanish 8th Wonder was not).
- Missions need a fifth to a third less processor time (Northland, scripted runs): the function that draws sprites
  with transparency is now ours. Its picture was compared with the game's own function for 23 million sprites in
  missions of Cultures 2, Northland, 8th Wonder and the Saga, without a different pixel. The Spanish 8th Wonder has
  the same code and was not run.
- Less work per frame: MMX shifts by a fixed count are translated as such, and a 32-bit picture is converted row by
  row instead of pixel by pixel. A few per cent in scripted runs, within their spread of about 10 %.
- Touch and pen: dragging over a mission's map moves it, and it glides on after a flick; holding first and then
  dragging draws the selection frame; holding and lifting right-clicks. The pen hovers, and with its button held
  draws a frame at once. The three-finger tap is gone (the menu is "Recomp Options" in the game). Run with scripted
  fingers in all five games' missions; not tried on a touch screen or with a pen.
- Android: the games inside an all-in-one app were never copied out of it, so none showed as installed. Not yet tried
  on a device.
- `cultures`: a start screen with all five games. Add a game from its GOG installer, the Gold CD image, a zip
  or an installed folder; its code is translated on the first start.
- A game can be added in several languages; the system's is preselected, else English. Files two installs share
  are stored once.
- On a wide screen the pictures before the main menu and the loading screen keep their shape, with black at the
  sides; movies are shown without the black bars built into them.
- A "Recomp Options" button in the game's own menu (the options window; in Cultures 1 a mission's main menu) opens
  the settings. The settings can show the frames per second, and in an extended form where the time
  of a frame goes (game code, Windows layer, picture, graphics card, waiting).
- Cultures 2, Northland, 8th Wonder and the Saga: in a mission the resolution follows the window, the screen or
  the browser's page as they change (the main menu is scaled until then).
- Dragging the map with the middle mouse button no longer runs away.
- The window cannot be made smaller than 640 x 480.
- The web page offers each added game as a download, ready to play: the program with the game's files and its
  code translated in the browser, as a zip (Windows), an AppImage (Linux) or an APK (Android). It also offers the
  program alone for each system. All added games and languages also come as one
  download.
- Games can be prepared to ship with the program (`cultures add PATH --into DIR`); those cannot be removed.
- The same in the browser: the game is added and translated on your machine; nothing is uploaded.
- Settings menu in the game (F12, gamepad Guide): full screen, resolution and widescreen,
  scaling, frame limit, mouse pointer, gamepad, touch gestures, and a way back to the start screen. It speaks the
  running game's language (English, German, Spanish, French, Italian, Polish).
- Scaling filters: pixel exact, smooth, bicubic, Lanczos, xBR, AMD FSR 1.0, scanlines, CRT. They are shaders on the
  graphics card: with OpenGL (asked for first on every system), OpenGL ES and a browser's WebGL, and with Vulkan,
  Metal and Direct3D 12 through SDL's `gpu` renderer (`SDL_RENDER_DRIVER=vulkan`, `metal`, `direct3d12`). Direct3D
  needs Microsoft's `dxc` when the program is built (a Windows SDK has it). Without a graphics card only pixel exact
  and smooth are offered. The wheel zoom of the four later games goes through them too. FSR is offered in the browser
  again. The enlarged pointer is smoothed; under X11 it can be 3x and 4x only with Vulkan. Run in scripts in a
  virtual machine: OpenGL and OpenGL ES, Vulkan (every filter pixel-identical to OpenGL), and the Saga in Firefox.
  Metal and Direct3D have not been run, nor any of it on a real graphics card or on Android.
- Android: the app failed to start with "cannot locate symbol __clear_cache". Fixed in the code; not yet run on a
  device.
- Cultures 2, Northland, 8th Wonder and the Saga draw in 32-bit colour (`-- -gfx_screen_depth:16` for the old way).
  Missions, films, zoom and saved games were run in scripts; about as fast as 16-bit.
- The "Recomp Options" button is on the options window's "General" page only; it also showed on the others.
- Cultures 1: resizing the window in a mission froze the game; the loading picture was stretched on wide screens; in
  the Gold CD version the first start drew the game's own pointer and ignored its settings. Fixed, and checked in
  scripts with the GOG English, GOG German and Gold versions. Open: after loading a saved game the view is not where
  it was when saving (not known whether the original does the same).
- A tap on a text field (name, host address, chat) opens the system's on-screen keyboard. Not tried on a touch device.
- Gamepad and touch control.
- The games' own graphics options show the level of detail only; the rest is in the settings menu.
- Cultures 2, Northland, 8th Wonder and the Saga: six faults of the originals and the multiplayer music and map
  transfer are fixed (docs/ORIGINAL-BUGS.md).
- The settings have a second tab, "Limits and comfort", for those four games, all off until chosen: larger limits
  (people, houses, animals, map objects, pathfinders, missions, tributes), walls next to obstacles, farther sight,
  switchable list filters, selection keys, the assistant's extras and no walking bonus for two tribes. From the next
  start. Run in scripts: missions start with everything on; saved games load across limits (Cultures 2); the list
  filters (8th Wonder) and the key for single women (Northland) work. Walls, sight, speed, the assistant's window and
  the other keys have not been tried in play.
- The intro and logos can be skipped, the pointer can be 1x to 4x, and Print or F11 writes the game's picture as PNG
  to `screenshots` in the settings folder. The pointer's size and the screenshot keys have not been tried by hand.
- Fixed: resuming a saved multiplayer game whose other player does not have it failed ("compression failed").
- Written in Rust on SDL3. No C compiler is needed to play.
- Missions need less than a third of the processor time of the first translation: MMX as vector instructions,
  block copies in one go, jumps on the compared values.

### Shown to work, and not yet

Shown in scripted runs on Linux and, for the start of Cultures 1 and Northland, in Firefox:

- Intros, menus and first missions of all five games; the map editors of Northland, 8th Wonder and the Saga.

Not yet tried:

- No mission has been played to its end by hand. Game speed has not been measured against the original.
- Sound and music by ear; a match between two players since the rewrite; saved games in the browser.
- Windows, macOS and ARM64 builds have not been run by hand; Android has not been run at all.
- Network games only work between copies of this project, not with the original Windows games.
