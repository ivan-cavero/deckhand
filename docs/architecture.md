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
  streamdock-daemon/  `sdd`: owns the deck, paints profiles, runs actions, serves IPC
  streamdock-actions/ action decoding/validation + Windows executor
  streamdock-widgets/ generated key images (clock, date, text)
  streamdock-probe/   diagnostic CLI
apps/streamdock-studio/   the Tauri build, to be replaced by the native UI
```

Dependencies point one way: `model` and `core` know nothing about the machine;
`hid` is the only crate with `unsafe`; `daemon` composes them; clients talk to
the daemon only through `ipc`.

## Processes

* **`sdd`** (daemon). Single instance: owning the socket `streamdock-studio`
  (`\\.\pipe\streamdock-studio`) is the lock. A supervisor thread finds the
  panel, opens a `DeckSession`, paints the active profile and forwards key
  events; a press runs the key's action chain on its own thread. A replug
  repaints. One thread per client reads requests; one writer thread per client
  sends replies and events, so lines never interleave.
* **UI**. Not written yet. It will connect with `streamdock_ipc::connect()`.

`cargo run -p streamdock-ipc --example ctl -- state` is a command-line client
(`state`, `config`, `apply NAME`, `key PROFILE N IMAGE`, `watch`, ...).

## Wire format

One JSON document per line, at most 1 MiB. Client sends `{"id":n,"request":{...}}`;
the daemon answers `{"kind":"reply"|"failure","id":n,...}` and pushes
`{"kind":"event","type":"key"|"connection"|"configChanged",...}`. Images are
never sent: the daemon reads the paths in the config.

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
* Widgets (clock, date) are not part of the config yet, so the daemon cannot
  refresh them.
