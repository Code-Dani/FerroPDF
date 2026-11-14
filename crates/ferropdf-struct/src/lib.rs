//! Pure-Rust structural PDF manipulation built on `lopdf`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use ferropdf_core::DocumentMetadata;
use lopdf::content::{Content, Operation};
use lopdf::{Document, Object, ObjectId, Stream, dictionary};
use thiserror::Error;

/// Errors raised during structural PDF inspection or rewriting.
#[derive(Debug, Error)]
pub enum StructError {
    #[error("PDF structural error: {0}")]
    Lopdf(#[from] lopdf::Error),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("requested page {page} does not exist (document has {total} pages)")]
    PageNotFound { page: u32, total: usize },

    #[error("no input files provided")]
    EmptyInput,

    #[error("invalid document structure: {0}")]
    InvalidStructure(String),
}

/// Summary metadata and page count extracted from a PDF file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PdfInfo {
    pub path: PathBuf,
    pub page_count: usize,
    pub metadata: DocumentMetadata,
}

/// Result summary for a PDF merge operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergeSummary {
    pub output_path: PathBuf,
    pub source_files: usize,
    pub total_pages: usize,
}

/// Reads metadata and page count from a PDF file without rasterizing pages.
pub fn inspect_pdf(path: &Path) -> Result<PdfInfo, StructError> {
    let doc = Document::load(path)?;
    let page_count = doc.get_pages().len();
    let metadata = extract_metadata(&doc);

    Ok(PdfInfo {
        path: path.to_path_buf(),
        page_count,
        metadata,
    })
}

fn extract_metadata(doc: &Document) -> DocumentMetadata {
    let mut meta = DocumentMetadata {
        pdf_version: doc.version.clone(),
        is_encrypted: doc.is_encrypted(),
        ..Default::default()
    };

    if let Ok(Object::Reference(info_id)) = doc.trailer.get(b"Info")
        && let Ok(Object::Dictionary(info_dict)) = doc.get_object(*info_id)
    {
        meta.title = read_pdf_string(info_dict, b"Title");
        meta.author = read_pdf_string(info_dict, b"Author");
        meta.subject = read_pdf_string(info_dict, b"Subject");
    }

    meta
}

fn read_pdf_string(dict: &lopdf::Dictionary, key: &[u8]) -> Option<String> {
    match dict.get(key).ok()? {
        Object::String(bytes, _) => Some(String::from_utf8_lossy(bytes).into_owned()),
        _ => None,
    }
}

/// Merges multiple PDF files into a single output document in the provided order.
pub fn merge_pdfs(inputs: &[PathBuf], output: &Path) -> Result<MergeSummary, StructError> {
    if inputs.is_empty() {
        return Err(StructError::EmptyInput);
    }

    let mut master = Document::with_version("1.5");
    let mut max_id = 1_u32;
    let mut ordered_pages: Vec<(ObjectId, Object)> = Vec::new();
    let mut all_objects: BTreeMap<ObjectId, Object> = BTreeMap::new();

    for path in inputs {
        let mut doc = Document::load(path)?;
        doc.renumber_objects_with(max_id);
        max_id = doc.max_id + 1;

        let pages = doc.get_pages();
        for page_id in pages.into_values() {
            if let Ok(page_obj) = doc.get_object(page_id) {
                ordered_pages.push((page_id, page_obj.clone()));
            }
        }
        all_objects.extend(doc.objects);
    }

    let pages_id = master.new_object_id();
    let total_pages = ordered_pages.len();
    let kids: Vec<Object> = ordered_pages
        .iter()
        .map(|(id, _)| Object::Reference(*id))
        .collect();

    master.objects.extend(all_objects);

    for (page_id, page_obj) in ordered_pages {
        if let Ok(dict) = page_obj.as_dict() {
            let mut updated = dict.clone();
            updated.set("Parent", pages_id);
            master.objects.insert(page_id, Object::Dictionary(updated));
        } else {
            master.objects.insert(page_id, page_obj);
        }
    }

    master.objects.insert(
        pages_id,
        Object::Dictionary(dictionary! {
            "Type" => "Pages",
            "Kids" => kids,
            "Count" => total_pages as i64,
        }),
    );

    let catalog_id = master.add_object(dictionary! {
        "Type" => "Catalog",
        "Pages" => pages_id,
    });
    master.trailer.set("Root", catalog_id);
    master.max_id = master.objects.len() as u32;
    master.renumber_objects();
    master.compress();
    master.save(output)?;

    Ok(MergeSummary {
        output_path: output.to_path_buf(),
        source_files: inputs.len(),
        total_pages,
    })
}

/// Extracts specific 1-based pages from `input` into a new PDF at `output`.
pub fn extract_pages(input: &Path, output: &Path, pages: &[u32]) -> Result<usize, StructError> {
    if pages.is_empty() {
        return Err(StructError::EmptyInput);
    }

    let mut doc = Document::load(input)?;
    let all_pages = doc.get_pages();
    let total = all_pages.len();

    for &page in pages {
        if !all_pages.contains_key(&page) {
            return Err(StructError::PageNotFound { page, total });
        }
    }

    let to_delete: Vec<u32> = all_pages
        .keys()
        .copied()
        .filter(|p| !pages.contains(p))
        .collect();
    doc.delete_pages(&to_delete);
    doc.prune_objects();
    doc.compress();
    doc.save(output)?;

    Ok(pages.len())
}

/// Permanently rotates the specified 1-based pages (or all pages if `pages` is empty) by `degrees`.
pub fn rotate_pages(
    input: &Path,
    output: &Path,
    pages: &[u32],
    degrees: i64,
) -> Result<usize, StructError> {
    let mut doc = Document::load(input)?;
    let all_pages = doc.get_pages();
    let total = all_pages.len();

    let targets: Vec<(u32, ObjectId)> = if pages.is_empty() {
        all_pages.into_iter().collect()
    } else {
        let mut selected = Vec::with_capacity(pages.len());
        for &p in pages {
            let id = all_pages
                .get(&p)
                .copied()
                .ok_or(StructError::PageNotFound { page: p, total })?;
            selected.push((p, id));
        }
        selected
    };

    let mut rotated = 0_usize;
    for (_, page_id) in targets {
        let dict = doc
            .get_object_mut(page_id)?
            .as_dict_mut()
            .map_err(|_| StructError::InvalidStructure("page object is not a dictionary".into()))?;
        let current = dict
            .get(b"Rotate")
            .ok()
            .and_then(|o| o.as_i64().ok())
            .unwrap_or(0);
        let next = (current + degrees).rem_euclid(360);
        dict.set("Rotate", next);
        rotated += 1;
    }

    doc.save(output)?;
    Ok(rotated)
}

/// Generates a clean multi-page sample PDF in pure Rust (ideal for testing and demos).
pub fn create_sample_pdf(output: &Path, num_pages: usize, title: &str) -> Result<(), StructError> {
    let mut doc = Document::with_version("1.5");
    let pages_id = doc.new_object_id();
    let font_bold_id = doc.add_object(dictionary! {
        "Type" => "Font",
        "Subtype" => "Type1",
        "BaseFont" => "Helvetica-Bold",
    });
    let font_regular_id = doc.add_object(dictionary! {
        "Type" => "Font",
        "Subtype" => "Type1",
        "BaseFont" => "Helvetica",
    });
    let resources_id = doc.add_object(dictionary! {
        "Font" => dictionary! {
            "F1" => font_bold_id,
            "F2" => font_regular_id,
        },
    });

    let mut kids = Vec::with_capacity(num_pages);
    for idx in 0..num_pages {
        let page_num = idx + 1;
        let content = Content {
            operations: vec![
                // Outer page margin frame
                Operation::new("q", vec![]),
                Operation::new("RG", vec![0.82.into(), 0.84.into(), 0.88.into()]),
                Operation::new("w", vec![1.into()]),
                Operation::new("re", vec![48.into(), 48.into(), 499.into(), 746.into()]),
                Operation::new("S", vec![]),
                // Top accent banner (burnt rust-orange #D9532F)
                Operation::new("rg", vec![0.85.into(), 0.33.into(), 0.18.into()]),
                Operation::new("re", vec![48.into(), 730.into(), 499.into(), 64.into()]),
                Operation::new("f", vec![]),
                Operation::new("Q", vec![]),
                // Banner title text (white)
                Operation::new("BT", vec![]),
                Operation::new("rg", vec![1.into(), 1.into(), 1.into()]),
                Operation::new("Tf", vec!["F1".into(), 20.into()]),
                Operation::new("Td", vec![68.into(), 754.into()]),
                Operation::new(
                    "Tj",
                    vec![Object::string_literal(format!(
                        "{title} - Pagina {page_num} di {num_pages}"
                    ))],
                ),
                Operation::new("ET", vec![]),
                // Main body heading & paragraphs
                Operation::new("BT", vec![]),
                Operation::new("rg", vec![0.12.into(), 0.15.into(), 0.20.into()]),
                Operation::new("Tf", vec!["F1".into(), 15.into()]),
                Operation::new("Td", vec![68.into(), 680.into()]),
                Operation::new(
                    "Tj",
                    vec![Object::string_literal(format!(
                        "Sezione {page_num}.0 - Architettura e Prestazioni Native in Rust"
                    ))],
                ),
                Operation::new("Tf", vec!["F2".into(), 12.into()]),
                Operation::new("Td", vec![0.into(), (-28).into()]),
                Operation::new(
                    "Tj",
                    vec![Object::string_literal(
                        "Questo documento PDF multipagina e' stato generato interamente in Rust.",
                    )],
                ),
                Operation::new("Td", vec![0.into(), (-20).into()]),
                Operation::new(
                    "Tj",
                    vec![Object::string_literal(
                        "Il rendering pixel-perfect ad alta risoluzione e' eseguito dal motore PDFium.",
                    )],
                ),
                Operation::new("Td", vec![0.into(), (-32).into()]),
                Operation::new("Tf", vec!["F1".into(), 13.into()]),
                Operation::new(
                    "Tj",
                    vec![Object::string_literal(
                        "Funzionalita' attive in questa vista:",
                    )],
                ),
                Operation::new("Tf", vec!["F2".into(), 12.into()]),
                Operation::new("Td", vec![14.into(), (-22).into()]),
                Operation::new(
                    "Tj",
                    vec![Object::string_literal(
                        "- Scorrimento continuo verticale di tutte le pagine (stile Adobe Acrobat)",
                    )],
                ),
                Operation::new("Td", vec![0.into(), (-18).into()]),
                Operation::new(
                    "Tj",
                    vec![Object::string_literal(
                        "- Zoom nitido ricalcolato in tempo reale con campionamento vettoriale",
                    )],
                ),
                Operation::new("Td", vec![0.into(), (-18).into()]),
                Operation::new(
                    "Tj",
                    vec![Object::string_literal(
                        "- Rotazione vista con supporto completo Undo / Redo (Command Pattern)",
                    )],
                ),
                Operation::new("Td", vec![(-14).into(), (-480).into()]),
                Operation::new("Tf", vec!["F2".into(), 10.into()]),
                Operation::new("rg", vec![0.45.into(), 0.48.into(), 0.54.into()]),
                Operation::new(
                    "Tj",
                    vec![Object::string_literal(format!(
                        "FerroPDF Open-Source Document Engine  |  Pagina {page_num} / {num_pages}"
                    ))],
                ),
                Operation::new("ET", vec![]),
            ],
        };
        let content_bytes = content.encode()?;
        let content_id = doc.add_object(Stream::new(dictionary! {}, content_bytes));
        let page_id = doc.add_object(dictionary! {
            "Type" => "Page",
            "Parent" => pages_id,
            "MediaBox" => vec![0.into(), 0.into(), 595.into(), 842.into()],
            "Contents" => content_id,
            "Resources" => resources_id,
        });
        kids.push(Object::Reference(page_id));
    }

    doc.objects.insert(
        pages_id,
        Object::Dictionary(dictionary! {
            "Type" => "Pages",
            "Kids" => kids,
            "Count" => num_pages as i64,
        }),
    );

    let info_id = doc.add_object(dictionary! {
        "Title" => Object::string_literal(title),
        "Producer" => Object::string_literal("FerroPDF"),
    });
    let catalog_id = doc.add_object(dictionary! {
        "Type" => "Catalog",
        "Pages" => pages_id,
    });
    doc.trailer.set("Root", catalog_id);
    doc.trailer.set("Info", info_id);
    doc.compress();
    doc.save(output)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path(name: &str) -> PathBuf {
        let mut p = std::env::temp_dir();
        p.push(format!("ferropdf_test_{}_{name}", std::process::id()));
        p
    }

    #[test]
    fn sample_inspect_merge_extract_and_rotate() {
        let pdf_a = temp_path("a.pdf");
        let pdf_b = temp_path("b.pdf");
        let merged = temp_path("merged.pdf");
        let extracted = temp_path("extracted.pdf");
        let rotated = temp_path("rotated.pdf");

        create_sample_pdf(&pdf_a, 2, "Doc A").expect("create a");
        create_sample_pdf(&pdf_b, 3, "Doc B").expect("create b");

        let info_a = inspect_pdf(&pdf_a).expect("inspect a");
        assert_eq!(info_a.page_count, 2);
        assert_eq!(info_a.metadata.title.as_deref(), Some("Doc A"));

        let summary = merge_pdfs(&[pdf_a.clone(), pdf_b.clone()], &merged).expect("merge");
        assert_eq!(summary.total_pages, 5);
        assert_eq!(inspect_pdf(&merged).expect("inspect merged").page_count, 5);

        let count = extract_pages(&merged, &extracted, &[2, 4]).expect("extract");
        assert_eq!(count, 2);
        assert_eq!(
            inspect_pdf(&extracted)
                .expect("inspect extracted")
                .page_count,
            2
        );

        let rot_count = rotate_pages(&extracted, &rotated, &[1], 90).expect("rotate");
        assert_eq!(rot_count, 1);

        let rot_doc = Document::load(&rotated).expect("load rotated");
        let first_page_id = *rot_doc.get_pages().get(&1).expect("page 1");
        let rot_val = rot_doc
            .get_object(first_page_id)
            .expect("page obj")
            .as_dict()
            .expect("dict")
            .get(b"Rotate")
            .expect("rotate key")
            .as_i64()
            .expect("i64");
        assert_eq!(rot_val, 90);

        for path in [pdf_a, pdf_b, merged, extracted, rotated] {
            let _ = std::fs::remove_file(path);
        }
    }
}
