use std::sync::Arc;

use crate::cache::RenderedBitmap;

/// Standard palette for PDF annotations, highlights, ink strokes, and text boxes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AnnotationColor {
    #[default]
    Yellow,
    Red,
    Blue,
    Green,
    Black,
}

impl AnnotationColor {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Yellow => "Giallo",
            Self::Red => "Rosso",
            Self::Blue => "Blu",
            Self::Green => "Verde",
            Self::Black => "Nero",
        }
    }

    #[must_use]
    pub const fn rgb_u8(self) -> (u8, u8, u8) {
        match self {
            Self::Yellow => (255, 235, 59),
            Self::Red => (220, 48, 42),
            Self::Blue => (24, 98, 204),
            Self::Green => (46, 150, 64),
            Self::Black => (24, 28, 34),
        }
    }

    #[must_use]
    pub fn rgb_f32(self) -> (f32, f32, f32) {
        let (r, g, b) = self.rgb_u8();
        (
            f32::from(r) / 255.0,
            f32::from(g) / 255.0,
            f32::from(b) / 255.0,
        )
    }
}

/// Normalized 2D coordinate on a page (`x` and `y` in `0.0..=1.0`, origin at top-left).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NormalizedPoint {
    pub x: f32,
    pub y: f32,
}

impl NormalizedPoint {
    #[must_use]
    pub fn clamped(x: f32, y: f32) -> Self {
        Self {
            x: x.clamp(0.0, 1.0),
            y: y.clamp(0.0, 1.0),
        }
    }
}

/// Normalized axis-aligned rectangle on a page (`0.0..=1.0`, origin at top-left).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NormalizedRect {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}

impl NormalizedRect {
    #[must_use]
    pub fn new(x0: f32, y0: f32, x1: f32, y1: f32) -> Self {
        let nx0 = x0.min(x1).clamp(0.0, 1.0);
        let nx1 = x0.max(x1).clamp(0.0, 1.0);
        let ny0 = y0.min(y1).clamp(0.0, 1.0);
        let ny1 = y0.max(y1).clamp(0.0, 1.0);
        Self {
            x0: nx0,
            y0: ny0,
            x1: nx1,
            y1: ny1,
        }
    }

    #[must_use]
    pub fn from_points(a: NormalizedPoint, b: NormalizedPoint) -> Self {
        Self::new(a.x, a.y, b.x, b.y)
    }

    #[must_use]
    pub fn width(self) -> f32 {
        (self.x1 - self.x0).max(0.0)
    }

    #[must_use]
    pub fn height(self) -> f32 {
        (self.y1 - self.y0).max(0.0)
    }

    #[must_use]
    pub fn center_x(self) -> f32 {
        0.5 * (self.x0 + self.x1)
    }

    #[must_use]
    pub fn center_y(self) -> f32 {
        0.5 * (self.y0 + self.y1)
    }

    #[must_use]
    pub fn overlap_ratio(self, other: Self) -> f32 {
        let ix0 = self.x0.max(other.x0);
        let iy0 = self.y0.max(other.y0);
        let ix1 = self.x1.min(other.x1);
        let iy1 = self.y1.min(other.y1);
        if ix1 <= ix0 || iy1 <= iy0 {
            return 0.0;
        }
        let inter = (ix1 - ix0) * (iy1 - iy0);
        let min_area = (self.width() * self.height())
            .min(other.width() * other.height())
            .max(1e-7);
        inter / min_area
    }
}

/// Character glyph bounding box extracted from PDFium in normalized top-left coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextGlyphBox {
    pub ch: char,
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}

impl TextGlyphBox {
    #[must_use]
    pub fn center_x(self) -> f32 {
        0.5 * (self.x0 + self.x1)
    }

    #[must_use]
    pub fn center_y(self) -> f32 {
        0.5 * (self.y0 + self.y1)
    }

    #[must_use]
    pub fn height(self) -> f32 {
        (self.y1 - self.y0).max(0.004)
    }
}

/// Type of interactive or auto-detected PDF form field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FormFieldKind {
    Text,
    Checkbox,
}

/// A fillable form field detected either from PDF AcroForm widgets or heuristically
/// from page geometry (underlines, empty boxes, checkboxes).
#[derive(Debug, Clone, PartialEq)]
pub struct DetectedFormField {
    pub id: String,
    pub page_index: usize,
    pub label: String,
    pub kind: FormFieldKind,
    pub rect: NormalizedRect,
    pub is_acroform: bool,
    pub initial_value: String,
}

/// An existing line/block of PDF text detected from glyph geometry, ready for inline editing (M4).
#[derive(Debug, Clone, PartialEq)]
pub struct EditableTextBlock {
    pub id: String,
    pub page_index: usize,
    pub rect: NormalizedRect,
    pub text: String,
    pub font_size_pt: f32,
}

/// A single word recognized by the offline deterministic OCR engine (M6).
#[derive(Debug, Clone, PartialEq)]
pub struct OcrWord {
    pub text: String,
    pub rect: NormalizedRect,
}

/// OCR output for a single rendered PDF page.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct OcrPageResult {
    pub page_index: usize,
    pub full_text: String,
    pub words: Vec<OcrWord>,
}

/// Specific payload for each supported PDF annotation and content editing tool.
#[derive(Debug, Clone, PartialEq)]
pub enum AnnotationKind {
    /// Freehand pen drawing (polyline in normalized coordinates).
    Ink {
        points: Vec<NormalizedPoint>,
        color: AnnotationColor,
        thickness_pt: f32,
    },
    /// Text highlighter consisting of one or more per-line quads snapped to PDF glyphs.
    Highlight {
        rects: Vec<NormalizedRect>,
        color: AnnotationColor,
    },
    /// Sticky note marker with attached comment text.
    StickyNote {
        pos: NormalizedPoint,
        text: String,
        color: AnnotationColor,
    },
    /// Direct text addition placed on the page.
    TextBox {
        pos: NormalizedPoint,
        text: String,
        font_size_pt: f32,
        color: AnnotationColor,
    },
    /// Inserted raster image (PNG/JPEG/TIFF/BMP/WebP), movable & resizable on page (M4).
    Image {
        rect: NormalizedRect,
        rgba: Arc<Vec<u8>>,
        width: u32,
        height: u32,
        raw_bytes: Arc<Vec<u8>>,
        format_ext: String,
    },
    /// In-place replacement of an existing PDF text block (M4).
    TextReplace {
        rect: NormalizedRect,
        original_text: String,
        new_text: String,
        font_size_pt: f32,
        color: AnnotationColor,
    },
    /// Pending irreversible redaction zone (strips glyphs, image pixels & annotations on apply) (M4).
    Redaction { rect: NormalizedRect },
}

/// A single annotation or content element placed on a PDF page.
#[derive(Debug, Clone, PartialEq)]
pub struct PageAnnotation {
    pub id: u64,
    pub page_index: usize,
    pub kind: AnnotationKind,
}

/// Snaps a mouse drag (`start` -> `end`) onto exact text glyph runs (Chrome / Edge style),
/// producing one crisp [`NormalizedRect`] per highlighted visual line.
///
/// Falls back to a plain box only when the page has no extractable text layer (e.g. image scans).
#[must_use]
pub fn snap_highlight_to_text(
    glyphs: &[TextGlyphBox],
    start: NormalizedPoint,
    end: NormalizedPoint,
) -> Vec<NormalizedRect> {
    let visible: Vec<(usize, TextGlyphBox)> = glyphs
        .iter()
        .enumerate()
        .filter(|(_, g)| !g.ch.is_control() && !g.ch.is_whitespace() && (g.x1 - g.x0) > 0.0005)
        .map(|(i, g)| (i, *g))
        .collect();

    if visible.is_empty() {
        let mut fallback = NormalizedRect::from_points(start, end);
        if fallback.width() < 0.01 && fallback.height() < 0.01 {
            fallback = NormalizedRect::new(start.x, start.y, start.x + 0.16, start.y + 0.024);
        }
        return vec![fallback];
    }

    let find_nearest = |pt: NormalizedPoint| -> Option<(usize, f32)> {
        let mut best: Option<(usize, f32)> = None;
        for (pos_in_vis, (_, g)) in visible.iter().enumerate() {
            let dx = if pt.x < g.x0 {
                g.x0 - pt.x
            } else if pt.x > g.x1 {
                pt.x - g.x1
            } else {
                0.0
            };
            let dy = if pt.y < g.y0 {
                g.y0 - pt.y
            } else if pt.y > g.y1 {
                pt.y - g.y1
            } else {
                0.0
            };
            let score = dy * 4.5 + dx;
            if best.is_none_or(|(_, b)| score < b) {
                best = Some((pos_in_vis, score));
            }
        }
        best
    };

    let Some((start_vis, start_score)) = find_nearest(start) else {
        return Vec::new();
    };
    let Some((end_vis, end_score)) = find_nearest(end) else {
        return Vec::new();
    };

    // If user drags completely outside any text area, avoid false highlights.
    if start_score > 0.14 && end_score > 0.14 {
        return Vec::new();
    }

    let lo = start_vis.min(end_vis);
    let hi = start_vis.max(end_vis);
    let min_y = start.y.min(end.y);
    let max_y = start.y.max(end.y);

    // Verify reading order doesn't jump far across multi-column blocks; if it does,
    // use spatial box clipping so multi-column documents highlight cleanly per column.
    let reading_slice = &visible[lo..=hi];
    let reading_jumps = reading_slice
        .iter()
        .any(|(_, g)| g.center_y() < min_y - 0.055 || g.center_y() > max_y + 0.055);

    let selected: Vec<TextGlyphBox> = if !reading_jumps {
        reading_slice.iter().map(|(_, g)| *g).collect()
    } else {
        let box_x0 = start.x.min(end.x) - 0.008;
        let box_x1 = start.x.max(end.x) + 0.008;
        let box_y0 = min_y - 0.008;
        let box_y1 = max_y + 0.008;
        let mut clipped: Vec<TextGlyphBox> = visible
            .iter()
            .filter(|(_, g)| {
                g.center_x() >= box_x0 && g.center_x() <= box_x1 && g.y1 >= box_y0 && g.y0 <= box_y1
            })
            .map(|(_, g)| *g)
            .collect();
        clipped.sort_by(|a, b| {
            let line_tol = 0.5 * a.height().max(b.height());
            if (a.center_y() - b.center_y()).abs() <= line_tol {
                a.x0.total_cmp(&b.x0)
            } else {
                a.center_y().total_cmp(&b.center_y())
            }
        });
        clipped
    };

    if selected.is_empty() {
        return Vec::new();
    }

    group_glyphs_into_line_rects(&selected)
}

/// Searches `glyphs` case-insensitively for `query` (collapsing internal whitespace)
/// and returns one list of tight per-line [`NormalizedRect`]s per visual occurrence.
#[must_use]
pub fn find_search_highlight_rects(
    glyphs: &[TextGlyphBox],
    query: &str,
) -> Vec<Vec<NormalizedRect>> {
    let needle_str: String = query
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    let needle: Vec<char> = needle_str.chars().collect();
    if needle.is_empty() || glyphs.is_empty() {
        return Vec::new();
    }

    let mut haystack: Vec<(char, usize)> = Vec::with_capacity(glyphs.len());
    let mut prev_space = true;
    for (idx, g) in glyphs.iter().enumerate() {
        if g.ch.is_control() {
            continue;
        }
        if g.ch.is_whitespace() {
            if !prev_space {
                haystack.push((' ', idx));
                prev_space = true;
            }
            continue;
        }
        prev_space = false;
        for lc in g.ch.to_lowercase() {
            haystack.push((lc, idx));
        }
    }

    if haystack.len() < needle.len() {
        return Vec::new();
    }

    let mut results = Vec::new();
    let mut i = 0_usize;
    while i + needle.len() <= haystack.len() {
        let matched = haystack[i..i + needle.len()]
            .iter()
            .zip(&needle)
            .all(|((hc, _), nc)| hc == nc);
        if matched {
            let mut matched_glyphs: Vec<TextGlyphBox> = Vec::new();
            let mut last_g_idx: Option<usize> = None;
            for &(_, g_idx) in &haystack[i..i + needle.len()] {
                if last_g_idx == Some(g_idx) {
                    continue;
                }
                last_g_idx = Some(g_idx);
                let g = glyphs[g_idx];
                if !g.ch.is_whitespace() && !g.ch.is_control() {
                    matched_glyphs.push(g);
                }
            }
            let rects = group_glyphs_into_line_rects(&matched_glyphs);
            if !rects.is_empty() {
                results.push(rects);
            }
            i += needle.len();
        } else {
            i += 1;
        }
    }

    results
}

fn group_glyphs_into_line_rects(selected: &[TextGlyphBox]) -> Vec<NormalizedRect> {
    let mut line_rects: Vec<NormalizedRect> = Vec::new();
    for &g in selected {
        let pad_y = (g.height() * 0.08).clamp(0.0005, 0.0025);
        let gy0 = (g.y0 - pad_y).clamp(0.0, 1.0);
        let gy1 = (g.y1 + pad_y).clamp(0.0, 1.0);

        if let Some(last) = line_rects.last_mut() {
            let max_h = last.height().max(g.height());
            let same_line = (g.center_y() - last.center_y()).abs() <= max_h * 0.65;
            let small_gap = (g.x0 - last.x1).abs() <= 0.12 && g.x0 >= last.x0 - 0.01;
            if same_line && small_gap {
                last.x0 = last.x0.min(g.x0);
                last.x1 = last.x1.max(g.x1);
                last.y0 = last.y0.min(gy0);
                last.y1 = last.y1.max(gy1);
                continue;
            }
        }
        line_rects.push(NormalizedRect::new(g.x0, gy0, g.x1, gy1));
    }

    line_rects
}

/// Groups PDFium character glyphs into editable horizontal text blocks/lines with estimated font
/// sizes for M4 inline text editing.
#[must_use]
pub fn group_glyphs_into_text_blocks(
    glyphs: &[TextGlyphBox],
    page_index: usize,
    page_height_pt: f32,
) -> Vec<EditableTextBlock> {
    let mut visible: Vec<TextGlyphBox> = glyphs
        .iter()
        .copied()
        .filter(|g| !g.ch.is_control() && (g.x1 - g.x0) > 0.0003)
        .collect();

    if visible.is_empty() {
        return Vec::new();
    }

    visible.sort_by(|a, b| {
        let tol = 0.55 * a.height().max(b.height());
        if (a.center_y() - b.center_y()).abs() <= tol {
            a.x0.total_cmp(&b.x0)
        } else {
            a.center_y().total_cmp(&b.center_y())
        }
    });

    struct AccBlock {
        rect: NormalizedRect,
        text: String,
        max_h: f32,
        last_x1: f32,
    }

    let mut accs: Vec<AccBlock> = Vec::new();
    for g in visible {
        if g.ch.is_whitespace() {
            continue;
        }
        let mut merged = false;
        if let Some(last) = accs.last_mut() {
            let line_h = last.max_h.max(g.height());
            let same_line = (g.center_y() - last.rect.center_y()).abs() <= line_h * 0.60;
            let gap = g.x0 - last.last_x1;
            let max_word_gap = (line_h * 2.2).clamp(0.025, 0.085);
            if same_line && gap >= -0.008 && gap <= max_word_gap {
                let space_thresh = (line_h * 0.28).clamp(0.003, 0.015);
                if gap > space_thresh && !last.text.ends_with(' ') {
                    last.text.push(' ');
                }
                last.text.push(g.ch);
                last.rect.x0 = last.rect.x0.min(g.x0);
                last.rect.x1 = last.rect.x1.max(g.x1);
                last.rect.y0 = last.rect.y0.min(g.y0);
                last.rect.y1 = last.rect.y1.max(g.y1);
                last.max_h = line_h;
                last.last_x1 = last.last_x1.max(g.x1);
                merged = true;
            }
        }
        if !merged {
            accs.push(AccBlock {
                rect: NormalizedRect::new(g.x0, g.y0, g.x1, g.y1),
                text: g.ch.to_string(),
                max_h: g.height(),
                last_x1: g.x1,
            });
        }
    }

    let ph = page_height_pt.max(100.0);
    accs.into_iter()
        .filter(|b| b.text.trim().len() >= 2 && b.rect.width() >= 0.012)
        .enumerate()
        .map(|(idx, b)| {
            let est_font_pt = (b.max_h * ph * 0.85).clamp(7.0, 48.0);
            EditableTextBlock {
                id: format!("p{page_index}_tb{idx}"),
                page_index,
                rect: b.rect,
                text: b.text.trim().to_owned(),
                font_size_pt: est_font_pt,
            }
        })
        .collect()
}

/// Renders a **transparent** RGBA8 overlay layer (`overlay_width × overlay_height`) containing
/// temporary search match highlights, committed annotations, and live-in-progress highlights/ink.
///
/// The underlying PDF page `base_handle` never has to be re-created or re-uploaded, completely
/// eliminating any white refresh flash. For highlights, luminance sampled from `base_bitmap` keeps
/// dark PDF text glyphs sharp while saturating the surrounding paper background.
#[must_use]
pub fn render_annotations_overlay(
    base_bitmap: &RenderedBitmap,
    overlay_width: u32,
    overlay_height: u32,
    committed_for_page: &[PageAnnotation],
    live_preview: Option<&AnnotationKind>,
    search_highlights: &[(NormalizedRect, bool)],
) -> RenderedBitmap {
    let w = overlay_width.clamp(1, 2048);
    let h = overlay_height.clamp(1, 2048);
    let byte_len = (w as usize)
        .checked_mul(h as usize)
        .and_then(|px| px.checked_mul(4))
        .unwrap_or(4);
    let mut pixels = vec![0_u8; byte_len];

    for &(rect, is_active) in search_highlights {
        let rgb = if is_active {
            (255, 132, 24)
        } else {
            (255, 224, 64)
        };
        draw_highlight_rgb(&mut pixels, w, h, base_bitmap, rect, rgb);
    }

    for ann in committed_for_page {
        draw_overlay_kind(&mut pixels, w, h, base_bitmap, &ann.kind);
    }
    if let Some(preview) = live_preview {
        draw_overlay_kind(&mut pixels, w, h, base_bitmap, preview);
    }

    RenderedBitmap {
        width: w,
        height: h,
        rgba: Arc::new(pixels),
    }
}

fn draw_overlay_kind(
    pixels: &mut [u8],
    width: u32,
    height: u32,
    base_bitmap: &RenderedBitmap,
    kind: &AnnotationKind,
) {
    match kind {
        AnnotationKind::Highlight { rects, color } => {
            for r in rects {
                draw_highlight_overlay(pixels, width, height, base_bitmap, *r, *color);
            }
        }
        AnnotationKind::Ink {
            points,
            color,
            thickness_pt,
        } => {
            let radius = ((thickness_pt * width as f32 / 595.0) * 0.5).clamp(1.0, 10.0);
            draw_polyline(pixels, width, height, points, *color, radius);
        }
        AnnotationKind::StickyNote { .. }
        | AnnotationKind::TextBox { .. }
        | AnnotationKind::Image { .. } => {}
        AnnotationKind::TextReplace { rect, .. } => {
            draw_solid_rect(pixels, width, height, *rect, (255, 255, 255, 245));
        }
        AnnotationKind::Redaction { rect } => {
            draw_redaction_preview(pixels, width, height, *rect);
        }
    }
}

fn draw_solid_rect(
    pixels: &mut [u8],
    width: u32,
    height: u32,
    rect: NormalizedRect,
    (r, g, b, a): (u8, u8, u8, u8),
) {
    if width == 0 || height == 0 {
        return;
    }
    let x0 = ((rect.x0 * width as f32).floor() as u32).min(width - 1);
    let x1 = ((rect.x1 * width as f32).ceil() as u32).min(width - 1);
    let y0 = ((rect.y0 * height as f32).floor() as u32).min(height - 1);
    let y1 = ((rect.y1 * height as f32).ceil() as u32).min(height - 1);

    for y in y0..=y1 {
        let row = (y * width) as usize;
        for x in x0..=x1 {
            let idx = (row + x as usize) * 4;
            if idx + 3 < pixels.len() {
                pixels[idx] = r;
                pixels[idx + 1] = g;
                pixels[idx + 2] = b;
                pixels[idx + 3] = a;
            }
        }
    }
}

fn draw_redaction_preview(pixels: &mut [u8], width: u32, height: u32, rect: NormalizedRect) {
    if width == 0 || height == 0 {
        return;
    }
    let x0 = ((rect.x0 * width as f32).floor() as u32).min(width - 1);
    let x1 = ((rect.x1 * width as f32).ceil() as u32).min(width - 1);
    let y0 = ((rect.y0 * height as f32).floor() as u32).min(height - 1);
    let y1 = ((rect.y1 * height as f32).ceil() as u32).min(height - 1);

    for y in y0..=y1 {
        let row = (y * width) as usize;
        for x in x0..=x1 {
            let is_border = x <= x0.saturating_add(1)
                || x.saturating_add(1) >= x1
                || y <= y0.saturating_add(1)
                || y.saturating_add(1) >= y1;
            let is_stripe = ((x + y) % 10) < 2;
            let (r, g, b, a) = if is_border {
                (220, 38, 38, 255)
            } else if is_stripe {
                (165, 24, 24, 210)
            } else {
                (14, 16, 20, 195)
            };
            let idx = (row + x as usize) * 4;
            if idx + 3 < pixels.len() {
                pixels[idx] = r;
                pixels[idx + 1] = g;
                pixels[idx + 2] = b;
                pixels[idx + 3] = a;
            }
        }
    }
}

fn draw_highlight_overlay(
    pixels: &mut [u8],
    width: u32,
    height: u32,
    base_bitmap: &RenderedBitmap,
    rect: NormalizedRect,
    color: AnnotationColor,
) {
    draw_highlight_rgb(pixels, width, height, base_bitmap, rect, color.rgb_u8());
}

fn draw_highlight_rgb(
    pixels: &mut [u8],
    width: u32,
    height: u32,
    base_bitmap: &RenderedBitmap,
    rect: NormalizedRect,
    (tr, tg, tb): (u8, u8, u8),
) {
    if width == 0 || height == 0 || base_bitmap.width == 0 || base_bitmap.height == 0 {
        return;
    }

    let x0 = ((rect.x0 * width as f32).floor() as u32).min(width - 1);
    let x1 = ((rect.x1 * width as f32).ceil() as u32).min(width - 1);
    let y0 = ((rect.y0 * height as f32).floor() as u32).min(height - 1);
    let y1 = ((rect.y1 * height as f32).ceil() as u32).min(height - 1);

    let base_rgba = base_bitmap.rgba.as_slice();
    let bw = base_bitmap.width as usize;
    let bh = base_bitmap.height as usize;

    for y in y0..=y1 {
        let by = ((y as usize * bh) / height as usize).min(bh - 1);
        let row_out = (y * width) as usize;
        let row_base = by * bw;
        for x in x0..=x1 {
            let bx = ((x as usize * bw) / width as usize).min(bw - 1);
            let b_idx = (row_base + bx) * 4;
            let lum = if b_idx + 2 < base_rgba.len() {
                (0.299 * f32::from(base_rgba[b_idx])
                    + 0.587 * f32::from(base_rgba[b_idx + 1])
                    + 0.114 * f32::from(base_rgba[b_idx + 2]))
                    / 255.0
            } else {
                1.0
            };

            // On dark glyph ink (low luminance), drop overlay alpha near 0 so pure black text
            // from the immutable base page shows through sharply. On light paper, saturate to ~54%.
            let alpha = (138.0 * lum * lum).round().clamp(0.0, 145.0) as u8;
            if alpha == 0 {
                continue;
            }

            let idx = (row_out + x as usize) * 4;
            if idx + 3 < pixels.len() {
                pixels[idx] = tr;
                pixels[idx + 1] = tg;
                pixels[idx + 2] = tb;
                pixels[idx + 3] = pixels[idx + 3].max(alpha);
            }
        }
    }
}

fn draw_polyline(
    pixels: &mut [u8],
    width: u32,
    height: u32,
    points: &[NormalizedPoint],
    color: AnnotationColor,
    radius: f32,
) {
    if points.is_empty() || width == 0 || height == 0 {
        return;
    }
    let (cr, cg, cb) = color.rgb_u8();
    if points.len() == 1 {
        let p = points[0];
        draw_disc(
            pixels,
            width,
            height,
            p.x * width as f32,
            p.y * height as f32,
            radius,
            (cr, cg, cb),
        );
        return;
    }

    for pair in points.windows(2) {
        let x0 = pair[0].x * width as f32;
        let y0 = pair[0].y * height as f32;
        let x1 = pair[1].x * width as f32;
        let y1 = pair[1].y * height as f32;
        let dist = ((x1 - x0).hypot(y1 - y0)).max(1.0);
        let steps = (dist * 1.5).ceil() as usize;
        for s in 0..=steps {
            let t = s as f32 / steps as f32;
            let px = x0 + (x1 - x0) * t;
            let py = y0 + (y1 - y0) * t;
            draw_disc(pixels, width, height, px, py, radius, (cr, cg, cb));
        }
    }
}

fn draw_disc(
    pixels: &mut [u8],
    width: u32,
    height: u32,
    cx: f32,
    cy: f32,
    radius: f32,
    (cr, cg, cb): (u8, u8, u8),
) {
    let min_x = ((cx - radius - 1.0).floor().max(0.0)) as u32;
    let max_x = ((cx + radius + 1.0).ceil().min((width - 1) as f32)) as u32;
    let min_y = ((cy - radius - 1.0).floor().max(0.0)) as u32;
    let max_y = ((cy + radius + 1.0).ceil().min((height - 1) as f32)) as u32;
    let r2 = radius * radius;

    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let dx = x as f32 - cx;
            let dy = y as f32 - cy;
            if dx * dx + dy * dy <= r2 {
                let idx = ((y * width + x) * 4) as usize;
                if idx + 3 < pixels.len() {
                    pixels[idx] = cr;
                    pixels[idx + 1] = cg;
                    pixels[idx + 2] = cb;
                    pixels[idx + 3] = 255;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snap_highlight_clips_to_glyph_lines() {
        let mut glyphs = Vec::new();
        for (i, ch) in "Hello World".chars().enumerate() {
            let x0 = 0.1 + (i as f32) * 0.02;
            glyphs.push(TextGlyphBox {
                ch,
                x0,
                y0: 0.20,
                x1: x0 + 0.018,
                y1: 0.22,
            });
        }
        for (i, ch) in "Second Line".chars().enumerate() {
            let x0 = 0.1 + (i as f32) * 0.02;
            glyphs.push(TextGlyphBox {
                ch,
                x0,
                y0: 0.24,
                x1: x0 + 0.018,
                y1: 0.26,
            });
        }

        let rects = snap_highlight_to_text(
            &glyphs,
            NormalizedPoint::clamped(0.11, 0.21),
            NormalizedPoint::clamped(0.25, 0.25),
        );
        assert_eq!(rects.len(), 2);
        assert!(rects[0].x0 >= 0.09 && rects[0].x1 <= 0.35);
        assert!(rects[1].y0 >= 0.235 && rects[1].y1 <= 0.265);
    }

    #[test]
    fn search_highlights_match_case_insensitive_multiword() {
        let mut glyphs = Vec::new();
        for (i, ch) in "FerroPDF Rust Engine".chars().enumerate() {
            let x0 = 0.05 + (i as f32) * 0.02;
            glyphs.push(TextGlyphBox {
                ch,
                x0,
                y0: 0.10,
                x1: x0 + 0.018,
                y1: 0.12,
            });
        }
        let matches = find_search_highlight_rects(&glyphs, "ferropdf rust");
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].len(), 1);
        assert!(matches[0][0].x0 <= 0.06);
    }
}
