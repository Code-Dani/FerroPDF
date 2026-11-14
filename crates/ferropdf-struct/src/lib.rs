//! Pure-Rust structural PDF manipulation built on `lopdf`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use ferropdf_core::{
    AnnotationKind, DetectedFormField, DocumentMetadata, FormFieldKind, PageAnnotation,
};
use lopdf::content::{Content, Operation};
use lopdf::{Dictionary, Document, Object, ObjectId, Stream, dictionary};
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
        max_id = doc.max_id.saturating_add(1);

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

/// Encodes a UTF-8 string into Windows-1252 (`WinAnsiEncoding`) bytes so Type1 PDF fonts
/// render European accented characters (e.g. `à è é ì ò ù`) accurately.
fn to_winansi_bytes(text: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len());
    for ch in text.chars() {
        let b = match ch {
            '\u{00}'..='\u{7F}' => ch as u8,
            '\u{A0}'..='\u{FF}' => ch as u8,
            '€' => 0x80,
            '‚' => 0x82,
            'ƒ' => 0x83,
            '„' => 0x84,
            '…' => 0x85,
            '†' => 0x86,
            '‡' => 0x87,
            'ˆ' => 0x88,
            '‰' => 0x89,
            'Š' => 0x8A,
            '‹' => 0x8B,
            'Œ' => 0x8C,
            'Ž' => 0x8E,
            '\u{2018}' => 0x91,
            '\u{2019}' => 0x92,
            '\u{201C}' => 0x93,
            '\u{201D}' => 0x94,
            '•' => 0x95,
            '–' => 0x96,
            '—' => 0x97,
            '˜' => 0x98,
            '™' => 0x99,
            'š' => 0x9A,
            '›' => 0x9B,
            'œ' => 0x9C,
            'ž' => 0x9E,
            'Ÿ' => 0x9F,
            _ => b'?',
        };
        out.push(b);
    }
    out
}

/// Permanently writes page annotations (drawings, highlights, sticky notes, text),
/// filled form fields, and view rotations into a PDF document and saves it to `output`.
pub fn apply_annotations_to_pdf(
    input: &Path,
    output: &Path,
    annotations: &[PageAnnotation],
    filled_forms: &[(DetectedFormField, String)],
    page_rotations: &[u16],
) -> Result<usize, StructError> {
    let mut doc = Document::load(input)?;
    let all_pages = doc.get_pages();

    let font_reg = doc.add_object(dictionary! {
        "Type" => "Font",
        "Subtype" => "Type1",
        "BaseFont" => "Helvetica",
        "Encoding" => "WinAnsiEncoding",
    });
    let font_bold = doc.add_object(dictionary! {
        "Type" => "Font",
        "Subtype" => "Type1",
        "BaseFont" => "Helvetica-Bold",
        "Encoding" => "WinAnsiEncoding",
    });

    let mut applied_count = 0_usize;

    for (page_num_1based, page_id) in all_pages {
        let page_idx = (page_num_1based as usize).saturating_sub(1);

        if let Some(&rot_deg) = page_rotations.get(page_idx)
            && rot_deg % 360 != 0
            && let Ok(page_obj) = doc.get_object_mut(page_id)
            && let Ok(dict) = page_obj.as_dict_mut()
        {
            let current = dict
                .get(b"Rotate")
                .ok()
                .and_then(|o| o.as_i64().ok())
                .unwrap_or(0);
            let next = (current + i64::from(rot_deg)).rem_euclid(360);
            dict.set("Rotate", next);
        }

        let page_annots: Vec<&PageAnnotation> = annotations
            .iter()
            .filter(|a| a.page_index == page_idx)
            .collect();
        let page_forms: Vec<(&DetectedFormField, &str)> = filled_forms
            .iter()
            .filter(|(f, val)| f.page_index == page_idx && !val.trim().is_empty())
            .map(|(f, val)| (f, val.as_str()))
            .collect();

        if page_annots.is_empty() && page_forms.is_empty() {
            continue;
        }

        let (mx0, my0, mx1, my1) = get_page_media_box(&doc, page_id);
        let pw = (mx1 - mx0).max(1.0);
        let ph = (my1 - my0).max(1.0);

        ensure_page_fonts(&mut doc, page_id, font_reg, font_bold);

        let mut ops: Vec<Operation> = Vec::new();
        let mut pdf_annot_ids: Vec<Object> = Vec::new();

        for ann in page_annots {
            applied_count += 1;
            match &ann.kind {
                AnnotationKind::Ink {
                    points,
                    color,
                    thickness_pt,
                } => {
                    if points.is_empty() {
                        continue;
                    }
                    let (r, g, b) = color.rgb_f32();
                    ops.push(Operation::new("q", vec![]));
                    ops.push(Operation::new("RG", vec![r.into(), g.into(), b.into()]));
                    ops.push(Operation::new("w", vec![(*thickness_pt).into()]));
                    ops.push(Operation::new("J", vec![1.into()]));
                    ops.push(Operation::new("j", vec![1.into()]));

                    let first = points[0];
                    let fx = mx0 + first.x * pw;
                    let fy = my0 + (1.0 - first.y) * ph;
                    ops.push(Operation::new("m", vec![fx.into(), fy.into()]));

                    for pt in points.iter().skip(1) {
                        let px = mx0 + pt.x * pw;
                        let py = my0 + (1.0 - pt.y) * ph;
                        ops.push(Operation::new("l", vec![px.into(), py.into()]));
                    }
                    if points.len() == 1 {
                        ops.push(Operation::new("l", vec![(fx + 0.5).into(), fy.into()]));
                    }
                    ops.push(Operation::new("S", vec![]));
                    ops.push(Operation::new("Q", vec![]));
                }
                AnnotationKind::Highlight { rects, color } => {
                    if rects.is_empty() {
                        continue;
                    }
                    let (r, g, b) = color.rgb_f32();
                    let mut ux0 = f32::MAX;
                    let mut uy0 = f32::MAX;
                    let mut ux1 = f32::MIN;
                    let mut uy1 = f32::MIN;
                    let mut quad_points: Vec<Object> = Vec::with_capacity(rects.len() * 8);

                    for rect in rects {
                        let rx0 = mx0 + rect.x0 * pw;
                        let rx1 = mx0 + rect.x1 * pw;
                        let ry0 = my0 + (1.0 - rect.y1) * ph;
                        let ry1 = my0 + (1.0 - rect.y0) * ph;
                        ux0 = ux0.min(rx0);
                        uy0 = uy0.min(ry0);
                        ux1 = ux1.max(rx1);
                        uy1 = uy1.max(ry1);

                        quad_points.extend([
                            rx0.into(),
                            ry1.into(),
                            rx1.into(),
                            ry1.into(),
                            rx0.into(),
                            ry0.into(),
                            rx1.into(),
                            ry0.into(),
                        ]);
                    }

                    let annot_id = doc.add_object(dictionary! {
                        "Type" => "Annot",
                        "Subtype" => "Highlight",
                        "Rect" => vec![ux0.into(), uy0.into(), ux1.into(), uy1.into()],
                        "QuadPoints" => quad_points,
                        "C" => vec![r.into(), g.into(), b.into()],
                        "CA" => 0.45_f32,
                        "F" => 4_i64,
                    });
                    pdf_annot_ids.push(Object::Reference(annot_id));
                }
                AnnotationKind::StickyNote { pos, text, color } => {
                    let (r, g, b) = color.rgb_f32();
                    let nx = (mx0 + pos.x * pw).min(mx1 - 165.0).max(mx0 + 8.0);
                    let ny = (my0 + (1.0 - pos.y) * ph).min(my1 - 12.0).max(my0 + 54.0);
                    let box_w = 158.0_f32;
                    let box_h = 44.0_f32;
                    let by0 = ny - box_h;

                    ops.push(Operation::new("q", vec![]));
                    ops.push(Operation::new(
                        "rg",
                        vec![1.0.into(), 0.97.into(), 0.72.into()],
                    ));
                    ops.push(Operation::new("RG", vec![r.into(), g.into(), b.into()]));
                    ops.push(Operation::new("w", vec![1.0.into()]));
                    ops.push(Operation::new(
                        "re",
                        vec![nx.into(), by0.into(), box_w.into(), box_h.into()],
                    ));
                    ops.push(Operation::new("B", vec![]));

                    ops.push(Operation::new("rg", vec![r.into(), g.into(), b.into()]));
                    ops.push(Operation::new(
                        "re",
                        vec![nx.into(), (ny - 13.0).into(), box_w.into(), 13.0.into()],
                    ));
                    ops.push(Operation::new("f", vec![]));
                    ops.push(Operation::new("Q", vec![]));

                    ops.push(Operation::new("BT", vec![]));
                    ops.push(Operation::new(
                        "rg",
                        vec![1.0.into(), 1.0.into(), 1.0.into()],
                    ));
                    ops.push(Operation::new("Tf", vec!["F_FP_Bld".into(), 8.into()]));
                    ops.push(Operation::new(
                        "Td",
                        vec![(nx + 6.0).into(), (ny - 10.0).into()],
                    ));
                    ops.push(Operation::new("Tj", vec![Object::string_literal("NOTA")]));
                    ops.push(Operation::new("ET", vec![]));

                    let snippet: String = text.chars().take(34).collect();
                    ops.push(Operation::new("BT", vec![]));
                    ops.push(Operation::new(
                        "rg",
                        vec![0.12.into(), 0.14.into(), 0.18.into()],
                    ));
                    ops.push(Operation::new("Tf", vec!["F_FP_Reg".into(), 9.5.into()]));
                    ops.push(Operation::new(
                        "Td",
                        vec![(nx + 6.0).into(), (ny - 28.0).into()],
                    ));
                    ops.push(Operation::new(
                        "Tj",
                        vec![Object::string_literal(to_winansi_bytes(&snippet))],
                    ));
                    ops.push(Operation::new("ET", vec![]));

                    let annot_id = doc.add_object(dictionary! {
                        "Type" => "Annot",
                        "Subtype" => "Text",
                        "Name" => "Comment",
                        "Rect" => vec![nx.into(), by0.into(), (nx + 24.0).into(), ny.into()],
                        "Contents" => Object::string_literal(to_winansi_bytes(text.as_str())),
                        "C" => vec![r.into(), g.into(), b.into()],
                        "F" => 4_i64,
                    });
                    pdf_annot_ids.push(Object::Reference(annot_id));
                }
                AnnotationKind::TextBox {
                    pos,
                    text,
                    font_size_pt,
                    color,
                } => {
                    let (r, g, b) = color.rgb_f32();
                    let tx = mx0 + pos.x * pw;
                    let ty = my0 + (1.0 - pos.y) * ph;
                    ops.push(Operation::new("q", vec![]));
                    ops.push(Operation::new("BT", vec![]));
                    ops.push(Operation::new("rg", vec![r.into(), g.into(), b.into()]));
                    ops.push(Operation::new(
                        "Tf",
                        vec!["F_FP_Reg".into(), (*font_size_pt).into()],
                    ));
                    ops.push(Operation::new("Td", vec![tx.into(), ty.into()]));
                    ops.push(Operation::new(
                        "Tj",
                        vec![Object::string_literal(to_winansi_bytes(text.as_str()))],
                    ));
                    ops.push(Operation::new("ET", vec![]));
                    ops.push(Operation::new("Q", vec![]));
                }
            }
        }

        for (field, value) in page_forms {
            applied_count += 1;
            let fx0 = mx0 + field.rect.x0 * pw;
            let fx1 = mx0 + field.rect.x1 * pw;
            let fy0 = my0 + (1.0 - field.rect.y1) * ph;
            let fy1 = my0 + (1.0 - field.rect.y0) * ph;
            let box_w = (fx1 - fx0).max(4.0);
            let box_h = (fy1 - fy0).max(4.0);

            match field.kind {
                FormFieldKind::Text => {
                    let font_pt = (box_h * 0.68).clamp(8.0, 14.0);
                    let baseline_y = fy0 + ((box_h - font_pt) * 0.35).max(1.5);
                    ops.push(Operation::new("q", vec![]));
                    ops.push(Operation::new("BT", vec![]));
                    ops.push(Operation::new(
                        "rg",
                        vec![0.07.into(), 0.09.into(), 0.14.into()],
                    ));
                    ops.push(Operation::new(
                        "Tf",
                        vec!["F_FP_Reg".into(), font_pt.into()],
                    ));
                    ops.push(Operation::new(
                        "Td",
                        vec![(fx0 + 2.5).into(), baseline_y.into()],
                    ));
                    ops.push(Operation::new(
                        "Tj",
                        vec![Object::string_literal(to_winansi_bytes(value))],
                    ));
                    ops.push(Operation::new("ET", vec![]));
                    ops.push(Operation::new("Q", vec![]));
                }
                FormFieldKind::Checkbox => {
                    if matches!(value, "true" | "Yes" | "1" | "X") {
                        ops.push(Operation::new("q", vec![]));
                        ops.push(Operation::new(
                            "RG",
                            vec![0.08.into(), 0.28.into(), 0.72.into()],
                        ));
                        ops.push(Operation::new(
                            "w",
                            vec![(box_w.min(box_h) * 0.16).clamp(1.2, 2.5).into()],
                        ));
                        ops.push(Operation::new("J", vec![1.into()]));
                        ops.push(Operation::new("j", vec![1.into()]));
                        ops.push(Operation::new(
                            "m",
                            vec![(fx0 + box_w * 0.20).into(), (fy0 + box_h * 0.48).into()],
                        ));
                        ops.push(Operation::new(
                            "l",
                            vec![(fx0 + box_w * 0.42).into(), (fy0 + box_h * 0.24).into()],
                        ));
                        ops.push(Operation::new(
                            "l",
                            vec![(fx0 + box_w * 0.82).into(), (fy0 + box_h * 0.78).into()],
                        ));
                        ops.push(Operation::new("S", vec![]));
                        ops.push(Operation::new("Q", vec![]));
                    }
                }
            }
        }

        if !ops.is_empty() {
            let pre_stream_id = doc.add_object(Stream::new(dictionary! {}, b"q\n".to_vec()));
            let mut post_bytes = b"Q\nq\n".to_vec();
            let encoded = Content { operations: ops }.encode()?;
            post_bytes.extend_from_slice(&encoded);
            post_bytes.extend_from_slice(b"\nQ\n");
            let post_stream_id = doc.add_object(Stream::new(dictionary! {}, post_bytes));

            let mut new_contents = vec![Object::Reference(pre_stream_id)];
            if let Ok(page_obj) = doc.get_object(page_id)
                && let Ok(dict) = page_obj.as_dict()
                && let Ok(existing) = dict.get(b"Contents")
            {
                match existing {
                    Object::Reference(id) => new_contents.push(Object::Reference(*id)),
                    Object::Array(arr) => new_contents.extend(arr.iter().cloned()),
                    _ => {}
                }
            }
            new_contents.push(Object::Reference(post_stream_id));

            if let Ok(page_obj) = doc.get_object_mut(page_id)
                && let Ok(dict) = page_obj.as_dict_mut()
            {
                dict.set("Contents", Object::Array(new_contents));
            }
        }

        if !pdf_annot_ids.is_empty() {
            let mut combined_annots: Vec<Object> = Vec::new();
            if let Ok(page_obj) = doc.get_object(page_id)
                && let Ok(dict) = page_obj.as_dict()
                && let Ok(existing_annots) = dict.get(b"Annots")
            {
                match existing_annots {
                    Object::Array(arr) => combined_annots.extend(arr.iter().cloned()),
                    Object::Reference(ref_id) => {
                        if let Ok(Object::Array(arr)) = doc.get_object(*ref_id) {
                            combined_annots.extend(arr.iter().cloned());
                        }
                    }
                    _ => {}
                }
            }
            combined_annots.extend(pdf_annot_ids);
            if let Ok(page_obj) = doc.get_object_mut(page_id)
                && let Ok(dict) = page_obj.as_dict_mut()
            {
                dict.set("Annots", Object::Array(combined_annots));
            }
        }
    }

    doc.compress();
    doc.save(output)?;
    Ok(applied_count)
}

fn get_page_media_box(doc: &Document, page_id: ObjectId) -> (f32, f32, f32, f32) {
    let mut current_id = Some(page_id);
    for _ in 0..8 {
        let Some(id) = current_id else {
            break;
        };
        let Ok(obj) = doc.get_object(id) else {
            break;
        };
        let Ok(dict) = obj.as_dict() else {
            break;
        };
        if let Ok(Object::Array(arr)) = dict.get(b"MediaBox")
            && arr.len() >= 4
        {
            let x0 = obj_to_f32(&arr[0]).unwrap_or(0.0);
            let y0 = obj_to_f32(&arr[1]).unwrap_or(0.0);
            let x1 = obj_to_f32(&arr[2]).unwrap_or(595.0);
            let y1 = obj_to_f32(&arr[3]).unwrap_or(842.0);
            return (x0, y0, x1, y1);
        }
        current_id = dict.get(b"Parent").ok().and_then(|o| o.as_reference().ok());
    }
    (0.0, 0.0, 595.0, 842.0)
}

fn obj_to_f32(obj: &Object) -> Option<f32> {
    match obj {
        Object::Integer(i) => Some(*i as f32),
        Object::Real(f) => Some(*f),
        _ => None,
    }
}

fn ensure_page_fonts(
    doc: &mut Document,
    page_id: ObjectId,
    font_reg: ObjectId,
    font_bold: ObjectId,
) {
    let mut res_dict = Dictionary::new();
    let mut current_id = Some(page_id);
    for _ in 0..8 {
        let Some(id) = current_id else {
            break;
        };
        let Ok(obj) = doc.get_object(id) else {
            break;
        };
        let Ok(dict) = obj.as_dict() else {
            break;
        };
        if let Ok(res_obj) = dict.get(b"Resources") {
            match res_obj {
                Object::Dictionary(d) => {
                    res_dict = d.clone();
                    break;
                }
                Object::Reference(r_id) => {
                    if let Ok(Object::Dictionary(d)) = doc.get_object(*r_id) {
                        res_dict = d.clone();
                        break;
                    }
                }
                _ => {}
            }
        }
        current_id = dict.get(b"Parent").ok().and_then(|o| o.as_reference().ok());
    }

    let mut font_dict = match res_dict.get(b"Font") {
        Ok(Object::Dictionary(d)) => d.clone(),
        Ok(Object::Reference(f_id)) => doc
            .get_object(*f_id)
            .ok()
            .and_then(|o| o.as_dict().ok())
            .cloned()
            .unwrap_or_default(),
        _ => Dictionary::new(),
    };

    font_dict.set("F_FP_Reg", font_reg);
    font_dict.set("F_FP_Bld", font_bold);
    res_dict.set("Font", Object::Dictionary(font_dict));

    let new_res_id = doc.add_object(Object::Dictionary(res_dict));
    if let Ok(page_obj) = doc.get_object_mut(page_id)
        && let Ok(dict) = page_obj.as_dict_mut()
    {
        dict.set("Resources", new_res_id);
    }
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

    #[test]
    fn apply_all_annotation_types_and_verify() {
        use ferropdf_core::{AnnotationColor, NormalizedPoint, NormalizedRect};

        let src = temp_path("annot_src.pdf");
        let dst = temp_path("annot_dst.pdf");
        create_sample_pdf(&src, 2, "Annot Test").expect("create sample");

        let annotations = vec![
            PageAnnotation {
                id: 1,
                page_index: 0,
                kind: AnnotationKind::Ink {
                    points: vec![
                        NormalizedPoint::clamped(0.1, 0.1),
                        NormalizedPoint::clamped(0.3, 0.2),
                    ],
                    color: AnnotationColor::Red,
                    thickness_pt: 2.5,
                },
            },
            PageAnnotation {
                id: 2,
                page_index: 0,
                kind: AnnotationKind::Highlight {
                    rects: vec![NormalizedRect::new(0.1, 0.3, 0.5, 0.34)],
                    color: AnnotationColor::Yellow,
                },
            },
            PageAnnotation {
                id: 3,
                page_index: 0,
                kind: AnnotationKind::StickyNote {
                    pos: NormalizedPoint::clamped(0.6, 0.2),
                    text: "Revisionare questo paragrafo".to_owned(),
                    color: AnnotationColor::Yellow,
                },
            },
            PageAnnotation {
                id: 4,
                page_index: 0,
                kind: AnnotationKind::TextBox {
                    pos: NormalizedPoint::clamped(0.15, 0.5),
                    text: "Testo aggiunto in FerroPDF".to_owned(),
                    font_size_pt: 14.0,
                    color: AnnotationColor::Blue,
                },
            },
        ];

        let forms = vec![(
            DetectedFormField {
                id: "p1_f0".to_owned(),
                page_index: 1,
                label: "Nome".to_owned(),
                kind: FormFieldKind::Text,
                rect: NormalizedRect::new(0.2, 0.6, 0.5, 0.64),
                is_acroform: false,
                initial_value: String::new(),
            },
            "Mario Rossi".to_owned(),
        )];

        let count = apply_annotations_to_pdf(&src, &dst, &annotations, &forms, &[0, 0])
            .expect("apply annotations");
        assert_eq!(count, 5);

        let info = inspect_pdf(&dst).expect("inspect annotated pdf");
        assert_eq!(info.page_count, 2);

        let _ = std::fs::remove_file(src);
        let _ = std::fs::remove_file(dst);
    }
}
