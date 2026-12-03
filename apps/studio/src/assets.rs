//! Files the app keeps for the user: imported pictures, animations, baked icon faces.
//!
//! Everything lives under `<config dir>/assets`. A file is named after a hash of its
//! contents, so importing the same picture twice stores it once and a profile that
//! points at it keeps working after the original is moved or deleted.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use streamdock_model::{paths, Fit, IconStyle};
use tiny_skia::Pixmap;

/// The key size the deck uses for its 15 main keys.
pub const KEY: u32 = 95;

/// The app config directory (the same one the daemon uses).
pub fn config_dir() -> PathBuf {
    paths::default_config_dir().unwrap_or_else(|| std::env::temp_dir().join("StreamDockStudio"))
}

pub fn assets_dir() -> PathBuf {
    paths::assets_dir(&config_dir())
}

/// FNV-1a: stable across runs and builds, which is all a file name needs.
pub fn hash(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3)
    })
}

fn store(dir: &Path, name: &str, bytes: &[u8]) -> io::Result<PathBuf> {
    fs::create_dir_all(dir)?;
    let path = dir.join(name);
    if !path.exists() {
        // A name of its own per writer: two threads can store the same picture at the same moment.
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let unique = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let temp = path.with_extension(format!("{}-{unique}.part", std::process::id()));
        fs::write(&temp, bytes)?;
        fs::rename(&temp, &path)?;
    }
    Ok(path)
}

/// Copy a user file into `assets/<sub>`, named by content. Returns the stored path.
pub fn import(src: &Path, sub: &str) -> io::Result<PathBuf> {
    let bytes = fs::read(src)?;
    let ext = src
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("bin")
        .to_ascii_lowercase();
    let stem: String = src
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("file")
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(24)
        .collect();
    store(
        &assets_dir().join(sub),
        &format!("{stem}-{:08x}.{ext}", hash(&bytes) & 0xffff_ffff),
        &bytes,
    )
}

fn png_bytes(pm: &Pixmap) -> io::Result<Vec<u8>> {
    pm.encode_png().map_err(|e| io::Error::other(e.to_string()))
}

/// A still picture fitted to the key and stored as a 95 x 95 PNG: this is what the deck gets.
pub fn bake_still(src: &Path, fit: Fit) -> Result<PathBuf, String> {
    let media = streamdock_media::load(
        src,
        streamdock_core::MODEL_293SV3
            .image_size(0)
            .ok_or("no key size")?,
        to_media_fit(fit),
    )
    .map_err(|e| e.to_string())?;
    let frame = media.frames.first().ok_or("the file has no picture")?;
    let rgba = frame.image.to_rgba8();
    let mut pm = Pixmap::new(rgba.width(), rgba.height()).ok_or("empty picture")?;
    for (dst, px) in pm.pixels_mut().iter_mut().zip(rgba.pixels()) {
        *dst = tiny_skia::ColorU8::from_rgba(px[0], px[1], px[2], px[3]).premultiply();
    }
    let bytes = png_bytes(&pm).map_err(|e| e.to_string())?;
    store(
        &assets_dir().join("faces"),
        &format!("still-{:016x}.png", hash(&bytes)),
        &bytes,
    )
    .map_err(|e| e.to_string())
}

pub fn to_media_fit(fit: Fit) -> streamdock_media::Fit {
    match fit {
        Fit::Cover => streamdock_media::Fit::Cover,
        Fit::Contain => streamdock_media::Fit::Contain,
        Fit::Stretch => streamdock_media::Fit::Stretch,
    }
}

/// Draw an icon face (style, colour, label) and store it as a 95 x 95 PNG.
pub fn bake_icon(name: &str, style: IconStyle, tone: u32, label: &str) -> Option<PathBuf> {
    let pm = crate::faces::bake_icon(name, style, tone, label, KEY)?;
    let bytes = png_bytes(&pm).ok()?;
    store(
        &assets_dir().join("faces"),
        &format!("icon-{:016x}.png", hash(&bytes)),
        &bytes,
    )
    .ok()
}

/// Decode a video with ffmpeg and store it as an animated GIF the daemon can play.
pub fn video_to_gif(src: &Path, fps: u32) -> Result<PathBuf, String> {
    use image::codecs::gif::{GifEncoder, Repeat};
    use image::{Delay, Frame};
    let size = streamdock_core::MODEL_293SV3
        .image_size(0)
        .ok_or("no key size")?;
    let options = streamdock_media::VideoOptions {
        fps,
        ..streamdock_media::VideoOptions::default()
    };
    let media =
        streamdock_media::load_video(src, size, options, None).map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    {
        let mut encoder = GifEncoder::new_with_speed(&mut bytes, 10);
        encoder
            .set_repeat(Repeat::Infinite)
            .map_err(|e| e.to_string())?;
        for frame in &media.frames {
            let delay = Delay::from_numer_denom_ms(
                u32::try_from(frame.delay.as_millis()).unwrap_or(100),
                1,
            );
            encoder
                .encode_frame(Frame::from_parts(frame.image.to_rgba8(), 0, 0, delay))
                .map_err(|e| e.to_string())?;
        }
    }
    store(
        &assets_dir().join("motion"),
        &format!("video-{:016x}.gif", hash(&bytes)),
        &bytes,
    )
    .map_err(|e| e.to_string())
}

/// First frame of an image or animation as a pixmap, for previews.
pub fn thumbnail(path: &Path) -> Option<Pixmap> {
    let size = streamdock_core::MODEL_293SV3.image_size(0)?;
    let media = streamdock_media::load(path, size, streamdock_media::Fit::Cover).ok()?;
    let rgba = media.frames.first()?.image.to_rgba8();
    let mut pm = Pixmap::new(rgba.width(), rgba.height())?;
    for (dst, px) in pm.pixels_mut().iter_mut().zip(rgba.pixels()) {
        *dst = tiny_skia::ColorU8::from_rgba(px[0], px[1], px[2], px[3]).premultiply();
    }
    Some(pm)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hash_is_stable_and_content_addressed() {
        assert_eq!(hash(b"abc"), hash(b"abc"));
        assert_ne!(hash(b"abc"), hash(b"abd"));
    }

    #[test]
    fn importing_the_same_file_twice_stores_it_once() {
        let dir = std::env::temp_dir().join(format!("studio-assets-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("dir");
        let file = dir.join("pic.png");
        fs::write(&file, b"not really a png, only bytes").expect("file");
        // SAFETY of the env change: tests in this module run on one thread and nothing else reads it.
        let a = store(&dir.join("a"), "x.png", b"same").expect("first");
        let b = store(&dir.join("a"), "x.png", b"same").expect("second");
        assert_eq!(a, b);
        assert_eq!(fs::read_dir(dir.join("a")).expect("list").count(), 1);
    }
}
