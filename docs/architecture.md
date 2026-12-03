# Architecture

Stream Dock Studio is a resident daemon plus a native UI. The deck belongs to the
daemon; the UI is a window onto it and can be opened and closed without the deck
noticing.

```
crates/
  streamdock-core/    protocol, model geometry, image encoding. No OS code.
  streamdock-hid/     Windows HID backend (CreateFileW, overlapped I/O) + DeckSession
  streamdock-model/   domain: Config, Profile, KeySlot, Action chains, config paths
  streamdock-ipc/     messages + local socket (named pipe) between daemon and clients
  streamdock-daemon/  `sdd`: owns the deck, paints profiles, plays animations, runs actions, serves IPC
  streamdock-actions/ action decoding/validation + Windows executor
  streamdock-media/   image / GIF / WebP / APNG / video -> key-sized JPEG frames
  streamdock-widgets/ generated key images (clock, date, text)
  streamdock-probe/   diagnostic CLI
apps/studio/        the native UI (separate work; talks to `sdd` over `ipc` only)
```

The Tauri app (`apps/streamdock-studio`) is deleted. Its job is split: the daemon owns the
deck, `apps/studio` is the window.

Dependencies point one way: `model` and `core` know nothing about the machine;
`hid` is the only crate with `unsafe`; `daemon` composes them; clients talk to
the daemon only through `ipc`.

## Processes

* **`sdd`** (daemon). Single instance: owning the socket `streamdock-studio`
  (`\\.\pipe\streamdock-studio`) is the lock. A supervisor thread finds the
  panel, opens a `DeckSession`, paints the active profile and forwards key
  events. A replug repaints. One thread per client reads requests; one writer
  thread per client sends replies and events, so lines never interleave.
* **UI** (`apps/studio`). Connects with `streamdock_ipc::connect()`; the daemon keeps
  working when it is closed.

`cargo run -p streamdock-ipc --example ctl -- state` is a command-line client
(`state`, `config`, `apply NAME`, `create NAME`, `delete NAME`,
`put-profile FILE.json [PREVIOUS]`, `boot-logo PATH [--confirm]`, `brightness N`,
`wake`, `sleep`, `watch`, `shutdown`).

## What the daemon does (`crates/streamdock-daemon`)

| Module | Job |
|---|---|
| `engine` | State and requests. `apply(profile)` prepares every face, clears the cells the previous profile painted and this one does not, paints by **logical index**, and hands moving faces to the scheduler. A key whose file is missing or undecodable is reported (`problems()`, stderr, and the `ApplyProfile` failure text) and the rest of the profile is still painted. |
| `looks` | A face ready to paint: `Image`/`Icon` are decoded from `slot.image`; `Motion` is loaded and baked with `streamdock-media`; `Widget::Text` is drawn once; `Clock`/`Date` are live. Relative paths are relative to the config directory. |
| `scheduler` | **One** writer thread owns every animated key and live widget. Each tick it picks frames from the wall clock (`Baked::frame_at`), uploads only keys whose frame changed (`queue_key_jpeg`) and sends one `refresh()`. The tick follows the fastest `fps` among animated keys (capped at `MAX_FPS` = 30). Widgets alone wake once a minute (never later than 30 s); nothing animated means it waits on a condition variable (no wake-ups). It shares the panel through `DeckSession::with_device`; a *generation* counter drops frames prepared before a newer paint, so a stale frame never lands on a key that was just repainted. It stops when the profile changes, when the panel is lost, and pauses on `Sleep`. |
| `chains` | Runs action chains on worker threads. `SwitchProfile` is intercepted and applied by the daemon, never sent to the executor. A small set remembers every key a `KeyDown` left pressed; it is released on a profile switch, on panel loss and on `Shutdown`. |
| `validate` | Everything `PutProfile` checks before the config is touched (below). |
| `autoswitch` (+ `sys`) | Windows only. Every 500 ms: foreground window -> process id -> exe file name (`QueryFullProcessImageNameW`). The first profile (name order) whose `rule` equals the exe name, ignoring case, is applied. It reacts only to *changes* of the foreground exe, so a manual profile choice is not undone while the same program stays in front; no matching rule keeps the current profile. The two Win32 blocks in `sys` carry their safety comments. |
| `bootlogo` | Builds the boot-logo upload exactly like `probe logo --confirm --overwrite-boot-splash` (`encode_logo`, `logo_upload_for`, **Splash** slot, then `clear_all`). |
| `link` | `DeckLink`: the object-safe view of the panel the engine and the scheduler use. `DeckSession` is the real one; tests use a device over a recording transport, so paint, animation and boot-logo writes are asserted byte for byte without hardware. |

Toggle keys (`slot.alt`): each press flips an in-memory state and repaints that key with the
other face; the state resets to the first face whenever a profile is applied. The press chain
runs on a worker thread; the release chain runs when the key comes up (push to talk: `KeyDown`
on press, `KeyUp` on release).

### `PutProfile` validation

Nothing is saved unless all of this passes. Key numbers in messages are 1-based (key 1 is
logical 0): name non-empty and unique unless it equals `previous`; app rule is an exe name, not a
path; brightness 0..=100; each `logical` < key count and used once; every image/icon/alt file exists
and has a readable image header; `Motion` fps 1..=30 and the file decodes through
`streamdock-media`; every action passes `streamdock_actions::validate` (`key 6, press step 2: ...`).
With `policy: oneInputPerPress`: no `Wait`, no `SwitchProfile`, no hotkey with `repeat` > 1, at most one
input per press (`TypeText`, `Launch`, `Url`, `Media`, `Hotkey`, `KeyDown` each count one; a
`KeyDown` with its matching `KeyUp` is one input held), and the release chain may only contain the
`KeyUp` of a key the press chain holds. When `previous` differs from the name the profile is
renamed (the active profile follows). A profile that is active is repainted afterwards, and
`configChanged` is broadcast.

## Wire format

One JSON document per line, at most 1 MiB. Client sends `{"id":n,"request":{"type":...}}`;
the daemon answers `{"kind":"reply"|"failure","id":n,...}` and pushes
`{"kind":"event","type":"key"|"connection"|"configChanged",...}`. Images are
never sent: the daemon reads the paths in the config.

Changes in this revision: `SetKeyImage` and `SetKeyActions` are gone (edit a profile and send it
whole with `putProfile`). New: `{"type":"putProfile","profile":{...},"previous":"Old name"|null}`
and `{"type":"setBootLogo","path":"...","confirm":true}`. `setBootLogo` **overwrites the splash
stored in the panel**; without `"confirm":true` the daemon refuses and writes nothing. On success
the request also records `bootBackground` and repaints the keys. `applyProfile` answers with a
failure that begins `"<name>" is on the panel, but N key(s) could not be painted: ...` when some
keys had problems; the profile is applied anyway. `getState` reports the active profile and
whether the panel is connected.

The socket uses the platform default access rules for a named pipe. That is fine
for a single-user desktop; it is not a boundary against another local user.
Tightening it is open work.

## Measured, on the real 293SV3 (release builds)

| What | Result |
|---|---|
| process start -> 18 keys painted, direct Win32 (probe `startup`) | 22-24 ms (was 275-410 ms with hidapi) |
| `sdd` start -> deck ready with a 15-key profile (decode + paint) | 17.5-18.4 ms, measured from `main`; excludes OS process creation |
| window, softbuffer (CPU), process start -> first frame | 64-91 ms |
| window, wgpu 30 default backends, -> first frame | 1.0-1.7 s |
| window, wgpu 30 DX12 only, -> first frame | 0.49-0.55 s (adapter request alone ~0.35 s) |

The window numbers come from a throwaway spike (winit 0.30, one cleared frame)
on this machine. They are why the UI renders on the CPU (tiny-skia into a
softbuffer surface) and initializes a GPU only later, if ever.

## Decisions and known gaps

* Switching profiles clears cells the new profile does not use (the daemon tracks
  what it painted). The Tauri build painted `profile.keys` in sequence instead of
  by logical index, which put images on the wrong keys for sparse profiles.
* `Shutdown` stops the daemon and leaves the deck as it is; it does not restore
  the factory logo or sleep the panel.
* On start the daemon always repaints (about 1 ms per key). Skipping the repaint
  when the screen is known to be intact needs a reliable "was the panel
  power-cycled" signal; none is implemented.
* The daemon has no tray icon and no autostart yet; it runs as a console process.
* The hidapi fallback in `streamdock-hid` for non-Windows platforms has not been
  compiled or run.
* The clock face is `HH:MM` and the date face `DD/MM`, in local time, drawn with the 5x7
  bitmap font. The widgets crate now shrinks a line that is wider than the key (before, a
  5-character date drew only its first glyph).
* A toggle key's state is not shared with clients and is lost when a profile is applied.
* Auto switch cannot see an elevated (administrator) foreground window from a normal
  process; such a window is ignored rather than treated as a change.
* Animations pause on `Sleep` and resume on `Wake`; a panel put to sleep by its own timeout is
  not noticed, so the scheduler keeps sending frames.
