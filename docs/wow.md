# The WoW Forever deck bridge

The deck can press the same spells, items and macros you already use in World of Warcraft
Forever. The point is that you do not type anything twice: drag what you use onto the
addon's panel in the game, and Studio builds the profile from it.

There are two halves.

* **The addon**, `addon/DeckhandBridge`, runs in the game. It remembers what you put on
  its fifteen slots and writes it to `WTF\SavedVariables\DeckhandBridge.lua`.
* **Studio** watches that file and turns each slot into a key: the icon from the game and
  the key combination that presses it.

## What is not used, and why

* **No screen reading.** The deck never looks at the game window, takes no screenshot and
  reads no pixels. If it cannot work without looking, it does not do it.
* **No memory reading, no injection.** The addon and the file it writes are the only
  channel.
* **The file is written on `/reload` or logout**, never while you play. After dropping
  something onto the panel, type `/reload` (or log out) and press **Sync** in Studio.

## The fifteen keys

The deck sends these combinations; the addon binds each one to a hidden secure button, so
the press happens in the game's own secure code and works for spells, items, macros and
cast sequences.

| Slots | Keys |
|---|---|
| 1–12 | `Ctrl+Alt+F1` … `Ctrl+Alt+F12` |
| 13–15 | `Ctrl+Shift+F1` … `Ctrl+Shift+F3` |

Slots 13–15 use a second set because the game has no `F13`–`F24` keys.

A key the game already uses for something else is **not** taken over. The addon leaves it
alone and says so on the panel; free it in *Key Bindings* and press **Re-apply deck keys**.

## In the game

1. Open `/deckhand` (or the addon compartment button).
2. Drag a spell, item or macro **from an action bar** onto a slot. Dragging from the
   spellbook or the bags works too, as long as the cursor holds it.
3. Right-click a slot to clear it. In combat, slots are locked and nothing changes.
4. Type `/reload` so the game writes the file.

`/deckhand keys` lists every slot and its key. `/deckhand status` says whether the keys
are still bound and which ones belong to something else.

![The WoW Forever panel in dark mode](img/wow-panel.png)

## In Studio

Turn on **WoW Forever** in Settings. The top bar then shows a **WoW** button.

* **Sync** reads the saved file and replaces the keys of the `WoW Forever` profile.
* **Install addon** copies the bundled addon into the client. The files are compiled into
  Studio, so the packaged build can install it with no extra folder.
* **Pick folder** is for a client in an unusual place.
* **Get icons** downloads the icon pictures into the app's own `assets` folder, once per
  icon, from `wow.zamimg.com`. This is a network call from your machine and it only
  happens when you press it.

Icons are matched by the game's icon file IDs against the community listfile
(`wowdev/wow-listfile`), which is embedded in Studio as
`apps/studio/assets/wow-icons.tsv.gz`. The download is only for the pictures; the names
and shapes are local. If an icon is missing, the key still works and Studio draws a
fallback face.

The profile is named `WoW Forever`, switches on `Wow.exe`, and sends one input per press
(the game profile policy).

## What has been verified, and what has not

Verified without a game:

* The addon's Lua runs against a stand-in client and every check passes: drops of a spell,
  an item and a macro; the secure attributes each one needs; right-click clearing;
  conflicts left alone; combat refusing changes; the shape of the saved file.
* Studio reads exactly the file the game writes (a test uses the addon's own output).
* The embedded addon installs into a scratch client whole.

Not verified: a real client. The addon has not yet been loaded in Forever, because the
game was closed while this was written. Presses, SavedVariables timing and the panel's
look are unconfirmed on hardware.

## Running the addon tests

```powershell
cargo test -p streamdock-ui --bin studio the_addon_works
```

Lua is built from source for the test binary (`mlua`, `vendored`), so no interpreter
is needed. The stand-in client is `addon/test/client.lua`; the checks are in
`addon/test/addon-test.lua` and read like the list above.
