//! Building the boot-logo upload. Sending it is the engine's decision, and only on request.
//!
//! This mirrors `probe logo --confirm --overwrite-boot-splash`: decode, `encode_logo`,
//! `logo_upload_for` the **splash** slot (the only one verified to render a boot
//! background), write every report, then clear the keys because the commit paints
//! the logo bytes over them.

use std::path::Path;

use streamdock_core::protocol::{self, LogoKind, Report};
use streamdock_core::{image_util, StreamDockDevice};

/// The slot the probe writes: verified on hardware as the one that shows at power-on.
pub const SLOT: LogoKind = LogoKind::Splash;

/// Decode `path` and build the reports. Touches no device.
///
/// # Errors
///
/// A message when the file cannot be decoded or the logo does not fit.
pub fn prepare(path: &Path) -> Result<Vec<Report>, String> {
    let picture = image::open(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let jpeg = image_util::encode_logo(&picture).map_err(|error| error.to_string())?;
    protocol::logo_upload_for(&jpeg, SLOT).map_err(|error| error.to_string())
}

/// Write `reports` to the panel and wipe the keys the commit painted over.
///
/// # Errors
///
/// The driver error of the first failed write. A failed clean-up is reported in the
/// `Ok` value instead, because the logo itself was written.
pub fn write(
    device: &StreamDockDevice,
    reports: &[Report],
) -> streamdock_core::Result<Option<String>> {
    for report in reports {
        device.write_report(report)?;
    }
    Ok(device
        .clear_all()
        .err()
        .map(|error| format!("could not clear the keys afterwards: {error}")))
}

#[cfg(test)]
mod tests {
    use image::{Rgb, RgbImage};

    use super::*;

    #[test]
    fn a_picture_becomes_a_header_a_body_and_one_commit() {
        let path = std::env::temp_dir().join(format!("sdd-logo-{}.png", std::process::id()));
        RgbImage::from_pixel(64, 40, Rgb([200, 30, 30]))
            .save(&path)
            .expect("png");
        let reports = prepare(&path).expect("prepare");
        let _ = std::fs::remove_file(&path);
        assert!(reports.len() >= 3);
        assert_eq!(&reports[0][6..9], b"LOG");
        assert_eq!(reports[0][13], SLOT as u8, "the splash slot");
        assert_eq!(&reports[reports.len() - 1][6..9], b"STP");
    }

    #[test]
    fn a_missing_file_is_a_message_not_a_panic() {
        assert!(prepare(Path::new("Z:/definitely/not/here.png")).is_err());
    }
}
