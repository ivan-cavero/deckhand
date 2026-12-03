//! Procedurally generated example media: stills, two GIFs and a boot-logo demo.
//!
//! Everything is computed from formulas (no source art), so the files are small, reproducible and
//! free of anyone's rights. `write_examples` writes them into a folder the person can then try
//! as key faces.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    clippy::many_single_char_names,
    clippy::too_many_arguments,
    clippy::similar_names,
    clippy::too_many_lines
)]

use std::f32::consts::TAU;
use std::fs::File;
use std::path::{Path, PathBuf};

use image::codecs::gif::{GifEncoder, Repeat};
use image::{Delay, Frame, RgbaImage};

type Rgb = [f32; 3];

fn hex(c: u32) -> Rgb {
    [
        ((c >> 16) & 0xff) as f32 / 255.0,
        ((c >> 8) & 0xff) as f32 / 255.0,
        (c & 0xff) as f32 / 255.0,
    ]
}

fn lerp(a: Rgb, b: Rgb, t: f32) -> Rgb {
    let t = t.clamp(0.0, 1.0);
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

fn scale(a: Rgb, k: f32) -> Rgb {
    [a[0] * k, a[1] * k, a[2] * k]
}

fn add(a: Rgb, b: Rgb) -> Rgb {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn smooth(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Piecewise colour ramp over 0..1.
fn ramp(stops: &[(f32, u32)], t: f32) -> Rgb {
    let t = t.clamp(0.0, 1.0);
    for pair in stops.windows(2) {
        if t <= pair[1].0 {
            let span = (pair[1].0 - pair[0].0).max(1e-6);
            return lerp(hex(pair[0].1), hex(pair[1].1), (t - pair[0].0) / span);
        }
    }
    hex(stops[stops.len() - 1].1)
}

fn hash(x: i32, y: i32, seed: u32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x9E37_79B1)
        ^ (y as u32).wrapping_mul(0x85EB_CA77)
        ^ seed.wrapping_mul(0xC2B2_AE3D);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297A_2D39);
    h ^= h >> 15;
    (h & 0xffff) as f32 / 65535.0
}

/// Smooth 1-D value noise in 0..1.
fn noise1(x: f32, seed: u32) -> f32 {
    let i = x.floor();
    let f = x - i;
    let u = f * f * (3.0 - 2.0 * f);
    let a = hash(i as i32, 0, seed);
    let b = hash(i as i32 + 1, 0, seed);
    a + (b - a) * u
}

/// Smooth 2-D value noise in 0..1.
fn noise2(x: f32, y: f32, seed: u32) -> f32 {
    let (ix, iy) = (x.floor(), y.floor());
    let (fx, fy) = (x - ix, y - iy);
    let (ux, uy) = (fx * fx * (3.0 - 2.0 * fx), fy * fy * (3.0 - 2.0 * fy));
    let (ix, iy) = (ix as i32, iy as i32);
    let a = hash(ix, iy, seed);
    let b = hash(ix + 1, iy, seed);
    let c = hash(ix, iy + 1, seed);
    let d = hash(ix + 1, iy + 1, seed);
    let top = a + (b - a) * ux;
    let bottom = c + (d - c) * ux;
    top + (bottom - top) * uy
}

fn fbm(x: f32, seed: u32) -> f32 {
    noise1(x, seed) * 0.55 + noise1(x * 2.1, seed + 1) * 0.28 + noise1(x * 4.3, seed + 2) * 0.17
}

/// Render `f` for every pixel (x, y in pixels), `ss` x `ss` samples each. A little dither
/// hides gradient banding.
fn render(w: u32, h: u32, ss: u32, f: impl Fn(f32, f32) -> Rgb) -> RgbaImage {
    let mut img = RgbaImage::new(w, h);
    let n = (ss * ss) as f32;
    for y in 0..h {
        for x in 0..w {
            let mut acc = [0.0f32; 3];
            for sy in 0..ss {
                for sx in 0..ss {
                    let c = f(
                        x as f32 + (sx as f32 + 0.5) / ss as f32,
                        y as f32 + (sy as f32 + 0.5) / ss as f32,
                    );
                    acc = add(acc, c);
                }
            }
            let dither = (hash(x as i32, y as i32, 7) - 0.5) / 255.0;
            let px: Vec<u8> = acc
                .iter()
                .map(|v| ((v / n + dither).clamp(0.0, 1.0) * 255.0).round() as u8)
                .collect();
            img.put_pixel(x, y, image::Rgba([px[0], px[1], px[2], 255]));
        }
    }
    img
}

// ---------------------------------------------------------------- stills

const HORIZON: f32 = 150.0;

/// The sky and ranges above the lake. `y` is above `HORIZON`.
fn sunset_scene(x: f32, y: f32) -> Rgb {
    let haze = hex(0xf6b27a);
    let sky = ramp(
        &[
            (0.0, 0x1d1a4a),
            (0.35, 0x6a2c70),
            (0.62, 0xc8506a),
            (0.82, 0xf08a5a),
            (1.0, 0xffd08a),
        ],
        y / HORIZON,
    );
    // Sun low on the horizon, with a wide warm bloom.
    let (sx, sy) = (168.0, 100.0);
    let dist = ((x - sx).powi(2) + (y - sy).powi(2)).sqrt();
    let mut col = add(sky, scale(hex(0xffc477), (-dist / 55.0).exp() * 0.55));
    col = lerp(col, hex(0xfff0c8), smooth(15.0, 12.0, dist));
    // Thin cloud streaks.
    let streak = noise2(x * 0.018, y * 0.22, 3) * smooth(30.0, 90.0, y) * smooth(130.0, 95.0, y);
    col = lerp(col, hex(0xffb894), streak * 0.35);
    // Five ranges, far to near; each one is mixed toward the haze by its distance.
    let ranges = [
        (112.0, 20.0, 0.020, 0x9a5a86u32),
        (122.0, 26.0, 0.016, 0x7a4478),
        (134.0, 30.0, 0.012, 0x573868),
        (144.0, 24.0, 0.017, 0x3a2a56),
        (152.0, 18.0, 0.022, 0x221a3c),
    ];
    for (i, (base, amp, freq, color)) in ranges.iter().enumerate() {
        let ridge = base
            - amp * fbm(x * freq + i as f32 * 17.0, 40 + i as u32)
            - 6.0 * (x * 0.01 + i as f32).sin();
        if y > ridge {
            let depth = i as f32 / (ranges.len() - 1) as f32;
            let mut m = hex(*color);
            // Light on the ridge line, haze lying in the valleys below it.
            let below = ((y - ridge) / 40.0).clamp(0.0, 1.0);
            let air = ramp(
                &[
                    (0.0, 0x6a2c70),
                    (0.5, 0xc8506a),
                    (0.8, 0xf08a5a),
                    (1.0, 0xffd08a),
                ],
                y / HORIZON,
            );
            m = lerp(m, air, (1.0 - depth) * 0.5);
            m = lerp(
                m,
                lerp(haze, hex(0x30204a), depth),
                (1.0 - below) * 0.22 * (1.0 - depth * 0.6),
            );
            m = add(
                m,
                scale(
                    hex(0xffb070),
                    smooth(2.5, 0.0, y - ridge) * 0.35 * (1.0 - depth * 0.5),
                ),
            );
            col = m;
        }
    }
    col
}

fn sunset() -> RgbaImage {
    render(256, 256, 2, |x, y| {
        if y < HORIZON {
            return sunset_scene(x, y);
        }
        // The lake mirrors the scene, rippled, darker and cooler.
        let dy = y - HORIZON;
        let ripple = ((dy * 0.9).sin() + (dy * 0.37 + x * 0.05).sin()) * (0.6 + dy * 0.05);
        let my = (HORIZON - 1.0 - dy * 0.95).max(0.0);
        let mirrored = sunset_scene(x + ripple, my);
        let mut col = lerp(mirrored, hex(0x2a2250), 0.38 + dy / 200.0);
        // Horizontal glints where the light breaks up.
        let glint = noise2(x * 0.07, dy * 0.9, 9);
        col = add(
            col,
            scale(
                hex(0xffb070),
                smooth(0.72, 0.95, glint) * 0.30 * (-dy / 60.0).exp(),
            ),
        );
        // Mist on the shoreline.
        lerp(col, hex(0xf6b27a), (-dy / 6.0).exp() * 0.5)
    })
}

fn synthwave() -> RgbaImage {
    let horizon = 140.0;
    render(256, 256, 2, |x, y| {
        let (cx, sy, sr) = (128.0, 100.0, 52.0);
        if y < horizon {
            let mut col = ramp(
                &[
                    (0.0, 0x0a0420),
                    (0.55, 0x2b0b57),
                    (0.85, 0x7a1a7a),
                    (1.0, 0xd9308a),
                ],
                y / horizon,
            );
            // Stars.
            let star = hash((x / 3.0) as i32, (y / 3.0) as i32, 5);
            col = add(
                col,
                scale(
                    [1.0, 0.9, 1.0],
                    smooth(0.992, 1.0, star) * smooth(90.0, 20.0, y) * 0.8,
                ),
            );
            // Distant mountains in violet outline.
            let ridge =
                horizon - 14.0 - 12.0 * fbm(x * 0.03 + 4.0, 21) - 5.0 * ((x - 128.0).abs() / 128.0);
            if y > ridge {
                col = lerp(hex(0x1a0638), hex(0x6a1c8c), smooth(2.0, 0.0, y - ridge));
            }
            // The sun: striped cut-outs grow toward the bottom.
            let d = ((x - cx).powi(2) + (y - sy).powi(2)).sqrt();
            col = add(
                col,
                scale(hex(0xff4aa0), (-(d - sr).max(0.0) / 24.0).exp() * 0.4),
            );
            if d < sr && y > ridge - 4.0 || d < sr && y < ridge {
                let t = (y - (sy - sr)) / (2.0 * sr);
                let stripe_phase = (y * 0.5).fract();
                let cut = t > 0.45 && stripe_phase < (t - 0.45) * 1.3;
                if !cut {
                    col = lerp(
                        ramp(&[(0.0, 0xffee66), (0.5, 0xff9a3c), (1.0, 0xff2e93)], t),
                        col,
                        smooth(sr - 1.0, sr + 0.5, d),
                    );
                }
            }
            return col;
        }
        // The grid: lines recede toward the vanishing point.
        let dy = y - horizon;
        let z = 28.0 / dy;
        let u = (x - 128.0) * z / 18.0;
        let v = z * 1.6;
        let fu = (u - u.round()).abs() * (dy / 14.0).min(6.0);
        let fv = (v - v.round()).abs() / z * 5.0;
        let line_u = smooth(1.3, 0.2, fu);
        let line_v = smooth(1.3, 0.2, fv);
        let glow_u = smooth(4.0, 0.0, fu) * 0.25;
        let glow_v = smooth(4.0, 0.0, fv) * 0.25;
        let ground = lerp(hex(0x2a0a52), hex(0x0a0420), (dy / 116.0).powf(0.7));
        let neon = lerp(hex(0xff2e93), hex(0x2ee6ff), (dy / 116.0).powf(0.9));
        let k = (line_u.max(line_v) + (glow_u + glow_v)) * (0.35 + 0.65 * (dy / 40.0).min(1.0));
        let mut col = add(ground, scale(neon, k));
        // Bloom from the horizon line.
        col = add(col, scale(hex(0xff2e93), (-dy / 5.0).exp() * 0.55));
        col
    })
}

fn aurora() -> RgbaImage {
    render(256, 256, 2, |x, y| {
        let (u, v) = (x / 256.0, y / 256.0);
        let mut col = ramp(&[(0.0, 0x02050f), (0.6, 0x071530), (1.0, 0x0d2a3a)], v);
        let star = hash((x / 2.0) as i32, (y / 2.0) as i32, 11);
        col = add(
            col,
            scale([0.9, 0.95, 1.0], smooth(0.993, 1.0, star) * 0.7 * (1.0 - v)),
        );
        // Three curtains, each a wavering vertical band with bright lower edge.
        let curtains = [
            (0.34, 0x2dffa0u32, 0x6a3cff, 1.0, 0.0),
            (0.46, 0x38f2d0, 0x8a4cff, 0.75, 2.3),
            (0.58, 0x6dff7a, 0xff4ad0, 0.55, 4.1),
        ];
        for (base, low, high, strength, phase) in curtains {
            let wave = (u * 5.0 + phase).sin() * 0.06
                + (u * 11.0 + phase * 1.7).sin() * 0.025
                + (noise1(u * 6.0 + phase, 31) - 0.5) * 0.12;
            let centre = base + wave;
            let d = v - centre;
            // Sharp lower edge, long soft fade upward.
            let body = if d > 0.0 {
                (-d / 0.035).exp()
            } else {
                (d / 0.22).exp()
            };
            // Vertical rays.
            let rays = 0.65 + 0.35 * noise1(u * 70.0 + phase * 9.0, 77);
            let k = body * rays * strength;
            let tint = lerp(hex(low), hex(high), smooth(0.0, -0.3, d));
            col = add(col, scale(tint, k * 0.95));
        }
        // A faint horizon of dark land.
        let land = 0.93 + 0.03 * noise1(u * 9.0, 91) + 0.015 * (u * 25.0).sin();
        if v > land {
            col = lerp(hex(0x02060b), col, 0.15);
        }
        col
    })
}

fn geometry() -> RgbaImage {
    let tile = 32.0;
    render(256, 256, 3, |x, y| {
        let (tx, ty) = ((x / tile).floor(), (y / tile).floor());
        let (u, v) = (x - tx * tile, y - ty * tile);
        let flip = hash(tx as i32, ty as i32, 3) < 0.5;
        let kind = hash(tx as i32, ty as i32, 8);
        let ink = if ((tx + ty) as i32) % 2 == 0 {
            hex(0x15120e)
        } else {
            hex(0x1c1812)
        };
        // Quarter-circle arcs in two orientations.
        let (c1, c2) = if flip {
            ((0.0, 0.0), (tile, tile))
        } else {
            ((tile, 0.0), (0.0, tile))
        };
        let d1 = ((u - c1.0).powi(2) + (v - c1.1).powi(2)).sqrt();
        let d2 = ((u - c2.0).powi(2) + (v - c2.1).powi(2)).sqrt();
        let half = tile / 2.0;
        let mut col = ink;
        // Wide ivory-amber bands, thin ink gaps: concentric rings in the corners.
        for (d, corner) in [(d1, 0), (d2, 1)] {
            let band = (d - half).abs();
            let amber = if corner == 0 {
                hex(0xe8a33a)
            } else {
                hex(0xc77a1c)
            };
            col = lerp(col, amber, smooth(5.2, 4.2, band));
            let inner = (d - half * 0.5).abs();
            col = lerp(col, hex(0xf4e3c0), smooth(1.9, 1.0, inner) * 0.9);
        }
        // A few filled dots for rhythm.
        if kind > 0.8 {
            let dot = ((u - half).powi(2) + (v - half).powi(2)).sqrt();
            col = lerp(col, hex(0xf4e3c0), smooth(3.6, 2.8, dot));
        }
        // Thin seams between tiles.
        let seam = u.min(tile - u).min(v).min(tile - v);
        lerp(col, hex(0x0b0906), smooth(0.9, 0.0, seam) * 0.6)
    })
}

// ---------------------------------------------------------------- GIFs

fn hsv(h: f32, s: f32, v: f32) -> Rgb {
    let h = h.rem_euclid(1.0) * 6.0;
    let f = h - h.floor();
    let (p, q, t) = (v * (1.0 - s), v * (1.0 - s * f), v * (1.0 - s * (1.0 - f)));
    match h as u32 {
        0 => [v, t, p],
        1 => [q, v, p],
        2 => [p, v, t],
        3 => [p, q, v],
        4 => [t, p, v],
        _ => [v, p, q],
    }
}

fn wheel_frame(i: u32, n: u32) -> RgbaImage {
    let phase = i as f32 / n as f32;
    render(95, 95, 2, |x, y| {
        let (dx, dy) = (x - 47.5, y - 47.5);
        let r = (dx * dx + dy * dy).sqrt();
        let ang = dy.atan2(dx) / TAU;
        let bg = hex(0x0e0d0b);
        let hue = ang - phase;
        // Eight bright spokes sweep with the colours, so the spin reads clearly.
        let mut col = hsv(hue, smooth(8.0, 40.0, r) * 0.55 + 0.45, 1.0);
        col = lerp(col, [1.0, 1.0, 1.0], (1.0 - smooth(0.0, 12.0, r)) * 0.0);
        let spoke = ((ang * 8.0 - phase * 8.0 + 8.0).fract() - 0.5).abs();
        col = scale(col, 0.82 + 0.18 * smooth(0.3, 0.0, spoke));
        let outside = smooth(43.0, 44.5, r);
        let hole = smooth(11.0, 9.5, r);
        let rim = smooth(2.0, 0.0, (r - 43.5).abs());
        let mut out = lerp(col, bg, outside);
        out = lerp(out, bg, hole);
        out = add(out, scale([1.0, 1.0, 1.0], rim * 0.15));
        // A white marker rides the rim so rotation is unmistakable.
        let ma = phase * TAU;
        let mk = ((x - (47.5 + 36.0 * ma.cos())).powi(2) + (y - (47.5 + 36.0 * ma.sin())).powi(2))
            .sqrt();
        lerp(out, [1.0, 1.0, 1.0], smooth(3.2, 2.2, mk))
    })
}

fn pulse_frame(i: u32, n: u32) -> RgbaImage {
    let p = i as f32 / n as f32;
    render(95, 95, 2, |x, y| {
        let r = ((x - 47.5).powi(2) + (y - 47.5).powi(2)).sqrt();
        let mut col = lerp(hex(0x140909), hex(0x0b0606), r / 67.0);
        let dot_r = 17.0 + 5.0 * (p * TAU).sin();
        let glow = (-(r - dot_r).max(0.0) / 9.0).exp() * 0.45;
        col = add(col, scale(hex(0xe5391f), glow));
        let ring_r = 20.0 + 26.0 * p;
        let ring_a = (1.0 - p).powf(1.3);
        col = lerp(
            col,
            hex(0xff6a4d),
            smooth(2.2, 1.0, (r - ring_r).abs()) * ring_a * 0.9,
        );
        let body = lerp(hex(0xff5a3c), hex(0xb81f0c), (r / dot_r).clamp(0.0, 1.0));
        col = lerp(col, body, smooth(dot_r + 0.8, dot_r - 0.8, r));
        // Specular spot.
        let hl = ((x - 41.0).powi(2) + (y - 41.0).powi(2)).sqrt();
        add(
            col,
            scale(
                [1.0, 0.8, 0.7],
                smooth(dot_r * 0.35, 0.0, hl) * 0.35 * smooth(dot_r + 1.0, dot_r - 1.0, r),
            ),
        )
    })
}

fn write_gif(path: &Path, frames: Vec<RgbaImage>, delay_ms: u32) -> std::io::Result<()> {
    let mut enc = GifEncoder::new_with_speed(File::create(path)?, 10);
    enc.set_repeat(Repeat::Infinite)
        .map_err(std::io::Error::other)?;
    for img in frames {
        let frame = Frame::from_parts(img, 0, 0, Delay::from_numer_denom_ms(delay_ms, 1));
        enc.encode_frame(frame).map_err(std::io::Error::other)?;
    }
    Ok(())
}

// ---------------------------------------------------------------- boot logo

/// Signed distance to a rounded box centred on (cx, cy) with half size `hs`.
fn sd_round_box(x: f32, y: f32, cx: f32, cy: f32, hs: f32, r: f32) -> f32 {
    let (qx, qy) = ((x - cx).abs() - (hs - r), (y - cy).abs() - (hs - r));
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r
}

fn bootlogo() -> RgbaImage {
    let (w, h) = (854u32, 480u32);
    let (key, gap) = (96.0f32, 22.0f32);
    let total_w = 5.0 * key + 4.0 * gap;
    let total_h = 3.0 * key + 2.0 * gap;
    let (ox, oy) = ((w as f32 - total_w) / 2.0, (h as f32 - total_h) / 2.0);
    let amber_cell = (2usize, 1usize);
    render(w, h, 1, |x, y| {
        let (nx, ny) = (x / w as f32 - 0.5, y / h as f32 - 0.5);
        let mut col = lerp(
            hex(0x0f1a36),
            hex(0x050810),
            (nx * nx * 1.6 + ny * ny * 2.4).sqrt() * 1.4,
        );
        let mut best = (f32::MAX, 0usize, 0usize, 0.0f32);
        for cy in 0..3usize {
            for cx in 0..5usize {
                let (kx, ky) = (
                    ox + cx as f32 * (key + gap) + key / 2.0,
                    oy + cy as f32 * (key + gap) + key / 2.0,
                );
                let d = sd_round_box(x, y, kx, ky, key / 2.0, 16.0);
                let glow =
                    (-d.max(0.0) / 16.0).exp() * if (cx, cy) == amber_cell { 0.55 } else { 0.28 };
                let tint = if (cx, cy) == amber_cell {
                    hex(0xffa81c)
                } else {
                    hex(0x3a68ff)
                };
                col = add(col, scale(tint, glow));
                if d < best.0 {
                    best = (d, cx, cy, ky);
                }
            }
        }
        let (d, cx, cy, ky) = best;
        let amber = (cx, cy) == amber_cell;
        let (glow_col, top, bottom, edge) = if amber {
            (hex(0xffa81c), hex(0xffc24a), hex(0xd2761a), hex(0xffe3a0))
        } else {
            (hex(0x3a68ff), hex(0x2a3f78), hex(0x15234c), hex(0x7a9cff))
        };
        // Body.
        let cover = smooth(0.8, -0.8, d);
        let t = ((y - (ky - key / 2.0)) / key).clamp(0.0, 1.0);
        let mut body = lerp(top, bottom, t);
        // Inner light that fades toward the edges, and a bright rim.
        body = add(body, scale(glow_col, smooth(-26.0, 0.0, d) * 0.10));
        body = lerp(body, edge, smooth(2.2, 0.0, d.abs()) * 0.8);
        // Gloss on the upper third.
        body = add(
            body,
            scale([1.0, 1.0, 1.0], smooth(0.5, 0.0, t) * 0.07 * cover),
        );
        lerp(col, body, cover)
    })
}

// ---------------------------------------------------------------- API

/// Write every example into `dir` (created if missing) and return the paths.
pub fn write_examples(dir: &Path) -> std::io::Result<Vec<PathBuf>> {
    std::fs::create_dir_all(dir)?;
    let mut out = Vec::new();
    let mut png = |name: &str, img: &RgbaImage| -> std::io::Result<()> {
        let path = dir.join(name);
        img.save(&path).map_err(std::io::Error::other)?;
        out.push(path);
        Ok(())
    };
    png("sunset-lake.png", &sunset())?;
    png("synthwave-grid.png", &synthwave())?;
    png("aurora.png", &aurora())?;
    png("amber-geometry.png", &geometry())?;
    png("bootlogo-demo.png", &bootlogo())?;
    let gif = |name: &str, frames: Vec<RgbaImage>, ms: u32| -> std::io::Result<PathBuf> {
        let path = dir.join(name);
        write_gif(&path, frames, ms)?;
        Ok(path)
    };
    out.push(gif(
        "color-wheel-10f.gif",
        (0..10).map(|i| wheel_frame(i, 10)).collect(),
        80,
    )?);
    out.push(gif(
        "pulse-dot-30f.gif",
        (0..30).map(|i| pulse_frame(i, 30)).collect(),
        40,
    )?);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use streamdock_core::PanelSize;
    use streamdock_media::{bake, load, Fit};

    fn out_dir() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/examples")
    }

    #[test]
    fn examples_load_and_bake_under_the_limit() -> Result<(), Box<dyn std::error::Error>> {
        let started = std::time::Instant::now();
        let files = write_examples(&out_dir())?;
        eprintln!("generated {} files in {:?}", files.len(), started.elapsed());
        assert_eq!(files.len(), 7);
        let key = PanelSize {
            width: 95,
            height: 95,
        };
        for path in &files {
            let media = load(path, key, Fit::Cover)?;
            let baked = bake(&media, key)?;
            for jpeg in &baked.jpegs {
                assert!(
                    jpeg.len() < 10_240,
                    "{} has a frame of {} bytes",
                    path.display(),
                    jpeg.len()
                );
            }
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            match name {
                "color-wheel-10f.gif" => assert_eq!(media.frames.len(), 10),
                "pulse-dot-30f.gif" => assert_eq!(media.frames.len(), 30),
                _ => assert!(!media.is_animated(), "{name}"),
            }
            if name.ends_with(".gif") {
                assert!(media.is_animated());
            }
        }
        Ok(())
    }

    #[test]
    fn bootlogo_has_the_size_of_the_boot_screen() -> Result<(), Box<dyn std::error::Error>> {
        let img = image::open(
            write_examples(&out_dir())?
                .iter()
                .find(|p| p.ends_with("bootlogo-demo.png"))
                .ok_or("missing")?,
        )?;
        assert_eq!((img.width(), img.height()), (854, 480));
        Ok(())
    }
}
