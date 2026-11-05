//! Wire format for the Stream Dock 293SV3.
//!
//! Every HID output report is 1025 bytes: one zero report id followed by a
//! 1024-byte packet. Commands live at offset 6 of that packet
//! (`CRT\0\0` prefix), while image chunks use the full 1024-byte payload.

pub const REPORT_ID: u8 = 0x00;
pub const PACKET_SIZE: usize = 1024;
pub const REPORT_SIZE: usize = PACKET_SIZE + 1;

pub const CMD_WAKE: &[u8] = b"DIS";
pub const CMD_SLEEP: &[u8] = b"HAN";
pub const CMD_REFRESH: &[u8] = b"STP";
pub const CMD_HEARTBEAT: &[u8] = b"CONNECT";

/// Build a 1025-byte HID report containing `payload` after the `CRT` header.
pub fn command(payload: &[u8]) -> Vec<u8> {
    let mut report = vec![0u8; REPORT_SIZE];
    report[0] = REPORT_ID;
    report[1..4].copy_from_slice(b"CRT");
    // bytes 4..6 are the protocol's two zero padding bytes
    let length = payload.len().min(PACKET_SIZE - 6);
    report[6..6 + length].copy_from_slice(&payload[..length]);
    report
}

pub fn wake() -> Vec<u8> {
    command(CMD_WAKE)
}

pub fn sleep() -> Vec<u8> {
    command(CMD_SLEEP)
}

pub fn refresh() -> Vec<u8> {
    command(CMD_REFRESH)
}

pub fn heartbeat() -> Vec<u8> {
    command(CMD_HEARTBEAT)
}

/// Ask the panel for its firmware string. The reply arrives on the input
/// report, not in this packet.
pub fn firmware_query() -> Vec<u8> {
    command(b"VER")
}

/// End-of-image marker used by some firmware after a burst of chunks.
pub fn upload_end() -> Vec<u8> {
    command(b"ULEND")
}

/// Header for a boot-logo JPEG. The official 293SV3 button sends `kind`
/// 0x01 and the big-endian length of the JPEG it re-encoded. The app logs a
/// timeout waiting for an ack, then sends the JPEG anyway as raw 1024-byte
/// chunks followed by `STP`. That sequence did replace the stored splash.
/// `kind` 0x02 is only the splash value seen in the vendor library for
/// other models.
///
/// This only builds the packet. A bad logo is stored in the panel and has
/// bricked other models in this family, so nothing in the driver sends it
/// on its own.
pub fn logo_header(length: usize, kind: u8) -> Vec<u8> {
    let length = u32::try_from(length).unwrap_or(u32::MAX);
    command(&[
        b'L',
        b'O',
        b'G',
        (length >> 24) as u8,
        (length >> 16) as u8,
        (length >> 8) as u8,
        length as u8,
        kind,
    ])
}

/// Generic command. Bytes are `QUCMD` plus five parameters, which is the
/// shape in the vendor library.
///
/// On this 293SV3 the official app sends one longer packet at connect,
/// `QUCMD 11 11 00 11 00 11 00`, and then never again while brightness,
/// rotation or the screen-off timer change. Those three controls are not
/// this opcode: brightness is `LIG`, rotation is host-side, and the
/// screen-off combo is only a local timer. The builder still does not
/// invent a parameter block.
pub fn qucmd(params: [u8; 5]) -> Vec<u8> {
    let mut payload = Vec::with_capacity(10);
    payload.extend_from_slice(b"QUCMD");
    payload.extend_from_slice(&params);
    command(&payload)
}

/// The single `QUCMD` the official app writes when the 293SV3 connects.
///
/// These bytes stayed the same through brightness, rotation and screen-off
/// changes, so the session open replays them as captured.
pub fn session_hello() -> Vec<u8> {
    command(&[
        b'Q', b'U', b'C', b'M', b'D', 0x11, 0x11, 0x00, 0x11, 0x00, 0x11, 0x00,
    ])
}

pub fn set_brightness(percent: u8) -> Vec<u8> {
    let percent = percent.min(100);
    command(&[b'L', b'I', b'G', 0, 0, percent])
}

pub fn clear_all() -> Vec<u8> {
    command(&[b'C', b'L', b'E', 0, 0, 0, 0xFF])
}

pub fn clear_key(output_id: u8) -> Vec<u8> {
    command(&[b'C', b'L', b'E', 0, 0, 0, output_id])
}

/// Restore the factory logo and put the panel to sleep.
pub fn shutdown() -> Vec<Vec<u8>> {
    vec![
        command(&[b'C', b'L', b'E', 0, 0, b'D', b'C']),
        command(&[b'H', b'A', b'N']),
    ]
}

/// `BAT` header announcing a JPEG of `length` bytes for `output_id`.
pub fn image_header(length: usize, output_id: u8) -> Vec<u8> {
    command(&[
        b'B',
        b'A',
        b'T',
        0,
        0,
        ((length >> 8) & 0xFF) as u8,
        (length & 0xFF) as u8,
        output_id,
    ])
}

/// Split a JPEG into 1024-byte HID reports (1024 bytes of payload per report).
pub fn image_chunks(jpeg: &[u8]) -> Vec<Vec<u8>> {
    jpeg.chunks(PACKET_SIZE)
        .map(|chunk| {
            let mut report = vec![0u8; REPORT_SIZE];
            report[0] = REPORT_ID;
            report[1..1 + chunk.len()].copy_from_slice(chunk);
            report
        })
        .collect()
}

/// Parse an input report. Accepts reports both with and without the leading
/// zero report id, because hidapi backends differ on this.
pub fn parse_input(report: &[u8]) -> Option<(u8, bool)> {
    let data = match report {
        [0, b'A', b'C', b'K', ..] => &report[1..],
        [b'A', b'C', b'K', ..] => report,
        _ => return None,
    };

    if data.len() < 11 || &data[..3] != b"ACK" {
        return None;
    }

    let key_id = data[9];
    if key_id == 0 {
        return None;
    }

    // Protocol v3 reports both edges: 0 = released, 1 = pressed.
    Some((key_id, data[10] != 0))
}

/// Pull a printable run out of an input report, skipping NULs.
pub fn printable_text(report: &[u8]) -> Option<String> {
    let text: String = report
        .iter()
        .copied()
        .map(|byte| if byte.is_ascii_graphic() || byte == b' ' { byte as char } else { '\0' })
        .collect();
    let trimmed = text.trim_matches('\0').trim();
    (trimmed.len() >= 3).then(|| trimmed.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn firmware_query_is_crt_ver() {
        let report = firmware_query();
        assert_eq!(&report[1..9], b"CRT\0\0VER");
    }

    #[test]
    fn logo_header_carries_be32_length_and_kind() {
        let report = logo_header(0x0102_0304, 0x02);
        assert_eq!(&report[6..9], b"LOG");
        assert_eq!(&report[9..13], &[0x01, 0x02, 0x03, 0x04]);
        assert_eq!(report[13], 0x02);
    }

    #[test]
    fn captured_brightness_and_logo_headers_match_the_official_app() {
        assert_eq!(&set_brightness(70)[6..12], b"LIG\0\0\x46");
        // Official button, re-encoded 854x480 JPEG, kind 0x01. The body
        // followed as raw chunks after the app's ack timeout.
        assert_eq!(
            &logo_header(23070, 0x01)[6..14],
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
    fn upload_end_is_five_byte_word() {
        let report = upload_end();
        assert_eq!(&report[6..11], b"ULEND");
    }
}
