//! Key faces in three visual languages: Plain (our flat tiles), Arcane (a painted fantasy ability
//! icon: bevelled gold frame, glow, gloss) and Tactical (a shooter HUD plate: stencil on gunmetal).
//!
//! Everything is drawn by code from the embedded silhouettes (Lucide, game-icons.net CC BY 3.0).
//! Nothing here copies or traces any game's artwork: only the *visual language* is imitated.
//! The result is deterministic: the grain is seeded by the icon name.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    clippy::many_single_char_names,
    clippy::too_many_arguments,
    clippy::similar_names
)]

use std::cell::RefCell;
use std::collections::HashMap;
#[cfg(test)]
use std::path::Path;

use streamdock_model::IconStyle;
use tiny_skia::{
    BlendMode, FillRule, GradientStop, LinearGradient, Mask, Paint, Path as SkPath, PathBuilder,
    Pixmap, PixmapPaint, Point, RadialGradient, Rect, Shader, SpreadMode, Stroke, Transform,
};

use crate::gfx::{rgb, rgba, Canvas, FontId, Fonts};

// ---------------------------------------------------------------- small helpers

fn chan(c: u32, shift: u32) -> f32 {
    ((c >> shift) & 0xff) as f32
}

fn mix(a: u32, b: u32, t: f32) -> u32 {
    let m = |sh: u32| {
        (chan(a, sh) + (chan(b, sh) - chan(a, sh)) * t)
            .round()
            .clamp(0.0, 255.0) as u32
    };
    m(16) << 16 | m(8) << 8 | m(0)
}

fn luma(c: u32) -> f32 {
    (0.2126 * chan(c, 16) + 0.7152 * chan(c, 8) + 0.0722 * chan(c, 0)) / 255.0
}

/// Keep a tone usable as a painted background: very light tones are darkened.
fn paintable(tone: u32) -> u32 {
    let l = luma(tone);
    if l > 0.5 {
        mix(tone, 0x000000, 1.0 - 0.5 / l)
    } else {
        tone
    }
}

fn seed_of(name: &str, label: &str) -> u32 {
    let mut h: u32 = 0x811c_9dc5;
    for b in name.bytes().chain(label.bytes()) {
        h ^= u32::from(b);
        h = h.wrapping_mul(0x0100_0193);
    }
    h
}

fn hash2(x: u32, y: u32, seed: u32) -> f32 {
    let mut h =
        x.wrapping_mul(0x9E37_79B1) ^ y.wrapping_mul(0x85EB_CA77) ^ seed.wrapping_mul(0xC2B2_AE3D);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297A_2D39);
    h ^= h >> 15;
    (h & 0xffff) as f32 / 32767.5 - 1.0
}

struct Rng(u32);

impl Rng {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 & 0xffff) as f32 / 65535.0
    }
}

fn solid(color: tiny_skia::Color) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color(color);
    p.anti_alias = true;
    p
}

fn shaded(shader: Shader<'static>) -> Paint<'static> {
    Paint {
        shader,
        anti_alias: true,
        ..Paint::default()
    }
}

fn stops(list: &[(f32, u32, f32)]) -> Vec<GradientStop> {
    list.iter()
        .map(|&(p, c, a)| GradientStop::new(p, rgba(c, a)))
        .collect()
}

fn lin(x0: f32, y0: f32, x1: f32, y1: f32, list: &[(f32, u32, f32)]) -> Shader<'static> {
    LinearGradient::new(
        Point::from_xy(x0, y0),
        Point::from_xy(x1, y1),
        stops(list),
        SpreadMode::Pad,
        Transform::identity(),
    )
    .unwrap_or(Shader::SolidColor(rgba(list[0].1, list[0].2)))
}

fn rad(cx: f32, cy: f32, r: f32, list: &[(f32, u32, f32)]) -> Shader<'static> {
    RadialGradient::new(
        Point::from_xy(cx, cy),
        0.0,
        Point::from_xy(cx, cy),
        r.max(0.5),
        stops(list),
        SpreadMode::Pad,
        Transform::identity(),
    )
    .unwrap_or(Shader::SolidColor(rgba(list[0].1, list[0].2)))
}

fn rrect(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<SkPath> {
    let r = r.min(w / 2.0).min(h / 2.0).max(0.0);
    let k = 0.552_284_8 * r;
    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.cubic_to(x + w - r + k, y, x + w, y + r - k, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.cubic_to(x + w, y + h - r + k, x + w - r + k, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.cubic_to(x + r - k, y + h, x, y + h - r + k, x, y + h - r);
    pb.line_to(x, y + r);
    pb.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
    pb.close();
    pb.finish()
}

fn fill_rr(pm: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, r: f32, paint: &Paint<'_>) {
    if let Some(p) = rrect(x, y, w, h, r) {
        pm.fill_path(&p, paint, FillRule::Winding, Transform::identity(), None);
    }
}

/// A stroke centred on the rounded rectangle's outline.
fn stroke_rr(
    pm: &mut Pixmap,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    r: f32,
    width: f32,
    paint: &Paint<'_>,
) {
    if let Some(p) = rrect(x, y, w, h, r) {
        let stroke = Stroke {
            width,
            ..Stroke::default()
        };
        pm.stroke_path(&p, paint, &stroke, Transform::identity(), None);
    }
}

fn fill_rect(pm: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, paint: &Paint<'_>) {
    // Drawn as a path, not with `Pixmap::fill_rect`: that fast path has a debug assertion that
    // trips on a fractional rectangle crossing a pixel boundary without covering a whole pixel
    // (release builds just skip it). The picture is the same.
    if let Some(r) = Rect::from_xywh(x, y, w, h) {
        let path = PathBuilder::from_rect(r);
        pm.fill_path(&path, paint, FillRule::Winding, Transform::identity(), None);
    }
}

fn fill_circle(pm: &mut Pixmap, cx: f32, cy: f32, r: f32, paint: &Paint<'_>) {
    let mut pb = PathBuilder::new();
    pb.push_circle(cx, cy, r);
    if let Some(p) = pb.finish() {
        pm.fill_path(&p, paint, FillRule::Winding, Transform::identity(), None);
    }
}

fn clip_rounded(pm: &mut Pixmap, r: f32) {
    let (w, h) = (pm.width(), pm.height());
    if let (Some(mut mask), Some(path)) = (Mask::new(w, h), rrect(0.0, 0.0, w as f32, h as f32, r))
    {
        mask.fill_path(&path, FillRule::Winding, true, Transform::identity());
        pm.apply_mask(&mask);
    }
}

fn blit(dst: &mut Pixmap, src: &Pixmap, x: i32, y: i32, opacity: f32) {
    let paint = PixmapPaint {
        opacity,
        ..PixmapPaint::default()
    };
    dst.draw_pixmap(x, y, src.as_ref(), &paint, Transform::identity(), None);
}

/// Same shape as `src`, one flat colour, alpha scaled.
fn tinted(src: &Pixmap, color: u32, alpha: f32) -> Pixmap {
    let mut out = Pixmap::new(src.width(), src.height())
        .unwrap_or_else(|| Pixmap::new(1, 1).unwrap_or_else(|| unreachable!()));
    let (r, g, b) = (chan(color, 16), chan(color, 8), chan(color, 0));
    let (src_px, _) = src.data().as_chunks::<4>();
    for (o, i) in out.data_mut().as_chunks_mut::<4>().0.iter_mut().zip(src_px) {
        let a = f32::from(i[3]) / 255.0 * alpha;
        o[0] = (r * a) as u8;
        o[1] = (g * a) as u8;
        o[2] = (b * a) as u8;
        o[3] = (a * 255.0) as u8;
    }
    out
}

/// Paint a gradient over the opaque parts only (the glyph keeps its silhouette).
fn gradient_over(pm: &mut Pixmap, shader: Shader<'static>) {
    let mut paint = shaded(shader);
    paint.blend_mode = BlendMode::SourceAtop;
    let (w, h) = (pm.width() as f32, pm.height() as f32);
    fill_rect(pm, 0.0, 0.0, w, h, &paint);
}

fn box_pass(src: &[u8], dst: &mut [u8], w: usize, h: usize, r: usize, horizontal: bool) {
    let (lines, n, stride, line_stride) = if horizontal {
        (h, w, 4, w * 4)
    } else {
        (w, h, w * 4, 4)
    };
    let div = (2 * r + 1) as u32;
    for line in 0..lines {
        let base = line * line_stride;
        for ch in 0..4 {
            let at = |i: usize| base + i * stride + ch;
            let mut sum: u32 = (0..=r.min(n - 1)).map(|i| u32::from(src[at(i)])).sum();
            for i in 0..n {
                dst[at(i)] = (sum / div) as u8;
                if i + r + 1 < n {
                    sum += u32::from(src[at(i + r + 1)]);
                }
                if i >= r {
                    sum -= u32::from(src[at(i - r)]);
                }
            }
        }
    }
}

/// Two box passes in each direction: a close-enough gaussian.
fn blur(pm: &mut Pixmap, r: usize) {
    if r == 0 {
        return;
    }
    let (w, h) = (pm.width() as usize, pm.height() as usize);
    let mut tmp = vec![0u8; pm.data().len()];
    for _ in 0..2 {
        box_pass(pm.data(), &mut tmp, w, h, r, true);
        box_pass(&tmp, pm.data_mut(), w, h, r, false);
    }
}

/// Add deterministic grain to every opaque pixel.
fn grain(pm: &mut Pixmap, amp: f32, seed: u32) {
    let w = pm.width();
    for (i, px) in pm.data_mut().as_chunks_mut::<4>().0.iter_mut().enumerate() {
        if px[3] != 255 {
            continue;
        }
        let (x, y) = (i as u32 % w, i as u32 / w);
        let n = hash2(x, y, seed) * amp * 255.0;
        let n2 = hash2(y, x, seed ^ 0x55) * amp * 80.0;
        px[0] = (f32::from(px[0]) + n + n2).clamp(0.0, 255.0) as u8;
        px[1] = (f32::from(px[1]) + n).clamp(0.0, 255.0) as u8;
        px[2] = (f32::from(px[2]) + n - n2).clamp(0.0, 255.0) as u8;
    }
}

// ---------------------------------------------------------------- glyphs

/// Icon name, style tag, tone, label, pixel size.
type FaceKey = (String, u8, u32, String, u32);

thread_local! {
    static GLYPHS: RefCell<HashMap<(String, u32, u32), Pixmap>> = RefCell::new(HashMap::new());
    static FACES: RefCell<HashMap<FaceKey, Pixmap>> = RefCell::new(HashMap::new());
    static BAKE_FONTS: RefCell<Option<Fonts>> = const { RefCell::new(None) };
}

/// A white silhouette of the icon, `px` square. Unknown names fall back to a sparkle.
fn glyph(name: &str, px: u32, stroke: f32) -> Option<Pixmap> {
    let key = (name.to_owned(), px, (stroke * 100.0) as u32);
    if let Some(hit) = GLYPHS.with(|g| g.borrow().get(&key).cloned()) {
        return Some(hit);
    }
    let source = crate::icons::svg(name).or_else(|| crate::icons::svg("sparkles"))?;
    let svg = source
        .replace("currentColor", "#ffffff")
        .replace("stroke-width=\"2\"", &format!("stroke-width=\"{stroke}\""));
    let tree = resvg::usvg::Tree::from_str(&svg, &resvg::usvg::Options::default()).ok()?;
    let mut pm = Pixmap::new(px.max(1), px.max(1))?;
    let scale = px as f32 / tree.size().width().max(1.0);
    resvg::render(&tree, Transform::from_scale(scale, scale), &mut pm.as_mut());
    GLYPHS.with(|g| {
        let mut g = g.borrow_mut();
        if g.len() > 400 {
            g.clear();
        }
        g.insert(key, pm.clone());
    });
    Some(pm)
}

/// Lucide icons carry 2/24 padding, game icons fill their box: even out the visual size.
fn glyph_px(name: &str, extent: f32) -> u32 {
    let k = if name.starts_with("game/") { 1.0 } else { 1.14 };
    (extent * k).round().max(8.0) as u32
}

/// Glyph on a transparent square padded by `pad` on every side.
fn padded(g: &Pixmap, pad: u32) -> Pixmap {
    let mut out =
        Pixmap::new(g.width() + 2 * pad, g.height() + 2 * pad).unwrap_or_else(|| g.clone());
    blit(&mut out, g, pad as i32, pad as i32, 1.0);
    out
}

// ---------------------------------------------------------------- public API

/// Draw a key face of the given style at logical (x, y), `size` logical units square.
///
/// `name` is a Lucide name or `game/<name>`; `tone` is 0xRRGGBB. The result is cached per
/// (icon, style, tone, label, pixel size), so calling this every frame is cheap.
pub fn draw_icon_face(
    c: &mut Canvas<'_>,
    name: &str,
    style: IconStyle,
    tone: u32,
    label: &str,
    x: f32,
    y: f32,
    size: f32,
) {
    let s = c.s;
    let px = (size * s).round().max(4.0) as u32;
    let tag = match style {
        IconStyle::Plain => 0u8,
        IconStyle::Arcane => 1,
        IconStyle::Tactical => 2,
    };
    let key = (name.to_owned(), tag, tone, label.to_owned(), px);
    let hit = FACES.with(|f| f.borrow().get(&key).cloned());
    let card = if let Some(card) = hit {
        card
    } else {
        let Some(pm) = Pixmap::new(px, px) else {
            return;
        };
        let mut card = Canvas {
            pm,
            s,
            fonts: &mut *c.fonts,
        };
        let logical = px as f32 / s;
        match style {
            IconStyle::Plain => plain(&mut card, name, tone, label, logical),
            IconStyle::Arcane => arcane(&mut card, name, tone, label, logical),
            IconStyle::Tactical => tactical(&mut card, name, tone, label, logical),
        }
        let pm = card.pm;
        FACES.with(|f| {
            let mut f = f.borrow_mut();
            if f.len() > 300 {
                f.clear();
            }
            f.insert(key, pm.clone());
        });
        pm
    };
    blit(
        &mut c.pm,
        &card,
        (x * s).round() as i32,
        (y * s).round() as i32,
        1.0,
    );
}

/// Render a face at scale 1 into an opaque `px` x `px` pixmap (95 for the deck).
#[must_use]
pub fn bake_icon(name: &str, style: IconStyle, tone: u32, label: &str, px: u32) -> Option<Pixmap> {
    BAKE_FONTS.with(|f| {
        let mut f = f.borrow_mut();
        if f.is_none() {
            *f = Fonts::load().ok();
        }
        let fonts = f.as_mut()?;
        let mut canvas = Canvas::new(px, px, 1.0, fonts)?;
        canvas.clear(rgb(0x000000));
        draw_icon_face(&mut canvas, name, style, tone, label, 0.0, 0.0, px as f32);
        Some(canvas.pm)
    })
}

/// Write a pixmap as PNG.
#[cfg(test)]
pub fn save_png(pm: &Pixmap, path: &Path) -> std::io::Result<()> {
    let mut rgba = Vec::with_capacity(pm.data().len());
    for p in pm.pixels() {
        let d = p.demultiply();
        rgba.extend_from_slice(&[d.red(), d.green(), d.blue(), d.alpha()]);
    }
    image::save_buffer(
        path,
        &rgba,
        pm.width(),
        pm.height(),
        image::ColorType::Rgba8,
    )
    .map_err(std::io::Error::other)
}

// ---------------------------------------------------------------- Plain

fn plain(c: &mut Canvas<'_>, name: &str, tone: u32, label: &str, size: f32) {
    let s = c.s;
    c.fill(0.0, 0.0, size, size, size * 0.07, rgb(tone));
    let ink = if luma(tone) > 0.62 {
        0x1b1a17
    } else {
        0xffffff
    };
    let (cy, extent) = if label.is_empty() {
        (0.5, 0.52)
    } else {
        (0.42, 0.46)
    };
    if let Some(g) = glyph(name, glyph_px(name, size * extent * s), 2.2) {
        let tint = tinted(&g, ink, 1.0);
        blit(
            &mut c.pm,
            &tint,
            (size * 0.5 * s - tint.width() as f32 / 2.0).round() as i32,
            (size * cy * s - tint.height() as f32 / 2.0).round() as i32,
            1.0,
        );
    }
    if !label.is_empty() {
        let fs = (size * 0.135).max(10.0);
        let text = c.fit(FontId::UiMedium, label, fs, size * 0.92);
        c.text_center(
            FontId::UiMedium,
            &text,
            size / 2.0,
            size - size * 0.105,
            fs,
            rgb(ink),
        );
    }
}

// ---------------------------------------------------------------- Arcane

fn arcane(c: &mut Canvas<'_>, name: &str, tone: u32, label: &str, size: f32) {
    let s = c.s;
    let d = size * s;
    let r = 0.07 * d;
    let a = 0.012 * d;
    let ring = 0.075 * d;
    let lw = (0.013 * d).max(1.0);
    let b = a + ring;
    let line = (0.012 * d).max(1.0);
    {
        let pm = &mut c.pm;
        fill_rr(pm, 0.0, 0.0, d, d, r, &solid(rgb(0x120a05)));
        let gold = lin(
            0.0,
            0.0,
            d,
            d,
            &[
                (0.0, 0xfbe9a0, 1.0),
                (0.30, 0xe0b04a, 1.0),
                (0.62, 0xa8741f, 1.0),
                (1.0, 0x5c3a0e, 1.0),
            ],
        );
        fill_rr(pm, a, a, d - 2.0 * a, d - 2.0 * a, r - a, &shaded(gold));
        // Groove half way across the ring.
        stroke_rr(
            pm,
            a + ring * 0.5,
            a + ring * 0.5,
            d - 2.0 * a - ring,
            d - 2.0 * a - ring,
            r - a - ring * 0.5,
            lw * 0.9,
            &solid(rgba(0x4a2a08, 0.45)),
        );
        // Light on the outer top-left edge, shade on the bottom-right.
        let edge = lin(
            0.0,
            0.0,
            d,
            d,
            &[
                (0.0, 0xfff8d0, 0.95),
                (0.45, 0xfff8d0, 0.0),
                (0.55, 0x2a1604, 0.0),
                (1.0, 0x2a1604, 0.75),
            ],
        );
        stroke_rr(
            pm,
            a + lw / 2.0,
            a + lw / 2.0,
            d - 2.0 * a - lw,
            d - 2.0 * a - lw,
            r - a,
            lw,
            &shaded(edge),
        );
        // The inner lip is the other way round.
        let lip = lin(
            0.0,
            0.0,
            d,
            d,
            &[
                (0.0, 0x2a1604, 0.85),
                (0.5, 0x2a1604, 0.0),
                (0.6, 0xfff0b0, 0.0),
                (1.0, 0xfff0b0, 0.7),
            ],
        );
        stroke_rr(
            pm,
            b - lw / 2.0,
            b - lw / 2.0,
            d - 2.0 * b + lw,
            d - 2.0 * b + lw,
            (r - b).max(1.0),
            lw,
            &shaded(lip),
        );
        fill_rr(
            pm,
            b,
            b,
            d - 2.0 * b,
            d - 2.0 * b,
            (r - b).max(1.0),
            &solid(rgb(0x1a0e06)),
        );
        // Rivets in the corners.
        let st = a + ring * 0.5;
        for (cx, cy) in [(st, st), (d - st, st), (st, d - st), (d - st, d - st)] {
            let rr = ring * 0.30;
            fill_circle(
                pm,
                cx,
                cy,
                rr,
                &shaded(rad(
                    cx - rr * 0.3,
                    cy - rr * 0.3,
                    rr * 1.4,
                    &[
                        (0.0, 0xfff2b8, 1.0),
                        (0.5, 0xc99432, 1.0),
                        (1.0, 0x5c3a0e, 1.0),
                    ],
                )),
            );
        }
    }
    let c0 = b + line;
    let iw = (d - 2.0 * c0).round().max(4.0) as u32;
    let inner = arcane_interior(name, tone, label, iw);
    blit(&mut c.pm, &inner, c0.round() as i32, c0.round() as i32, 1.0);
    if !label.is_empty() {
        let fs = (size * 0.15).max(10.0);
        let text = c.fit(FontId::UiBold, label, fs, size * 0.84);
        let cx = size / 2.0;
        let base = size - (c0 / s) - size * 0.045;
        let o = (1.2 / s).max(size * 0.012);
        for (dx, dy) in [
            (-o, 0.0),
            (o, 0.0),
            (0.0, -o),
            (0.0, o),
            (-o, -o),
            (o, -o),
            (-o, o),
            (o, o),
        ] {
            c.text_center(FontId::UiBold, &text, cx + dx, base + dy, fs, rgb(0x0a0603));
        }
        c.text_center(FontId::UiBold, &text, cx, base, fs, rgb(0xfff1c0));
    }
}

fn arcane_interior(name: &str, tone: u32, label: &str, iw: u32) -> Pixmap {
    let w = iw as f32;
    let mut pm =
        Pixmap::new(iw, iw).unwrap_or_else(|| Pixmap::new(1, 1).unwrap_or_else(|| unreachable!()));
    let seed = seed_of(name, "");
    let base = paintable(tone);
    let light = mix(base, 0xffffff, 0.30);
    let deep = mix(base, 0x000000, 0.86);
    fill_rect(
        &mut pm,
        0.0,
        0.0,
        w,
        w,
        &shaded(rad(
            w * 0.5,
            w * 0.44,
            w * 0.80,
            &[(0.0, light, 1.0), (0.42, base, 1.0), (1.0, deep, 1.0)],
        )),
    );
    // Loose "brush" blotches, light and dark.
    let mut rng = Rng(seed | 1);
    for i in 0..8 {
        let (cx, cy) = (rng.next() * w, rng.next() * w);
        let rr = w * (0.16 + rng.next() * 0.22);
        let (col, al) = if i % 2 == 0 {
            (mix(base, 0xffffff, 0.45), 0.20)
        } else {
            (mix(base, 0x000000, 0.7), 0.30)
        };
        fill_circle(
            &mut pm,
            cx,
            cy,
            rr,
            &shaded(rad(cx, cy, rr, &[(0.0, col, al), (1.0, col, 0.0)])),
        );
    }
    // Vignette.
    fill_rect(
        &mut pm,
        0.0,
        0.0,
        w,
        w,
        &shaded(rad(
            w * 0.5,
            w * 0.5,
            w * 0.74,
            &[
                (0.0, 0x000000, 0.0),
                (0.55, 0x000000, 0.0),
                (1.0, 0x000000, 0.65),
            ],
        )),
    );
    let has_label = !label.is_empty();
    if has_label {
        fill_rect(
            &mut pm,
            0.0,
            w * 0.55,
            w,
            w * 0.45,
            &shaded(lin(
                0.0,
                w * 0.55,
                0.0,
                w,
                &[(0.0, 0x000000, 0.0), (1.0, 0x000000, 0.6)],
            )),
        );
    }
    // The glyph: outline, shadow, coloured glow, then the bright body.
    let (cy, extent) = if has_label { (0.43, 0.66) } else { (0.5, 0.72) };
    if let Some(g) = glyph(name, glyph_px(name, w * extent), 2.0) {
        let pad = (w * 0.14) as u32;
        let big = padded(&g, pad);
        let (px, py) = (
            (w * 0.5 - big.width() as f32 / 2.0).round() as i32,
            (w * cy - big.height() as f32 / 2.0).round() as i32,
        );
        let glow_col = mix(base, 0xffffff, 0.35);
        let mut glow = tinted(&big, glow_col, 1.0);
        blur(&mut glow, (w * 0.05).max(1.0) as usize);
        blit(&mut pm, &glow, px, py, 1.0);
        blit(&mut pm, &glow, px, py, 0.8);
        let mut shadow = tinted(&big, 0x000000, 0.9);
        blur(&mut shadow, (w * 0.018).max(1.0) as usize);
        let off = (w * 0.025).max(1.0).round() as i32;
        blit(&mut pm, &shadow, px + off, py + off, 1.0);
        let dark = tinted(&big, 0x120a05, 1.0);
        let o = (w * 0.016).max(1.0).round() as i32;
        for (dx, dy) in [
            (-o, 0),
            (o, 0),
            (0, -o),
            (0, o),
            (-o, -o),
            (o, -o),
            (-o, o),
            (o, o),
        ] {
            blit(&mut pm, &dark, px + dx, py + dy, 1.0);
        }
        let mut body = tinted(&big, 0xffffff, 1.0);
        let bh = body.height() as f32;
        gradient_over(
            &mut body,
            lin(
                0.0,
                bh * 0.12,
                0.0,
                bh * 0.9,
                &[
                    (0.0, 0xfffbea, 1.0),
                    (0.55, 0xffe9a8, 1.0),
                    (1.0, 0xe9b556, 1.0),
                ],
            ),
        );
        blit(&mut pm, &body, px, py, 1.0);
    }
    // Gloss: a pale ellipse in the upper left.
    if let Some(oval) =
        Rect::from_xywh(w * 0.05, w * 0.03, w * 0.62, w * 0.36).and_then(PathBuilder::from_oval)
    {
        let gloss = lin(
            0.0,
            w * 0.03,
            w * 0.3,
            w * 0.39,
            &[(0.0, 0xffffff, 0.34), (1.0, 0xffffff, 0.02)],
        );
        pm.fill_path(
            &oval,
            &shaded(gloss),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
    grain(&mut pm, 0.035, seed);
    clip_rounded(&mut pm, w * 0.05);
    pm
}

// ---------------------------------------------------------------- Tactical

fn tactical(c: &mut Canvas<'_>, name: &str, tone: u32, label: &str, size: f32) {
    let s = c.s;
    let d = size * s;
    let seed = seed_of(name, "t");
    let khaki = 0xc9bf86;
    let has_label = !label.is_empty();
    let bar_h = if has_label { 0.2 * d } else { 0.045 * d };
    let inset = 0.07 * d;
    let bar_y = d - inset - bar_h;
    let area_top = inset + 0.01 * d;
    let area_bot = bar_y - 0.045 * d;
    {
        let pm = &mut c.pm;
        fill_rect(
            pm,
            0.0,
            0.0,
            d,
            d,
            &shaded(lin(
                0.0,
                0.0,
                0.0,
                d,
                &[(0.0, 0x474c4e, 1.0), (1.0, 0x1a1d1f, 1.0)],
            )),
        );
        let cy = (area_top + area_bot) / 2.0;
        fill_rect(
            pm,
            0.0,
            0.0,
            d,
            d,
            &shaded(rad(
                d * 0.5,
                cy,
                d * 0.55,
                &[(0.0, 0x7b8470, 0.30), (1.0, 0x7b8470, 0.0)],
            )),
        );
        grain(pm, 0.03, seed);
        // Scanlines.
        let period = (d * 0.03).round().max(2.0);
        let mut y = 1.0;
        while y < d {
            fill_rect(
                pm,
                0.0,
                y,
                d,
                (period / 2.0).max(1.0),
                &solid(rgba(0x000000, 0.14)),
            );
            y += period;
        }
        // Brackets frame the glyph area.
        let (bl, bt) = (0.14 * d, (0.022 * d).max(1.5));
        let (l, r, t, bm) = (inset, d - inset, area_top, area_bot);
        let br = solid(rgba(khaki, 0.85));
        for (x, sx) in [(l, 1.0), (r, -1.0)] {
            for (y, sy) in [(t, 1.0), (bm, -1.0)] {
                let (hx, hy) = (
                    if sx > 0.0 { x } else { x - bl },
                    if sy > 0.0 { y } else { y - bt },
                );
                fill_rect(pm, hx, hy, bl, bt, &br);
                let (vx, vy) = (
                    if sx > 0.0 { x } else { x - bt },
                    if sy > 0.0 { y } else { y - bl },
                );
                fill_rect(pm, vx, vy, bt, bl, &br);
            }
        }
        // Accent bar.
        fill_rr(
            pm,
            inset,
            bar_y,
            d - 2.0 * inset,
            bar_h,
            0.02 * d,
            &solid(rgb(tone)),
        );
        fill_rect(
            pm,
            inset,
            bar_y,
            d - 2.0 * inset,
            (bar_h * 0.12).max(1.0),
            &solid(rgba(0xffffff, 0.28)),
        );
        fill_rect(
            pm,
            inset,
            bar_y + bar_h - (bar_h * 0.12).max(1.0),
            d - 2.0 * inset,
            (bar_h * 0.12).max(1.0),
            &solid(rgba(0x000000, 0.25)),
        );
    }
    // Glyph: stencil khaki with an offset shadow.
    let area_h = area_bot - area_top;
    if let Some(g) = glyph(name, glyph_px(name, area_h * 0.82), 2.6) {
        let (px, py) = (
            (d * 0.5 - g.width() as f32 / 2.0).round() as i32,
            ((area_top + area_bot) / 2.0 - g.height() as f32 / 2.0).round() as i32,
        );
        let off = (d * 0.018).max(1.5).round() as i32;
        let shadow = tinted(&g, 0x000000, 0.8);
        blit(&mut c.pm, &shadow, px + off, py + off, 1.0);
        let mut body = tinted(&g, 0xffffff, 1.0);
        let bh = body.height() as f32;
        gradient_over(
            &mut body,
            lin(
                0.0,
                0.0,
                0.0,
                bh,
                &[(0.0, 0xe4dba0, 1.0), (1.0, 0x9e9660, 1.0)],
            ),
        );
        blit(&mut c.pm, &body, px, py, 1.0);
    }
    // Borders last, so nothing crosses them.
    {
        let pm = &mut c.pm;
        let lw = (0.012 * d).max(1.0);
        let fine = (0.008 * d).max(1.0);
        stroke_rr(
            pm,
            0.035 * d,
            0.035 * d,
            d - 0.07 * d,
            d - 0.07 * d,
            0.02 * d,
            fine,
            &solid(rgba(0x8d9680, 0.45)),
        );
        stroke_rr(
            pm,
            lw / 2.0,
            lw / 2.0,
            d - lw,
            d - lw,
            0.05 * d,
            lw,
            &solid(rgba(0x070808, 0.95)),
        );
    }
    clip_rounded(&mut c.pm, 0.05 * d);
    if has_label {
        let upper = label.to_uppercase();
        let fs = (bar_h / s * 0.60).max(10.0);
        let text = c.fit(
            FontId::Mono,
            &upper,
            fs,
            (d - 2.0 * inset) / s - 0.04 * size,
        );
        let base = (bar_y + bar_h / 2.0) / s + fs * 0.34;
        c.text_center(FontId::Mono, &text, size / 2.0, base, fs, rgb(0x14110b));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn sheet(cell: u32, file: &str) -> Result<(), Box<dyn std::error::Error>> {
        const ROWS: [(&str, &str, u32); 8] = [
            ("game/crossed-swords", "Strike", 0x8c3b1e),
            ("game/health-potion", "Potion", 0xb0243a),
            ("game/fire-spell-cast", "Fireball", 0xd9531e),
            ("game/healing-shield", "Ward", 0x2f7fb8),
            ("game/pocket-radio", "Radio", 0xe07a1f),
            ("game/grenade", "Frag", 0xd6851c),
            ("game/helicopter", "Evac", 0xe5b21f),
            ("game/crosshair", "Aim", 0xe5391f),
        ];
        let gap = cell / 12;
        let w = 3 * cell + 4 * gap;
        let h = 8 * cell + 9 * gap;
        let mut fonts = Fonts::load()?;
        let mut canvas = Canvas::new(w, h, 1.0, &mut fonts).ok_or("canvas")?;
        canvas.clear(rgb(0x121212));
        for (row, (name, label, tone)) in ROWS.iter().enumerate() {
            for (col, style) in [IconStyle::Plain, IconStyle::Arcane, IconStyle::Tactical]
                .into_iter()
                .enumerate()
            {
                let x = (gap + col as u32 * (cell + gap)) as f32;
                let y = (gap + row as u32 * (cell + gap)) as f32;
                // The tactical column uses an orange bar, as the shooter HUDs do.
                let t = if style == IconStyle::Tactical {
                    0xe0821f
                } else {
                    *tone
                };
                draw_icon_face(&mut canvas, name, style, t, label, x, y, cell as f32);
            }
        }
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target");
        std::fs::create_dir_all(&dir)?;
        save_png(&canvas.pm, &dir.join(file))?;
        Ok(())
    }

    #[test]
    fn contact_sheets() -> Result<(), Box<dyn std::error::Error>> {
        sheet(190, "faces-sheet.png")?;
        sheet(95, "faces-sheet-95.png")?;
        Ok(())
    }

    #[test]
    fn bake_is_opaque_and_stable() {
        let a = bake_icon("mic", IconStyle::Arcane, 0x2255aa, "Mute", 95);
        let b = bake_icon("mic", IconStyle::Arcane, 0x2255aa, "Mute", 95);
        let (Some(a), Some(b)) = (a, b) else {
            panic!("bake failed");
        };
        assert_eq!(a.data(), b.data());
        assert!(a.pixels().iter().all(|p| p.alpha() == 255));
        assert!(bake_icon("no-such-icon", IconStyle::Tactical, 0xe0821f, "", 95).is_some());
    }
}
