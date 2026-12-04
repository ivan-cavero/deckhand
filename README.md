# Deckhand

A native, no-webview control app for the **Mirabox / HotSpot Stream Dock 293SV3** (USB `6603:1014`):
15 LCD keys in a 5x3 grid plus a three-cell status strip. Windows 10/11, one small download, no installer.

> Unofficial. Not affiliated with Mirabox, HotSpot, Elgato, Blizzard, Bulkhead or Discord.
> The window is titled **Stream Dock Studio**.

![Deckhand with the WARDOGS profile](docs/img/wardogs.png)

## What it does

* **Two programs.** `sdd` is a small background service that owns the deck; `studio` is the editor.
  Close the editor and the deck keeps working. Closing the window hides it in the tray (a setting).
* **Fast.** From process start to all 18 keys painted: about 24 ms (measured on the real deck, release build).
* **Real faces.** Built-in icons in three styles (plain, arcane, tactical), your own pictures, GIF, WebP and APNG
  animations (up to 60 fps), live clock and date, text.
* **Two-state keys** (mute / unmute) and press / release chains: hold a key down while you hold the button.
* **Hotkey capture and macro recording.** Press the combination, it is stored.
* **Profiles that follow the program in front.** Name an `.exe` and the deck switches to that profile.
* **Game-aware.** Profiles marked as games send exactly one input per press: no waits, chains or recording.
* **Presets** to start from: Streaming, WoW Raid, WARDOGS, Discord, Dev, Desktop, Showcase.
* **WoW Forever bridge.** Drag spells, items and macros onto an in-game panel; Studio reads
  the addon's saved file and builds the profile with the game's icons. No screen reading.
  See [docs/wow.md](docs/wow.md).
* **AI brief.** Copy a prompt, let an assistant write a profile, paste the JSON back; it is validated key by key.
* **Starts with Windows** (service, and optionally the tray icon). The first run turns the service on.

## Install

1. Download `deckhand-<version>-windows-x64.zip` from the [Releases](../../releases) page and unzip it anywhere
   (keep `studio.exe` and `sdd.exe` in the same folder).
2. Run `studio.exe`. It starts `sdd.exe` if it is not running.
3. Plug the deck in. Your profiles live in `%APPDATA%\StreamDockStudio` (`config.json`, `ui.json`, `assets/`).

Windows SmartScreen may warn about an unsigned program the first time: the exes are not code-signed.
Check the SHA-256 published with the release if you want to be sure what you are running.

## Status

It works on the author's 293SV3. Verified on hardware: connecting, painting profiles, animated keys,
key input, profile switching by foreground program, tray behaviour. **Not yet verified with physical presses:**
two-state keys, push-to-talk holds and recorded macros (covered by tests against a simulated deck).
Discord's mute state is inferred from the key itself, not read from Discord. Video import needs `ffmpeg` and is untested.
The auto-switch cannot see windows running as administrator.

### The boot logo

The app can replace the picture the deck shows at power-on. That write goes into the deck's own memory,
**cannot be read back and cannot be undone** except by writing another picture. It is refused unless you type
`REPLACE` in a confirmation box. Firmware updates and upgrade-mode commands are never sent.

## Build

See [BUILDING.md](BUILDING.md). In short:

```powershell
./build.ps1          # builds, tests nothing, and writes dist/deckhand-<version>-windows-x64.zip
```

## Layout

```
crates/
  streamdock-core/     the driver: protocol, model geometry, image pipeline (no OS code)
  streamdock-hid/      Windows HID backend (direct Win32, no hidapi) and the background session
  streamdock-model/    profiles, keys, faces, macros, persisted config and UI settings
  streamdock-ipc/      daemon <-> window messages over a named pipe
  streamdock-daemon/   sdd: the resident process that owns the deck
  streamdock-media/    pictures, GIF, WebP, APNG and video turned into key frames
  streamdock-actions/  what a key press does (hotkeys, hold, text, launch, media, ...)
  streamdock-widgets/  clock, date and text faces
  streamdock-probe/    a CLI that exercises every driver command
apps/studio/           the window (winit + softbuffer + tiny-skia, CPU rendered)
addon/DeckhandBridge/  the in-game addon the WoW bridge reads, and its Lua tests
docs/                  architecture, wire protocol, firmware notes, design, driver measurements
research/              curated HID captures and ecosystem notes
```

* [docs/architecture.md](docs/architecture.md): processes, IPC, measurements, open gaps
* [docs/protocol.md](docs/protocol.md): the wire format, with what is and is not verified
* [docs/driver.md](docs/driver.md): using the driver as a library, the probe CLI, benchmarks
* [docs/wow.md](docs/wow.md): the WoW Forever bridge, its keys and what is verified

## Credits and licence

MIT, see [LICENSE](LICENSE). Fonts (Barlow, JetBrains Mono: OFL 1.1) and icons (Lucide: ISC;
game-icons.net by Lorc and Delapouite: CC BY 3.0) are listed with their licences in
[apps/studio/assets/NOTICE.md](apps/studio/assets/NOTICE.md). No game artwork is included; the
"arcane" and "tactical" styles are drawn by code.
