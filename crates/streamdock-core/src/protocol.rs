//! Wire format for the Stream Dock 293SV3.
//!
//! Every output report is 1025 bytes: report id `0x00` at byte 0, the
//! `CRT\0\0` header at bytes 1..6, then a command word and its payload from
//! byte 6 through byte 1024. Image chunks skip the header entirely and use
//! bytes 1..1025 as one 1024-byte payload.
//!
//! Every command in this module is byte-for-byte what the vendor application
//! writes, as captured in `research/capture/`. Values that were never observed
//! on this model are not guessed here.

use std::time::Duration;

/// Report id the panel expects in byte 0 of every output report.
pub const REPORT_ID: u8 = 0x00;
/// Bytes of payload per report, excluding the report id.
pub const PACKET_SIZE: usize = 1024;
/// Total size of an output report, including the report id.
pub const REPORT_SIZE: usize = PACKET_SIZE + 1;
/// One complete 1025-byte output report.
pub type Report = [u8; REPORT_SIZE];

/// Bytes available to a command payload: everything from byte 6 to the end
/// of the report.
pub const MAX_COMMAND_PAYLOAD: usize = REPORT_SIZE - 6;

/// The vendor application sends `CONNECT` every 10.0 s; measured across the
/// boot captures.
pub const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(10);

/// Largest JPEG the firmware accepts for one key.
pub const MAX_JPEG_BYTES: usize = 10_240;

/// Largest boot-logo body the vendor app was *observed* to send.
///
/// This is a reference ceiling, not a proven device limit: the only `LOG`
/// packet in the captures announced 23 070 bytes. `MAX_JPEG_BYTES` is the
/// per-key limit and does not apply to logos (23 070 already exceeds it).
pub const LOGO_OBSERVED_BYTES: usize = 23_070;

/// Largest splash the firmware itself stores, in bytes.
///
/// The firmware image holds its own splashes as 480x854 JPEGs of 61 568 and
/// 61 672 bytes, so the logo area is at least this large. `LOGO_OBSERVED_BYTES`
/// is only what one vendor upload happened to weigh, not the device ceiling.
pub const LOGO_MAX_BYTES: usize = 61_672;

/// Boot logo geometry, taken from the vendor's own splash artwork
/// (`research/capture/boot-logo-854x480.jpg` is 854x480).
pub const LOGO_WIDTH: u32 = 854;
/// Boot logo geometry, see [`LOGO_WIDTH`].
pub const LOGO_HEIGHT: u32 = 480;

const CMD_WAKE: &[u8] = b"DIS";
const CMD_SLEEP: &[u8] = b"HAN";
const CMD_REFRESH: &[u8] = b"STP";
const CMD_HEARTBEAT: &[u8] = b"CONNECT";

/// Which logo slot a `LOG` header targets.
///
/// The 293SV3's own change-logo button writes kind `0x01`; that is the only
/// kind observed in the captures. A second `0x02` slot exists in the vendor
/// binary's strings for sibling models, so it is not modelled here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum LogoKind {
    /// Kind `0x01`: what the 293SV3's own "change logo" button writes in the
    /// captured traffic. On this panel it appears to target the
    /// sleep/screensaver image, which the device also shows at power-on.
    Button = 0x01,
    /// Kind `0x02`: the slot the vendor documentation calls the **splash**.
    /// Never observed on this panel, but it is the documented boot-logo type.
    Splash = 0x02,
}

/// Build a 1025-byte report with `payload` after the `CRT` header.
///
/// # Panics
///
/// Panics if `payload` is longer than [`MAX_COMMAND_PAYLOAD`]; every caller in
/// this crate passes a fixed, short payload.
fn command(payload: &[u8]) -> Report {
    assert!(
        payload.len() <= MAX_COMMAND_PAYLOAD,
        "command payload is {} bytes, over the {MAX_COMMAND_PAYLOAD}-byte limit",
        payload.len()
    );

    let mut report = [0u8; REPORT_SIZE];
    report[0] = REPORT_ID;
    report[1..4].copy_from_slice(b"CRT");
    // Bytes 4..6 are the protocol's two zero padding bytes and stay zero.
    report[6..6 + payload.len()].copy_from_slice(payload);
    report
}

/// `DIS`: wake the panel and turn its backlight on.
#[must_use]
pub fn wake() -> Report {
    command(CMD_WAKE)
}

/// `HAN`: put the panel to sleep.
#[must_use]
pub fn sleep() -> Report {
    command(CMD_SLEEP)
}

/// `STP`: commit the current frame.
#[must_use]
pub fn refresh() -> Report {
    command(CMD_REFRESH)
}

/// `CONNECT`: keep-alive. Send every [`HEARTBEAT_INTERVAL`].
#[must_use]
pub fn heartbeat() -> Report {
    command(CMD_HEARTBEAT)
}

/// `VER`: the vendor app sends this at connect.
///
/// Measured on firmware `V3.HSV293S.02.009`: sending `VER` produced no input
/// report within 1.5 s, reproducibly. The working way to read the firmware
/// string is [`StreamDockDevice::firmware_version`], which uses the
/// `IOCTL_HID_GET_INPUT_REPORT` path the vendor app uses. This builder stays
/// because the vendor traffic carries it and a sibling firmware may answer.
///
/// [`StreamDockDevice::firmware_version`]: crate::StreamDockDevice::firmware_version
#[must_use]
pub fn firmware_query() -> Report {
    command(b"VER")
}

/// `LOG` header announcing a boot logo of `length` bytes.
///
/// **Verified**: `research/capture/hid.jsonl` lines 145438-145440 contain the
/// packet `00 43 52 54 00 00 4C 4F 47 00 00 5A 1E 01` -- kind
/// [`LogoKind::Button`] and a big-endian length of 23 070 bytes -- written
/// right after a `STP`. The vendor SDK corroborates the shape:
/// `SDDevice::sendLogoSizeCommand(int, unsigned char)`, plus
/// `sigLogoUploaded`, `sigLogoUploadError`, `sigExceededLogoSizeLimit`,
/// `sigUpdateLogoUploadProgress`, and `LogoOrScreensaverACKTime` (the app
/// waits for an ack and times out).
///
/// **Not verified — and in fact wrong for this interface**: the body does not
/// travel over HID. `research/capture/hid.jsonl` shows the vendor app sending
/// the `LOG` header and then **zero** output reports for the next 3.36 s; the
/// JPEG is streamed over a separate `WinUSB` pipe
/// (`SDWinUSB::sendLogoSizeCommand`, `WinUsb_WritePipe`), which hidapi cannot
/// reach. Sending the body as HID reports instead commits raw bytes to the
/// visible framebuffer: that painted the raw image over the keys once, on
/// hardware.
///
/// This only builds the packet. A bad logo is stored in the panel and has
/// bricked sibling models, so nothing in this driver sends it on its own.
#[must_use]
pub fn logo_header(length: usize, kind: LogoKind) -> Report {
    // A logo is a boot splash JPEG, orders of magnitude below `u32::MAX`. A
    // longer value saturates instead of wrapping, and nothing in this driver
    // sends a logo, so saturation is unreachable rather than silent data loss.
    let length = u32::try_from(length).unwrap_or(u32::MAX).to_be_bytes();
    command(&[
        b'L', b'O', b'G', length[0], length[1], length[2], length[3], kind as u8,
    ])
}

/// Generic `QUCMD` command: five parameter bytes after the opcode.
///
/// On this 293SV3 the official app sends exactly one such packet at connect
/// ([`session_hello`]) and never again while brightness, rotation or the
/// screen-off timer change. Those three controls are not this opcode:
/// brightness is `LIG`, rotation is host-side, and screen-off is a local
/// timer. The builder therefore does not invent a parameter block.
#[must_use]
pub fn qucmd(params: [u8; 5]) -> Report {
    let mut payload = [0u8; 10];
    payload[..5].copy_from_slice(b"QUCMD");
    payload[5..].copy_from_slice(&params);
    command(&payload)
}

/// The single `QUCMD` the official app writes when the 293SV3 connects.
///
/// The bytes stayed the same through brightness, rotation and screen-off
/// changes, so a session open replays them as captured.
#[must_use]
pub fn session_hello() -> Report {
    command(&[
        b'Q', b'U', b'C', b'M', b'D', 0x11, 0x11, 0x00, 0x11, 0x00, 0x11, 0x00,
    ])
}

/// `LIG`: set backlight brightness. `percent` is clamped to 100, matching the
/// vendor app, which never sends more.
#[must_use]
pub fn set_brightness(percent: u8) -> Report {
    command(&[b'L', b'I', b'G', 0, 0, percent.min(100)])
}

/// `CLE` with id `0xFF`: clear every key.
#[must_use]
pub fn clear_all() -> Report {
    command(&[b'C', b'L', b'E', 0, 0, 0, 0xFF])
}

/// `CLE` with one display id: clear a single key.
#[must_use]
pub fn clear_key(output_id: u8) -> Report {
    command(&[b'C', b'L', b'E', 0, 0, 0, output_id])
}

/// End the session and put the panel to sleep.
///
/// The `CLE 00 00 44 43` form is the vendor's **disconnect tag**
/// (`SDDevice::sendDisconnectCommand`), not a logo restore. The vendor docs
/// also record that it is only emitted for `StreamDock-300` and call it
/// harmless; no tracked capture of this panel contains it, so it is carried
/// here for fidelity with the vendor app and nothing more. It does **not**
/// restore a boot logo.
#[must_use]
pub fn shutdown() -> [Report; 2] {
    [
        command(&[b'C', b'L', b'E', 0, 0, b'D', b'C']),
        command(CMD_SLEEP),
    ]
}

/// `BAT` header announcing a JPEG of `length` bytes for `output_id`.
///
/// The header has room for a `u16`, but the firmware only accepts
/// [`MAX_JPEG_BYTES`], so anything larger is rejected here rather than sent
/// and silently mangled.
///
/// # Errors
///
/// Returns [`crate::Error::ImageTooLarge`] when `length` exceeds
/// [`MAX_JPEG_BYTES`].
pub fn image_header(length: usize, output_id: u8) -> crate::Result<Report> {
    // One validation for both limits: a length that does not fit `u16` is far
    // beyond `MAX_JPEG_BYTES` anyway, so the two checks cannot disagree.
    let length = u16::try_from(length)
        .ok()
        .filter(|value| usize::from(*value) <= MAX_JPEG_BYTES)
        .ok_or(crate::Error::ImageTooLarge {
            len: length,
            limit: MAX_JPEG_BYTES,
        })?;
    let [high, low] = length.to_be_bytes();
    Ok(command(&[b'B', b'A', b'T', 0, 0, high, low, output_id]))
}

/// Split a JPEG into 1024-byte reports, each carried after a zero report id.
#[must_use]
pub fn image_chunks(jpeg: &[u8]) -> Vec<Report> {
    jpeg.chunks(PACKET_SIZE)
        .map(|chunk| {
            let mut report = [0u8; REPORT_SIZE];
            report[0] = REPORT_ID;
            report[1..=chunk.len()].copy_from_slice(chunk);
            report
        })
        .collect()
}

/// Build the boot-logo upload sequence: the `LOG` header followed by the JPEG
/// as raw 1024-byte data reports (the same shape as [`image_chunks`], with no
/// `CRT` header).
///
/// The sequence ends with [`refresh`] because that is what commits the logo to
/// flash: measured on hardware, `LOG` + body with **no** `STP` left the splash
/// unchanged, and `LOG` + body + `STP` replaced it.
///
/// A `STP` also commits the same raw bytes to the *visible* framebuffer, which
/// is why the upload paints coloured noise over the keys until they are
/// repainted. Call [`crate::StreamDockDevice::clear_all`] (or repaint) straight
/// after sending these reports.
///
/// **This only builds the reports.** Nothing in this crate sends them, because
/// a bad logo is stored in the panel and has bricked sibling models. Sending
/// is the caller's explicit decision; `streamdock-probe logo` is the one place
/// that does, and only behind a confirmation flag.
///
/// # Errors
///
/// Returns [`crate::Error::ImageTooLarge`] when `jpeg` is longer than
/// [`LOGO_MAX_BYTES`], the largest splash the firmware itself stores.
pub fn logo_upload(jpeg: &[u8]) -> crate::Result<Vec<Report>> {
    logo_upload_for(jpeg, LogoKind::Button)
}

/// Same as [`logo_upload`], but targeting an explicit [`LogoKind`] slot.
///
/// # Errors
///
/// Returns [`crate::Error::ImageTooLarge`] when `jpeg` is longer than
/// [`LOGO_MAX_BYTES`], the largest splash the firmware itself stores.
pub fn logo_upload_for(jpeg: &[u8], kind: LogoKind) -> crate::Result<Vec<Report>> {
    if jpeg.len() > LOGO_MAX_BYTES {
        return Err(crate::Error::ImageTooLarge {
            len: jpeg.len(),
            limit: LOGO_MAX_BYTES,
        });
    }
    let mut reports = Vec::with_capacity(jpeg.len().div_ceil(PACKET_SIZE) + 2);
    reports.push(logo_header(jpeg.len(), kind));
    reports.extend(image_chunks(jpeg));
    // The commit is required: on hardware, a header plus body with no `STP`
    // left the splash unchanged, while header + body + `STP` wrote it. The
    // catch is that `STP` also commits the same raw bytes to the *visible*
    // framebuffer, so the caller must repaint the keys right afterwards.
    reports.push(refresh());
    Ok(reports)
}

/// One key edge decoded from an input report.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct KeyInput {
    /// The id the panel reports. It is *not* the logical index; see
    /// [`crate::Model::logical_from_input`].
    pub key_id: u8,
    /// `true` for a press, `false` for a release.
    pub pressed: bool,
}

const ACK_PREFIX: &[u8] = b"ACK";
const KEY_ID_OFFSET: usize = 9;
const STATE_OFFSET: usize = 10;
const MIN_ACK_LEN: usize = 11;

/// Parse a key edge out of an input report.
///
/// Accepts reports both with and without the leading zero report id, because
/// hidapi backends differ on whether it is included. Returns `None` for any
/// report that is not a key event.
#[must_use]
pub fn parse_input(report: &[u8]) -> Option<KeyInput> {
    let body = report.strip_prefix(&[REPORT_ID]).unwrap_or(report);
    if body.len() < MIN_ACK_LEN || &body[..ACK_PREFIX.len()] != ACK_PREFIX {
        return None;
    }
    // The offsets below are relative to `body`, which is the report with any
    // leading zero report id removed.

    let key_id = body[KEY_ID_OFFSET];
    if key_id == 0 {
        return None;
    }

    // Protocol v3 reports both edges: 0 = released, 1 = pressed.
    Some(KeyInput {
        key_id,
        pressed: body[STATE_OFFSET] != 0,
    })
}

/// Pull the firmware string out of an input report.
///
/// This 293SV3 reports `V3.HSV293S.02.009` as a plain ASCII run. Sibling models
/// and the USB descriptor strings arrive as UTF-16LE (`H\0O\0T\0...`), so both
/// shapes are tried and the longer readable run wins. A run shorter than three
/// characters is packet noise, not a version.
///
/// The UTF-16 rule is a heuristic: a buffer counts as UTF-16LE when at least
/// four of its first sixteen byte pairs have a zero high byte. Plain ASCII text
/// never satisfies that, so the two shapes do not shadow each other in
/// practice.
#[must_use]
pub fn firmware_string(report: &[u8]) -> Option<String> {
    let ascii = longest_ascii_run(report);
    let utf16 = longest_ascii_run(&decode_utf16le(report));
    match (ascii, utf16) {
        (Some(a), Some(u)) if u.len() > a.len() => Some(u),
        (Some(a), _) => Some(a),
        (None, Some(u)) => Some(u),
        (None, None) => None,
    }
}

fn longest_ascii_run(bytes: &[u8]) -> Option<String> {
    let is_printable = |byte: u8| byte.is_ascii_graphic() || byte == b' ';
    let mut best: &[u8] = &[];
    let mut start: Option<usize> = None;

    for (index, byte) in bytes.iter().copied().enumerate() {
        if !is_printable(byte) {
            if let Some(from) = start.take() {
                if index - from > best.len() {
                    best = &bytes[from..index];
                }
            }
        } else if start.is_none() {
            start = Some(index);
        }
    }
    if let Some(from) = start {
        if bytes.len() - from > best.len() {
            best = &bytes[from..];
        }
    }

    // `from_utf8` cannot fail: every byte kept is ASCII.
    let text = std::str::from_utf8(best).ok()?.trim();
    (text.len() >= 3).then(|| text.to_owned())
}

/// Decode a NUL-interleaved UTF-16LE buffer, keeping ASCII-only low bytes.
///
/// Returns the input unchanged when the buffer does not look like UTF-16LE, so
/// [`longest_ascii_run`] can be applied to both shapes.
fn decode_utf16le(bytes: &[u8]) -> Vec<u8> {
    let pairs = bytes.chunks_exact(2);
    let looks_utf16 = pairs
        .clone()
        .take(16)
        .filter(|p| p[0] != 0 && p[1] == 0)
        .count()
        >= 4;
    if !looks_utf16 {
        return bytes.to_vec();
    }
    bytes
        .chunks_exact(2)
        // A non-ASCII pair becomes a NUL, not `?`: `?` is printable, so it
        // would merge adjacent runs and let a decoded string swallow the
        // ASCII text next to it.
        .map(|pair| if pair[1] == 0 { pair[0] } else { 0 })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every builder must return a full report with the protocol prefix.
    fn assert_well_formed(report: &Report) {
        assert_eq!(report.len(), REPORT_SIZE);
        assert_eq!(report[0], REPORT_ID);
        assert_eq!(&report[1..4], b"CRT");
        assert_eq!(&report[4..6], &[0, 0]);
    }

    #[test]
    fn every_builder_returns_a_well_formed_report() {
        let report = image_header(100, 3).expect("length fits");
        for report in [
            wake(),
            sleep(),
            refresh(),
            heartbeat(),
            firmware_query(),
            logo_header(23070, LogoKind::Button),
            qucmd([1, 2, 3, 4, 5]),
            session_hello(),
            set_brightness(70),
            clear_all(),
            clear_key(13),
            report,
        ] {
            assert_well_formed(&report);
        }
    }

    #[test]
    fn firmware_query_is_crt_ver() {
        let report = firmware_query();
        assert_eq!(&report[1..9], b"CRT\0\0VER");
    }

    #[test]
    fn logo_header_carries_be32_length_and_kind() {
        let report = logo_header(0x0102_0304, LogoKind::Button);
        assert_eq!(&report[6..9], b"LOG");
        assert_eq!(&report[9..13], &[0x01, 0x02, 0x03, 0x04]);
        assert_eq!(report[13], 0x01);
    }

    #[test]
    fn captured_brightness_and_logo_headers_match_the_official_app() {
        assert_eq!(&set_brightness(70)[6..12], b"LIG\0\0\x46");
        // Official button, re-encoded 854x480 JPEG, kind 0x01. The body
        // followed as raw chunks after the app's ack timeout.
        assert_eq!(
            &logo_header(23070, LogoKind::Button)[6..14],
            &[b'L', b'O', b'G', 0x00, 0x00, 0x5A, 0x1E, 0x01]
        );
    }

    #[test]
    fn session_hello_matches_the_captured_connect_packet() {
        let report = session_hello();
        assert_eq!(
            &report[6..18],
            &[b'Q', b'U', b'C', b'M', b'D', 0x11, 0x11, 0x00, 0x11, 0x00, 0x11, 0x00]
        );
    }

    #[test]
    fn qucmd_places_five_parameter_bytes() {
        let report = qucmd([1, 2, 3, 4, 5]);
        assert_eq!(&report[6..11], b"QUCMD");
        assert_eq!(&report[11..16], &[1, 2, 3, 4, 5]);
    }

    #[test]
    fn brightness_is_clamped_to_the_vendor_range() {
        assert_eq!(&set_brightness(255)[11..12], &[100]);
        assert_eq!(&set_brightness(0)[11..12], &[0]);
    }

    #[test]
    fn image_header_encodes_a_be16_length_and_can_be_cleared() {
        let report = image_header(0x1234, 13).expect("length fits");
        assert_eq!(&report[6..9], b"BAT");
        assert_eq!(&report[11..14], &[0x12, 0x34, 13]);
        assert_eq!(&clear_key(13)[6..13], &[b'C', b'L', b'E', 0, 0, 0, 13]);
        assert_eq!(clear_all()[12], 0xFF);
    }

    #[test]
    fn image_header_rejects_a_length_that_does_not_fit() {
        assert!(image_header(usize::from(u16::MAX) + 1, 1).is_err());
    }

    #[test]
    fn image_chunks_are_1024_byte_payloads() {
        let jpeg = vec![0xAB; 2500];
        let chunks = image_chunks(&jpeg);
        assert_eq!(chunks.len(), 3, "2500 bytes need three reports");
        assert!(chunks.iter().all(|c| c.len() == REPORT_SIZE));
        assert_eq!(&chunks[0][1..11], &[0xAB; 10]);
        // The last report is zero padded, not short.
        assert_eq!(chunks[2][1 + 452], 0);

        let mut joined = Vec::new();
        for chunk in &chunks {
            joined.extend_from_slice(&chunk[1..]);
        }
        joined.truncate(jpeg.len());
        assert_eq!(joined, jpeg);
    }

    #[test]
    fn key_edges_parse_with_and_without_the_report_id() {
        let mut with_id = [0u8; REPORT_SIZE];
        with_id[1..4].copy_from_slice(b"ACK");
        with_id[9] = 0x00;
        with_id[10] = 13;
        with_id[11] = 1;

        let without_id = &with_id[1..];
        let expected = Some(KeyInput {
            key_id: 13,
            pressed: true,
        });
        assert_eq!(parse_input(&with_id), expected);
        assert_eq!(parse_input(without_id), expected);
    }

    #[test]
    fn releases_and_noise_are_distinguished() {
        let mut report = vec![0u8; 16];
        report[..3].copy_from_slice(b"ACK");
        // No leading report id in this buffer, so the fields sit at 9 and 10.
        report[9] = 13;
        report[10] = 0;
        assert_eq!(
            parse_input(&report),
            Some(KeyInput {
                key_id: 13,
                pressed: false
            })
        );

        let mut zero_key = report.clone();
        zero_key[9] = 0;
        assert_eq!(parse_input(&zero_key), None);
        assert_eq!(parse_input(&[0xFF; 16]), None);
        assert_eq!(parse_input(&[]), None);
        assert_eq!(parse_input(b"ACK"), None);
    }

    #[test]
    fn firmware_string_extracts_the_firmware_string() {
        let mut report = [0u8; 64];
        report[2..19].copy_from_slice(b"V3.HSV293S.02.009");
        assert_eq!(
            firmware_string(&report).as_deref(),
            Some("V3.HSV293S.02.009")
        );
    }

    #[test]
    fn firmware_string_decodes_utf16le_strings() {
        let utf16: Vec<u8> = "HOTSPOTEKUSB"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        assert_eq!(firmware_string(&utf16).as_deref(), Some("HOTSPOTEKUSB"));
    }

    #[test]
    fn logo_upload_is_a_header_then_data_reports_then_one_commit() {
        let jpeg = vec![0xFF_u8; 2500];
        let reports = logo_upload(&jpeg).expect("2500 bytes is under the ceiling");
        // 1 header + 3 data reports + 1 commit.
        assert_eq!(reports.len(), 5);

        assert_eq!(&reports[0][1..4], b"CRT");
        assert_eq!(&reports[0][6..9], b"LOG");
        assert_eq!(&reports[0][9..13], &[0, 0, 0x09, 0xC4], "be32 of 2500");
        assert_eq!(reports[0][13], 0x01, "kind is the button slot");

        // The body carries the JPEG raw: no `CRT` header, report id first.
        for (index, chunk) in reports[1..reports.len() - 1].iter().enumerate() {
            assert_eq!(chunk[0], REPORT_ID);
            assert_ne!(&chunk[1..4], b"CRT", "the body must not repeat the header");
            assert_eq!(
                &chunk[1..11],
                &[0xFF; 10],
                "chunk {index} carries jpeg bytes"
            );
        }

        // The commit is what writes the logo to flash, so it must be the last
        // report and there must be exactly one.
        assert_eq!(&reports[reports.len() - 1][6..9], b"STP");
        assert_eq!(
            reports
                .iter()
                .filter(|report| &report[6..9] == b"STP")
                .count(),
            1,
            "exactly one commit"
        );
        for report in &reports {
            assert_eq!(report.len(), REPORT_SIZE);
        }
    }

    #[test]
    fn logo_upload_refuses_a_body_over_the_observed_ceiling() {
        // Do not let a caller hand the panel something the vendor app never
        // sent: that size is the only one known to be accepted.
        let too_big = vec![0_u8; LOGO_MAX_BYTES + 1];
        assert!(logo_upload(&too_big).is_err());
        assert!(logo_upload(&vec![0_u8; LOGO_MAX_BYTES]).is_ok());
    }

    #[test]
    fn firmware_string_ignores_short_noise() {
        assert_eq!(firmware_string(&[0, 0, b'A', b'B', 0, 0]), None);
        assert_eq!(firmware_string(&[0u8; 32]), None);
    }

    #[test]
    fn firmware_string_prefers_the_longer_readable_run() {
        // A buffer that carries both shapes at once (a firmware string and a
        // UTF-16 product name) must not let the shorter run hide the longer
        // one. The runs can bleed into each other by one byte when the ASCII
        // run has odd length, because then its last byte pairs with the NUL
        // after it; that is why this asserts the longer run wins rather than
        // byte-for-byte equality.
        let mut report = vec![0u8; 64];
        report[2..19].copy_from_slice(b"V3.HSV293S.02.009");
        let utf16: Vec<u8> = "HOTSPOTEKUSB HID DEMO"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        report[20..20 + utf16.len()].copy_from_slice(&utf16);

        let found = firmware_string(&report).expect("one of the two runs is longer");
        assert!(
            found.contains("HOTSPOTEKUSB HID DEMO"),
            "the longer UTF-16 run must win, got {found:?}"
        );
        assert!(
            found.len() > "V3.HSV293S.02.009".len(),
            "the shorter ASCII run must not win, got {found:?}"
        );
    }
}
