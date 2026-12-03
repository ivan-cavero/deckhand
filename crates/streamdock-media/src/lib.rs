//! From a file the user chose to frames a key can show.
//!
//! A key face is one JPEG of at most 10 240 bytes. An animation is a list of such
//! JPEGs with a delay each, sent one after another by the PC: the deck has no
//! player of its own. This crate does the offline half: decode, fit to the key,
//! encode under the byte budget.
//!
//! Sources: still images (PNG, JPEG, GIF, `WebP`, BMP), animated GIF, animated `WebP`,
//! APNG and, through an external `ffmpeg`, video. Every decode is bounded, because
//! the file may come from anywhere: a shared profile is untrusted input.

use std::fs::File;
use std::io::BufReader;
use std::path::Path;
use std::time::Duration;

use image::codecs::gif::GifDecoder;
use image::codecs::png::PngDecoder;
use image::codecs::webp::WebPDecoder;
use image::{AnimationDecoder, DynamicImage, ImageDecoder, ImageFormat, Limits, Rgba, RgbaImage};
use streamdock_core::PanelSize;

mod video;

pub use video::{find_ffmpeg, load_video, VideoOptions};

/// Most frames an animation may have. More than a key can usefully show.
pub const MAX_FRAMES: usize = 150;
/// Largest source file read, in bytes.
pub const MAX_SOURCE_BYTES: u64 = 64 * 1024 * 1024;
/// Widest or tallest source decoded, in pixels.
pub const MAX_SOURCE_SIDE: u32 = 8192;
/// Shortest delay honoured: browsers treat 0-10 ms as 100 ms, and so do we.
pub const MIN_DELAY: Duration = Duration::from_millis(20);
const DEFAULT_DELAY: Duration = Duration::from_millis(100);

/// How a source of another shape is fitted into the square key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Fit {
    /// Fill the key and crop the overflow.
    #[default]
    Cover,
    /// Show everything, with bars on the short sides.
    Contain,
    /// Stretch to the key, ignoring the aspect ratio.
    Stretch,
}

/// Everything that can go wrong turning a file into key frames.
#[derive(Debug, thiserror::Error)]
pub enum MediaError {
    /// The file could not be read.
    #[error("cannot read {path}: {source}")]
    Io {
        path: String,
        source: std::io::Error,
    },
    /// The file is larger than [`MAX_SOURCE_BYTES`].
    #[error("{path} is {bytes} bytes; the limit is {MAX_SOURCE_BYTES}")]
    TooLarge { path: String, bytes: u64 },
    /// The file is not an image or animation this crate understands.
    #[error("{path} is not a supported image or animation: {reason}")]
    Unsupported { path: String, reason: String },
    /// The animation has no frames.
    #[error("{path} contains no frames")]
    Empty { path: String },
    /// A frame cannot be squeezed under the firmware limit.
    #[error("frame {index} cannot fit in {limit} bytes even at the lowest quality")]
    FrameTooLarge { index: usize, limit: usize },
    /// `ffmpeg` is needed for video and was not found.
    #[error("video needs ffmpeg on PATH (or an explicit path); it was not found")]
    NoFfmpeg,
    /// `ffmpeg` ran and failed.
    #[error("ffmpeg failed: {0}")]
    Ffmpeg(String),
}

/// One decoded frame, already fitted to the key (not yet rotated for the panel).
#[derive(Debug, Clone)]
pub struct Frame {
    pub image: DynamicImage,
    pub delay: Duration,
}

/// A decoded still or animation.
#[derive(Debug, Clone)]
pub struct Media {
    pub frames: Vec<Frame>,
}

impl Media {
    /// More than one frame.
    #[must_use]
    pub fn is_animated(&self) -> bool {
        self.frames.len() > 1
    }

    /// Length of one loop.
    #[must_use]
    pub fn duration(&self) -> Duration {
        self.frames.iter().map(|f| f.delay).sum()
    }
}

/// Frames encoded for the device, ready to send.
#[derive(Debug, Clone)]
pub struct Baked {
    pub jpegs: Vec<Vec<u8>>,
    pub delays: Vec<Duration>,
}

impl Baked {
    /// Index of the frame to show `elapsed` after the animation started.
    ///
    /// Chosen from the clock, not from a counter, so a slow pipe skips frames
    /// instead of slowing the animation down.
    #[must_use]
    pub fn frame_at(&self, elapsed: Duration) -> usize {
        let total: Duration = self.delays.iter().sum();
        if total.is_zero() || self.jpegs.len() <= 1 {
            return 0;
        }
        let mut t =
            Duration::from_nanos(u64::try_from(elapsed.as_nanos() % total.as_nanos()).unwrap_or(0));
        for (i, delay) in self.delays.iter().enumerate() {
            if t < *delay {
                return i;
            }
            t -= *delay;
        }
        self.jpegs.len() - 1
    }

    /// Total bytes of all frames.
    #[must_use]
    pub fn bytes(&self) -> usize {
        self.jpegs.iter().map(Vec::len).sum()
    }
}

fn limits() -> Limits {
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SOURCE_SIDE);
    limits.max_image_height = Some(MAX_SOURCE_SIDE);
    limits.max_alloc = Some(256 * 1024 * 1024);
    limits
}

/// Fit `source` into a `size` square. Transparent pixels go over `background`.
#[must_use]
// The sizes are bounded by the key (95 px) and `MAX_SOURCE_SIDE`, so the float-to-int casts cannot overflow.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub fn fit_frame(
    source: &RgbaImage,
    size: PanelSize,
    fit: Fit,
    background: Rgba<u8>,
) -> DynamicImage {
    let (w, h) = (size.width, size.height);
    let mut canvas = RgbaImage::from_pixel(w, h, background);
    let (sw, sh) = (source.width().max(1), source.height().max(1));
    let filter = image::imageops::FilterType::Lanczos3;
    let place = |canvas: &mut RgbaImage, img: &RgbaImage, x: i64, y: i64| {
        image::imageops::overlay(canvas, img, x, y);
    };
    match fit {
        Fit::Stretch => {
            let r = image::imageops::resize(source, w, h, filter);
            place(&mut canvas, &r, 0, 0);
        }
        Fit::Contain => {
            let scale = f64::from(w) / f64::from(sw);
            let scale = scale.min(f64::from(h) / f64::from(sh));
            let (nw, nh) = (
                ((f64::from(sw) * scale).round() as u32).max(1),
                ((f64::from(sh) * scale).round() as u32).max(1),
            );
            let r = image::imageops::resize(source, nw, nh, filter);
            place(
                &mut canvas,
                &r,
                i64::from((w - nw.min(w)) / 2),
                i64::from((h - nh.min(h)) / 2),
            );
        }
        Fit::Cover => {
            let scale = f64::from(w) / f64::from(sw);
            let scale = scale.max(f64::from(h) / f64::from(sh));
            let (nw, nh) = (
                ((f64::from(sw) * scale).round() as u32).max(w),
                ((f64::from(sh) * scale).round() as u32).max(h),
            );
            let r = image::imageops::resize(source, nw, nh, filter);
            let (cx, cy) = ((nw - w) / 2, (nh - h) / 2);
            let cropped = image::imageops::crop_imm(&r, cx, cy, w, h).to_image();
            place(&mut canvas, &cropped, 0, 0);
        }
    }
    DynamicImage::ImageRgba8(canvas)
}

fn clamp_delay(delay: Duration) -> Duration {
    if delay < MIN_DELAY {
        DEFAULT_DELAY
    } else {
        delay
    }
}

fn collect_frames(
    frames: image::Frames<'_>,
    size: PanelSize,
    fit: Fit,
    background: Rgba<u8>,
    path: &str,
) -> Result<Media, MediaError> {
    let mut out = Vec::new();
    for frame in frames {
        if out.len() >= MAX_FRAMES {
            break;
        }
        let frame = frame.map_err(|error| MediaError::Unsupported {
            path: path.to_owned(),
            reason: error.to_string(),
        })?;
        let delay = clamp_delay(Duration::from(frame.delay()));
        out.push(Frame {
            image: fit_frame(frame.buffer(), size, fit, background),
            delay,
        });
    }
    if out.is_empty() {
        return Err(MediaError::Empty {
            path: path.to_owned(),
        });
    }
    Ok(Media { frames: out })
}

/// Load an image or animation and fit every frame to a key of `size`.
///
/// # Errors
///
/// [`MediaError`] for unreadable, oversized, unsupported or empty files.
pub fn load(path: &Path, size: PanelSize, fit: Fit) -> Result<Media, MediaError> {
    let name = path.display().to_string();
    let io = |source| MediaError::Io {
        path: name.clone(),
        source,
    };
    let bytes = std::fs::metadata(path).map_err(io)?.len();
    if bytes > MAX_SOURCE_BYTES {
        return Err(MediaError::TooLarge { path: name, bytes });
    }
    let background = Rgba([0, 0, 0, 255]);
    let mut head = [0_u8; 16];
    {
        use std::io::Read;
        let mut file = File::open(path).map_err(io)?;
        let n = file.read(&mut head).map_err(io)?;
        head[n..].fill(0);
    }
    let unsupported = |reason: String| MediaError::Unsupported {
        path: name.clone(),
        reason,
    };
    let format = image::guess_format(&head).map_err(|e| unsupported(e.to_string()))?;
    let reader = || -> Result<BufReader<File>, MediaError> {
        Ok(BufReader::new(File::open(path).map_err(io)?))
    };

    match format {
        ImageFormat::Gif => {
            let mut decoder = GifDecoder::new(reader()?).map_err(|e| unsupported(e.to_string()))?;
            decoder
                .set_limits(limits())
                .map_err(|e| unsupported(e.to_string()))?;
            collect_frames(decoder.into_frames(), size, fit, background, &name)
        }
        ImageFormat::WebP => {
            let mut decoder =
                WebPDecoder::new(reader()?).map_err(|e| unsupported(e.to_string()))?;
            decoder
                .set_limits(limits())
                .map_err(|e| unsupported(e.to_string()))?;
            collect_frames(decoder.into_frames(), size, fit, background, &name)
        }
        ImageFormat::Png => {
            let mut decoder = PngDecoder::new(reader()?).map_err(|e| unsupported(e.to_string()))?;
            decoder
                .set_limits(limits())
                .map_err(|e| unsupported(e.to_string()))?;
            if decoder.is_apng().map_err(|e| unsupported(e.to_string()))? {
                let apng = decoder.apng().map_err(|e| unsupported(e.to_string()))?;
                collect_frames(apng.into_frames(), size, fit, background, &name)
            } else {
                still(
                    image::DynamicImage::from_decoder(decoder),
                    size,
                    fit,
                    background,
                    &name,
                )
            }
        }
        _ => {
            let mut reader = image::ImageReader::open(path)
                .map_err(io)?
                .with_guessed_format()
                .map_err(io)?;
            reader.limits(limits());
            still(reader.decode(), size, fit, background, &name)
        }
    }
}

fn still(
    decoded: image::ImageResult<DynamicImage>,
    size: PanelSize,
    fit: Fit,
    background: Rgba<u8>,
    path: &str,
) -> Result<Media, MediaError> {
    let img = decoded.map_err(|e| MediaError::Unsupported {
        path: path.to_owned(),
        reason: e.to_string(),
    })?;
    Ok(Media {
        frames: vec![Frame {
            image: fit_frame(&img.to_rgba8(), size, fit, background),
            delay: DEFAULT_DELAY,
        }],
    })
}

/// Encode every frame for the device (rotated for the panel, under the byte limit).
///
/// # Errors
///
/// [`MediaError::FrameTooLarge`] when a frame cannot be made small enough.
pub fn bake(media: &Media, size: PanelSize) -> Result<Baked, MediaError> {
    let sources: Vec<(&DynamicImage, PanelSize)> =
        media.frames.iter().map(|f| (&f.image, size)).collect();
    let jpegs =
        streamdock_core::image_util::encode_many(&sources).map_err(|error| match error {
            streamdock_core::Error::ImageTooLarge { limit, .. } => {
                let index = media
                    .frames
                    .iter()
                    .position(|f| {
                        streamdock_core::image_util::encode_for_device(&f.image, size).is_err()
                    })
                    .unwrap_or(0);
                MediaError::FrameTooLarge { index, limit }
            }
            other => MediaError::Unsupported {
                path: String::new(),
                reason: other.to_string(),
            },
        })?;
    Ok(Baked {
        jpegs,
        delays: media.frames.iter().map(|f| f.delay).collect(),
    })
}

#[cfg(test)]
mod tests {
    use image::codecs::gif::{GifEncoder, Repeat};
    use image::Frame as ImgFrame;

    use super::*;

    fn key() -> PanelSize {
        streamdock_core::MODEL_293SV3
            .image_size(0)
            .expect("key 0 exists")
    }

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("streamdock-media-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("scratch");
        dir
    }

    #[allow(clippy::cast_possible_truncation)]
    fn write_gif(path: &Path, frames: u8, delay_ms: u32) {
        let file = File::create(path).expect("gif file");
        let mut encoder = GifEncoder::new(file);
        encoder.set_repeat(Repeat::Infinite).expect("repeat");
        for i in 0..frames {
            let shade = i.wrapping_mul(40);
            let img = RgbaImage::from_fn(60, 40, |x, y| {
                Rgba([shade, (x * 4) as u8, (y * 6) as u8, 255])
            });
            let delay = image::Delay::from_numer_denom_ms(delay_ms, 1);
            encoder
                .encode_frame(ImgFrame::from_parts(img, 0, 0, delay))
                .expect("frame");
        }
    }

    #[test]
    fn a_gif_becomes_key_sized_frames_under_the_budget() {
        let dir = scratch("gif");
        let path = dir.join("a.gif");
        write_gif(&path, 6, 100);
        let media = load(&path, key(), Fit::Cover).expect("load");
        assert_eq!(media.frames.len(), 6);
        assert!(media.is_animated());
        assert_eq!(media.frames[0].image.width(), key().width);
        assert_eq!(media.duration(), Duration::from_millis(600));
        let baked = bake(&media, key()).expect("bake");
        assert_eq!(baked.jpegs.len(), 6);
        assert!(baked
            .jpegs
            .iter()
            .all(|j| j.len() <= streamdock_core::MAX_JPEG_BYTES));
        assert!(
            baked.jpegs.iter().all(|j| j.starts_with(&[0xFF, 0xD8])),
            "JPEG magic"
        );
    }

    #[test]
    fn a_still_png_is_one_frame() {
        let dir = scratch("png");
        let path = dir.join("a.png");
        RgbaImage::from_pixel(30, 30, Rgba([10, 200, 90, 255]))
            .save(&path)
            .expect("png");
        let media = load(&path, key(), Fit::Stretch).expect("load");
        assert_eq!(media.frames.len(), 1);
        assert!(!media.is_animated());
    }

    #[test]
    fn cover_crops_and_contain_letterboxes() {
        let wide = RgbaImage::from_pixel(200, 100, Rgba([255, 255, 255, 255]));
        let black = Rgba([0, 0, 0, 255]);
        let contain = fit_frame(&wide, key(), Fit::Contain, black).to_rgba8();
        let cover = fit_frame(&wide, key(), Fit::Cover, black).to_rgba8();
        assert_eq!(
            contain.get_pixel(key().width / 2, 2),
            &black,
            "bar at the top"
        );
        assert_eq!(
            contain.get_pixel(key().width / 2, key().height / 2),
            &Rgba([255, 255, 255, 255])
        );
        assert_eq!(
            cover.get_pixel(key().width / 2, 2),
            &Rgba([255, 255, 255, 255]),
            "no bar when covering"
        );
    }

    #[test]
    fn frame_selection_follows_the_clock_and_loops() {
        let baked = Baked {
            jpegs: vec![vec![1], vec![2], vec![3]],
            delays: vec![Duration::from_millis(100); 3],
        };
        assert_eq!(baked.frame_at(Duration::from_millis(0)), 0);
        assert_eq!(baked.frame_at(Duration::from_millis(150)), 1);
        assert_eq!(baked.frame_at(Duration::from_millis(299)), 2);
        assert_eq!(baked.frame_at(Duration::from_millis(310)), 0, "loops");
        assert_eq!(baked.frame_at(Duration::from_secs(3600)), 0);
    }

    #[test]
    fn a_file_that_is_not_an_image_is_refused_politely() {
        let dir = scratch("junk");
        let path = dir.join("a.gif");
        std::fs::write(&path, b"this is definitely not a gif").expect("junk");
        assert!(matches!(
            load(&path, key(), Fit::Cover),
            Err(MediaError::Unsupported { .. })
        ));
        assert!(matches!(
            load(&dir.join("missing.png"), key(), Fit::Cover),
            Err(MediaError::Io { .. })
        ));
    }

    #[test]
    fn a_huge_declared_image_is_refused_before_it_is_decoded() {
        // A PNG header declaring 20000 x 20000: well past MAX_SOURCE_SIDE.
        let dir = scratch("bomb");
        let path = dir.join("bomb.png");
        let mut png = vec![
            0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13, b'I', b'H', b'D', b'R',
        ];
        png.extend_from_slice(&20000_u32.to_be_bytes());
        png.extend_from_slice(&20000_u32.to_be_bytes());
        png.extend_from_slice(&[8, 6, 0, 0, 0, 0, 0, 0, 0]);
        std::fs::write(&path, png).expect("bomb");
        assert!(load(&path, key(), Fit::Cover).is_err());
    }
}
