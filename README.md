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
```

`raw` exists for protocol work: it prints every input report, decoded or not,
so an unmodelled message is visible instead of silently dropped.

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
* The three status cells paint but are not confirmed to report presses. See
  `docs/protocol.md`.
* Boot-logo upload is captured but intentionally not wired up: a bad logo is
  stored in the panel and has bricked sibling models.
