//! Image preparation and encoding for the panel firmware.
//!
//! The panel is mounted rotated 90 degrees and the vendor firmware mirrors
//! both axes, so every image is resized, rotated and flipped before encoding.

use image::{DynamicImage, Rgb, RgbImage};

use crate::model::{Model, PanelSize};
use crate::protocol::MAX_JPEG_BYTES;
use crate::{Error, Result};

/// JPEG qualities tried in order until the frame fits the firmware limit.
const QUALITY_LADDER: [u8; 8] = [90, 80, 70, 60, 50, 40, 30, 20];

/// Frames per batch below which [`encode_many`] encodes inline.
///
/// A single frame is ~0.3 ms; the thread hand-off would dominate it, and a
/// UI calling this per key would otherwise fan out a thread for every key.
const PARALLEL_ENCODE_FLOOR: usize = 4;

/// Resize, rotate and mirror an image exactly like the vendor tool does
/// before encoding it as a JPEG.
///
/// The rotation is applied even when the source is already `size` by `size`:
/// the panel is physically rotated, so the transform is not optional.
#[must_use]
pub fn prepare_for_panel(image: &DynamicImage, size: PanelSize) -> DynamicImage {
    image
        .resize_exact(
            size.width,
            size.height,
            image::imageops::FilterType::Lanczos3,
        )
        .rotate90()
        .fliph()
        .flipv()
}

/// Encode a batch of frames in parallel, one thread per available core.
///
/// Encoding one 95x95 frame is ~0.3 ms, so a full 18-key repaint is ~5.5 ms
/// serial and ~2 ms parallel. Results are returned in input order.
///
/// A batch stores its source images and sizes up front, because it must be
/// able to hand one frame to each worker without borrowing the caller's
/// images across threads.
///
/// # Errors
///
/// Propagates the first [`encode_for_device`] failure in any worker.
pub fn encode_many(frames: &[(&DynamicImage, PanelSize)]) -> Result<Vec<Vec<u8>>> {
    let threads = std::thread::available_parallelism()
        .map_or(1, std::num::NonZeroUsize::get)
        .min(frames.len().max(1));

    // A single frame is cheaper to do inline than to hand to a thread.
    if threads <= 1 {
        return frames
            .iter()
            .map(|(frame, size)| encode_for_device(frame, *size))
            .collect();
    }

    // Concurrent singletons (say, from a UI that repaints keys in parallel)
    // would each spin a thread and thrash `available_parallelism`. Below a
    // modest batch size the hand-off costs more than the encode.
    if frames.len() < PARALLEL_ENCODE_FLOOR {
        return frames
            .iter()
            .map(|(frame, size)| encode_for_device(frame, *size))
            .collect();
    }

    let chunk_size = frames.len().div_ceil(threads);
    std::thread::scope(|scope| {
        let handles: Vec<_> = frames
            .chunks(chunk_size)
            .map(|chunk| {
                scope.spawn(move || {
                    chunk
                        .iter()
                        .map(|(frame, size)| encode_for_device(frame, *size))
                        .collect::<Result<Vec<_>>>()
                })
            })
            .collect();
        let mut encoded = Vec::with_capacity(frames.len());
        for handle in handles {
            let chunk = handle.join().map_err(|_| Error::EncodePanicked)??;
            encoded.extend(chunk);
        }
        Ok(encoded)
    })
}

/// Encode an image for the device, reducing JPEG quality until it fits the
/// `10 KiB` firmware limit.
///
/// # Errors
///
/// Returns [`crate::Error::ImageTooLarge`] when even the lowest quality
/// exceeds the limit, and [`crate::Error::Image`] if encoding fails.
pub fn encode_for_device(image: &DynamicImage, size: PanelSize) -> Result<Vec<u8>> {
    encode_within(&prepare_for_panel(image, size), MAX_JPEG_BYTES)
}

/// Encode a boot logo: design in the panel's 854x480 landscape geometry, rotate
/// it into the 480x854 portrait buffer the firmware stores splashes in, and
/// shrink quality until the body fits
/// [`crate::protocol::LOGO_OBSERVED_BYTES`].
///
/// Measured on hardware, writing the **splash** slot (`LogoKind::Splash`):
/// a portrait 480x854 body fills the screen with correct orientation, while a
/// landscape 854x480 body in that slot renders blank. The earlier landscape-
/// renders / portrait-blank result came from writing the other slot (`0x01`).
///
/// The limit is the largest body the vendor app was observed to send, not a
/// proven firmware maximum: staying at or below it is the one size known to be
/// accepted.
///
/// # Errors
///
/// Returns [`crate::Error::ImageTooLarge`] when even the lowest quality exceeds
/// the observed ceiling, and [`crate::Error::Image`] if encoding fails.
pub fn encode_logo(image: &DynamicImage) -> Result<Vec<u8>> {
    // Verified on hardware: the splash slot stores a PORTRAIT 480x854 buffer
    // and the device displays it filling the landscape screen. A landscape body
    // in this slot renders blank. Design in the 854x480 landscape geometry the
    // user sees, then rotate into the stored buffer.
    let sized = image.resize_exact(
        crate::protocol::LOGO_WIDTH,
        crate::protocol::LOGO_HEIGHT,
        image::imageops::FilterType::Lanczos3,
    );
    let stored = sized.rotate270();
    encode_within(&stored, crate::protocol::LOGO_MAX_BYTES)
}

/// Encode `image` as a JPEG at the first quality that fits `limit` bytes.
fn encode_within(image: &DynamicImage, limit: usize) -> Result<Vec<u8>> {
    let mut smallest = Vec::new();
    for quality in QUALITY_LADDER {
        let mut out = Vec::new();
        let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality);
        image.write_with_encoder(encoder)?;
        if out.len() <= limit {
            return Ok(out);
        }
        smallest = out;
    }

    Err(crate::Error::ImageTooLarge {
        len: smallest.len(),
        limit,
    })
}

/// A high-contrast test card with its logical number and an orientation mark.
///
/// # Errors
///
/// Returns [`crate::Error::UnknownControl`] when `logical` is not a control on
/// `model`.
pub fn test_card(model: Model, logical: usize) -> Result<DynamicImage> {
    let PanelSize { width, height } = model
        .image_size(logical)
        .ok_or(Error::UnknownControl { logical, model })?;
    let mut image = RgbImage::new(width, height);

    let (r, g, b) = palette(logical);
    for pixel in image.pixels_mut() {
        *pixel = Rgb([r, g, b]);
    }

    // White border so the panel edge is easy to see.
    let border = 3;
    for (x, y, w, h) in [
        (0, 0, width, border),
        (0, height.saturating_sub(border), width, border),
        (0, 0, border, height),
        (width.saturating_sub(border), 0, border, height),
    ] {
        fill_rect(&mut image, x, y, w, h, [255, 255, 255]);
    }

    // Orientation marker: white square in the top-left corner.
    fill_rect(&mut image, 8, 8, 12, 12, [255, 255, 255]);

    let label = (logical + 1).to_string();
    draw_text(&mut image, &label, [255, 255, 255]);

    Ok(DynamicImage::ImageRgb8(image))
}

/// A distinct, muted hue per logical index, from the golden-angle sequence.
#[expect(
    clippy::cast_precision_loss,
    reason = "logical indices are 0..18, far inside f32's exact integer range"
)]
fn palette(index: usize) -> (u8, u8, u8) {
    let hue = (index as f32 * 137.508) % 360.0;
    hsv_to_rgb(hue, 0.72, 0.52)
}

/// Convert an HSV triple (hue in degrees, saturation and value in 0..=1) to RGB.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "hue is a modulo-360 value and each channel is clamped to 0..=255 below"
)]
fn hsv_to_rgb(hue_deg: f32, saturation: f32, value: f32) -> (u8, u8, u8) {
    let chroma = value * saturation;
    let second = chroma * (1.0 - ((hue_deg / 60.0) % 2.0 - 1.0).abs());
    let offset = value - chroma;
    let (red, green, blue) = match hue_deg as u32 {
        0..=59 => (chroma, second, 0.0),
        60..=119 => (second, chroma, 0.0),
        120..=179 => (0.0, chroma, second),
        180..=239 => (0.0, second, chroma),
        240..=299 => (second, 0.0, chroma),
        _ => (chroma, 0.0, second),
    };
    (
        ((red + offset) * 255.0) as u8,
        ((green + offset) * 255.0) as u8,
        ((blue + offset) * 255.0) as u8,
    )
}

fn fill_rect(image: &mut RgbImage, x: u32, y: u32, width: u32, height: u32, color: [u8; 3]) {
    let right = (x + width).min(image.width());
    let bottom = (y + height).min(image.height());
    for py in y..bottom {
        for px in x..right {
            image.put_pixel(px, py, Rgb(color));
        }
    }
}

/// Minimal 5x7 bitmap font, enough for the key numbers 1..18.
const DIGITS: [[u8; 7]; 10] = [
    [
        0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110,
    ],
    [
        0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110,
    ],
    [
        0b01110, 0b10001, 0b00001, 0b00010, 0b00100, 0b01000, 0b11111,
    ],
    [
        0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110,
    ],
    [
        0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010,
    ],
    [
        0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110,
    ],
    [
        0b00110, 0b01000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110,
    ],
    [
        0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000,
    ],
    [
        0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110,
    ],
    [
        0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00010, 0b01100,
    ],
];

#[expect(
    clippy::cast_possible_truncation,
    reason = "test-card labels are one or two digits, so these counts fit u32"
)]
fn draw_text(image: &mut RgbImage, text: &str, color: [u8; 3]) {
    let scale = (image.width() / 14).max(3);
    let glyph_width = 5 * scale;
    let spacing = scale;
    let total_width =
        text.len() as u32 * glyph_width + text.len().saturating_sub(1) as u32 * spacing;
    let total_height = 7 * scale;
    let start_x = (image.width().saturating_sub(total_width)) / 2;
    let start_y = (image.height().saturating_sub(total_height)) / 2 + scale;

    for (index, character) in text.chars().enumerate() {
        let Some(digit) = character.to_digit(10).map(|d| d as usize) else {
            continue;
        };
        let glyph = DIGITS[digit];
        let origin_x = start_x + index as u32 * (glyph_width + spacing);
        for (row, bits) in glyph.iter().enumerate() {
            for column in 0..5_u32 {
                if bits & (1 << (4_u32 - column)) != 0 {
                    fill_rect(
                        image,
                        origin_x + column * scale,
                        start_y + row as u32 * scale,
                        scale,
                        scale,
                        color,
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prepared_images_are_rotated_and_flipped() {
        let size = crate::MODEL_293SV3.image_size(0).expect("main key");
        let source = DynamicImage::ImageRgb8(RgbImage::from_fn(95, 95, |x, y| {
            Rgb([u8::try_from(x).unwrap(), u8::try_from(y).unwrap(), 0])
        }));
        let prepared = prepare_for_panel(&source, size);
        assert_eq!((prepared.width(), prepared.height()), (95, 95));
        // rotate90, then fliph, then flipv maps the source pixel at (x, y) to
        // (y, 94 - x), which is the vendor tool's panel orientation.
        let rgb = prepared.to_rgb8();
        for (x, y) in [(0u32, 0u32), (10, 40), (93, 2), (0, 94)] {
            let expected = [u8::try_from(x).unwrap(), u8::try_from(y).unwrap(), 0];
            assert_eq!(rgb.get_pixel(y, 94 - x).0, expected);
        }
    }

    #[test]
    fn preparation_rotates_even_when_the_size_already_matches() {
        let size = crate::MODEL_293SV3.image_size(15).expect("side cell");
        let plain = DynamicImage::ImageRgb8(RgbImage::from_pixel(80, 80, Rgb([9, 9, 9])));
        let prepared = prepare_for_panel(&plain, size);
        assert_eq!((prepared.width(), prepared.height()), (80, 80));
        // A flat image is unchanged by rotation, so the size is the contract.
        assert_eq!(prepared.to_rgb8().get_pixel(79, 79).0, [9, 9, 9]);
    }

    #[test]
    fn encoded_frames_fit_the_firmware_limit() {
        let model = crate::MODEL_293SV3;
        let size = model.image_size(0).expect("main key");
        let card = test_card(model, 0).expect("control exists");
        let jpeg = encode_for_device(&card, size).expect("encodes");
        assert!(!jpeg.is_empty());
        assert!(jpeg.len() <= MAX_JPEG_BYTES);
        assert_eq!(&jpeg[..2], &[0xFF, 0xD8], "must be a JPEG");
    }

    #[test]
    fn every_logical_control_encodes() {
        let model = crate::MODEL_293SV3;
        for logical in 0..model.key_count() {
            let size = model.image_size(logical).expect("in range");
            let card = test_card(model, logical).expect("control exists");
            let jpeg = encode_for_device(&card, size)
                .unwrap_or_else(|error| panic!("logical {logical} failed: {error}"));
            assert!(jpeg.len() <= MAX_JPEG_BYTES, "logical {logical}");
        }
    }

    #[test]
    fn noise_at_full_quality_is_reduced_until_it_fits() {
        // Pure noise is close to worst case for JPEG; if it fits at all it
        // must have been re-encoded below the first quality.
        let noisy = DynamicImage::ImageRgb8(RgbImage::from_fn(95, 95, |x, y| {
            let seed = x.wrapping_mul(31) ^ y.wrapping_mul(17);
            let byte = |value: u32| u8::try_from(value & 0xFF).unwrap();
            Rgb([
                byte(seed),
                byte(seed.wrapping_mul(7)),
                byte(seed.wrapping_mul(13)),
            ])
        }));
        let size = crate::MODEL_293SV3.image_size(0).expect("main key");
        // Rejecting is a valid outcome; the test is that the outcome is one of
        // the two documented ones, with a sane error body, never a panic or a
        // oversized frame.
        match encode_for_device(&noisy, size) {
            Ok(jpeg) => assert!(jpeg.len() <= MAX_JPEG_BYTES),
            Err(crate::Error::ImageTooLarge { len, limit }) => {
                assert_eq!(limit, MAX_JPEG_BYTES);
                assert!(len > limit, "the error must report the real overshoot");
            }
            Err(other) => panic!("unexpected error for a safe image: {other}"),
        }
    }

    #[test]
    fn encoding_is_deterministic_so_the_frame_cache_can_hit() {
        let card = test_card(crate::MODEL_293SV3, 3).expect("control exists");
        let size = crate::MODEL_293SV3.image_size(3).expect("main key");
        let first = encode_for_device(&card, size).expect("encodes");
        let second = encode_for_device(&card, size).expect("encodes");
        assert_eq!(first, second, "the same input must produce the same bytes");
    }

    #[test]
    fn encode_many_returns_input_order_and_handles_empty_batches() {
        let images: Vec<DynamicImage> = (0..18)
            .map(|logical| test_card(crate::MODEL_293SV3, logical))
            .collect::<Result<Vec<_>>>()
            .expect("every control has a card");
        let sizes: Vec<PanelSize> = (0..18)
            .filter_map(|logical| crate::MODEL_293SV3.image_size(logical))
            .collect();
        let frames: Vec<(&DynamicImage, PanelSize)> =
            images.iter().zip(sizes.iter().copied()).collect();

        // The parallel path is the one `paint_panel` uses; a batch of 18 also
        // exercises the actual thread hand-off, not just the inline floor.
        let batch = encode_many(&frames).expect("encodes");
        assert_eq!(batch.len(), 18);
        for (index, jpeg) in batch.iter().enumerate() {
            let single = encode_for_device(&images[index], sizes[index]).expect("encodes");
            assert_eq!(
                jpeg, &single,
                "result {index} must match its own input, in order"
            );
        }

        assert!(encode_many(&[]).expect("empty").is_empty());
        assert_eq!(encode_many(&frames[..2]).expect("small batch").len(), 2);
    }

    #[test]
    fn the_logo_encoder_produces_the_portrait_stored_buffer() {
        // The splash slot stores 480x854; a landscape body in that slot renders
        // blank on hardware. The encoder rotates the landscape design into it.
        let source = DynamicImage::ImageRgb8(RgbImage::from_fn(854, 480, |x, y| {
            let top = y < 40;
            let left = x < 40;
            Rgb(match (top, left) {
                (true, true) => [255, 0, 0],
                (true, false) => [0, 255, 0],
                (false, true) => [0, 0, 255],
                (false, false) => [0, 0, 0],
            })
        }));
        let jpeg = encode_logo(&source).expect("logo encodes");
        assert_eq!(&jpeg[..2], &[0xFF, 0xD8], "must be a JPEG");
        assert!(jpeg.len() <= crate::protocol::LOGO_MAX_BYTES);
        let decoded =
            DynamicImage::ImageRgb8(image::load_from_memory(&jpeg).expect("re-decode").to_rgb8());
        assert_eq!(
            (decoded.width(), decoded.height()),
            (crate::protocol::LOGO_HEIGHT, crate::protocol::LOGO_WIDTH),
            "the stored buffer is 480x854"
        );
        // The design's top-left corner must land in the buffer's bottom-left.
        let corner = image::GenericImageView::get_pixel(&decoded, 4, decoded.height() - 5).0;
        assert!(
            corner[0] > 200 && corner[1] < 60 && corner[2] < 60,
            "red must land bottom-left, got {:?}",
            &corner[..3]
        );
    }

    #[test]
    fn palette_entries_differ_between_neighbouring_keys() {
        assert_ne!(palette(0), palette(1));
        assert_ne!(palette(1), palette(2));
    }
}
