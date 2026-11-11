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
| 6..1025 | 1019 | command word + payload, zero padded |

Image chunks are different: they carry **no** `CRT` prefix. The JPEG bytes
start at offset 1 and run to 1024, zero padded.

## Commands (all verified against captures)

| Opcode | Bytes at offset 6 | Meaning |
|---|---|---|
| `DIS` | `44 49 53` | wake / backlight on |
| `HAN` | `48 41 4e` | sleep |
| `STP` | `53 54 50` | commit the current frame |
| `CONNECT` | `43 4f 4e 4e 45 43 54` | heartbeat, every **10.0 s** |
| `VER` | `56 45 52` | ask for the firmware string; sent by the vendor app, **no reply observed** on `02.009` |
| `LIG` | `4c 49 47 00 00 <pct>` | brightness, `pct` 0..=100 |
| `CLE` | `43 4c 45 00 00 00 <id>` | clear one key; `id = 0xFF` clears all |
| `QUCMD` | `51 55 43 4d 44` + 5 params | generic command |
| `BAT` | `42 41 54 00 00 <hi> <lo> <id>` | image header for key `id` |
| `LOG` | `4c 4f 47 <be32 len> <kind>` | boot-logo header |

`QUCMD` is sent **exactly once** per connection, as
`51 55 43 4d 44 11 11 00 11 00 11 00`. Its bytes did not change across
brightness, rotation, or screen-off changes in the captures, so do not infer
that it controls them.

`CLE 00 00 44 43` (payload `CLE\0\0DC`) restores the factory logo rather than
clearing a key by id. `StreamDockDevice::shutdown` sends that packet followed
by `HAN`, which is what the vendor app does on a clean exit.

## Image upload

```
BAT(len, output_id)   -> ceil(len/1024) data reports -> STP
```

* Each key: 95x95 for the main grid, 80x80 for the three status cells.
* Images are pre-rotated and mirrored: `rotate90().fliph().flipv()`, which
  maps source `(x, y)` to `(y, 94 - x)` for a 95 px panel.
* The hardware limit is 10 240 bytes per frame. The largest frame the vendor
  app ever sent for one key was **6269 bytes**, needing 7 data reports.
* The commit is `STP`. `ULEND`, which other Stream Dock families (the AKP05)
  use as an upload sentinel, does not exist in this model's vendor SDK and was
  never observed in the captures, so it is not modelled.

## Reading the firmware string

`VER` is what the vendor app sends, but on firmware `V3.HSV293S.02.009` it
produced **no** input report within 1.5 s, reproducibly. The string is readable
through `IOCTL_HID_GET_INPUT_REPORT` (the same call the vendor app makes), which
Windows answers with the buffered report: `V3.HSV293S.02.009` as plain ASCII.
`StreamDockDevice::firmware_version` uses that path; `query_firmware` is kept as
a diagnostic and documents the empty result rather than pretending otherwise.

## Heartbeat

`CONNECT` every 10.0 s, measured across captures (`10.00 s` median, 100+ samples).

## Input reports

Key edges arrive as an `ACK`-prefixed input report:

Every key edge is one **512-byte** input report:

| Offset | Meaning |
|---|---|
| 0..3 | `ACK` |
| 5..7 | `OK` |
| 9 | key id |
| 10 | `1` = finger down, `0` = finger up |

The reported id is **not** the logical index. This layout is identical to the
vendor SDK's reader (`readcontroller.cpp` checks `ACK`/`OK` and reads
`response[9]`/`response[10]`).

**Verified on hardware** (`research/notes/input-2026-11-11.md`, firmware
`V3.HSV293S.02.009`): ids 2, 3, 7, 8, 10, 11, 12, 13 and 14 arrived with both
edges and mapped to the expected logical cells (top-left `13`, top-right `1`,
bottom-left `15`, bottom-right `3`).

Behaviour the driver must account for:

* **No repeat while held.** A key held for 7.34 s produced exactly one press
  and one release. Long-press and auto-repeat have to be computed host-side
  from the press timestamp.
* **Press/release normally alternate.** Over 220 measured edges the stream was
  balanced. One single orphaned press (key 11, no release before a second
  press) was seen once and is **unexplained**; it is not a general firmware
  trait. Windows duplicates every input report to each open handle (verified
  with two concurrent readers: 108 of 108 edges matched), so extra handles --
  including the vendor app running at the same time -- do not split the
  stream. The driver still tracks held keys defensively, because a repeated
  press must restart the hold timer rather than produce a nonsensical
  duration.

**Unverified:** pressing the three status cells produced no input report in
testing, and the vendor SDK comments that they have "no press or release
actions; it only supports display functionality". Treat them as output-only.

**Why the vendor captures contain no input:** the capture hooks sample the
`ReadFile` buffer on entry, but these HID reads are overlapped and the data is
only written when `GetOverlappedResult` completes. The absence of `ACK` in
`research/capture/*.jsonl` is a measurement artifact, not evidence of absence.

## Boot-logo upload

### Verified on hardware

Two slots exist behind the `LOG` header, distinguished by the type byte at
offset 12:

| Type | Slot | What it does |
|---|---|---|
| `0x01` | [`LogoKind::Button`] | what the 293SV3's own "change logo" button writes; the **sleep / screensaver** image. A body sent here does not become the boot background. |
| `0x02` | [`LogoKind::Splash`] | the **boot background**. This is the one that renders at power-on. |

The type byte is the whole trick: the same 480x854 body that renders blank
through `0x01` fills the screen through `0x02`. The vendor documentation said
"byte 12 = `0x02` (logo type -- splash)" all along.

The body travels over plain HID (`WriteFile`), not WinUSB: a capture with
`hid.dll` and `winusb.dll` hooked recorded zero `WinUsb_WritePipe` events while
an upload ran.

### Working recipe

```
LOG(len, 0x02) -> raw 1024-byte data reports (no CRT) -> STP
```

1. Compose in the geometry the user sees: **854x480 landscape**.
2. Rotate into the stored buffer: **480x854 portrait** (`rotate270`).
3. Encode JPEG; the ceiling is **61 672 bytes**, the size of the firmware's own
   splash. (23 070 was one vendor upload's weight, not a device limit.)
4. Send the header, the body as raw 1024-byte reports, then exactly one `STP`.
5. The `STP` also commits those bytes to the **visible framebuffer**, so clear
   or repaint the keys immediately afterwards.

Verified end to end with both the firmware's own splash (61 568-byte JPEG
extracted from `research/firmware/V3.HSV293S_*.img`) and a generated test card:
both fill the screen with correct orientation.

### Restoring the factory splash

The factory artwork is reproduced byte-for-byte in
`research/capture/firmware-splash-2-61568.jpg` (480x854, the vendor's cat
splash). Uploading it with type `0x02` restores the factory look:

```
probe logo research/capture/firmware-splash-2-61568.jpg --raw --confirm --overwrite-boot-splash
```

### Failure mode to expect

An upload can leave
`hid_write/WaitForSingleObject: (0x000003E5) Overlapped I/O operation is in
progress`, after which the panel refuses every command and even reports no
firmware string. A **physical USB replug** clears it; the descriptor, product
string and firmware version all come back. No hardware damage was observed.

## Deliberately not implemented

* **`QUCMD` parameters.** Only the one captured packet is reproduced.

## Where the evidence lives

* `research/capture/hid.jsonl`, `hid-boot*.jsonl` — vendor app HID traces.
* `crates/streamdock-core/tests/wire.rs` — byte-for-byte assertions against
  the captured commands.
