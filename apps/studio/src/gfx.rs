//! A small CPU canvas: rounded shapes and text over `tiny-skia`.
//!
//! Everything takes **logical** coordinates; the canvas multiplies by the
//! window scale factor, so the layout code never thinks about DPI.

use std::collections::HashMap;

use fontdue::{Font, FontSettings, Metrics};
use tiny_skia::{
    Color, FillRule, LineCap, Paint, Path, PathBuilder, Pixmap, PixmapPaint, Stroke, Transform,
};

/// Icons asked for that the embedded set does not have; a test keeps it at zero.
pub static MISSING_ICONS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// The faces: Barlow (a DIN-like UI face) in three weights, and JetBrains Mono
/// for ids and readouts. Both are SIL OFL 1.1 and embedded in the binary.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum FontId {
    Ui,
    UiMedium,
    UiBold,
    Mono,
}

pub struct Fonts {
    faces: [Font; 4],
    cache: HashMap<(FontId, char, u32), (Metrics, Vec<u8>)>,
    icons: HashMap<(&'static str, u32, u32, u32), Pixmap>,
}

fn embedded(bytes: &'static [u8]) -> Result<Font, String> {
    Font::from_bytes(bytes, FontSettings::default()).map_err(str::to_owned)
}

impl Fonts {
    pub fn load() -> Result<Self, String> {
        Ok(Self {
            faces: [
                embedded(include_bytes!("../assets/fonts/Barlow-Regular.ttf"))?,
                embedded(include_bytes!("../assets/fonts/Barlow-Medium.ttf"))?,
                embedded(include_bytes!("../assets/fonts/Barlow-SemiBold.ttf"))?,
                embedded(include_bytes!("../assets/fonts/JetBrainsMono-Regular.ttf"))?,
            ],
            cache: HashMap::new(),
            icons: HashMap::new(),
        })
    }

    fn font(&self, id: FontId) -> &Font {
        &self.faces[id as usize]
    }

    fn glyph(&mut self, id: FontId, ch: char, px: f32) -> &(Metrics, Vec<u8>) {
        let key = (id, ch, (px * 4.0).round() as u32);
        if !self.cache.contains_key(&key) {
            let raster = self.font(id).rasterize(ch, px);
            self.cache.insert(key, raster);
        }
        &self.cache[&key]
    }

    /// Advance width of `text` at logical `size`, in logical units.
    pub fn width(&mut self, id: FontId, text: &str, size: f32, scale: f32) -> f32 {
        let px = size * scale;
        text.chars()
            .map(|ch| self.glyph(id, ch, px).0.advance_width)
            .sum::<f32>()
            / scale
    }
}

pub fn rgb(hex: u32) -> Color {
    Color::from_rgba8((hex >> 16) as u8, (hex >> 8) as u8, hex as u8, 255)
}

pub fn rgba(hex: u32, alpha: f32) -> Color {
    let mut color = rgb(hex);
    color.set_alpha(alpha.clamp(0.0, 1.0));
    color
}

fn paint(color: Color) -> Paint<'static> {
    let mut paint = Paint::default();
    paint.set_color(color);
    paint.anti_alias = true;
    paint
}

fn rrect(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<Path> {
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

pub struct Canvas<'a> {
    pub pm: Pixmap,
    pub s: f32,
    pub fonts: &'a mut Fonts,
}

impl<'a> Canvas<'a> {
    pub fn new(width: u32, height: u32, scale: f32, fonts: &'a mut Fonts) -> Option<Self> {
        Some(Self {
            pm: Pixmap::new(width.max(1), height.max(1))?,
            s: scale,
            fonts,
        })
    }

    fn t(&self) -> Transform {
        Transform::from_scale(self.s, self.s)
    }

    pub fn clear(&mut self, color: Color) {
        self.pm.fill(color);
    }

    pub fn fill(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, color: Color) {
        if let Some(path) = rrect(x, y, w, h, r) {
            let t = self.t();
            self.pm
                .fill_path(&path, &paint(color), FillRule::Winding, t, None);
        }
    }

    /// A border drawn **inside** the rectangle, so neighbours never overlap.
    pub fn stroke(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, width: f32, color: Color) {
        let half = width / 2.0;
        if let Some(path) = rrect(
            x + half,
            y + half,
            w - width,
            h - width,
            (r - half).max(0.0),
        ) {
            let t = self.t();
            let stroke = Stroke {
                width,
                ..Stroke::default()
            };
            self.pm.stroke_path(&path, &paint(color), &stroke, t, None);
        }
    }

    pub fn line(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, width: f32, color: Color) {
        let mut pb = PathBuilder::new();
        pb.move_to(x1, y1);
        pb.line_to(x2, y2);
        if let Some(path) = pb.finish() {
            let t = self.t();
            let stroke = Stroke {
                width,
                line_cap: LineCap::Round,
                ..Stroke::default()
            };
            self.pm.stroke_path(&path, &paint(color), &stroke, t, None);
        }
    }

    pub fn circle(&mut self, cx: f32, cy: f32, r: f32, color: Color) {
        let mut pb = PathBuilder::new();
        pb.push_circle(cx, cy, r);
        if let Some(path) = pb.finish() {
            let t = self.t();
            self.pm
                .fill_path(&path, &paint(color), FillRule::Winding, t, None);
        }
    }

    /// Draw a Lucide icon centred on (`cx`, `cy`), `size` logical units square.
    ///
    /// The SVG is tinted by swapping `currentColor`, rendered once per
    /// (icon, size, colour, stroke) and cached.
    pub fn icon(
        &mut self,
        name: &'static str,
        cx: f32,
        cy: f32,
        size: f32,
        color: Color,
        stroke: f32,
    ) {
        let px = (size * self.s).round().max(1.0) as u32;
        let c8 = color.to_color_u8();
        let tint = u32::from(c8.red()) << 16 | u32::from(c8.green()) << 8 | u32::from(c8.blue());
        let key = (name, px, tint, (stroke * 100.0) as u32);
        if let std::collections::hash_map::Entry::Vacant(slot) = self.fonts.icons.entry(key) {
            let Some(source) = crate::icons::svg(name) else {
                MISSING_ICONS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                return;
            };
            let svg = source
                .replace("currentColor", &format!("#{tint:06x}"))
                .replace("stroke-width=\"2\"", &format!("stroke-width=\"{stroke}\""));
            let Ok(tree) = resvg::usvg::Tree::from_str(&svg, &resvg::usvg::Options::default())
            else {
                return;
            };
            let Some(mut pm) = Pixmap::new(px, px) else {
                return;
            };
            let scale = px as f32 / tree.size().width().max(1.0);
            resvg::render(&tree, Transform::from_scale(scale, scale), &mut pm.as_mut());
            slot.insert(pm);
        }
        let Some(icon) = self.fonts.icons.get(&key) else {
            return;
        };
        let paint = PixmapPaint {
            opacity: color.alpha(),
            ..PixmapPaint::default()
        };
        let x = (cx * self.s - px as f32 / 2.0).round() as i32;
        let y = (cy * self.s - px as f32 / 2.0).round() as i32;
        self.pm
            .draw_pixmap(x, y, icon.as_ref(), &paint, Transform::identity(), None);
    }

    /// Draw a picture scaled into a `size` square, with rounded corners of radius `r`.
    pub fn blit(&mut self, picture: &Pixmap, x: f32, y: f32, size: f32, r: f32) {
        let scale = size / picture.width().max(1) as f32 * self.s;
        let Some(mask_path) = rrect(x, y, size, size, r) else {
            return;
        };
        let paint = tiny_skia::PixmapPaint {
            quality: tiny_skia::FilterQuality::Bilinear,
            ..tiny_skia::PixmapPaint::default()
        };
        let mut mask = tiny_skia::Mask::new(self.pm.width(), self.pm.height());
        let t = self.t();
        if let Some(mask) = mask.as_mut() {
            mask.fill_path(&mask_path, FillRule::Winding, true, t);
        }
        let transform = Transform::from_translate(x * self.s, y * self.s).pre_scale(scale, scale);
        self.pm
            .draw_pixmap(0, 0, picture.as_ref(), &paint, transform, mask.as_ref());
    }

    pub fn width(&mut self, font: FontId, text: &str, size: f32) -> f32 {
        let s = self.s;
        self.fonts.width(font, text, size, s)
    }

    /// Shorten `text` with an ellipsis until it fits `max` logical units.
    pub fn fit(&mut self, font: FontId, text: &str, size: f32, max: f32) -> String {
        if self.width(font, text, size) <= max {
            return text.to_owned();
        }
        let mut chars: Vec<char> = text.chars().collect();
        while !chars.is_empty() {
            chars.pop();
            let candidate: String = chars.iter().collect::<String>() + "\u{2026}";
            if self.width(font, &candidate, size) <= max {
                return candidate;
            }
        }
        String::new()
    }

    /// Draw text with its baseline at `y`.
    pub fn text(&mut self, font: FontId, text: &str, x: f32, y: f32, size: f32, color: Color) {
        let px = size * self.s;
        let mut pen = x * self.s;
        let base = (y * self.s).round();
        let (cr, cg, cb) = (
            (color.red() * 255.0) as u32,
            (color.green() * 255.0) as u32,
            (color.blue() * 255.0) as u32,
        );
        let alpha = color.alpha();
        let (pw, ph) = (self.pm.width() as i32, self.pm.height() as i32);
        for ch in text.chars() {
            let (m, bitmap) = {
                let g = self.fonts.glyph(font, ch, px);
                (g.0, g.1.clone())
            };
            let gx = (pen + m.xmin as f32).round() as i32;
            let gy = base as i32 - m.ymin - m.height as i32;
            let data = self.pm.data_mut();
            for row in 0..m.height as i32 {
                let py = gy + row;
                if py < 0 || py >= ph {
                    continue;
                }
                for col in 0..m.width as i32 {
                    let pxx = gx + col;
                    if pxx < 0 || pxx >= pw {
                        continue;
                    }
                    let cov =
                        f32::from(bitmap[(row as usize) * m.width + col as usize]) / 255.0 * alpha;
                    if cov <= 0.0 {
                        continue;
                    }
                    let i = ((py * pw + pxx) * 4) as usize;
                    let inv = 1.0 - cov;
                    // The pixmap is premultiplied RGBA.
                    data[i] = (cr as f32 * cov + f32::from(data[i]) * inv) as u8;
                    data[i + 1] = (cg as f32 * cov + f32::from(data[i + 1]) * inv) as u8;
                    data[i + 2] = (cb as f32 * cov + f32::from(data[i + 2]) * inv) as u8;
                    data[i + 3] = (255.0 * cov + f32::from(data[i + 3]) * inv) as u8;
                }
            }
            pen += m.advance_width;
        }
    }

    pub fn text_center(
        &mut self,
        font: FontId,
        text: &str,
        cx: f32,
        y: f32,
        size: f32,
        color: Color,
    ) {
        let w = self.width(font, text, size);
        self.text(font, text, cx - w / 2.0, y, size, color);
    }

    pub fn text_right(
        &mut self,
        font: FontId,
        text: &str,
        right: f32,
        y: f32,
        size: f32,
        color: Color,
    ) {
        let w = self.width(font, text, size);
        self.text(font, text, right - w, y, size, color);
    }
}
