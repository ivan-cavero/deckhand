//! What a key shows, prepared once when a profile is applied.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use image::DynamicImage;
use streamdock_core::{PanelSize, MODEL_293SV3};
use streamdock_media::Baked;
use streamdock_model::config::MAX_FPS;
use streamdock_model::{Face, Fit, WidgetKind};
use streamdock_widgets::{Style, Widget};

use crate::clock::LocalTime;

/// A face ready to paint.
#[derive(Debug, Clone)]
pub enum Look {
    /// A picture, painted once.
    Still(DynamicImage),
    /// Baked frames that the scheduler plays from the wall clock. `fps` is how often it
    /// looks at the clock, capped at [`MAX_FPS`].
    Playing(Arc<Baked>, u32),
    /// The clock widget, redrawn when the minute changes.
    Clock,
    /// The date widget, redrawn when the day changes.
    Date,
}

/// Both states of a key.
#[derive(Debug, Clone, Default)]
pub struct SlotLooks {
    pub primary: Option<Look>,
    pub alt: Option<Look>,
}

/// A path from the config: absolute as is, relative to the config directory.
#[must_use]
pub fn resolve(dir: &Path, path: &str) -> PathBuf {
    let path = Path::new(path);
    if path.is_absolute() {
        path.to_owned()
    } else {
        dir.join(path)
    }
}

/// The size of the key `logical`.
///
/// # Errors
///
/// A message when the panel has no such key.
pub fn key_size(logical: usize) -> Result<PanelSize, String> {
    MODEL_293SV3
        .cell(logical)
        .map(|cell| cell.size)
        .ok_or_else(|| {
            format!(
                "the panel has no key {logical}; it has {}",
                MODEL_293SV3.key_count()
            )
        })
}

/// Map the model's fit onto the media crate's.
#[must_use]
pub const fn media_fit(fit: Fit) -> streamdock_media::Fit {
    match fit {
        Fit::Cover => streamdock_media::Fit::Cover,
        Fit::Contain => streamdock_media::Fit::Contain,
        Fit::Stretch => streamdock_media::Fit::Stretch,
    }
}

/// Decode, bake or render the face of key `logical`.
///
/// # Errors
///
/// A message naming the file or the problem; the caller adds the key.
pub fn prepare(dir: &Path, logical: usize, face: &Face, image: &str) -> Result<Look, String> {
    let size = key_size(logical)?;
    match face {
        Face::Image | Face::Icon { .. } => {
            let path = resolve(dir, image);
            image::open(&path)
                .map(Look::Still)
                .map_err(|error| format!("{}: {error}", path.display()))
        }
        Face::Motion { fps, fit } => {
            let path = resolve(dir, image);
            let media = streamdock_media::load(&path, size, media_fit(*fit))
                .map_err(|error| error.to_string())?;
            let baked = streamdock_media::bake(&media, size)
                .map_err(|error| format!("{}: {error}", path.display()))?;
            Ok(Look::Playing(Arc::new(baked), (*fps).clamp(1, MAX_FPS)))
        }
        Face::Widget { widget, text } => match widget {
            WidgetKind::Clock => Ok(Look::Clock),
            WidgetKind::Date => Ok(Look::Date),
            WidgetKind::Text => {
                let lines = text.lines().map(str::to_owned).collect();
                draw(&Widget::Text { lines }, size).map(Look::Still)
            }
        },
    }
}

/// Draw a widget into a key image.
///
/// # Errors
///
/// The widget renderer's message.
pub fn draw(widget: &Widget, size: PanelSize) -> Result<DynamicImage, String> {
    streamdock_widgets::render(widget, size.width, &Style::default()).map(DynamicImage::ImageRgb8)
}

/// JPEG for a clock or date face at `time`, plus the text it shows (to notice a change).
///
/// # Errors
///
/// A message when the face cannot be drawn or encoded.
pub fn render_live(
    look: &Look,
    size: PanelSize,
    time: &LocalTime,
) -> Result<(String, Vec<u8>), String> {
    let (text, widget) = match look {
        Look::Clock => {
            let text = time.clock_text();
            (
                text.clone(),
                Widget::Clock {
                    hhmm: text,
                    seconds: None,
                },
            )
        }
        Look::Date => {
            let text = time.date_text();
            (text.clone(), Widget::Date { text })
        }
        Look::Still(_) | Look::Playing(..) => {
            return Err("only the clock and the date are drawn live".to_owned())
        }
    };
    let picture = draw(&widget, size)?;
    let jpeg = streamdock_core::image_util::encode_for_device(&picture, size)
        .map_err(|error| error.to_string())?;
    Ok((text, jpeg))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_paths_live_under_the_config_directory() {
        let dir = Path::new("C:/cfg");
        assert_eq!(resolve(dir, "assets/a.png"), dir.join("assets/a.png"));
        let absolute = std::env::temp_dir().join("a.png");
        assert_eq!(resolve(dir, &absolute.to_string_lossy()), absolute);
    }

    #[test]
    fn widgets_render_to_a_jpeg_under_the_budget() {
        let time = LocalTime {
            year: 2026,
            month: 12,
            day: 3,
            hour: 9,
            minute: 41,
            second: 0,
        };
        let size = key_size(0).expect("key 0");
        for look in [Look::Clock, Look::Date] {
            let (text, jpeg) = render_live(&look, size, &time).expect("renders");
            assert!(!text.is_empty());
            assert!(jpeg.starts_with(&[0xFF, 0xD8]));
            assert!(jpeg.len() <= streamdock_core::MAX_JPEG_BYTES);
        }
    }
}
