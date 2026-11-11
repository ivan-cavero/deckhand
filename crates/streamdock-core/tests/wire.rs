//! Integration tests over the public API: the bytes this driver writes must
//! stay byte-identical to the vendor application's captures.

use streamdock_core::protocol::{
    self, clear_all, clear_key, firmware_query, heartbeat, image_chunks, image_header, qucmd,
    refresh, session_hello, set_brightness, sleep, wake, LogoKind,
};
use streamdock_core::{image_util, Model, MODEL_293SV3, REPORT_ID, REPORT_SIZE};

/// Parse the vendor capture notation `00 43 52 54 ...` into bytes.
#[expect(
    clippy::expect_used,
    reason = "the hex literals are test data; bad hex should fail the test loudly"
)]
fn wire(hex: &str) -> Vec<u8> {
    hex.split_whitespace()
        .map(|pair| u8::from_str_radix(pair, 16).expect("valid hex pair"))
        .collect()
}

#[test]
fn captured_commands_reproduce_byte_for_byte() {
    let cases: [(&str, Vec<u8>); 8] = [
        ("00 43 52 54 00 00 44 49 53", wake().to_vec()),
        ("00 43 52 54 00 00 48 41 4e", sleep().to_vec()),
        ("00 43 52 54 00 00 53 54 50", refresh().to_vec()),
        (
            "00 43 52 54 00 00 43 4f 4e 4e 45 43 54",
            heartbeat().to_vec(),
        ),
        ("00 43 52 54 00 00 56 45 52", firmware_query().to_vec()),
        (
            "00 43 52 54 00 00 4c 49 47 00 00 46",
            set_brightness(70).to_vec(),
        ),
        (
            "00 43 52 54 00 00 43 4c 45 00 00 00 ff",
            clear_all().to_vec(),
        ),
        (
            "00 43 52 54 00 00 51 55 43 4d 44 11 11 00 11 00 11 00",
            session_hello().to_vec(),
        ),
    ];

    for (captured, built) in cases {
        let expected = wire(captured);
        assert_eq!(built[..expected.len()], expected[..], "prefix mismatch");
        assert_eq!(built.len(), REPORT_SIZE, "must be a full report");
        assert!(built[expected.len()..].iter().all(|byte| *byte == 0));
    }
}

#[test]
fn logo_header_matches_the_captured_splash_upload() {
    // `LOG 00 00 5a 1e 01`: big-endian 23070 bytes, button slot.
    let expected = wire("00 43 52 54 00 00 4c 4f 47 00 00 5a 1e 01");
    assert_eq!(
        protocol::logo_header(23070, LogoKind::Button)[..expected.len()],
        expected[..]
    );
    assert_eq!(LogoKind::Button as u8, 0x01);
}

/// `shutdown` is the only destructive command the driver sends on its own;
/// its bytes come from the vendor app's clean-exit sequence.
#[test]
fn shutdown_restores_the_factory_logo_then_sleeps() {
    let [restore, sleep] = protocol::shutdown();
    let expected_restore = wire("00 43 52 54 00 00 43 4c 45 00 00 44 43");
    assert_eq!(restore[..expected_restore.len()], expected_restore[..]);
    assert_eq!(sleep[6..9], *b"HAN");
    // It must not be mistaken for a key clear: `CLE 00 00 44 43` restores the
    // logo, while a key clear carries `00` then the display id.
    assert_ne!(clear_key(13)[6..13], restore[6..13]);
}

#[test]
fn the_captured_connect_sequence_is_what_a_session_replays() {
    // The driver's ordering is unit-tested against a mock transport
    // (`device::tests::begin_session_writes_the_captured_order`); this pins the
    // bytes of the four packets that sequence consists of.
    let sequence = [
        (wake().to_vec(), "00 43 52 54 00 00 44 49 53"),
        (
            set_brightness(70).to_vec(),
            "00 43 52 54 00 00 4c 49 47 00 00 46",
        ),
        (
            session_hello().to_vec(),
            "00 43 52 54 00 00 51 55 43 4d 44 11 11 00 11 00 11 00",
        ),
        (
            clear_all().to_vec(),
            "00 43 52 54 00 00 43 4c 45 00 00 00 ff",
        ),
    ];
    for (built, captured) in sequence {
        let expected = wire(captured);
        assert_eq!(built[..expected.len()], expected[..]);
    }
}

#[test]
fn image_upload_writes_a_bat_header_chunks_and_refresh() {
    // The largest frame the vendor app ever sent for one key was 6269 bytes,
    // which needs seven reports of 1024 bytes.
    let jpeg = vec![0xFF_u8; 6269];
    let header = image_header(jpeg.len(), 13).expect("fits");
    let chunks = image_chunks(&jpeg);

    assert!(header[6..9].eq(b"BAT"));
    assert_eq!(&header[11..14], &[0x18, 0x7D, 13]);
    assert_eq!(chunks.len(), 7);
    assert!(chunks.iter().all(|chunk| chunk[0] == REPORT_ID));

    // `STP` is the commit this model uses; `ULEND` belongs to other families.
    assert!(refresh()[6..9].eq(b"STP"));
}

#[test]
fn a_jpeg_over_the_limit_is_rejected_before_any_bytes_are_written() {
    let too_big = vec![0u8; 10_241];
    assert!(image_header(too_big.len(), 1).is_err());
}

#[test]
fn qucmd_carries_exactly_five_parameters() {
    let report = qucmd([0xAA, 0xBB, 0xCC, 0xDD, 0xEE]);
    assert_eq!(&report[6..11], b"QUCMD");
    assert_eq!(&report[11..16], &[0xAA, 0xBB, 0xCC, 0xDD, 0xEE]);
    assert!(report[16..].iter().all(|byte| *byte == 0));
}

#[test]
fn every_physical_control_has_a_unique_display_id() {
    let model = MODEL_293SV3;
    let mut seen = Vec::new();
    for cell in model.cells() {
        assert!(
            !seen.contains(&cell.output_id),
            "duplicate {}",
            cell.output_id
        );
        seen.push(cell.output_id);
        assert_eq!(Some(cell.size), model.image_size(cell.logical));
        assert_eq!(
            cell.output_id,
            model.output_id(cell.logical).expect("in range")
        );
    }
    assert_eq!(seen.len(), 18);
}

#[test]
fn the_panel_sizes_are_the_ones_the_firmware_accepts() {
    let size = |logical| MODEL_293SV3.image_size(logical).expect("in range");
    assert_eq!((size(0).width, size(0).height), (95, 95));
    assert_eq!((size(14).width, size(14).height), (95, 95));
    assert_eq!((size(15).width, size(15).height), (80, 80));
    assert_eq!((size(17).width, size(17).height), (80, 80));
}

#[test]
fn a_control_that_does_not_exist_has_no_size() {
    let model = MODEL_293SV3;
    assert_eq!(model.image_size(model.key_count()), None);
    assert_eq!(model.image_size(usize::MAX), None);
    assert!(image_util::test_card(model, model.key_count()).is_err());
}

#[test]
fn the_status_strip_sits_to_the_right_of_the_grid() {
    for logical in 15..18 {
        let position = MODEL_293SV3.position(logical).expect("side cell");
        assert_eq!(position.column, 5, "side cells live outside the 5x3 grid");
        assert_eq!(position.row, logical - 15);
    }
    let last_key = MODEL_293SV3.position(14).expect("bottom-right key");
    assert_eq!((last_key.row, last_key.column), (2, 4));
}

#[test]
fn a_key_edge_round_trips_through_the_reported_id() {
    // Hardware check: the top-left key reports id 13. See the capture in
    // `research/notes/input-2026-11-11.md`.
    for (logical, output_id) in [(0usize, 13u8), (14, 3), (15, 16), (17, 18)] {
        assert_eq!(MODEL_293SV3.output_id(logical), Some(output_id));
        assert_eq!(MODEL_293SV3.logical_from_input(output_id), Some(logical));
    }
}

#[test]
fn a_key_report_parses_from_a_real_sized_buffer() {
    let mut report = vec![0u8; 513];
    report[1..4].copy_from_slice(b"ACK");
    report[10] = 13;
    report[11] = 1;
    let key = protocol::parse_input(&report).expect("a key press");
    assert_eq!(key.key_id, 13);
    assert!(key.pressed);
    assert_eq!(MODEL_293SV3.logical_from_input(key.key_id), Some(0));
}

#[test]
fn clear_key_targets_the_display_id_not_the_logical_index() {
    let report = clear_key(13);
    assert_eq!(&report[6..13], &[b'C', b'L', b'E', 0, 0, 0, 13]);
    assert_ne!(report[12], 0, "logical 0 must be sent as display id 13");
}

#[test]
fn models_are_matched_from_usb_ids_only() {
    assert_eq!(Model::from_ids(0x6603, 0x1014), Some(MODEL_293SV3));
    // 0x1005 is the 293V3, a different geometry, so it must not match.
    assert_eq!(Model::from_ids(0x6603, 0x1005), None);
    assert_eq!(Model::from_ids(0x6603, 0x1015), None);
}
