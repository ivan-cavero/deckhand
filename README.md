# Stream Dock Studio

A native console for the Mirabox / HotSpot Stream Dock 293SV3 (`USB 6603:1014`):
15 LCD keys in a 5x3 grid plus a three-cell status strip.

Two programs, built from this workspace:

* **`sdd`**, the daemon. It owns the deck: it paints profiles, plays animated keys, runs key
  actions and switches profile when a program you named comes to the front. It keeps working
  with no window open.
* **`studio`**, the native window (no webview). It edits profiles, icons, pictures, animations
  and macros, shows the deck and tests its keys live, and starts `sdd` when none is running.

```
cargo build --release -p streamdock-daemon -p streamdock-ui
target/release/studio.exe        # starts target/release/sdd.exe next to it if needed
```

Your profiles and the pictures they use live in `%APPDATA%\StreamDockStudio`
(`config.json`, `ui.json` for the theme and window size, `assets/`).

## Layout

```
crates/
  streamdock-core/     the driver: protocol, model geometry, image pipeline (no OS code)
  streamdock-hid/      Windows HID backend (direct, no hidapi) and the background session
  streamdock-model/    profiles, keys, faces, macros, persisted config and UI settings
  streamdock-ipc/      daemon <-> client messages over a local socket
  streamdock-daemon/   sdd: the resident process that owns the deck
  streamdock-media/    pictures, GIF, WebP, APNG and video turned into key frames
  streamdock-actions/  what a key press does (hotkeys, hold, text, launch, media, ...)
  streamdock-widgets/  clock, date and text faces
  streamdock-probe/    a CLI that exercises every driver command
apps/studio/           the window
docs/architecture.md   crates, processes, measurements, open gaps
docs/protocol.md       the wire format, with what is and is not verified
docs/firmware.md       what the firmware image contains (offline analysis)
docs/design/vision.md  the design and where it goes
research/              vendor HID captures, firmware strings, ecosystem research
```

Third-party fonts and icons are listed, with licenses, in `apps/studio/assets/NOTICE.md`.

## Using the driver

```rust
use streamdock_core::image_util;

let deck = streamdock_hid::open_first()?;
deck.begin_session(80)?;                    // wake, brightness, hello, clear
let card = image_util::test_card(deck.model(), 0)?;
deck.set_key_image(0, &card)?;              // encodes and uploads one key
```

Errors are one `streamdock_core::Error` enum, and every variant carries the
value that failed. Nothing in the library panics on a fallible path, and every
index into the panel is checked: `cell`, `output_id`, `image_size` and the write
methods all return `None` or `UnknownControl` for a control that does not exist.

### Features

`serde` is off by default; enable it when the types need to cross a JSON or IPC
boundary:

```toml
streamdock-core = { path = "crates/streamdock-core", features = ["serde"] }
```

## The probe CLI

```
cargo run -p streamdock-probe -- list
cargo run -p streamdock-probe -- version
cargo run -p streamdock-probe -- test        # paint every key, then watch input
cargo run -p streamdock-probe -- one 3
cargo run -p streamdock-probe -- brightness 60
cargo run -p streamdock-probe -- raw         # hex-dump unknown input traffic
cargo run -p streamdock-probe -- logo art.jpg   # boot logo: dry run, no device
cargo run -p streamdock-probe -- bench       # open, session, key paint, shutdown
```

`raw` exists for protocol work: it prints every input report, decoded or not,
so an unmodelled message is visible instead of silently dropped.

**The Windows backend no longer uses hidapi** (`crates/streamdock-hid`): it lists HID
interface paths with the Configuration Manager and opens the matching ones with
`CreateFileW`. Measured on the same deck, release build, `probe startup`:

| | hidapi (tables below) | direct Win32 |
|---|---|---|
| find + open | 147 ms | 2.9 ms |
| open, path remembered | 1.1 ms | 0.09 ms |
| **process start until 18 keys are painted** | **410 ms first, 275 ms warm** | **24 ms first, 22 ms warm** |

About 20 ms of the 22 is painting the 18 keys. The tables below were taken with
hidapi and stay as the record of what that backend cost.

`bench` measures the operations a user waits on against the real deck. Sample
results on the 293SV3 (`8730DB78250F`), hidapi backend:

| Operation | Median |
|---|---|
| `open_first()` (enumerates) | 144 ms |
| `open_known()` (path already known) | **1.1 ms** |
| `begin_session(80)` (wake, brightness, hello, clear) | 0.8 ms |
| Assign one key, already encoded | 0.9 ms |
| Assign one key, encode + upload | 1.2 ms |
| `shutdown()` (restore logo + sleep) | 1.3 ms |

`bench` discards one warm-up call per operation and leaves 30 ms of quiet
between samples. Without that pacing it measures the driver's write queue
rather than the operation: 5 uploads back to back made the *pre-encoded* key
assignment look slower than the encode+upload that does strictly more work.
The difference between the last two rows (~0.3 ms) is exactly the encoder
cost, which is the check that the numbers are now meaningful.

The open cost is **entirely enumeration**: the Windows backend opens every
HID interface on the machine (~30 here) before applying the VID filter, and
narrowing the filter does not help (180 ms vs 187 ms measured). The driver
keeps one shared hidapi context and refreshes it in place, so enumeration does
not pay a second platform init. A caller that keeps the previous path reconnects
in **1.1 ms** with `open_known`, so enumerate only once per process and reuse
the path.

`startup` measures the whole thing end to end, from process start to all 18
keys lit. Release build; the debug build is not meaningful here, its encoder
is ~13x slower and made a previous estimate of the paint cost 3x too high.

| Phase | First run | Later runs (cached path) |
|---|---|---|
| hidapi context init | 241 ms | 244 ms |
| find + open the deck | 147 ms | **1.3 ms** |
| session open (`begin_session`) | 0.7 ms | 0.8 ms |
| paint 18 keys + one `STP` | 20 ms | 21 ms |
| **until the deck shows everything** | **410 ms** | **275 ms** |

So a warm start shows the whole deck in about **0.27 s**; a first launch takes
about half again as long because it must enumerate.

What each optimisation bought, measured on the device:

| Path | Time |
|---|---|
| `paint_panel`, 18 keys, parallel encode, one `STP`, cold cache | 20 ms |
| `paint_panel` again, same images (encode cache hit) | **15 ms** |
| `paint_panel`, only 5 keys assigned | 5 ms |
| `begin_session_preserving` + no repaint (see below) | **0.4 ms** |
| Single key, encode + upload | ~5 ms |

Four things are now in the driver:

* **Parallel encoding.** 18 frames are split across cores; ~2 ms instead of
  ~5.5 ms. Below four frames it encodes inline, so concurrent per-key calls do
  not each spawn a thread.
* **Skipping unassigned cells.** `paint_panel` takes `Option<&DynamicImage>`
  per cell, so a sparse profile only pays for the keys it uses.
* **One commit for the whole panel.** Eighteen `STP` reports become one.
* **An encode cache** keyed by a content hash of the source pixels. A profile
  switch usually re-uses the same images, and a hit skips encoding entirely.

And the big one, now that the panel's retention is confirmed on hardware:

**The 293SV3 keeps its framebuffer across a process exit and across
sleep/wake.** A key press wakes the panel and the last painted keys are still
on it. So a restart that knows the on-screen content has not changed can call
`begin_session_preserving` and put **nothing** on the wire — 0.4 ms — for a
total warm start of just the hidapi init. Painting is then only needed when
the content actually differs.

The remaining ~185 ms is the hidapi context init, once per process. It cannot
be skipped through the safe API, so a GUI should call `device::warm_up()` on a
background thread while the window draws.

JPEG quality changes the bytes on the wire and therefore the upload time: all
18 keys are 69 KB at q90 (~85 reports) but 41 KB at q50 (~57 reports).

A 30 fps animated repaint sustained **30.3 fps**, and the raw write path
measured ~700 uploads/s in the throughput probe, so animation has headroom.

The CPU half is repeatable: `cargo bench` times encoding, where `Lanczos3`
resampling dominates.

| Benchmark | Time |
|---|---|
| Encode 95x95 frame, native size | 256 µs |
| Encode 80x80 side cell | 179 µs |
| Encode 512x512 frame, resampled | 4.4 ms |
| Encode all 18 cells, serial | 4.0 ms |
| Encode all 18 cells, `encode_many` (what `paint_panel` runs) | **1.4 ms** |
| `Model::cell` lookup | 2.1 ns |

Both paths are measured on purpose: `paint_panel` uses `encode_many`, so a
serial-only number would time a path no caller runs and hide a regression in
the one that matters.

The takeaway: a native-size key assignment costs **~0.3 ms of CPU**, so
client-measured `set_key_image` is mostly USB round-trips, not computation.
Large source images are the real cost and are worth pre-resizing at import.

## Key input

The panel reports both edges of every press as a 512-byte `ACK` report (id at
offset 9, state at 10). It does **not** repeat while a key is held, so
`InputEvent` carries the hold duration, measured host-side from the press
timestamp and reported on the release:

```rust
let event = device.read_event(Duration::from_millis(250))?;
// event.pressed == false, event.held == Some(Duration::from_millis(120))
```

Verified on hardware (`research/notes/input-2026-11-11.md`): 220 edges across
two sessions, holds from 9 ms to 7.34 s, and no lost edges. Long-press and
auto-repeat are derived by the UI from `held`; the firmware sends no repeat.

`probe read` and `probe live` print every edge with `held N ms`, flagging a
hold over 500 ms as a long press.

**Why the vendor captures show no input:** the frida hooks sampled the
`ReadFile` buffer on entry, but these reads are overlapped and the buffer is
filled only when `GetOverlappedResult` completes. Zero `ACK` reports in 275 000
captured lines is a measurement artifact, not absence.

## Checks

```
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo test --workspace --all-features
cargo doc --no-deps --workspace
cargo bench --no-run
```

The same set runs in CI (`.github/workflows/ci.yml`) on every push and pull
request, plus a build at the declared MSRV (`rust-version` in `Cargo.toml`,
currently 1.88 because `image` 0.25 requires it).

Lints are configured once in `Cargo.toml` (`[workspace.lints]`) and
`clippy.toml`; there is no `#![deny(warnings)]` in source. `streamdock-core`
additionally sets `#![forbid(unsafe_code)]` and `#![warn(missing_docs)]`.

Every write path is unit-tested without hardware: `device.rs` drives the real
`StreamDockDevice` over a mock `Transport`, so `set_key_jpeg`, `paint_panel`,
`begin_session`, `shutdown` and `read_event` are asserted byte for byte.

## Known limits

* Windows only for now: the action layer and foreground-app detection will use
  Win32 APIs.
* The three status cells paint but do not report presses: the firmware sends
  no press/release for them, and the vendor SDK documents them as
  display-only. See `docs/protocol.md`.
* **Boot-logo upload works**, through the splash slot: `LOG(len, 0x02)` + raw
  1024-byte reports + one `STP`, with the body composed at 854x480 and rotated
  to the stored 480x854 portrait buffer, up to 61 672 bytes. The `0x01` slot is
  the sleep/screensaver image and does not change the boot background. There is
  still no read-back and no in-device reset, so `probe logo` writes only with
  `--confirm` + `--overwrite-boot-splash`; the factory splash is reproducible
  byte-for-byte from `research/capture/firmware-splash-2-61568.jpg`. See
  `docs/protocol.md#boot-logo-upload`.
* `VER` is not answered on firmware `V3.HSV293S.02.009`: the firmware string
  comes from the input-report path (`firmware_version`), and `query_firmware`
  is a diagnostic that documents the empty result.
