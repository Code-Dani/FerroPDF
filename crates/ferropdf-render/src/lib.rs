//! High-fidelity PDF rasterization, glyph extraction, and form field detection backed by Google PDFium.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use ferropdf_core::{
    DetectedFormField, DocumentMetadata, FormFieldKind, NormalizedRect, PageCache, PageDimension,
    RenderKey, RenderedBitmap, TextGlyphBox, find_search_highlight_rects,
};

const MAX_PATH_OBJECTS_SCANNED: usize = 8_000;

/// Highlight rectangles (one per wrapped line) forming a single text search occurrence.
pub type SearchOccurrenceRects = Vec<NormalizedRect>;
/// Search results for a single page: `(page_index, occurrences)`.
pub type PageSearchHits = (usize, Vec<SearchOccurrenceRects>);

use pdfium_render::prelude::*;
use thiserror::Error;

/// Errors originating from the PDFium rendering backend.
#[derive(Debug, Error)]
pub enum RenderError {
    #[error(
        "PDFium native library not found. Place pdfium.dll (or libpdfium.so/.dylib) next to the executable, in assets/bin/, or set FERROPDF_PDFIUM_PATH. Details: {0}"
    )]
    LibraryUnavailable(String),

    #[error("PDFium error: {0}")]
    Pdfium(#[from] PdfiumError),

    #[error("page index {index} out of bounds (total pages: {total})")]
    PageOutOfBounds { index: usize, total: usize },
}

/// Snapshot of document geometry and metadata loaded via PDFium.
#[derive(Debug, Clone)]
pub struct LoadedDocumentInfo {
    pub metadata: DocumentMetadata,
    pub pages: Vec<PageDimension>,
    pub outline_titles: Vec<(String, Option<usize>)>,
}

/// Extracted text glyph geometry and detected fillable form fields for a single page.
#[derive(Debug, Clone, Default)]
pub struct PageStructureInfo {
    pub glyphs: Vec<TextGlyphBox>,
    pub form_fields: Vec<DetectedFormField>,
}

/// Resolves and binds the PDFium shared library across common locations.
pub struct PdfiumBackend {
    pdfium: Pdfium,
    cache: Arc<PageCache>,
}

impl PdfiumBackend {
    /// Attempts to bind PDFium from `FERROPDF_PDFIUM_PATH`, `./`, `./assets/bin/`, or system library paths.
    pub fn bind_default(cache: Arc<PageCache>) -> Result<Self, RenderError> {
        let mut candidates: Vec<PathBuf> = Vec::new();

        if let Ok(custom) = std::env::var("FERROPDF_PDFIUM_PATH") {
            candidates.push(PathBuf::from(custom));
        }

        if let Ok(exe) = std::env::current_exe()
            && let Some(dir) = exe.parent()
        {
            candidates.push(dir.to_path_buf());
            candidates.push(dir.join("assets").join("bin"));
        }

        candidates.push(PathBuf::from("assets/bin"));
        candidates.push(PathBuf::from("."));
        candidates.push(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("..")
                .join("..")
                .join("assets")
                .join("bin"),
        );

        for dir in &candidates {
            let lib_path = Pdfium::pdfium_platform_library_name_at_path(dir);
            if lib_path.exists()
                && let Ok(bindings) = Pdfium::bind_to_library(&lib_path)
            {
                return Ok(Self {
                    pdfium: Pdfium::new(bindings),
                    cache,
                });
            }
        }

        match Pdfium::bind_to_system_library() {
            Ok(bindings) => Ok(Self {
                pdfium: Pdfium::new(bindings),
                cache,
            }),
            Err(err) => Err(RenderError::LibraryUnavailable(err.to_string())),
        }
    }

    /// Loads document dimensions, metadata, and top-level bookmarks.
    pub fn inspect_document(
        &self,
        path: &Path,
        password: Option<&str>,
    ) -> Result<LoadedDocumentInfo, RenderError> {
        let doc = self.pdfium.load_pdf_from_file(path, password)?;
        let pages = doc
            .pages()
            .iter()
            .map(|p| PageDimension {
                width_pt: p.width().value,
                height_pt: p.height().value,
            })
            .collect();

        let metadata_tag = doc.metadata();
        let metadata = DocumentMetadata {
            title: metadata_tag
                .get(PdfDocumentMetadataTagType::Title)
                .map(|t| t.value().to_owned()),
            author: metadata_tag
                .get(PdfDocumentMetadataTagType::Author)
                .map(|t| t.value().to_owned()),
            subject: metadata_tag
                .get(PdfDocumentMetadataTagType::Subject)
                .map(|t| t.value().to_owned()),
            pdf_version: format!("{:?}", doc.version()),
            is_encrypted: password.is_some(),
        };

        let outline_titles = doc
            .bookmarks()
            .iter()
            .take(200)
            .filter_map(|bm| {
                let title = bm.title()?;
                let page_idx = bm
                    .destination()
                    .and_then(|d| d.page_index().ok())
                    .map(|i| i as usize);
                Some((title, page_idx))
            })
            .collect();

        Ok(LoadedDocumentInfo {
            metadata,
            pages,
            outline_titles,
        })
    }

    /// Renders a single page into an RGBA8 bitmap, serving from [`PageCache`] when available.
    pub fn render_page(
        &self,
        doc_id: u64,
        path: &Path,
        page_index: usize,
        target_width: u32,
        rotation_deg: u16,
    ) -> Result<RenderedBitmap, RenderError> {
        let key = RenderKey {
            doc_id,
            page_index,
            target_width,
            rotation_deg,
        };
        if let Some(cached) = self.cache.get(&key) {
            return Ok(cached);
        }

        let doc = self.pdfium.load_pdf_from_file(path, None)?;
        let page = load_page(&doc, page_index)?;
        let rendered = rasterize_pdf_page(&page, target_width, rotation_deg)?;
        self.cache.insert(key, rendered.clone());
        Ok(rendered)
    }

    /// Evicts all cached page/thumbnail renders for a closed or replaced document.
    pub fn invalidate_document(&self, doc_id: u64) {
        self.cache.invalidate_document(doc_id);
    }

    /// Renders up to `max_pages` thumbnails in a single PDF open pass (avoiding O(N) file re-parses).
    pub fn render_thumbnails_batch(
        &self,
        doc_id: u64,
        path: &Path,
        rotations: &[u16],
        max_pages: usize,
        target_width: u32,
    ) -> Result<Vec<(usize, RenderedBitmap)>, RenderError> {
        let count = rotations.len().min(max_pages);
        let mut results = Vec::with_capacity(count);
        let mut missing_indices = Vec::new();

        for (idx, &rot) in rotations.iter().take(count).enumerate() {
            let key = RenderKey {
                doc_id,
                page_index: idx,
                target_width,
                rotation_deg: rot,
            };
            if let Some(cached) = self.cache.get(&key) {
                results.push((idx, cached));
            } else {
                missing_indices.push((idx, rot, key));
            }
        }

        if !missing_indices.is_empty() {
            let doc = self.pdfium.load_pdf_from_file(path, None)?;
            for (idx, rot, key) in missing_indices {
                if let Ok(page) = load_page(&doc, idx)
                    && let Ok(rendered) = rasterize_pdf_page(&page, target_width, rot)
                {
                    self.cache.insert(key, rendered.clone());
                    results.push((idx, rendered));
                }
            }
            results.sort_by_key(|(idx, _)| *idx);
        }

        Ok(results)
    }

    /// Searches the whole document in a single PDF open pass and returns exact per-line visual
    /// match rectangles for every page that contains occurrences.
    pub fn search_document_highlights(
        &self,
        path: &Path,
        query: &str,
    ) -> Result<Vec<PageSearchHits>, RenderError> {
        let needle_parts: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
        if needle_parts.is_empty() {
            return Ok(Vec::new());
        }

        let doc = self.pdfium.load_pdf_from_file(path, None)?;
        let total = usize::try_from(doc.pages().len()).unwrap_or(0);
        let mut hits = Vec::new();

        for page_idx in 0..total {
            let Ok(page) = load_page(&doc, page_idx) else {
                continue;
            };
            let Ok(text_page) = page.text() else {
                continue;
            };
            let full_lower = text_page.all().to_lowercase();
            if !needle_parts.iter().all(|part| full_lower.contains(part)) {
                continue;
            }

            let ps = page.page_size();
            let glyphs = extract_glyphs_from_text_page(
                &text_page,
                ps.left().value,
                ps.bottom().value,
                ps.width().value.max(1.0),
                ps.height().value.max(1.0),
            );
            let occs = find_search_highlight_rects(&glyphs, query);
            if !occs.is_empty() {
                hits.push((page_idx, occs));
            }
        }

        Ok(hits)
    }

    /// Extracts full plain text from a single page for search and copy operations.
    pub fn extract_page_text(&self, path: &Path, page_index: usize) -> Result<String, RenderError> {
        let doc = self.pdfium.load_pdf_from_file(path, None)?;
        let page = load_page(&doc, page_index)?;
        Ok(page.text()?.all())
    }

    /// Extracts exact normalized glyph boxes (for text-snapped highlighting) and detects both
    /// native AcroForm widgets and Apple-Preview-style heuristic fillable form fields.
    pub fn extract_page_structure(
        &self,
        path: &Path,
        page_index: usize,
    ) -> Result<PageStructureInfo, RenderError> {
        let doc = self.pdfium.load_pdf_from_file(path, None)?;
        let page = load_page(&doc, page_index)?;
        let ps = page.page_size();
        let origin_x = ps.left().value;
        let origin_y = ps.bottom().value;
        let pw = ps.width().value.max(1.0);
        let ph = ps.height().value.max(1.0);

        let normalize_rect =
            |r: PdfRect| -> NormalizedRect { normalize_pdf_rect(r, origin_x, origin_y, pw, ph) };

        // 1. Extract glyph bounding boxes for Chrome/Edge-style text highlight clipping.
        let glyphs = match page.text() {
            Ok(text_page) => extract_glyphs_from_text_page(&text_page, origin_x, origin_y, pw, ph),
            Err(_) => Vec::new(),
        };

        // 2. Collect candidate form fields: Native AcroForm widgets first.
        let mut candidates: Vec<DetectedFormField> = Vec::new();
        for annot in page.annotations().iter() {
            let PdfPageAnnotation::Widget(widget) = &annot else {
                continue;
            };
            let Ok(bounds) = annot.bounds() else {
                continue;
            };
            let nr = normalize_rect(bounds);
            if nr.width() < 0.008 || nr.height() < 0.008 {
                continue;
            }

            let Some(field) = widget.form_field() else {
                continue;
            };

            match field {
                PdfFormField::Text(tf) => {
                    let label = tf
                        .name()
                        .filter(|s| !s.trim().is_empty())
                        .unwrap_or_else(|| "Campo testo".to_owned());
                    let initial_value = tf.value().unwrap_or_default();
                    candidates.push(DetectedFormField {
                        id: String::new(),
                        page_index,
                        label,
                        kind: FormFieldKind::Text,
                        rect: nr,
                        is_acroform: true,
                        initial_value,
                    });
                }
                PdfFormField::Checkbox(cb) => {
                    let label = cb
                        .name()
                        .filter(|s| !s.trim().is_empty())
                        .unwrap_or_else(|| "Casella".to_owned());
                    let checked = cb.is_checked().unwrap_or(false);
                    candidates.push(DetectedFormField {
                        id: String::new(),
                        page_index,
                        label,
                        kind: FormFieldKind::Checkbox,
                        rect: nr,
                        is_acroform: true,
                        initial_value: if checked {
                            "true".to_owned()
                        } else {
                            String::new()
                        },
                    });
                }
                PdfFormField::ComboBox(cb) => {
                    let label = cb
                        .name()
                        .filter(|s| !s.trim().is_empty())
                        .unwrap_or_else(|| "Selezione".to_owned());
                    let initial_value = cb.value().unwrap_or_default();
                    candidates.push(DetectedFormField {
                        id: String::new(),
                        page_index,
                        label,
                        kind: FormFieldKind::Text,
                        rect: nr,
                        is_acroform: true,
                        initial_value,
                    });
                }
                _ => {}
            }
        }

        // 3. Apple-Preview-style heuristic detection for flat PDFs:
        //    (a) Empty vector rectangles & small checkbox squares
        //    (b) Vector horizontal fill rules (with empty space immediately above them)
        //    (c) Underscore runs ("____") & ballot box glyphs ("☐" / "□" / "[ ]")
        let mut vector_boxes = Vec::new();
        let mut vector_lines = Vec::new();
        let mut vector_checkboxes = Vec::new();

        for obj in page.objects().iter().take(MAX_PATH_OBJECTS_SCANNED) {
            if let PdfPageObject::Path(path_obj) = obj
                && let Ok(bounds) = path_obj.bounds()
            {
                let w_pt = bounds.width().value;
                let h_pt = bounds.height().value;
                let nr = normalize_rect(bounds.to_rect());

                if (7.0..=22.0).contains(&w_pt)
                    && (7.0..=22.0).contains(&h_pt)
                    && (w_pt / h_pt.max(1.0)) >= 0.72
                    && (w_pt / h_pt.max(1.0)) <= 1.38
                {
                    if !count_glyphs_exceeds(&glyphs, inset_rect(nr, 0.002), 0) {
                        vector_checkboxes.push(DetectedFormField {
                            id: String::new(),
                            page_index,
                            label: "Casella".to_owned(),
                            kind: FormFieldKind::Checkbox,
                            rect: nr,
                            is_acroform: false,
                            initial_value: String::new(),
                        });
                    }
                } else if w_pt >= 48.0 && (11.5..=46.0).contains(&h_pt) {
                    if !count_glyphs_exceeds(&glyphs, inset_rect(nr, 0.004), 1) {
                        let label = find_left_or_above_label(&glyphs, nr)
                            .unwrap_or_else(|| "Testo".to_owned());
                        vector_boxes.push(DetectedFormField {
                            id: String::new(),
                            page_index,
                            label,
                            kind: FormFieldKind::Text,
                            rect: inset_rect(nr, 0.002),
                            is_acroform: false,
                            initial_value: String::new(),
                        });
                    }
                } else if w_pt >= 42.0 && h_pt <= 3.5 {
                    let bottom = nr.y0.clamp(0.0, 1.0);
                    let top = (bottom - 0.018).clamp(0.0, 1.0);
                    let field_rect = NormalizedRect::new(nr.x0, top, nr.x1, bottom);
                    let left_label = find_left_or_above_label(&glyphs, field_rect);
                    let not_full_divider = (w_pt / pw) < 0.72 || left_label.is_some();
                    if not_full_divider
                        && field_rect.height() >= 0.011
                        && !count_glyphs_exceeds(&glyphs, inset_rect(field_rect, 0.003), 0)
                    {
                        vector_lines.push(DetectedFormField {
                            id: String::new(),
                            page_index,
                            label: left_label.unwrap_or_else(|| "Testo".to_owned()),
                            kind: FormFieldKind::Text,
                            rect: field_rect,
                            is_acroform: false,
                            initial_value: String::new(),
                        });
                    }
                }
            }
        }

        let underscore_fields = detect_underscore_fields(&glyphs, page_index);
        let text_checkboxes = detect_text_checkboxes(&glyphs, page_index);

        // Merge in strict priority order, deduplicating overlapping boxes.
        let mut form_fields: Vec<DetectedFormField> = Vec::new();
        for cand in candidates
            .into_iter()
            .chain(vector_boxes)
            .chain(underscore_fields)
            .chain(vector_lines)
            .chain(vector_checkboxes)
            .chain(text_checkboxes)
        {
            if form_fields
                .iter()
                .any(|existing| existing.rect.overlap_ratio(cand.rect) > 0.35)
            {
                continue;
            }
            form_fields.push(cand);
        }

        // Sort top-to-bottom, left-to-right and assign deterministic IDs.
        form_fields.sort_by(|a, b| {
            if (a.rect.y0 - b.rect.y0).abs() <= 0.012 {
                a.rect.x0.total_cmp(&b.rect.x0)
            } else {
                a.rect.y0.total_cmp(&b.rect.y0)
            }
        });
        for (idx, f) in form_fields.iter_mut().enumerate() {
            f.id = format!("p{page_index}_f{idx}");
        }

        Ok(PageStructureInfo {
            glyphs,
            form_fields,
        })
    }
}

fn rasterize_pdf_page(
    page: &PdfPage<'_>,
    target_width: u32,
    rotation_deg: u16,
) -> Result<RenderedBitmap, RenderError> {
    let mut config = PdfRenderConfig::new()
        .set_target_width(target_width.max(32) as i32)
        .render_form_data(true)
        .render_annotations(true);

    config = match rotation_deg % 360 {
        90 => config.rotate(PdfPageRenderRotation::Degrees90, true),
        180 => config.rotate(PdfPageRenderRotation::Degrees180, true),
        270 => config.rotate(PdfPageRenderRotation::Degrees270, true),
        _ => config,
    };

    let bitmap = page.render_with_config(&config)?;
    Ok(RenderedBitmap {
        width: bitmap.width() as u32,
        height: bitmap.height() as u32,
        rgba: Arc::new(bitmap.as_rgba_bytes()),
    })
}

fn normalize_pdf_rect(
    r: PdfRect,
    origin_x: f32,
    origin_y: f32,
    pw: f32,
    ph: f32,
) -> NormalizedRect {
    let x0 = (r.left().value - origin_x) / pw;
    let x1 = (r.right().value - origin_x) / pw;
    let y0 = 1.0 - (r.top().value - origin_y) / ph;
    let y1 = 1.0 - (r.bottom().value - origin_y) / ph;
    NormalizedRect::new(x0, y0, x1, y1)
}

fn extract_glyphs_from_text_page(
    text_page: &PdfPageText<'_>,
    origin_x: f32,
    origin_y: f32,
    pw: f32,
    ph: f32,
) -> Vec<TextGlyphBox> {
    let mut glyphs = Vec::new();
    for c in text_page.chars().iter() {
        let Some(ch) = c.unicode_char() else {
            continue;
        };
        let Ok(bounds) = c.loose_bounds() else {
            continue;
        };
        let nr = normalize_pdf_rect(bounds, origin_x, origin_y, pw, ph);
        glyphs.push(TextGlyphBox {
            ch,
            x0: nr.x0,
            y0: nr.y0,
            x1: nr.x1,
            y1: nr.y1,
        });
    }
    glyphs
}

fn inset_rect(r: NormalizedRect, pad: f32) -> NormalizedRect {
    let px = pad.min(r.width() * 0.25);
    let py = pad.min(r.height() * 0.25);
    NormalizedRect::new(r.x0 + px, r.y0 + py, r.x1 - px, r.y1 - py)
}

fn count_glyphs_exceeds(glyphs: &[TextGlyphBox], r: NormalizedRect, max_allowed: usize) -> bool {
    let mut found = 0_usize;
    for g in glyphs {
        if !g.ch.is_whitespace()
            && !g.ch.is_control()
            && g.center_x() >= r.x0
            && g.center_x() <= r.x1
            && g.center_y() >= r.y0
            && g.center_y() <= r.y1
        {
            found += 1;
            if found > max_allowed {
                return true;
            }
        }
    }
    false
}

fn find_left_or_above_label(glyphs: &[TextGlyphBox], field: NormalizedRect) -> Option<String> {
    let mut left_chars: Vec<&TextGlyphBox> = glyphs
        .iter()
        .filter(|g| {
            !g.ch.is_control()
                && g.ch != '_'
                && g.x1 <= field.x0 + 0.004
                && g.x0 >= field.x0 - 0.24
                && (g.center_y() - field.center_y()).abs() <= 0.020
        })
        .collect();
    left_chars.sort_by(|a, b| a.x0.total_cmp(&b.x0));

    let raw: String = left_chars.iter().map(|g| g.ch).collect();
    let trimmed = raw
        .trim()
        .trim_end_matches([':', '.', '_', '-'])
        .trim()
        .to_owned();
    if trimmed.len() >= 2 {
        return Some(trimmed.chars().take(28).collect());
    }
    None
}

fn detect_underscore_fields(glyphs: &[TextGlyphBox], page_index: usize) -> Vec<DetectedFormField> {
    let mut results = Vec::new();
    let mut i = 0_usize;

    while i < glyphs.len() {
        let g = glyphs[i];
        if g.ch != '_' {
            i += 1;
            continue;
        }
        let mut end_idx = i;
        let mut x0 = g.x0;
        let mut x1 = g.x1;
        let mut y0 = g.y0;
        let mut y1 = g.y1;

        while end_idx + 1 < glyphs.len() {
            let next = glyphs[end_idx + 1];
            let same_line = (next.center_y() - g.center_y()).abs() <= 0.010;
            let contiguous = (next.x0 - x1).abs() <= 0.012;
            if next.ch == '_' && same_line && contiguous {
                x0 = x0.min(next.x0);
                x1 = x1.max(next.x1);
                y0 = y0.min(next.y0);
                y1 = y1.max(next.y1);
                end_idx += 1;
            } else {
                break;
            }
        }

        let count = end_idx - i + 1;
        if count >= 4 && (x1 - x0) >= 0.045 {
            let bottom = (y1 - 0.001).clamp(0.0, 1.0);
            let line_h = (y1 - y0).clamp(0.014, 0.021);
            let top = (bottom - line_h).clamp(0.0, 1.0);
            let rect = NormalizedRect::new(x0, top, x1, bottom);
            let label =
                find_left_or_above_label(glyphs, rect).unwrap_or_else(|| "Testo".to_owned());
            results.push(DetectedFormField {
                id: String::new(),
                page_index,
                label,
                kind: FormFieldKind::Text,
                rect,
                is_acroform: false,
                initial_value: String::new(),
            });
        }
        i = end_idx + 1;
    }

    results
}

fn detect_text_checkboxes(glyphs: &[TextGlyphBox], page_index: usize) -> Vec<DetectedFormField> {
    let mut results = Vec::new();
    for g in glyphs {
        if matches!(g.ch, '☐' | '□') && (g.x1 - g.x0) >= 0.008 && (g.y1 - g.y0) >= 0.008 {
            results.push(DetectedFormField {
                id: String::new(),
                page_index,
                label: "Casella".to_owned(),
                kind: FormFieldKind::Checkbox,
                rect: NormalizedRect::new(g.x0, g.y0, g.x1, g.y1),
                is_acroform: false,
                initial_value: String::new(),
            });
        }
    }
    results
}

fn load_page<'a>(doc: &'a PdfDocument<'_>, page_index: usize) -> Result<PdfPage<'a>, RenderError> {
    let total = usize::try_from(doc.pages().len()).unwrap_or(0);
    let page_idx = i32::try_from(page_index).map_err(|_| RenderError::PageOutOfBounds {
        index: page_index,
        total,
    })?;
    doc.pages()
        .get(page_idx)
        .map_err(|_| RenderError::PageOutOfBounds {
            index: page_index,
            total,
        })
}

/// Checks if a PDFium shared library exists in standard local paths without initializing bindings.
#[must_use]
pub fn has_local_pdfium_library() -> bool {
    if let Ok(custom) = std::env::var("FERROPDF_PDFIUM_PATH")
        && Pdfium::pdfium_platform_library_name_at_path(Path::new(&custom)).exists()
    {
        return true;
    }
    Pdfium::pdfium_platform_library_name_at_path(Path::new("assets/bin")).exists()
        || Pdfium::pdfium_platform_library_name_at_path(Path::new(".")).exists()
}
