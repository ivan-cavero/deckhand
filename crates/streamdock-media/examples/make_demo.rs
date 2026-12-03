//! Writes two demo animations (95 x 95, 30 fps) to the directory given as the first argument.
//!
//! `cargo run -p streamdock-media --example make_demo -- out_dir`

// A throwaway generator for demo files: readability over pedantry.
#![allow(clippy::pedantic, clippy::expect_used)]

use std::fs::File;

use image::codecs::gif::{GifEncoder, Repeat};
use image::{Delay, Frame, Rgba, RgbaImage};

fn hsv(h: f32, s: f32, v: f32) -> Rgba<u8> {
    let c = v * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = v - c;
    let (r, g, b) = match (h / 60.0) as u32 % 6 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    Rgba([
        ((r + m) * 255.0) as u8,
        ((g + m) * 255.0) as u8,
        ((b + m) * 255.0) as u8,
        255,
    ])
}

fn write(path: &std::path::Path, frames: u32, make: impl Fn(u32) -> RgbaImage) {
    let file = File::create(path).expect("create gif");
    let mut encoder = GifEncoder::new_with_speed(file, 10);
    encoder.set_repeat(Repeat::Infinite).expect("repeat");
    for i in 0..frames {
        let delay = Delay::from_numer_denom_ms(33, 1);
        encoder
            .encode_frame(Frame::from_parts(make(i), 0, 0, delay))
            .expect("frame");
    }
}

fn main() {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).expect("output directory"));
    std::fs::create_dir_all(&dir).expect("mkdir");
    // A colour wheel that turns: the whole key changes every frame, the worst case for size.
    write(&dir.join("wheel.gif"), 36, |i| {
        RgbaImage::from_fn(95, 95, |x, y| {
            let (dx, dy) = (x as f32 - 47.0, y as f32 - 47.0);
            let angle = dy.atan2(dx).to_degrees() + 180.0 + i as f32 * 10.0;
            let r = (dx * dx + dy * dy).sqrt();
            if r < 44.0 {
                hsv(angle % 360.0, 0.85, 0.95)
            } else {
                Rgba([12, 12, 14, 255])
            }
        })
    });
    // A pulsing dot: mostly flat colour, the typical "recording" key.
    write(&dir.join("pulse.gif"), 30, |i| {
        let t = i as f32 / 30.0 * std::f32::consts::TAU;
        let radius = 20.0 + 12.0 * t.sin();
        RgbaImage::from_fn(95, 95, |x, y| {
            let (dx, dy) = (x as f32 - 47.0, y as f32 - 47.0);
            if (dx * dx + dy * dy).sqrt() < radius {
                Rgba([229, 57, 31, 255])
            } else {
                Rgba([27, 26, 23, 255])
            }
        })
    });
}
