# Protocol: Stream Dock 293SV3 (USB `6603:1014`)

Everything here was verified one of two ways: replayed against the physical
panel, or measured from the vendor app's own HID traffic in
`research/capture/`. A gap is marked **unverified** rather than filled in.

## Transport

The 293SV3 exposes two HID interfaces. Only interface 0 (usage page `0xFFA0`,
usage `0x0001`) speaks this protocol; interface 1 is a plain keyboard.

Every **output** report is 1025 bytes:

| Offset | Size | Meaning |
|---|---|---|
| 0 | 1 | report id, always `0x00` |
| 1..4 | 3 | `CRT` |
| 4..6 | 2 | zero padding |
| 6..1030 | 1024 | command word + payload, zero padded |

Image chunks are different: they carry **no** `CRT` prefix. The JPEG bytes
start at offset 1 and run to 1024, zero padded.

## Commands (all verified against captures)

| Opcode | Bytes at offset 6 | Meaning |
|---|---|---|
| `DIS` | `44 49 53` | wake / backlight on |
| `HAN` | `48 41 4e` | sleep |
| `STP` | `53 54 50` | commit the current frame |
| `CONNECT` | `43 4f 4e 4e 45 43 54` | heartbeat, every **10.0 s** |
| `VER` | `56 45 52` | ask for the firmware string |
| `LIG` | `4c 49 47 00 00 <pct>` | brightness, `pct` 0..=100 |
| `CLE` | `43 4c 45 00 00 00 <id>` | clear one key; `id = 0xFF` clears all |
| `QUCMD` | `51 55 43 4d 44` + 5 params | generic command |
| `BAT` | `42 41 54 00 00 <hi> <lo> <id>` | image header for key `id` |
| `LOG` | `4c 4f 47 <be32 len> <kind>` | boot-logo header |

`QUCMD` is sent **exactly once** per connection, as
`51 55 43 4d 44 11 11 00 11 00 11 00`. Its bytes did not change across
brightness, rotation, or screen-off changes in the captures, so do not infer
that it controls them.

## Image upload

```
BAT(len, output_id)   -> ceil(len/1024) data reports -> STP
```

* Each key: 95x95 for the main grid, 80x80 for the three status cells.
* Images are pre-rotated and mirrored: `rotate90().fliph().flipv()`, which
  maps source `(x, y)` to `(y, 94 - x)` for a 95 px panel.
* The hardware limit is 10 240 bytes per frame. The largest frame the vendor
  app ever sent for one key was **6269 bytes**, needing 7 data reports.
* `ULEND` exists in the vendor library but was **never** observed on this
  model. `STP` is what commits.

## Heartbeat

`CONNECT` every 10.0 s, measured across captures (`10.00 s` median, 100+ samples).

## Input reports

Key edges arrive as an `ACK`-prefixed input report:

| Offset | Meaning |
|---|---|
| 0..3 | `ACK` (a leading `0x00` report id may precede it) |
| 9 | key id |
| 10 | `1` = pressed, `0` = released |

The reported id is **not** the logical index. Both edges are reported.

**Verified on hardware:** all 15 main keys report the expected ids and map to
the expected logical cells (top-left `13`, top-right `1`, bottom-left `15`,
bottom-right `3`).

**Unverified:** pressing the three status cells produced no input report in
testing. They paint correctly via `BAT`, but there is no confirmed evidence
that the firmware reports their presses at all. Treat them as output-only
until a capture proves otherwise.

## Deliberately not implemented

* **Boot-logo upload.** The sequence is captured (`LOG` header, then raw
  chunks, then `STP`), but a bad logo is stored in the panel and has bricked
  sibling models. `protocol::logo_header` builds the packet; nothing sends it.
* **`QUCMD` parameters.** Only the one captured packet is reproduced.

## Where the evidence lives

* `research/capture/hid.jsonl`, `hid-boot*.jsonl` — vendor app HID traces.
* `crates/streamdock-core/tests/wire.rs` — byte-for-byte assertions against
  the captured commands.
