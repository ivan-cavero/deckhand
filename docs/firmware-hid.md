# Firmware HID parser (293SV3, app image `02.012`)

Offline reverse engineering of `os.bin` (FIT payload, RV32GC, base `0x40000000`). Nothing was
sent to a device or flashed. Every statement is tagged:

* **[decompiled]**: read from Ghidra's decompiler or disassembly of this image.
* **[inferred]**: follows from registers or call arguments, but the final step was not read.
* **[guess]**: plausible, not backed by code.

Addresses are virtual (`0x4003xxxx`); file offset = address - 0x40000000 + 0x800.

Tooling caveat: the core uses T-Head (Xuantie) custom instructions (`th.*`: indexed loads, `th.extu`,
`th.addsl`, byte swaps, cache ops). Ghidra 12.1.3 shows them as `custom0` or bad data and truncates
some decompilations (the USB receive thread, the DRA branch). Those parts were read from the disassembly.
Function names below are mine; the image has no symbols.

## Threads and entry points

| Address | Role |
|---|---|
| `0x40031c30` | `main` (called from `0x40010be0`): starts the threads, then polls once per second for the upgrade flag |
| `0x40031ea6` | creates `USB_ICON_DISPLAY` (entry `0x40032a90`, prio 0), `BOOT_IMAGE_READ` (`0x40032d8a`, prio 5), `BOOT_IMAGE_WRITE` (`0x40032c16`, prio 5), `KEYBOARD_SCAN` (`0x40033574`, prio 2) and `USB_DATA_RECEIVE` (`0x40032470`, prio 0x1e); stack 0xa000 each [decompiled] |
| `0x40032e34` | `usbd_hid_custom_init`: two 0x80020-byte buffers, semaphores `hid_recv`, `boot logo`, `boot logo write`, `clear_last_icon`, `g_usb_recv_sem`; sets `g_usb_state=1` [decompiled] |
| `0x40032470` | **USB OUT receive thread**: calls the parser for every packet |
| `0x40031fba` | **command parser** |
| `0x40032a90` | icon display thread |
| `0x40033260` | key scan and ACK reports |
| `0x400335ba` / `0x400337f2` | per-key draw / clear dispatch (jump tables at `0x40080534` / `0x40080580`) |
| `0x40073e38` | JPEG/PNG decode to the framebuffer (hardware decoder, mpp) |
| `0x40063232` | fill rectangle (clear) |
| `0x40033b02` | present (STP) |
| `0x40033016` / `0x4003307c` | backlight on (PWM ch 2) / off |

## 1. Commands the parser accepts

The USB thread accepts only transfers of exactly **0x400 bytes** and passes each to `0x40031fba`
**[decompiled]**. The report id is not part of that buffer, so protocol.md's offset N is offset N-1 here
**[inferred]**. The parser checks `buf[0..2] == "CRT"`, then switches on the first character at
`buf[5]` (opcode letters at `[5..7]`):

| Opcode | Letters | Bytes used | Effect [decompiled] |
|---|---|---|---|
| `CLE` | C,L,E | `[11]` = id | `clear_pending=1`; clear key `id` (below); if `[11]=='C'` ("DC"): `host_state=0`, signal the boot-logo thread (reload the stored logo), `dirty=1`; then `transfer_mode=0` |
| `CONNECT` | C,O,N,N,E,C,T | none | sets a flag at `0x400b4754`. **Nothing in the image reads that flag** (no xref) |
| `STP` | S,T,P | none | if `host_state==-1` then 1; if `clear_pending`: present the back buffer (`0x40033b02`) and clear it |
| `DIS` | D,I,S | none | if `host_state==0`: clear all + `host_state=1`; backlight on at the stored brightness; `display_on=1` |
| `DRA` | D,R,A | see below | **not in protocol.md**: draw a JPEG/PNG at an arbitrary position |
| `LOG` | L,O,G | `[8..11]` BE32 length, `[12]` kind | starts a logo upload (mode 4) |
| `LIG` | L,I,G | `[10]` = percent | stores brightness (default 0x50 = 80), applies it immediately |
| `BAT` | B,A,T | `[10..11]` BE16 length, `[12]` key id | starts a key image upload (mode 5) |
| `KEY` | K,E,Y | `[9..16]` | **not in protocol.md**: copies 8 bytes and queues them on IN endpoint `0x81` (an 8-byte boot-keyboard-sized report) [decompiled]; endpoint 1 is probably the keyboard interface [guess] |
| `HAN` | H,A,N | none | backlight off, `display_on=0` |
| `APP` | A,P,P | `[11]` | **not in protocol.md**: reboot into the upgrade mode (section 5) |

**Not handled:** `VER` and `QUCMD`. There is no branch for first letter `V` or `Q`; the packet is
dropped. This matches "no reply to VER" on `02.009` **[decompiled]**. The firmware string is served by the
HID class control path (`0x4002ba62`, `bRequest < 0xc` jump table), which was not decoded [guess].

`LIG` takes `[10]`, matching protocol.md. Values below 15 are raised to **15** and nothing clamps the
top: PWM duty is `pct * 300` out of period 30000 (`0x40033016`) [decompiled].

### DRA layout

Receive mode 3. `[9..11]` is a BE24 total length. At `0x400329f2`:
* `[13..14]`, `[15..16]`, `[17..18]`, `[19..20]` are BE16 (the swap and zero-extend are `th.*` ops [inferred]).
* Passed to `0x40073e38` as `(data = buf+0x20, len-0x20, a2 = [17..18], a3 = [19..20], a4 = [13..14], a5 = [15..16], 1)`.
* `0x40073e38` uses **a2, a3 as x, y** (clamped to the screen size); a4, a5 are not used by the decoder.
  So probably x = `[17..18]`, y = `[19..20]`, and `[13..16]` are w and h, informational [inferred].
* The decoder accepts **JPEG (FF D8)** and **PNG** (`?PNG`); other data returns -1 [decompiled].
* No EOI check for DRA. Largest payload about 0x80020 - 0x400 - 0x20 bytes (receive buffer).

## 2. Key image path (BAT + chunks + STP)

1. `BAT` packet: mode 5, `recv=0`. The **header packet itself is copied to `buf[0..0x3ff]`**, and chunk
   n lands at `buf + 0x400*n`. The JPEG starts at `buf+0x400` [decompiled].
2. Chunks are copied 0x400 at a time into the 0x80020-byte buffer. If `recv + 0x400 >= 0x80021`,
   it logs "The data length %d is too long" and resets [decompiled].
3. Complete when `recv >= len + 0x400`, where `len` is BE16 `[10..11]`. The thread then checks
   `buf[0x400+len-2..-1] == FF D9`. If the JPEG end marker is missing the frame is **silently dropped**
   [decompiled, `0x400327aa`].
4. Otherwise it writes a fixed **0x2b28-byte record** (0x400 header + payload) into a ring buffer of
   0x35f20 bytes (about 20 records), sets mode 2 and signals the display thread.
5. `USB_ICON_DISPLAY` reads one 0x2b28 record, takes `len = BE16[10..11]` and `id = [12]`, and calls
   `0x400335ba(jpeg, len, id)`. This dispatches by `id` (valid **0..18**; 0 is a no-op; bigger ids
   are ignored) to `0x40073e38` with the cell origin.
6. **Max key image = 0x2b28 - 0x400 = 10024 bytes.** A larger `len` still passes the EOI test but the ring
   record is cut off, so the frame is corrupt [inferred]. This is a little below the 10240 in protocol.md.
7. **Placement: one shared framebuffer** (480x854 portrait, the `0x1e0 x 0x356` constants), decoded by the
   hardware JPEG engine **directly into it at (x, y)**. There is no per-key buffer. Cell geometry is set at
   boot by `0x40033586`: cell 96x96, column pitch 149, row pitch 148, origin x=42, y=139;
   status cells 80x80 [decompiled].
   * ids 1..15: 3 columns x 5 rows, row-major, `x = 42 + 149*col`, `y = 139 + 148*row` [inferred from the
     per-id adds; the shift amounts are `th.addsl` ops].
   * ids 16..18: status cells at `y = 6`, `x = 50, 199, 348` [inferred].
   * These are **framebuffer coordinates, before the physical rotation**.
8. Double buffering: `0x400b476c` is the back-buffer index (the decoder adds the second page offset when
   it is non-zero). `CLE 0xFF` flips the index and clears the whole screen. `STP` presents it through
   an ioctl (`0x4643`), but **only if a `CLE` set `clear_pending`** (initial value 1). It is unclear
   whether a bare `BAT`+`STP` without a `CLE` is shown at once (it draws into the index already
   presented) [guess].
9. `CLE id` (`0x400337f2`): ids 1..18 clear a rectangle at the cell origin, 100x100 for the grid and
   112x112 for the status cells. `0x43` ('C') clears the full screen. `0xFF` flips the page and clears
   the full screen. Other ids are no-ops [decompiled].

## 3. Display, backlight, heartbeat

* Backlight is PWM channel 2 (`0x40033016`: period 30000, duty `pct*300`). `HAN` calls `0x4003307c`,
  which stops that channel. Whether it disables or only changes duty was not decoded [guess].
* **No screen timeout, sleep timer or idle timer was found** in the application range
  (`0x40031c30..0x40033b68`). The only waits are `rt_thread_mdelay`: 1000 ms (main poll), 500 ms
  (after a logo write and after the logo-mode backlight blink), 1500 ms (before USB init, section 4),
  30 ms (key scan period) and 60 ms (debounce) [decompiled].
* **CONNECT has no timeout effect in this build**: it writes one flag that nothing reads [decompiled].
  The 10 s heartbeat in the vendor app is therefore not needed by this firmware.
* `KEYBOARD_SCAN` (`0x40033260`) reads 3 strobes x 5 inputs. It sends a 0x200-byte `ACK\0\0OK` report
  (`[9]` key id, `[10]` 1 down / 0 up) on IN endpoint 2 [decompiled]. Behaviour by state:
  * **host_state = 1, display on**: press then release reports, as expected.
  * **host_state = 1, display off**: the key press only wakes the screen and sends **only a release** report.
  * **host_state in {-1, 0}** (no host yet): a key press toggles the backlight and sends nothing.
* A completed logo write sends an all-zero-id `ACK\0\0OK` report (0x200 bytes, at `0x4009f8f4`) [decompiled].

## 4. Boot and splash

* Boot chain: BootROM -> SPL -> U-Boot (`bootdelay=0` in `boot.bin`, so no U-Boot countdown; the env
  has no `bootcmd`, only the A/B and `bootlimit` variables) -> RT-Thread [decompiled strings].
* Init table at `0x40078830` includes `0x40032e34` (HID init, also builds the USB serial string from the
  efuse), `0x40033586` (cell geometry) and `0x40032b5a` (signals the `boot logo` semaphore).
* `BOOT_IMAGE_READ` (`0x40032d8a`): on that signal it opens `/data/logo_jpg_dir/test_logo.jpg`, reads it
  into the second 0x80020 buffer and decodes it **full screen at (0, 0)** (`0x40032cea`).
* **Boot-time constants.** Initial `host_state = -1`. After the logo is drawn the thread does
  `mdelay(1500)` and **only then calls the USB device init** (`0x4002b8ca`: descriptors, DWC2 setup at
  `0x10200000`, a few 200000-iteration busy loops). USB enumeration cannot start until
  **logo decode + 1.5 s** [decompiled; reading `0x4002b8ca` as the point where the device attaches is
  [inferred]]. This delay is hard-coded in the app image. U-Boot adds no delay.
* A logo upload (`LOG`): copied into the second buffer, `BOOT_IMAGE_WRITE` writes
  `/data/logo_jpg_dir/test_logo.jpg` (open flags 0xa02, falling back to 0x402), sends the ACK, and
  re-signals the display thread. Body max about 0x80020 - 0x400 bytes (about 523 000). The 61 672-byte
  figure in protocol.md is far below that [decompiled].
* `LOG` mode 4 and `BAT` mode 5 share the receive code; completion is by byte count (`recv >= len+0x400`),
  so `STP` is not what ends a logo upload [decompiled]. The `kind` byte `[12]` is **not examined** by the
  paths read here, so how kinds 1 and 2 differ was not found [guess: it is consumed in the truncated
  mode-4 branch].

## 5. Upgrade-mode entry (described, not tested)

`APP` (`CRT\0\0APP`, offsets `[5..7]`): sets `upgrade_req = ([11] != 0xFF) ? 2 : 1` (`0x40031fba`).
The main thread (1 s poll, `0x40031c30`) sees the flag, turns the backlight off and runs the shell
command **`aicupg`** (`[11] == 0xFF`) or **`aicupg hid`** (any other `[11]`) [decompiled]. The strings
"Reboot to the upgrade mode" and "Enter upgrade mode by software" belong to the same family
[guess for the exact link]. There is no confirmation, token or auth check in the parser. Any HID-capable
process can send this report, so the host app must **never** send an `APP` packet.

## 6. Open items

* The mode-4 (`LOG`) end-of-transfer branch and where `kind` is used (truncated decompilation).
* The class-request path for GET_REPORT (firmware string).
* `0x4002b8ca` was read structurally, not line by line.
* The T-Head ops that were guessed (`th.addsl`, byte swaps) should be re-checked with an objdump that
  knows XTheadBa/XTheadBb.
* Nothing here is checked on hardware.
