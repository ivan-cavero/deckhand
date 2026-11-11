# Stream Dock Studio

A native console for the Mirabox / HotSpot Stream Dock 293SV3 (`USB 6603:1014`):
15 LCD keys in a 5x3 grid plus a three-cell status strip.

This repository currently holds the **Rust driver and its diagnostic CLI**.
The desktop app is being rebuilt on top of them.

## Layout

```
crates/
  streamdock-core/     the driver: protocol, model geometry, image pipeline
  streamdock-probe/    a CLI that exercises every driver command
docs/protocol.md       the wire format, with what is and is not verified
research/              vendor HID captures, firmware strings, extracted symbols
```

## Using the driver

```rust
use streamdock_core::{device, image_util};

let deck = device::open_first()?;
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
cargo run -p streamdock-probe -- bench       # open, session, key paint, shutdown
```

`raw` exists for protocol work: it prints every input report, decoded or not,
so an unmodelled message is visible instead of silently dropped.

`bench` measures the operations a user waits on against the real deck. Sample
results on the 293SV3 (`8730DB78250F`):

| Operation | Median |
|---|---|
| `open_first()` (enumerates) | 198 ms |
| `open_known()` (path already known) | **1.2 ms** |
| `begin_session(80)` (wake, brightness, hello, clear) | 2.9 ms |
| Assign one key, already encoded | 2.6 ms |
| Assign one key, encode + upload | 6.9 ms |
| `shutdown()` (restore logo + sleep) | 1.4 ms |

The open cost is **entirely enumeration**: the Windows backend opens every
HID interface on the machine (~30 here) before applying the VID filter, and
narrowing the filter does not help (180 ms vs 187 ms measured). The driver now
builds one shared hidapi context instead of one per `open`, which halved
`open_first` from 351 ms to ~198 ms. A caller that keeps the previous path
reconnects in **1.2 ms** with `open_known`, so enumerate only once per
process and reuse the path.

`startup` measures the whole thing end to end, from process start to all 18
keys lit. Release build; the debug build is not meaningful here, its encoder
is ~13x slower and made a previous estimate of the paint cost 3x too high.

| Phase | First run | Later runs (cached path) |
|---|---|---|
| hidapi context init | 181 ms | 191 ms |
| find + open the deck | 184 ms | **1.2 ms** |
| session open (`begin_session`) | 0.9 ms | 0.8 ms |
| paint 18 keys + one `STP` | 20 ms | 20 ms |
| **until the deck shows everything** | **388 ms** | **214 ms** |

So a warm start shows the whole deck in about **0.21 s**; a first launch takes
about twice that because it must enumerate.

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
| Encode all 18 cells | 4.9 ms |
| `Model::cell` lookup | 2.1 ns |

The takeaway: a native-size key assignment costs **~0.3 ms of CPU**, so the
6.9 ms client-measured `set_key_image` is USB round-trips, not computation.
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
cargo doc --no-deps --workspace
```

Lints are configured once in `Cargo.toml` (`[workspace.lints]`) and
`clippy.toml`; there is no `#![deny(warnings)]` in source.

## Known limits

* Windows only for now: the action layer and foreground-app detection will use
  Win32 APIs.
* The three status cells paint but do not report presses: the firmware sends
  no press/release for them, and the vendor SDK documents them as
  display-only. See `docs/protocol.md`.
* Boot-logo upload is captured but intentionally not wired up: a bad logo is
  stored in the panel and has bricked sibling models.
