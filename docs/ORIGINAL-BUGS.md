# Bugs and quirks of the original games

What the recompiled programs inherit from the originals, or had to live with to run them. The code is translated as
it is: a bug of the game is still there unless it is listed here as handled. Findings belong here only when they were
traced to the original's own code; how they were found is in [RESEARCH.md](RESEARCH.md).

## Handled

### DirectMusic driver releases a field it never set (C2 engine)

`gedx8musicdrv.dll` builds an object for each music segment on a heap of its own C runtime. When the segment's audio
path configuration cannot be had (none of the games' segments has one), its cleanup releases the audio path field at
offset `0x1C0`, which the constructor never wrote. On Windows the block holds zero or a pointer released earlier,
because nothing else uses that heap. With one allocator for all heaps the block could hold the `0xED` bytes the game
writes over freed buffers, and the program crashed.

Handled: every `HeapCreate` heap keeps its freed blocks to itself, as on Windows.

## Left as they are

### `Game.exe` of the Saga asks for the CD

The older of the Saga's two single-player programs looks for a CD drive and asks for the disc. It is not patched: no
copy check is bypassed. `GameSaga.exe`, which the same release installs, has no such check, and is what `cultures`
runs.

### The Saga does not network with Northland or 8th Wonder

The Saga's readme says so.

## Not traced

No other fault of the originals has been found yet. No mission has been played to its end, so there may well be some.
