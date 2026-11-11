//! Key images generated at runtime: a clock, a date, or a line of text.
//!
//! Everything here is pure drawing into an [`RgbImage`], so it is testable
//! without hardware. The caller hands the result to
//! `streamdock_core::image_util::encode_for_device` like any other image.
//!
//! The font is a 5x7 bitmap covering printable ASCII. A bitmap keeps the crate
//! dependency-free (no font files, no text shaping) and is enough for the
//! labels a key shows: a time, a date, a short word.

#![forbid(unsafe_code)]

use image::{Rgb, RgbImage};
use serde::{Deserialize, Serialize};

/// Width of one glyph cell, including the one-column spacing.
const CELL_WIDTH: u32 = 6;
/// Height of one glyph.
const GLYPH_HEIGHT: u32 = 7;

/// What a widget shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Widget {
    /// Large `HH:MM` with an optional seconds line.
    Clock {
        hhmm: String,
        seconds: Option<String>,
    },
    /// A date line, shown smaller and centred.
    Date { text: String },
    /// A short label, wrapped over up to three lines.
    Text { lines: Vec<String> },
}

/// Palette for a widget. Defaults to the deck-friendly dark scheme.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Style {
    pub background: [u8; 3],
    pub foreground: [u8; 3],
    pub accent: [u8; 3],
}

impl Default for Style {
    fn default() -> Self {
        Self {
            background: [18, 18, 24],
            foreground: [238, 238, 244],
            accent: [240, 160, 32],
        }
    }
}

/// Render a widget into a square image of `size` pixels.
///
/// # Errors
///
/// Returns an error when `size` is zero: a zero-sized key image cannot be
/// encoded and is a caller mistake, not something to paper over.
pub fn render(widget: &Widget, size: u32, style: &Style) -> Result<RgbImage, String> {
    if size == 0 {
        return Err("widget size must be non-zero".to_owned());
    }
    let mut canvas = RgbImage::from_pixel(size, size, Rgb(style.background));
    match widget {
        Widget::Clock { hhmm, seconds } => {
            draw_clock(&mut canvas, hhmm, seconds.as_deref(), style);
        }
        Widget::Date { text } => {
            draw_lines(
                &mut canvas,
                std::slice::from_ref(text),
                size / 9,
                style.foreground,
            );
        }
        Widget::Text { lines } => {
            // At most three lines fit; a fourth would overlap the border.
            let lines = &lines[..lines.len().min(3)];
            draw_lines(&mut canvas, lines, size / 10, style.foreground);
        }
    }
    Ok(canvas)
}

fn draw_clock(canvas: &mut RgbImage, hhmm: &str, seconds: Option<&str>, style: &Style) {
    let size = canvas.width();
    // The time is the hero: fill most of the key with it.
    let scale = (size / 26).max(1);
    let width = text_width(hhmm, scale);
    let x = size.saturating_sub(width) / 2;
    let y = size.saturating_sub(GLYPH_HEIGHT * scale) / 2;
    draw_text(canvas, hhmm, x, y, scale, style.foreground);

    if let Some(seconds) = seconds {
        let small = (size / 34).max(1);
        let width = text_width(seconds, small);
        let x = size.saturating_sub(width) / 2;
        let y = y + GLYPH_HEIGHT * scale + small * 3;
        draw_text(canvas, seconds, x, y, small, style.accent);
    }
}

fn draw_lines(canvas: &mut RgbImage, lines: &[String], scale: u32, color: [u8; 3]) {
    let scale = scale.max(1);
    let size = canvas.width();
    let line_height = GLYPH_HEIGHT * scale + scale * 2;
    let total = line_height.saturating_mul(u32::try_from(lines.len()).unwrap_or(u32::MAX));
    let mut y = size.saturating_sub(total) / 2;

    for line in lines {
        let width = text_width(line, scale);
        if width > size {
            // A line wider than the key is clipped rather than shrunk: scaling
            // down per line would make a long label illegible anyway.
            let x = 0;
            draw_text(canvas, line, x, y, scale, color);
        } else {
            draw_text(canvas, line, (size - width) / 2, y, scale, color);
        }
        y += line_height;
    }
}

/// Width of `text` in pixels at `scale`.
fn text_width(text: &str, scale: u32) -> u32 {
    let count = u32::try_from(text.chars().count()).unwrap_or(u32::MAX);
    count.saturating_mul(CELL_WIDTH * scale)
}

fn draw_text(canvas: &mut RgbImage, text: &str, x: u32, y: u32, scale: u32, color: [u8; 3]) {
    let mut cursor = x;
    for character in text.chars() {
        if let Some(glyph) = glyph(character) {
            for (row, bits) in glyph.iter().enumerate() {
                for column in 0..5_u32 {
                    if bits & (1 << (4 - column)) != 0 {
                        fill(
                            canvas,
                            cursor + column * scale,
                            y + u32::try_from(row).unwrap_or(0) * scale,
                            scale,
                            scale,
                            color,
                        );
                    }
                }
            }
        }
        cursor = cursor.saturating_add(CELL_WIDTH * scale);
    }
}

fn fill(image: &mut RgbImage, x: u32, y: u32, width: u32, height: u32, color: [u8; 3]) {
    let right = x.saturating_add(width).min(image.width());
    let bottom = y.saturating_add(height).min(image.height());
    for py in y..bottom {
        for px in x..right {
            image.put_pixel(px, py, Rgb(color));
        }
    }
}

/// Glyph for a printable ASCII character, 5 columns wide, 7 rows tall.
///
/// Unknown characters draw nothing, so a missing glyph leaves a gap instead of
/// a wrong symbol.
fn glyph(character: char) -> Option<[u8; 7]> {
    let code = u32::from(character);
    let index = usize::try_from(code).ok()?.checked_sub(0x20)?;
    FONT.get(index).copied().flatten()
}

include!("font.rs");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clock_is_drawn_centred_with_bright_pixels() {
        let style = Style::default();
        let image = render(
            &Widget::Clock {
                hhmm: "12:34".to_owned(),
                seconds: Some("56".to_owned()),
            },
            95,
            &style,
        )
        .expect("renders");
        assert_eq!(image.dimensions(), (95, 95));
        let lit = image
            .pixels()
            .filter(|pixel| pixel.0 == style.foreground)
            .count();
        assert!(lit > 60, "the digits must actually draw, got {lit} px");

        // Symmetric about the vertical axis: the text is centred, so the
        // leftmost and rightmost lit columns must be roughly equidistant.
        let mut left = image.width();
        let mut right = 0;
        for (x, _y, pixel) in image.enumerate_pixels() {
            if pixel.0 == style.foreground {
                left = left.min(x);
                right = right.max(x);
            }
        }
        let leading = left;
        let trailing = image.width() - 1 - right;
        assert!(
            leading.abs_diff(trailing) <= 2,
            "not centred: leading {leading}, trailing {trailing}"
        );
    }

    #[test]
    fn text_wraps_at_three_lines_and_still_draws() {
        let style = Style::default();
        let image = render(
            &Widget::Text {
                lines: vec![
                    "ALPHA".to_owned(),
                    "BETA".to_owned(),
                    "GAMMA".to_owned(),
                    "DELTA".to_owned(),
                ],
            },
            95,
            &style,
        )
        .expect("renders");
        let lit = image
            .pixels()
            .filter(|pixel| pixel.0 == style.foreground)
            .count();
        assert!(lit > 40, "text must draw, got {lit} px");
    }

    #[test]
    fn a_zero_size_is_refused() {
        assert!(render(
            &Widget::Date {
                text: "2026".to_owned()
            },
            0,
            &Style::default()
        )
        .is_err());
    }

    #[test]
    fn unknown_characters_leave_a_gap_instead_of_a_wrong_glyph() {
        assert!(glyph('A').is_some());
        assert!(glyph('9').is_some());
        assert!(glyph(':').is_some());
        assert!(glyph('\u{1F600}').is_none(), "emoji has no bitmap glyph");
    }

    #[test]
    fn the_font_covers_every_printable_ascii_character() {
        for code in 0x20_u32..=0x7E {
            let character = char::from_u32(code).expect("valid char");
            assert!(
                glyph(character).is_some(),
                "missing glyph for {character:?} (0x{code:02x})"
            );
        }
    }
}
