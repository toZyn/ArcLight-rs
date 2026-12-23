use ab_glyph::{Font, FontArc, PxScale, ScaleFont};
use anyhow::{Context, Result, bail};
use image::{DynamicImage, ImageFormat, Rgba, RgbaImage, imageops::FilterType};
use std::io::Cursor;
use std::path::Path;
use std::sync::OnceLock;
use tiny_skia::{
    Color, FillRule, GradientStop, LinearGradient, Paint, PathBuilder, Pixmap, Point, Rect,
    SpreadMode, Stroke, Transform,
};

static DEFAULT_FONT: OnceLock<FontArc> = OnceLock::new();

pub fn load_default_font(assets_dir: &Path) -> Result<&'static FontArc> {
    if let Some(f) = DEFAULT_FONT.get() {
        return Ok(f);
    }
    let font_path = assets_dir.join("ArialNarrow.ttf");
    let bytes = std::fs::read(&font_path)
        .or_else(|_| std::fs::read("./assets/ArialNarrow.ttf"))
        .or_else(|_| std::fs::read("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"))
        .context("No se encontró fuente TTF (assets/ArialNarrow.ttf)")?;
    let font = FontArc::try_from_vec(bytes).map_err(|_| anyhow::anyhow!("Fuente TTF inválida"))?;
    let _ = DEFAULT_FONT.set(font);
    Ok(DEFAULT_FONT.get().expect("font set"))
}

pub fn rgba(r: u8, g: u8, b: u8, a: u8) -> Color {
    Color::from_rgba8(r, g, b, a)
}

pub fn parse_hex_color(hex: &str) -> Option<Color> {
    let s = hex.trim().trim_start_matches('#');
    if s.len() == 6 {
        let r = u8::from_str_radix(&s[0..2], 16).ok()?;
        let g = u8::from_str_radix(&s[2..4], 16).ok()?;
        let b = u8::from_str_radix(&s[4..6], 16).ok()?;
        Some(Color::from_rgba8(r, g, b, 255))
    } else if s.len() == 8 {
        let r = u8::from_str_radix(&s[0..2], 16).ok()?;
        let g = u8::from_str_radix(&s[2..4], 16).ok()?;
        let b = u8::from_str_radix(&s[4..6], 16).ok()?;
        let a = u8::from_str_radix(&s[6..8], 16).ok()?;
        Some(Color::from_rgba8(r, g, b, a))
    } else {
        None
    }
}

/// Native Rust 2D Canvas backed by `tiny-skia`, `ab_glyph`, `image`, and `resvg`.
pub struct Canvas {
    pixmap: Pixmap,
}

impl Canvas {
    pub fn new(width: u32, height: u32) -> Result<Self> {
        let pixmap = Pixmap::new(width, height).context("Dimensiones de canvas inválidas")?;
        Ok(Self { pixmap })
    }

    pub fn width(&self) -> u32 {
        self.pixmap.width()
    }

    pub fn height(&self) -> u32 {
        self.pixmap.height()
    }

    pub fn fill(&mut self, color: Color) {
        self.pixmap.fill(color);
    }

    pub fn fill_rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: Color) {
        let Some(rect) = Rect::from_xywh(x, y, w, h) else {
            return;
        };
        let mut paint = Paint::default();
        paint.set_color(color);
        paint.anti_alias = true;
        self.pixmap
            .fill_rect(rect, &paint, Transform::identity(), None);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn fill_linear_gradient(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        c1: Color,
        c2: Color,
        vertical: bool,
    ) {
        let Some(rect) = Rect::from_xywh(x, y, w, h) else {
            return;
        };
        let start = Point::from_xy(x, y);
        let end = if vertical {
            Point::from_xy(x, y + h)
        } else {
            Point::from_xy(x + w, y)
        };
        let stops = vec![GradientStop::new(0.0, c1), GradientStop::new(1.0, c2)];
        if let Some(shader) =
            LinearGradient::new(start, end, stops, SpreadMode::Pad, Transform::identity())
        {
            let paint = Paint {
                shader,
                anti_alias: true,
                ..Default::default()
            };
            self.pixmap
                .fill_rect(rect, &paint, Transform::identity(), None);
        }
    }

    fn rounded_rect_path(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<tiny_skia::Path> {
        let r = r.min(w / 2.0).min(h / 2.0).max(0.0);
        let mut pb = PathBuilder::new();
        pb.move_to(x + r, y);
        pb.line_to(x + w - r, y);
        pb.quad_to(x + w, y, x + w, y + r);
        pb.line_to(x + w, y + h - r);
        pb.quad_to(x + w, y + h, x + w - r, y + h);
        pb.line_to(x + r, y + h);
        pb.quad_to(x, y + h, x, y + h - r);
        pb.line_to(x, y + r);
        pb.quad_to(x, y, x + r, y);
        pb.close();
        pb.finish()
    }

    pub fn fill_rounded_rect(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, color: Color) {
        if let Some(path) = Self::rounded_rect_path(x, y, w, h, r) {
            let mut paint = Paint::default();
            paint.set_color(color);
            paint.anti_alias = true;
            self.pixmap.fill_path(
                &path,
                &paint,
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn stroke_rounded_rect(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        r: f32,
        color: Color,
        stroke_width: f32,
    ) {
        if let Some(path) = Self::rounded_rect_path(x, y, w, h, r) {
            let mut paint = Paint::default();
            paint.set_color(color);
            paint.anti_alias = true;
            let stroke = Stroke {
                width: stroke_width,
                ..Default::default()
            };
            self.pixmap
                .stroke_path(&path, &paint, &stroke, Transform::identity(), None);
        }
    }

    pub fn fill_circle(&mut self, cx: f32, cy: f32, radius: f32, color: Color) {
        if let Some(path) = PathBuilder::from_circle(cx, cy, radius) {
            let mut paint = Paint::default();
            paint.set_color(color);
            paint.anti_alias = true;
            self.pixmap.fill_path(
                &path,
                &paint,
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
    }

    pub fn draw_line(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, color: Color, width: f32) {
        let mut pb = PathBuilder::new();
        pb.move_to(x1, y1);
        pb.line_to(x2, y2);
        if let Some(path) = pb.finish() {
            let mut paint = Paint::default();
            paint.set_color(color);
            paint.anti_alias = true;
            let stroke = Stroke {
                width,
                ..Default::default()
            };
            self.pixmap
                .stroke_path(&path, &paint, &stroke, Transform::identity(), None);
        }
    }

    /// Composite an `RgbaImage` onto the canvas at `(dx, dy)` with alpha blending.
    pub fn draw_rgba(&mut self, img: &RgbaImage, dx: i32, dy: i32) {
        let cw = self.pixmap.width() as i32;
        let ch = self.pixmap.height() as i32;
        let pixels = self.pixmap.pixels_mut();
        for (ix, iy, p) in img.enumerate_pixels() {
            let x = dx + ix as i32;
            let y = dy + iy as i32;
            if x < 0 || y < 0 || x >= cw || y >= ch {
                continue;
            }
            let sa = p[3] as f32 / 255.0;
            if sa <= 0.0 {
                continue;
            }
            let idx = (y as usize) * (cw as usize) + (x as usize);
            let dst = pixels[idx];
            let da = dst.alpha() as f32 / 255.0;
            let out_a = sa + da * (1.0 - sa);
            if out_a <= 0.0 {
                continue;
            }
            let sr = p[0] as f32 / 255.0;
            let sg = p[1] as f32 / 255.0;
            let sb = p[2] as f32 / 255.0;
            let dr = dst.red() as f32 / 255.0;
            let dg = dst.green() as f32 / 255.0;
            let db = dst.blue() as f32 / 255.0;
            let or = (sr * sa + dr * (1.0 - sa)).clamp(0.0, 1.0);
            let og = (sg * sa + dg * (1.0 - sa)).clamp(0.0, 1.0);
            let ob = (sb * sa + db * (1.0 - sa)).clamp(0.0, 1.0);
            if let Some(c) = tiny_skia::PremultipliedColorU8::from_rgba(
                (or * 255.0).round() as u8,
                (og * 255.0).round() as u8,
                (ob * 255.0).round() as u8,
                (out_a * 255.0).round() as u8,
            ) {
                pixels[idx] = c;
            }
        }
    }

    pub fn draw_image_cover(&mut self, img: &DynamicImage, x: i32, y: i32, w: u32, h: u32) {
        let resized = img.resize_to_fill(w, h, FilterType::Lanczos3).to_rgba8();
        self.draw_rgba(&resized, x, y);
    }

    pub fn draw_circular_avatar(&mut self, img: &DynamicImage, cx: i32, cy: i32, radius: u32) {
        let diam = radius * 2;
        let mut resized = img
            .resize_to_fill(diam, diam, FilterType::Lanczos3)
            .to_rgba8();
        let r_f = radius as f32;
        for (px, py, pixel) in resized.enumerate_pixels_mut() {
            let dx = px as f32 + 0.5 - r_f;
            let dy = py as f32 + 0.5 - r_f;
            let dist = (dx * dx + dy * dy).sqrt();
            if dist > r_f {
                pixel[3] = 0;
            } else if dist > r_f - 1.0 {
                let edge = (r_f - dist).clamp(0.0, 1.0);
                pixel[3] = (pixel[3] as f32 * edge).round() as u8;
            }
        }
        self.draw_rgba(&resized, cx - radius as i32, cy - radius as i32);
    }

    pub fn measure_text(font: &FontArc, text: &str, size: f32) -> f32 {
        let scaled = font.as_scaled(PxScale::from(size));
        let mut width = 0.0f32;
        let mut prev = None;
        for ch in text.chars() {
            let gid = scaled.glyph_id(ch);
            if let Some(p) = prev {
                width += scaled.kern(p, gid);
            }
            width += scaled.h_advance(gid);
            prev = Some(gid);
        }
        width
    }

    pub fn draw_text(
        &mut self,
        font: &FontArc,
        text: &str,
        x: f32,
        y: f32,
        size: f32,
        color: Color,
    ) {
        let scaled = font.as_scaled(PxScale::from(size));
        let mut caret_x = x;
        let baseline_y = y + scaled.ascent();
        let mut prev = None;
        let cw = self.pixmap.width() as i32;
        let ch = self.pixmap.height() as i32;
        let cr = (color.red() * 255.0).round() as u8;
        let cg = (color.green() * 255.0).round() as u8;
        let cb = (color.blue() * 255.0).round() as u8;
        let ca = color.alpha();
        let pixels = self.pixmap.pixels_mut();

        for ch_char in text.chars() {
            let gid = scaled.glyph_id(ch_char);
            if let Some(p) = prev {
                caret_x += scaled.kern(p, gid);
            }
            let glyph = gid
                .with_scale_and_position(PxScale::from(size), ab_glyph::point(caret_x, baseline_y));
            if let Some(outlined) = font.outline_glyph(glyph) {
                let bounds = outlined.px_bounds();
                outlined.draw(|gx, gy, cov| {
                    let px = bounds.min.x as i32 + gx as i32;
                    let py = bounds.min.y as i32 + gy as i32;
                    if px < 0 || py < 0 || px >= cw || py >= ch {
                        return;
                    }
                    let sa = (cov * ca).clamp(0.0, 1.0);
                    if sa <= 0.001 {
                        return;
                    }
                    let idx = (py as usize) * (cw as usize) + (px as usize);
                    let dst = pixels[idx];
                    let da = dst.alpha() as f32 / 255.0;
                    let out_a = sa + da * (1.0 - sa);
                    let or = ((cr as f32 / 255.0) * sa + (dst.red() as f32 / 255.0) * (1.0 - sa))
                        .clamp(0.0, 1.0);
                    let og = ((cg as f32 / 255.0) * sa + (dst.green() as f32 / 255.0) * (1.0 - sa))
                        .clamp(0.0, 1.0);
                    let ob = ((cb as f32 / 255.0) * sa + (dst.blue() as f32 / 255.0) * (1.0 - sa))
                        .clamp(0.0, 1.0);
                    if let Some(c) = tiny_skia::PremultipliedColorU8::from_rgba(
                        (or * 255.0).round() as u8,
                        (og * 255.0).round() as u8,
                        (ob * 255.0).round() as u8,
                        (out_a * 255.0).round() as u8,
                    ) {
                        pixels[idx] = c;
                    }
                });
            }
            caret_x += scaled.h_advance(gid);
            prev = Some(gid);
        }
    }

    pub fn draw_text_centered(
        &mut self,
        font: &FontArc,
        text: &str,
        center_x: f32,
        y: f32,
        size: f32,
        color: Color,
    ) {
        let w = Self::measure_text(font, text, size);
        self.draw_text(font, text, center_x - w / 2.0, y, size, color);
    }

    pub fn wrap_text(font: &FontArc, text: &str, size: f32, max_width: f32) -> Vec<String> {
        let mut lines = Vec::new();
        for paragraph in text.split('\n') {
            if paragraph.trim().is_empty() {
                lines.push(String::new());
                continue;
            }
            let mut current = String::new();
            for word in paragraph.split_whitespace() {
                let candidate = if current.is_empty() {
                    word.to_string()
                } else {
                    format!("{current} {word}")
                };
                if Self::measure_text(font, &candidate, size) <= max_width || current.is_empty() {
                    current = candidate;
                } else {
                    lines.push(current);
                    current = word.to_string();
                }
            }
            if !current.is_empty() {
                lines.push(current);
            }
        }
        lines
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw_text_wrapped(
        &mut self,
        font: &FontArc,
        text: &str,
        x: f32,
        y: f32,
        size: f32,
        line_height: f32,
        max_width: f32,
        color: Color,
        max_lines: usize,
    ) -> f32 {
        let lines = Self::wrap_text(font, text, size, max_width);
        let mut cy = y;
        for (i, line) in lines.into_iter().take(max_lines).enumerate() {
            if i > 0 {
                cy += line_height;
            }
            self.draw_text(font, &line, x, cy, size, color);
        }
        cy + line_height
    }

    pub fn to_rgba_image(&self) -> RgbaImage {
        let w = self.pixmap.width();
        let h = self.pixmap.height();
        let mut out = RgbaImage::new(w, h);
        for (i, px) in self.pixmap.pixels().iter().enumerate() {
            let x = (i as u32) % w;
            let y = (i as u32) / w;
            let a = px.alpha();
            let (r, g, b) = if a == 0 {
                (0, 0, 0)
            } else if a == 255 {
                (px.red(), px.green(), px.blue())
            } else {
                let af = a as f32 / 255.0;
                (
                    ((px.red() as f32 / af).round() as u32).min(255) as u8,
                    ((px.green() as f32 / af).round() as u32).min(255) as u8,
                    ((px.blue() as f32 / af).round() as u32).min(255) as u8,
                )
            };
            out.put_pixel(x, y, Rgba([r, g, b, a]));
        }
        out
    }

    pub fn to_png(&self) -> Result<Vec<u8>> {
        self.pixmap.encode_png().context("Error codificando PNG")
    }

    pub fn to_jpeg(&self, quality: u8) -> Result<Vec<u8>> {
        let img = DynamicImage::ImageRgba8(self.to_rgba_image()).to_rgb8();
        let mut buf = Cursor::new(Vec::new());
        let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, quality);
        enc.encode_image(&img)?;
        Ok(buf.into_inner())
    }

    pub fn to_webp(&self) -> Result<Vec<u8>> {
        let img = DynamicImage::ImageRgba8(self.to_rgba_image());
        let mut buf = Cursor::new(Vec::new());
        img.write_to(&mut buf, ImageFormat::WebP)?;
        Ok(buf.into_inner())
    }
}

/// Render an SVG string onto a fresh `RgbaImage` via `resvg` (native Rust SVG engine).
pub fn render_svg_to_rgba(svg_str: &str, width: u32, height: u32) -> Result<RgbaImage> {
    let opt = resvg::usvg::Options::default();
    let tree = resvg::usvg::Tree::from_str(svg_str, &opt)
        .map_err(|e| anyhow::anyhow!("SVG inválido: {e}"))?;
    let mut pixmap = Pixmap::new(width, height).context("Pixmap SVG inválido")?;
    let sx = width as f32 / tree.size().width().max(1.0);
    let sy = height as f32 / tree.size().height().max(1.0);
    resvg::render(&tree, Transform::from_scale(sx, sy), &mut pixmap.as_mut());

    let mut out = RgbaImage::new(width, height);
    for (i, px) in pixmap.pixels().iter().enumerate() {
        let x = (i as u32) % width;
        let y = (i as u32) / width;
        out.put_pixel(x, y, Rgba([px.red(), px.green(), px.blue(), px.alpha()]));
    }
    Ok(out)
}

/// Sanitize untrusted SVG strings (blocks `<script>`, `<foreignObject>`, external hrefs).
pub fn sanitize_svg(svg: &str) -> Result<()> {
    let lower = svg.to_ascii_lowercase();
    for forbidden in [
        "<script",
        "<foreignobject",
        "javascript:",
        "onload=",
        "onerror=",
        "http://",
        "https://",
        "file://",
    ] {
        if lower.contains(forbidden) {
            bail!("SVG rechazado por contener elemento no permitido: {forbidden}");
        }
    }
    Ok(())
}
