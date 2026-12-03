//! Key images generated at runtime: a clock, a date, or a line of text.
//!
//! Everything here is pure drawing into an [`RgbImage`], so it is testable
//! without hardware. The caller hands the result to
//! `streamdock_core::image_util::encode_for_device` like any other image.
//!
//! Text is drawn with the embedded `Barlow SemiBold` (OFL 1.1), anti-aliased, and always
//! shrunk to fit inside the key with a margin, so nothing touches the edge.

#![forbid(unsafe_code)]
// Pixel maths on a 95 px canvas: these casts are exact in range.
#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    clippy::needless_range_loop,
    clippy::expect_used
)]

use image::{Rgb, RgbImage};
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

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

const FONT_BYTES: &[u8] = include_bytes!("../assets/Barlow-SemiBold.ttf");

fn font() -> &'static fontdue::Font {
    static FONT: OnceLock<fontdue::Font> = OnceLock::new();
    FONT.get_or_init(|| {
        fontdue::Font::from_bytes(FONT_BYTES, fontdue::FontSettings::default())
            .expect("the embedded font is valid")
    })
}

/// Fraction of the key a line of text may span.
const FILL: f32 = 0.84;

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
    let k = size as f32;
    match widget {
        Widget::Clock { hhmm, seconds } => {
            let top = if seconds.is_some() { 0.44 } else { 0.5 };
            draw_line(
                &mut canvas,
                hhmm,
                k * 0.5,
                k * top,
                k * 0.5,
                style.foreground,
            );
            if let Some(seconds) = seconds {
                draw_line(
                    &mut canvas,
                    seconds,
                    k * 0.5,
                    k * 0.72,
                    k * 0.22,
                    style.accent,
                );
            }
        }
        Widget::Date { text } => {
            draw_line(
                &mut canvas,
                text,
                k * 0.5,
                k * 0.5,
                k * 0.36,
                style.foreground,
            );
        }
        Widget::Text { lines } => {
            // At most three lines fit; a fourth would overlap the border.
            let lines = &lines[..lines.len().min(3)];
            let pitch = k * 0.27;
            let first = k * 0.5 - pitch * (lines.len() as f32 - 1.0) / 2.0;
            for (i, line) in lines.iter().enumerate() {
                draw_line(
                    &mut canvas,
                    line,
                    k * 0.5,
                    first + pitch * i as f32,
                    k * 0.24,
                    style.foreground,
                );
            }
        }
    }
    Ok(canvas)
}

/// Advance width of `text` at `px`; characters the font lacks leave a gap.
fn width_of(text: &str, px: f32) -> f32 {
    let font = font();
    text.chars()
        .map(|c| font.metrics(c, px).advance_width)
        .sum()
}

/// Draw one line centred on (`cx`, `cy`), shrunk until it fits `FILL` of the key.
fn draw_line(canvas: &mut RgbImage, text: &str, cx: f32, cy: f32, wanted: f32, color: [u8; 3]) {
    let font = font();
    let size = canvas.width() as f32;
    let mut px = wanted.max(4.0);
    let width = width_of(text, px);
    if width > size * FILL {
        px = (px * size * FILL / width).max(4.0);
    }
    let width = width_of(text, px);
    // Cap height of Barlow is about 0.7 em: centre the capitals on `cy`.
    let baseline = cy + px * 0.35;
    let mut x = cx - width / 2.0;
    for c in text.chars() {
        let (m, coverage) = font.rasterize(c, px);
        let left = (x + m.xmin as f32).round() as i32;
        let top = (baseline - m.height as f32 - m.ymin as f32).round() as i32;
        for row in 0..m.height {
            for col in 0..m.width {
                let a = u32::from(coverage[row * m.width + col]);
                let (px_x, px_y) = (left + col as i32, top + row as i32);
                if a == 0 || px_x < 0 || px_y < 0 {
                    continue;
                }
                if let Some(p) = canvas.get_pixel_mut_checked(px_x as u32, px_y as u32) {
                    for ch in 0..3 {
                        let (old, new) = (u32::from(p.0[ch]), u32::from(color[ch]));
                        p.0[ch] = ((old * (255 - a) + new * a) / 255) as u8;
                    }
                }
            }
        }
        x += m.advance_width;
    }
}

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
        let lit = image.pixels().filter(|pixel| pixel.0[0] > 120).count();
        assert!(lit > 150, "the digits must actually draw, got {lit} px");

        // Symmetric about the vertical axis: the text is centred, so the
        // leftmost and rightmost lit columns must be roughly equidistant.
        let mut left = image.width();
        let mut right = 0;
        for (x, _y, pixel) in image.enumerate_pixels() {
            if pixel.0[0] > 120 {
                left = left.min(x);
                right = right.max(x);
            }
        }
        let leading = left;
        let trailing = image.width() - 1 - right;
        assert!(
            leading.abs_diff(trailing) <= 3,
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
        let lit = image.pixels().filter(|pixel| pixel.0[0] > 120).count();
        assert!(lit > 40, "text must draw, got {lit} px");
    }

    #[test]
    fn a_short_date_fits_the_key_instead_of_being_clipped() {
        let style = Style::default();
        let image = render(
            &Widget::Date {
                text: "03/12".to_owned(),
            },
            95,
            &style,
        )
        .expect("renders");
        let mut left = image.width();
        let mut right = 0;
        for (x, _y, pixel) in image.enumerate_pixels() {
            if pixel.0[0] > 120 {
                left = left.min(x);
                right = right.max(x);
            }
        }
        assert!(
            right > left + 40,
            "five glyphs span most of the key: {left}..{right}"
        );
        assert!(
            left.abs_diff(image.width() - 1 - right) <= 4,
            "and are centred"
        );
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
    fn nothing_touches_the_edge_even_with_long_text() {
        let style = Style::default();
        for widget in [
            Widget::Text {
                lines: vec!["WWWWWWWWWWWW".to_owned()],
            },
            Widget::Clock {
                hhmm: "23:59".to_owned(),
                seconds: Some("59".to_owned()),
            },
            Widget::Date {
                text: "31/12".to_owned(),
            },
        ] {
            let image = render(&widget, 95, &style).expect("renders");
            for (x, y, p) in image.enumerate_pixels() {
                if x < 4 || y < 4 || x > 90 || y > 90 {
                    assert_eq!(
                        p.0, style.background,
                        "ink at the edge ({x},{y}) for {widget:?}"
                    );
                }
            }
        }
    }
}
