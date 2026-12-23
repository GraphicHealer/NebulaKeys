//! Drawing: rounded rectangles via tiny-skia, text via fontdue.

use std::collections::HashMap;

use fontdue::{Font, FontSettings, Metrics};
use tiny_skia::{FillRule, Paint, PathBuilder, Pixmap, PixmapMut, PixmapPaint, Rect, Transform};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rgba(pub u8, pub u8, pub u8, pub u8);

/// The glyph cache's bitmaps may take this much before it starts over. A
/// frame needs about 150 glyphs, but each label size is cached apart, so a
/// long resize drag at 200% would otherwise fill about 10 MB.
const GLYPH_CACHE_BYTES: usize = 2 << 20;

pub struct Renderer {
    font: Option<Font>,
    /// Emoji live here — the UI font rarely carries them.
    emoji: Option<Font>,
    glyphs: HashMap<(char, u32), (Metrics, Vec<u8>)>,
    glyph_bytes: usize,
}

/// Try the system's preferred UI fonts in order. A readable font file
/// may still use a format that fontdue cannot decode.
fn find_font() -> Option<Font> {
    let paths = std::process::Command::new("fc-match")
        .args(["-s", "-f", "%{file}\n", "sans-serif:weight=medium"])
        .output()
        .ok()
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .unwrap_or_default();
    let fallbacks = [
        "/usr/share/fonts/google-noto-vf/NotoSans[wght].ttf",
        "/usr/share/fonts/google-noto/NotoSans-Regular.ttf",
        "/usr/share/fonts/dejavu-sans-fonts/DejaVuSans.ttf",
        "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
    ];
    // After the first match, fontconfig's list goes on to fonts for other
    // scripts (Noto Sans Arabic has digits but no letters): skip those.
    paths.lines().chain(fallbacks).find_map(|path| {
        let bytes = std::fs::read(path).ok()?;
        let font = Font::from_bytes(bytes, FontSettings::default()).ok()?;
        "aA".chars().all(|c| font.lookup_glyph_index(c) != 0).then_some(font)
    })
}

/// The emoji font: Noto Emoji's monochrome outlines rasterize cleanly.
/// Fontconfig's coverage list is the fallback — Symbola covers emoji too,
/// but its glyphs are ornate next to the rest of the board.
fn find_emoji_font() -> Option<Font> {
    let preferred = [
        "/usr/share/fonts/google-noto-emoji-fonts/NotoEmoji-Regular.ttf",
        "/usr/share/fonts/truetype/noto/NotoEmoji-Regular.ttf",
        "/usr/share/fonts/gdouros-symbola/Symbola.ttf",
        "/usr/share/fonts/google-noto-color-emoji-fonts/Noto-COLRv1.ttf",
    ];
    let paths = std::process::Command::new("fc-match")
        .args(["-s", "-f", "%{file}\n", ":charset=1F600"])
        .output()
        .ok()
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .unwrap_or_default();
    let candidates = preferred.iter().map(|s| s.to_string()).chain(paths.lines().map(|l| l.trim().to_string()));
    let mut fonts = candidates.filter_map(|path| Font::from_bytes(std::fs::read(path).ok()?, FontSettings::default()).ok());
    fonts.find(|f| f.lookup_glyph_index('😀') != 0)
}

impl Renderer {
    pub fn new() -> Self {
        let font = find_font();
        if font.is_none() {
            eprintln!("nebulakeys: no font found; labels will be missing");
        }
        Renderer { font, emoji: find_emoji_font(), glyphs: HashMap::new(), glyph_bytes: 0 }
    }


    #[allow(clippy::too_many_arguments)] // drawing primitives: a rect is four numbers
    pub fn fill_round_rect(&self, pixmap: &mut PixmapMut, x: f32, y: f32, w: f32, h: f32, r: f32, color: Rgba) {
        let Some(path) = round_rect(x, y, w, h, r) else { return };
        let mut paint = Paint::default();
        paint.set_color_rgba8(color.0, color.1, color.2, color.3);
        paint.anti_alias = true;
        pixmap.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
    }

    #[allow(clippy::too_many_arguments)] // drawing primitives: a rect is four numbers
    pub fn stroke_round_rect(&self, pixmap: &mut PixmapMut, x: f32, y: f32, w: f32, h: f32, r: f32, width: f32, color: Rgba) {
        let Some(path) = round_rect(x, y, w, h, r) else { return };
        let mut paint = Paint::default();
        paint.set_color_rgba8(color.0, color.1, color.2, color.3);
        paint.anti_alias = true;
        let stroke = tiny_skia::Stroke { width, ..Default::default() };
        pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }

    /// Filled polygon (used for arrow icons, which many UI fonts lack).
    pub fn fill_polygon(&self, pixmap: &mut PixmapMut, points: &[(f32, f32)], color: Rgba) {
        let mut pb = PathBuilder::new();
        for (i, &(x, y)) in points.iter().enumerate() {
            if i == 0 { pb.move_to(x, y) } else { pb.line_to(x, y) }
        }
        pb.close();
        let Some(path) = pb.finish() else { return };
        let mut paint = Paint::default();
        paint.set_color_rgba8(color.0, color.1, color.2, color.3);
        paint.anti_alias = true;
        pixmap.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
    }

    pub fn line(&self, pixmap: &mut PixmapMut, from: (f32, f32), to: (f32, f32), width: f32, color: Rgba) {
        let mut pb = PathBuilder::new();
        pb.move_to(from.0, from.1);
        pb.line_to(to.0, to.1);
        let Some(path) = pb.finish() else { return };
        let mut paint = Paint::default();
        paint.set_color_rgba8(color.0, color.1, color.2, color.3);
        paint.anti_alias = true;
        let stroke = tiny_skia::Stroke { width, line_cap: tiny_skia::LineCap::Round, ..Default::default() };
        pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }

    /// Composite `src` src-over at (x, y) — for icon-theme labels rastered
    /// ahead of paint.
    pub fn blit(&self, pixmap: &mut PixmapMut, src: &Pixmap, x: f32, y: f32) {
        pixmap.draw_pixmap(x.round() as i32, y.round() as i32, src.as_ref(), &PixmapPaint::default(), Transform::default(), None);
    }

    /// `src` drawn in `color`'s ink: its alpha channel is the coverage.
    /// How Plasma recolors symbolic icons — monochrome theme icons
    /// rasterize `currentColor` black, so they must be tinted to fit.
    pub fn blit_tinted(&self, pixmap: &mut PixmapMut, src: &Pixmap, x: f32, y: f32, color: Rgba) {
        let (pw, ph) = (pixmap.width() as i32, pixmap.height() as i32);
        let (x0, y0) = (x.round() as i32, y.round() as i32);
        let data = pixmap.data_mut();
        for row in 0..src.height() as i32 {
            let y = y0 + row;
            if y < 0 || y >= ph {
                continue;
            }
            for col in 0..src.width() as i32 {
                let x = x0 + col;
                if x < 0 || x >= pw {
                    continue;
                }
                let si = ((row * src.width() as i32 + col) * 4) as usize;
                let a = src.data()[si + 3] as u32 * color.3 as u32 / 255;
                if a == 0 {
                    continue;
                }
                let i = ((y * pw + x) * 4) as usize;
                let inv = 255 - a;
                data[i] = ((color.0 as u32 * a + data[i] as u32 * inv) / 255) as u8;
                data[i + 1] = ((color.1 as u32 * a + data[i + 1] as u32 * inv) / 255) as u8;
                data[i + 2] = ((color.2 as u32 * a + data[i + 2] as u32 * inv) / 255) as u8;
                data[i + 3] = (a + data[i + 3] as u32 * inv / 255) as u8;
            }
        }
    }

    pub fn text_width(&mut self, text: &str, px: f32) -> f32 {
        text.chars().filter(|&ch| !is_variation_selector(ch)).map(|ch| self.glyph(ch, px).0.advance_width).sum()
    }

    /// Draw `text` centred in the given box, shrinking it to fit if needed.
    #[allow(clippy::too_many_arguments)] // drawing primitives: a rect is four numbers
    pub fn text_centered(&mut self, pixmap: &mut PixmapMut, text: &str, cx: f32, cy: f32, max_w: f32, px: f32, color: Rgba) {
        if self.font.is_none() {
            return;
        }
        let mut px = px;
        let width = self.text_width(text, px);
        if width > max_w && width > 0.0 {
            px = (px * max_w / width).max(6.0);
        }
        let x = cx - self.text_width(text, px) / 2.0;
        self.text_run(pixmap, text, x, cy, px, color);
    }

    /// Draw `text` left-justified at `x`, vertically centred on `cy`,
    /// shrinking it to fit `max_w` if needed.
    #[allow(clippy::too_many_arguments)]
    pub fn text(&mut self, pixmap: &mut PixmapMut, text: &str, x: f32, cy: f32, max_w: f32, px: f32, color: Rgba) {
        if self.font.is_none() {
            return;
        }
        let mut px = px;
        let width = self.text_width(text, px);
        if width > max_w && width > 0.0 {
            px = (px * max_w / width).max(6.0);
        }
        self.text_run(pixmap, text, x, cy, px, color);
    }

    fn text_run(&mut self, pixmap: &mut PixmapMut, text: &str, x: f32, cy: f32, px: f32, color: Rgba) {
        let line = self.font.as_ref().and_then(|font| font.horizontal_line_metrics(px));
        let (ascent, descent) = line.map_or((px * 0.8, -px * 0.2), |l| (l.ascent, l.descent));
        let baseline = cy + (ascent + descent) / 2.0;
        let mut pen_x = x;
        for ch in text.chars().filter(|&ch| !is_variation_selector(ch)) {
            let (metrics, bitmap) = self.glyph(ch, px);
            let gx = (pen_x + metrics.xmin as f32).round() as i32;
            let gy = (baseline - metrics.height as f32 - metrics.ymin as f32).round() as i32;
            blend_coverage(pixmap, gx, gy, metrics.width, metrics.height, bitmap, color);
            pen_x += metrics.advance_width;
        }
    }

    fn glyph(&mut self, ch: char, px: f32) -> &(Metrics, Vec<u8>) {
        let key = (ch, (px * 4.0).round() as u32);
        if !self.glyphs.contains_key(&key) {
            // The emoji font takes chars the UI font doesn't carry.
            let font = [self.font.as_ref(), self.emoji.as_ref()]
                .into_iter()
                .flatten()
                .find(|f| f.lookup_glyph_index(ch) != 0)
                .or(self.font.as_ref());
            let glyph = match font {
                Some(font) => font.rasterize(ch, px),
                None => (Metrics::default(), Vec::new()),
            };
            // Full: start over. What the next frames draw is rasterized again,
            // which takes well under a millisecond.
            if self.glyph_bytes + glyph.1.len() > GLYPH_CACHE_BYTES {
                self.glyphs.clear();
                self.glyphs.shrink_to(256);
                self.glyph_bytes = 0;
            }
            self.glyph_bytes += glyph.1.len();
            self.glyphs.insert(key, glyph);
        }
        &self.glyphs[&key]
    }
}

/// Variation selectors (✌️'s U+FE0F): per-char rasterizing would draw a
/// stray box; the base char already gives the emoji glyph.
pub fn is_variation_selector(ch: char) -> bool {
    ('\u{fe00}'..='\u{fe0f}').contains(&ch)
}

fn round_rect(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<tiny_skia::Path> {
    let r = r.min(w / 2.0).min(h / 2.0).max(0.0);
    if r == 0.0 {
        return Some(PathBuilder::from_rect(Rect::from_xywh(x, y, w, h)?));
    }
    // Cubic approximation of quarter circles.
    let k = r * 0.552_284_8;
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

/// Source-over blend a coverage mask in `color` onto the premultiplied pixmap.
fn blend_coverage(pixmap: &mut PixmapMut, x0: i32, y0: i32, w: usize, h: usize, coverage: &[u8], color: Rgba) {
    let (pw, ph) = (pixmap.width() as i32, pixmap.height() as i32);
    let data = pixmap.data_mut();
    for row in 0..h as i32 {
        let y = y0 + row;
        if y < 0 || y >= ph {
            continue;
        }
        for col in 0..w as i32 {
            let x = x0 + col;
            if x < 0 || x >= pw {
                continue;
            }
            let cov = coverage[(row as usize) * w + col as usize] as u32;
            if cov == 0 {
                continue;
            }
            let a = cov * color.3 as u32 / 255;
            let i = ((y * pw + x) * 4) as usize;
            let inv = 255 - a;
            data[i] = ((color.0 as u32 * a + data[i] as u32 * inv) / 255) as u8;
            data[i + 1] = ((color.1 as u32 * a + data[i + 1] as u32 * inv) / 255) as u8;
            data[i + 2] = ((color.2 as u32 * a + data[i + 2] as u32 * inv) / 255) as u8;
            data[i + 3] = (a + data[i + 3] as u32 * inv / 255) as u8;
        }
    }
}

/// Turn premultiplied RGBA (tiny-skia's order) into Wayland ARGB8888
/// (little-endian BGRA) in place, so the keyboard can be drawn straight into
/// the shared buffer without a second full-size image.
pub fn rgba_to_argb(buf: &mut [u8]) {
    for px in buf.as_chunks_mut::<4>().0 {
        px.swap(0, 2);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_glyph_cache_stays_bounded_through_a_long_resize() {
        // Every label size a resize drag at 200% passes through, quarter-pixel steps.
        let mut r = super::Renderer::new();
        let mut px = 6.5_f32;
        while px <= 60.0 {
            for ch in (32u8..127).map(char::from) {
                r.glyph(ch, px);
            }
            px += 0.25;
        }
        let bitmaps: usize = r.glyphs.values().map(|(_, b)| b.len()).sum();
        assert_eq!(bitmaps, r.glyph_bytes);
        assert!(bitmaps <= super::GLYPH_CACHE_BYTES, "{bitmaps} bytes cached");
    }
}
