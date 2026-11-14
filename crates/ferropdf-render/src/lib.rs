//! High-fidelity PDF rasterization and text extraction backed by Google PDFium.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use ferropdf_core::{DocumentMetadata, PageCache, PageDimension, RenderKey, RenderedBitmap};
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
        let width = bitmap.width() as u32;
        let height = bitmap.height() as u32;
        let rgba = Arc::new(bitmap.as_rgba_bytes());

        let rendered = RenderedBitmap {
            width,
            height,
            rgba,
        };
        self.cache.insert(key, rendered.clone());
        Ok(rendered)
    }

    /// Extracts full plain text from a single page for search and copy operations.
    pub fn extract_page_text(&self, path: &Path, page_index: usize) -> Result<String, RenderError> {
        let doc = self.pdfium.load_pdf_from_file(path, None)?;
        let page = load_page(&doc, page_index)?;
        Ok(page.text()?.all())
    }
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
