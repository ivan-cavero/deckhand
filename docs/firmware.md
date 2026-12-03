# Firmware: 293SV3 (`V3.HSV293S_HJDF.02.012.img`)

Offline analysis of the vendor image in `research/firmware/`. Nothing here was
flashed or sent to a device. **Measured** = read directly from the file.
**Inferred** = a conclusion from those bytes, not confirmed on hardware.
The deck currently runs `02.009`; this image is `02.012`, so it is a different build.

## Container (measured)

`AIC.FW` header: platform `d13x`, product `293SHID`, media `spi-nor`.
Eight components, each with offset, size and CRC32 in a `META` table at `0x800`:

| Component | Image offset | Size | Role |
|---|---|---|---|
| `image.updater.psram` | 0x1800 | 0x7010 | RAM init for the USB upgrade mode, `run` |
| `image.updater.spl` | 0x9000 | 0x34210 | updater bootloader, `run` |
| `image.info` | 0x0 | 0x800 | `info.bin` |
| `target.spl` -> `spl` | 0x3d800 | 0x34210 | SPL + U-Boot |
| `target.env` -> `env`,`env_r` | 0x72000 | 0x1000 | U-Boot environment (two copies) |
| `target.os` -> `os` | 0x73000 | 0xa2000 | the application, a FIT image |
| `target.rodata` -> `rodata` | 0x115000 | 0x16000 | FAT12, factory resources |
| `target.data` -> `data` | 0x12b000 | 0x500000 | littlefs, user data |

Flash map from the image itself: `spl 512k, env 128k, env_r 128k, os 2m, rodata 6m, data 5m`.

## What it is (measured strings)

* SoC family **ArtInChip D13x**, SDK **Luban-Lite**, OS **RT-Thread** (not Linux).
* The `os` FIT is uncompressed **RISC-V 32-bit** (576 `c.swsp` against 2 RV64
  prologues), load and entry `0x40000000`, 0xa115c bytes of code, integrity
  `crc32` + `md5` only: **no signature node in the FIT**.
* Application threads named in the binary: `USB_ICON_DISPLAY`, `KEYBOARD_SCAN`,
  `BOOT_IMAGE_READ`, `BOOT_IMAGE_WRITE`, plus a `hid_recv` path with its own
  statistics line and a `clear_last_icon` object.
* Display: `panel-st7701s2` on an RGB interface, a hardware JPEG decoder
  (`/dev/aic_ve`, `mjpeg_decoder.c`). Our JPEG key frames are decoded by that engine.
* The boot logo lives at `/data/logo_jpg_dir/test_logo.jpg` (littlefs). The factory
  copy is in `rodata` (FAT12, `LOGO_J~1/TEST_L~1.JPG`). That matches the protocol
  note that `CLE ... DC` restores the factory logo.

## Boot chain and recovery (measured strings)

BootROM (`PBP`) -> SPL (PSRAM training) -> U-Boot -> RT-Thread.

* Environment contains `osAB_now/next`, `rodataAB_*`, `dataAB_*`,
  `upgrade_available`, `bootlimit=5`, `bootcount=0`. U-Boot has
  `aic_ota_version_fallback`: after `bootlimit` failed boots it reverts to the
  previous slot. This is an A/B rollback, but only if both slots are populated.
* Three ways into upgrade mode are named: "Enter upgrade mode by software",
  "Enter upgrade mode by hardware PIN", and `aicupg brom` ("device will reset to
  Boot ROM upgrade mode"). The OS also has `aicupg hid` and "Reboot to the upgrade mode".
* The vendor tool talks `libusb` to the device in that mode (see
  `research/vendor/ajazz/docs/protocols/streamdeck/akp_dfu_protocol.md`, second-hand).
  The CBW/CSW and CRC details there are **not** verified here.

## Not known yet

* Whether the BootROM upgrade path is reachable on a unit whose OS is broken
  (the "hardware PIN" is a test point or a pad: location unknown).
* Whether the SoC has secure boot fused. SPL prints `image_authentication failed`,
  so a check exists; the FIT has no signature, so it may be a hash check only.
* Where boot time goes. No timestamps have been measured yet.
* The opcodes (`CRT`, `BAT`, `STP`...) are not contiguous strings in the OS, so the
  HID command parser needs disassembly (Ghidra, RISC-V 32 with the C extension,
  base `0x40000000`, file offset `0x800`).
* Whether `02.009` -> `02.012` changes anything we depend on.

## Rules until that is known

1. No write to `spl`, `env`, `os`, `rodata` or `data` from this repo.
2. A firmware change needs a restore path that has been exercised, plus an
   explicit go-ahead.
3. The logo upload stays behind its existing confirmation.
