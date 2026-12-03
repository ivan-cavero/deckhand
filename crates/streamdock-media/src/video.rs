//! Video through an external `ffmpeg`.
//!
//! The deck needs small frames at a low rate, so the work is "decode, crop to a
//! square, scale, sample at N fps" and ffmpeg does that. We do not bundle it: it is a
//! large program with its own licensing, and most people who want video already
//! have it. The frames come back as PNGs in a temporary directory and go through
//! the same bounded path as any other file.

use std::path::{Path, PathBuf};
use std::process::Command;

use streamdock_core::PanelSize;

use crate::{load, Fit, Media, MediaError, MAX_FRAMES};

/// What to extract from a video.
#[derive(Debug, Clone, Copy)]
pub struct VideoOptions {
    /// Frames per second to sample. Keys are slow: 10 is plenty.
    pub fps: u32,
    /// Seconds to take from the start, at most.
    pub max_seconds: u32,
    pub fit: Fit,
}

impl Default for VideoOptions {
    fn default() -> Self {
        Self {
            fps: 10,
            max_seconds: 6,
            fit: Fit::Cover,
        }
    }
}

/// Look for `ffmpeg` on PATH.
#[must_use]
pub fn find_ffmpeg() -> Option<PathBuf> {
    let name = if cfg!(windows) {
        "ffmpeg.exe"
    } else {
        "ffmpeg"
    };
    std::env::var_os("PATH")?
        .to_str()?
        .split(if cfg!(windows) { ';' } else { ':' })
        .map(|dir| Path::new(dir).join(name))
        .find(|candidate| candidate.is_file())
}

/// Extract frames from a video and fit them to a key.
///
/// # Errors
///
/// [`MediaError::NoFfmpeg`] without ffmpeg, [`MediaError::Ffmpeg`] if it fails.
pub fn load_video(
    path: &Path,
    size: PanelSize,
    options: VideoOptions,
    ffmpeg: Option<&Path>,
) -> Result<Media, MediaError> {
    let ffmpeg = ffmpeg
        .map(Path::to_path_buf)
        .or_else(find_ffmpeg)
        .ok_or(MediaError::NoFfmpeg)?;
    let work = std::env::temp_dir().join(format!("streamdock-video-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).map_err(|source| MediaError::Io {
        path: work.display().to_string(),
        source,
    })?;
    let frames = usize::try_from(options.fps.saturating_mul(options.max_seconds))
        .unwrap_or(MAX_FRAMES)
        .min(MAX_FRAMES);
    let filter = format!(
        "fps={fps},scale={w}:{h}:force_original_aspect_ratio={mode},{crop}",
        fps = options.fps.max(1),
        w = size.width,
        h = size.height,
        mode = if options.fit == Fit::Cover {
            "increase"
        } else {
            "decrease"
        },
        crop = if options.fit == Fit::Cover {
            format!("crop={}:{}", size.width, size.height)
        } else {
            "pad=iw:ih".to_owned()
        },
    );
    let output = Command::new(&ffmpeg)
        .args(["-v", "error", "-nostdin", "-i"])
        .arg(path)
        .args([
            "-t",
            &options.max_seconds.to_string(),
            "-vf",
            &filter,
            "-frames:v",
            &frames.to_string(),
        ])
        .arg(work.join("f%04d.png"))
        .output()
        .map_err(|error| MediaError::Ffmpeg(error.to_string()))?;
    if !output.status.success() {
        let _ = std::fs::remove_dir_all(&work);
        return Err(MediaError::Ffmpeg(
            String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        ));
    }
    let mut files: Vec<PathBuf> = std::fs::read_dir(&work)
        .map_err(|source| MediaError::Io {
            path: work.display().to_string(),
            source,
        })?
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .collect();
    files.sort();
    let delay = std::time::Duration::from_millis(u64::from(1000 / options.fps.max(1)));
    let mut media = Media { frames: Vec::new() };
    for file in files.iter().take(MAX_FRAMES) {
        let mut one = load(file, size, options.fit)?;
        if let Some(mut frame) = one.frames.pop() {
            frame.delay = delay;
            media.frames.push(frame);
        }
    }
    let _ = std::fs::remove_dir_all(&work);
    if media.frames.is_empty() {
        return Err(MediaError::Ffmpeg("ffmpeg produced no frames".to_owned()));
    }
    Ok(media)
}
