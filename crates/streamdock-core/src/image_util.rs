use image::{DynamicImage, Rgb, RgbImage};

use crate::{Result, model::Model};

/// The firmware rejects/flickers images larger than this.
pub const MAX_JPEG_BYTES: usize = 10_240;

/// Resize, rotate and mirror an image exactly like the vendor tool before
/// encoding it as a JPEG. The panel is mounted rotated 90 degrees and the
/// vendor firmware mirrors both axes.
pub fn prepare_for_panel(image: &DynamicImage, size: (u32, u32)) -> DynamicImage {
    let resized = image.resize_exact(size.0, size.1, image::imageops::FilterType::Lanczos3);
    resized.rotate90().fliph().flipv()
}

/// Encode an image for the device, reducing JPEG quality until it fits in
/// the 10 KiB firmware limit.
pub fn encode_for_device(image: &DynamicImage, size: (u32, u32)) -> Result<Vec<u8>> {
    let prepared = prepare_for_panel(image, size);

    let mut last = Vec::new();
    for quality in [90u8, 80, 70, 60, 50, 40, 30, 20] {
        let mut out = Vec::new();
        let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality);
        prepared.write_with_encoder(encoder)?;
        if out.len() <= MAX_JPEG_BYTES {
            return Ok(out);
        }
        last = out;
    }

    Err(crate::Error::ImageTooLarge(last.len()))
}

/// A high-contrast test card with its logical number and an orientation mark.
pub fn test_card(model: Model, logical: usize) -> DynamicImage {
    let (width, height) = model.image_size(logical);
    let mut image = RgbImage::new(width, height);

    let (r, g, b) = palette(logical);
    for pixel in image.pixels_mut() {
        *pixel = Rgb([r, g, b]);
    }

    // White border so the panel edge is easy to see.
    fill_rect(&mut image, 0, 0, width, 3, [255, 255, 255]);
    fill_rect(
        &mut image,
        0,
        height.saturating_sub(3),
        width,
        3,
        [255, 255, 255],
    );
    fill_rect(&mut image, 0, 0, 3, height, [255, 255, 255]);
    fill_rect(
        &mut image,
        width.saturating_sub(3),
        0,
        3,
        height,
        [255, 255, 255],
    );

    // Orientation marker: white square in the top-left corner.
    fill_rect(&mut image, 8, 8, 12, 12, [255, 255, 255]);

    let label = (logical + 1).to_string();
    draw_text(&mut image, &label, [255, 255, 255]);

    DynamicImage::ImageRgb8(image)
}

fn palette(index: usize) -> (u8, u8, u8) {
    let hue = (index as f32 * 137.508) % 360.0;
    hsv_to_rgb(hue, 0.72, 0.52)
}

fn hsv_to_rgb(h: f32, s: f32, v: f32) -> (u8, u8, u8) {
    let c = v * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = v - c;
    let (r, g, b) = match h as u32 {
        0..=59 => (c, x, 0.0),
        60..=119 => (x, c, 0.0),
        120..=179 => (0.0, c, x),
        180..=239 => (0.0, x, c),
        240..=299 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    (
        ((r + m) * 255.0) as u8,
        ((g + m) * 255.0) as u8,
        ((b + m) * 255.0) as u8,
    )
}

fn fill_rect(
    image: &mut RgbImage,
    x: u32,
    y: u32,
    width: u32,
    height: u32,
    color: [u8; 3],
) {
    for py in y..(y + height).min(image.height()) {
        for px in x..(x + width).min(image.width()) {
            image.put_pixel(px, py, Rgb(color));
        }
    }
}

/// Minimal 5x7 bitmap font, enough for the key numbers 1..18.
const DIGITS: [[u8; 7]; 10] = [
    [0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110],
    [0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
    [0b01110, 0b10001, 0b00001, 0b00010, 0b00100, 0b01000, 0b11111],
    [0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110],
    [0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010],
    [0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110],
    [0b00110, 0b01000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110],
    [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000],
    [0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110],
    [0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00010, 0b01100],
];

fn draw_text(image: &mut RgbImage, text: &str, color: [u8; 3]) {
    let scale = (image.width() / 14).max(3);
    let glyph_width = 5 * scale;
    let spacing = scale;
    let total_width = text.len() as u32 * glyph_width
        + text.len().saturating_sub(1) as u32 * spacing;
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
            for column in 0..5 {
                if bits & (1 << (4 - column)) != 0 {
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
