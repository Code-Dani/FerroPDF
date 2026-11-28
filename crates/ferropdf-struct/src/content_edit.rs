//! Content stream surgery for M4 (text block replacement & true irreversible redaction)
//! and M6 (invisible searchable OCR text layer injection).

use std::collections::HashMap;
use std::io::Cursor;
use std::path::Path;

use ferropdf_core::{AnnotationColor, NormalizedRect, OcrPageResult};
use image::codecs::jpeg::JpegEncoder;
use image::{DynamicImage, GrayImage, RgbImage};
use lopdf::content::{Content, Operation};
use lopdf::{Dictionary, Document, Object, ObjectId, Stream, dictionary};

use crate::security::{SanitizeOptions, sanitize_document};
use crate::{StructError, ensure_page_fonts, get_page_media_box, obj_to_f32, to_winansi_bytes};

/// Summary returned after applying irreversible redactions.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RedactionSummary {
    pub regions_redacted: usize,
    pub text_ops_stripped: usize,
    pub images_scrubbed: usize,
    pub annotations_removed: usize,
}

/// A PDF-space axis-aligned rectangle `(x0, y0, x1, y1)` with bottom-left origin.
#[derive(Debug, Clone, Copy)]
struct PdfBox {
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
}

impl PdfBox {
    fn from_normalized(r: NormalizedRect, media: (f32, f32, f32, f32)) -> Self {
        let (mx0, my0, mx1, my1) = media;
        let pw = (mx1 - mx0).max(1.0);
        let ph = (my1 - my0).max(1.0);
        Self {
            x0: mx0 + r.x0 * pw,
            x1: mx0 + r.x1 * pw,
            y0: my0 + (1.0 - r.y1) * ph,
            y1: my0 + (1.0 - r.y0) * ph,
        }
    }

    fn intersects(self, other: Self, pad: f32) -> bool {
        self.x0 - pad <= other.x1
            && self.x1 + pad >= other.x0
            && self.y0 - pad <= other.y1
            && self.y1 + pad >= other.y0
    }

    fn width(self) -> f32 {
        (self.x1 - self.x0).max(0.0)
    }

    fn height(self) -> f32 {
        (self.y1 - self.y0).max(0.0)
    }
}

#[derive(Debug, Clone, Copy)]
struct GState {
    ctm: [f32; 6],
    font_size: f32,
}

impl Default for GState {
    fn default() -> Self {
        Self {
            ctm: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
            font_size: 12.0,
        }
    }
}

fn mat_mul(a: [f32; 6], b: [f32; 6]) -> [f32; 6] {
    // Column-vector affine transform: apply `b` then `a` (PDF order: CTM * M).
    [
        a[0] * b[0] + a[2] * b[1],
        a[1] * b[0] + a[3] * b[1],
        a[0] * b[2] + a[2] * b[3],
        a[1] * b[2] + a[3] * b[3],
        a[0] * b[4] + a[2] * b[5] + a[4],
        a[1] * b[4] + a[3] * b[5] + a[5],
    ]
}

fn transform_pt(m: [f32; 6], x: f32, y: f32) -> (f32, f32) {
    (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5])
}

fn op_f32(op: &Operation, idx: usize) -> Option<f32> {
    op.operands.get(idx).and_then(obj_to_f32)
}

fn count_text_chars(op: &Operation) -> usize {
    match op.operator.as_str() {
        "Tj" | "'" => op
            .operands
            .first()
            .and_then(|o| o.as_str().ok())
            .map_or(1, <[u8]>::len),
        "\"" => op
            .operands
            .get(2)
            .and_then(|o| o.as_str().ok())
            .map_or(1, <[u8]>::len),
        "TJ" => {
            let Some(Object::Array(arr)) = op.operands.first() else {
                return 1;
            };
            arr.iter()
                .filter_map(|o| o.as_str().ok())
                .map(<[u8]>::len)
                .sum::<usize>()
                .max(1)
        }
        _ => 1,
    }
}

/// Strips text-showing operators intersecting `removal_boxes` from a page's content stream,
/// and optionally collects image XObject placements `(xobj_name, pdf_box)` that intersect
/// `scrub_image_boxes`.
fn rewrite_page_content_removing_regions(
    doc: &mut Document,
    page_id: ObjectId,
    removal_boxes: &[PdfBox],
    scrub_images: bool,
) -> Result<(usize, usize), StructError> {
    let raw_bytes = doc.get_page_content(page_id);
    if raw_bytes.is_empty() {
        return Ok((0, 0));
    }
    let content = Content::decode(&raw_bytes)?;

    let mut stack: Vec<GState> = Vec::new();
    let mut gs = GState::default();
    let mut tm = [1.0_f32, 0.0, 0.0, 1.0, 0.0, 0.0];
    let mut tlm = tm;
    let mut tl = 0.0_f32;

    let mut out_ops: Vec<Operation> = Vec::with_capacity(content.operations.len());
    let mut stripped_text_ops = 0_usize;
    let mut image_hits: Vec<(Vec<u8>, PdfBox)> = Vec::new();

    for op in content.operations {
        match op.operator.as_str() {
            "q" => {
                stack.push(gs);
                out_ops.push(op);
            }
            "Q" => {
                if let Some(prev) = stack.pop() {
                    gs = prev;
                }
                out_ops.push(op);
            }
            "cm" => {
                if let (Some(a), Some(b), Some(c), Some(d), Some(e), Some(f)) = (
                    op_f32(&op, 0),
                    op_f32(&op, 1),
                    op_f32(&op, 2),
                    op_f32(&op, 3),
                    op_f32(&op, 4),
                    op_f32(&op, 5),
                ) {
                    gs.ctm = mat_mul(gs.ctm, [a, b, c, d, e, f]);
                }
                out_ops.push(op);
            }
            "BT" => {
                tm = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
                tlm = tm;
                out_ops.push(op);
            }
            "Tf" => {
                if let Some(sz) = op_f32(&op, 1) {
                    gs.font_size = sz.abs().max(1.0);
                }
                out_ops.push(op);
            }
            "TL" => {
                if let Some(leading) = op_f32(&op, 0) {
                    tl = leading;
                }
                out_ops.push(op);
            }
            "Tm" => {
                if let (Some(a), Some(b), Some(c), Some(d), Some(e), Some(f)) = (
                    op_f32(&op, 0),
                    op_f32(&op, 1),
                    op_f32(&op, 2),
                    op_f32(&op, 3),
                    op_f32(&op, 4),
                    op_f32(&op, 5),
                ) {
                    tm = [a, b, c, d, e, f];
                    tlm = tm;
                }
                out_ops.push(op);
            }
            "Td" => {
                if let (Some(tx), Some(ty)) = (op_f32(&op, 0), op_f32(&op, 1)) {
                    tlm = mat_mul(tlm, [1.0, 0.0, 0.0, 1.0, tx, ty]);
                    tm = tlm;
                }
                out_ops.push(op);
            }
            "TD" => {
                if let (Some(tx), Some(ty)) = (op_f32(&op, 0), op_f32(&op, 1)) {
                    tl = -ty;
                    tlm = mat_mul(tlm, [1.0, 0.0, 0.0, 1.0, tx, ty]);
                    tm = tlm;
                }
                out_ops.push(op);
            }
            "T*" => {
                tlm = mat_mul(tlm, [1.0, 0.0, 0.0, 1.0, 0.0, -tl]);
                tm = tlm;
                out_ops.push(op);
            }
            "Tj" | "TJ" | "'" | "\"" => {
                if matches!(op.operator.as_str(), "'" | "\"") {
                    tlm = mat_mul(tlm, [1.0, 0.0, 0.0, 1.0, 0.0, -tl]);
                    tm = tlm;
                }
                let trm = mat_mul(gs.ctm, tm);
                let x0 = trm[4];
                let y0 = trm[5];
                let scale_y = trm[3].hypot(trm[2]).max(trm[0].hypot(trm[1])).max(0.1);
                let h = (scale_y * gs.font_size).clamp(5.0, 180.0);
                let n_chars = count_text_chars(&op);
                let w = (n_chars as f32 * h * 0.54).max(h * 0.65);

                let text_box = PdfBox {
                    x0,
                    y0: y0 - h * 0.25,
                    x1: x0 + w,
                    y1: y0 + h * 0.95,
                };

                let hits_any = removal_boxes.iter().any(|rb| rb.intersects(text_box, 1.5));
                if hits_any {
                    stripped_text_ops += 1;
                    // For `'` / `"`, preserve vertical line advance via `T*` without emitting text.
                    if matches!(op.operator.as_str(), "'" | "\"") {
                        out_ops.push(Operation::new("T*", vec![]));
                    }
                } else {
                    out_ops.push(op);
                }
            }
            "Do" => {
                if scrub_images && let Some(Object::Name(name)) = op.operands.first() {
                    let corners = [
                        transform_pt(gs.ctm, 0.0, 0.0),
                        transform_pt(gs.ctm, 1.0, 0.0),
                        transform_pt(gs.ctm, 0.0, 1.0),
                        transform_pt(gs.ctm, 1.0, 1.0),
                    ];
                    let ix0 = corners.iter().map(|p| p.0).fold(f32::MAX, f32::min);
                    let ix1 = corners.iter().map(|p| p.0).fold(f32::MIN, f32::max);
                    let iy0 = corners.iter().map(|p| p.1).fold(f32::MAX, f32::min);
                    let iy1 = corners.iter().map(|p| p.1).fold(f32::MIN, f32::max);
                    let img_box = PdfBox {
                        x0: ix0,
                        y0: iy0,
                        x1: ix1,
                        y1: iy1,
                    };
                    if removal_boxes.iter().any(|rb| rb.intersects(img_box, 0.5)) {
                        image_hits.push((name.clone(), img_box));
                    }
                }
                out_ops.push(op);
            }
            _ => out_ops.push(op),
        }
    }

    if stripped_text_ops > 0 {
        let encoded = Content {
            operations: out_ops,
        }
        .encode()?;
        let mut new_stream = Stream::new(dictionary! {}, encoded);
        let _ = new_stream.compress();
        let new_stream_id = doc.add_object(new_stream);
        if let Ok(page_obj) = doc.get_object_mut(page_id)
            && let Ok(dict) = page_obj.as_dict_mut()
        {
            dict.set("Contents", new_stream_id);
        }
    }

    let mut images_scrubbed = 0_usize;
    if scrub_images && !image_hits.is_empty() {
        images_scrubbed = scrub_intersecting_images(doc, page_id, &image_hits, removal_boxes);
    }

    Ok((stripped_text_ops, images_scrubbed))
}

fn scrub_intersecting_images(
    doc: &mut Document,
    page_id: ObjectId,
    image_hits: &[(Vec<u8>, PdfBox)],
    redaction_boxes: &[PdfBox],
) -> usize {
    let xobjects = collect_page_xobjects(doc, page_id);
    let mut scrubbed = 0_usize;

    for (name, img_box) in image_hits {
        let Some(&orig_id) = xobjects.get(name) else {
            continue;
        };
        let Ok(Object::Stream(orig_stream)) = doc.get_object(orig_id) else {
            continue;
        };
        let is_image = orig_stream
            .dict
            .get(b"Subtype")
            .ok()
            .and_then(|o| o.as_name().ok())
            == Some(b"Image".as_slice());
        if !is_image {
            continue;
        }

        let mut cloned_stream = orig_stream.clone();
        if scrub_image_stream_pixels(&mut cloned_stream, *img_box, redaction_boxes) {
            let new_id = doc.add_object(Object::Stream(cloned_stream));
            replace_page_xobject_ref(doc, page_id, name, new_id);
            scrubbed += 1;
        }
    }
    scrubbed
}

fn collect_page_xobjects(doc: &Document, page_id: ObjectId) -> HashMap<Vec<u8>, ObjectId> {
    let mut map = HashMap::new();
    let mut current_id = Some(page_id);
    for _ in 0..8 {
        let Some(id) = current_id else {
            break;
        };
        let Ok(dict) = doc.get_dictionary(id) else {
            break;
        };
        if let Ok(res_obj) = dict.get(b"Resources") {
            let res_dict = match res_obj {
                Object::Dictionary(d) => Some(d),
                Object::Reference(r_id) => doc.get_dictionary(*r_id).ok(),
                _ => None,
            };
            if let Some(rd) = res_dict
                && let Ok(xo_obj) = rd.get(b"XObject")
            {
                let xo_dict = match xo_obj {
                    Object::Dictionary(d) => Some(d),
                    Object::Reference(x_id) => doc.get_dictionary(*x_id).ok(),
                    _ => None,
                };
                if let Some(xd) = xo_dict {
                    for (k, v) in xd.iter() {
                        if let Ok(ref_id) = v.as_reference() {
                            map.insert(k.clone(), ref_id);
                        }
                    }
                    break;
                }
            }
        }
        current_id = dict.get(b"Parent").ok().and_then(|o| o.as_reference().ok());
    }
    map
}

fn replace_page_xobject_ref(
    doc: &mut Document,
    page_id: ObjectId,
    xobj_name: &[u8],
    new_id: ObjectId,
) {
    let name_str = String::from_utf8_lossy(xobj_name).into_owned();
    crate::images_pdf::attach_page_xobject(doc, page_id, &name_str, new_id);
}

fn scrub_image_stream_pixels(
    stream: &mut Stream,
    img_box: PdfBox,
    redaction_boxes: &[PdfBox],
) -> bool {
    let iw = img_box.width();
    let ih = img_box.height();
    if iw <= 0.0 || ih <= 0.0 {
        return false;
    }

    let width = stream
        .dict
        .get(b"Width")
        .ok()
        .and_then(|o| o.as_i64().ok())
        .and_then(|v| u32::try_from(v).ok())
        .unwrap_or(0);
    let height = stream
        .dict
        .get(b"Height")
        .ok()
        .and_then(|o| o.as_i64().ok())
        .and_then(|v| u32::try_from(v).ok())
        .unwrap_or(0);
    if width == 0 || height == 0 {
        return false;
    }

    let color_space = stream
        .dict
        .get(b"ColorSpace")
        .ok()
        .and_then(|o| o.as_name().ok())
        .map(<[u8]>::to_vec);
    let is_gray = color_space.as_deref() == Some(b"DeviceGray".as_slice());

    let filter = stream
        .dict
        .get(b"Filter")
        .ok()
        .and_then(|o| o.as_name().ok())
        .map(<[u8]>::to_vec);

    let mut dyn_img = match filter.as_deref() {
        Some(b"DCTDecode") => match image::load_from_memory(&stream.content) {
            Ok(i) => i,
            Err(_) => return false,
        },
        Some(b"FlateDecode") | None => {
            let raw = match stream.decompressed_content() {
                Ok(b) => b,
                Err(_) if filter.is_none() => stream.content.clone(),
                Err(_) => return false,
            };
            if is_gray {
                match GrayImage::from_raw(width, height, raw) {
                    Some(g) => DynamicImage::ImageLuma8(g),
                    None => return false,
                }
            } else {
                match RgbImage::from_raw(width, height, raw) {
                    Some(rgb) => DynamicImage::ImageRgb8(rgb),
                    None => return false,
                }
            }
        }
        _ => return false,
    };

    let mut modified = false;
    let mut rgb = dyn_img.to_rgb8();
    let (rw, rh) = (rgb.width(), rgb.height());

    for rb in redaction_boxes {
        let ix0 = rb.x0.max(img_box.x0);
        let ix1 = rb.x1.min(img_box.x1);
        let iy0 = rb.y0.max(img_box.y0);
        let iy1 = rb.y1.min(img_box.y1);
        if ix1 <= ix0 || iy1 <= iy0 {
            continue;
        }

        // Convert PDF bottom-up coords to image top-down pixel coords.
        let px0 = (((ix0 - img_box.x0) / iw) * rw as f32)
            .floor()
            .clamp(0.0, (rw - 1) as f32) as u32;
        let px1 = (((ix1 - img_box.x0) / iw) * rw as f32)
            .ceil()
            .clamp(0.0, (rw - 1) as f32) as u32;
        let py0 = ((1.0 - (iy1 - img_box.y0) / ih) * rh as f32)
            .floor()
            .clamp(0.0, (rh - 1) as f32) as u32;
        let py1 = ((1.0 - (iy0 - img_box.y0) / ih) * rh as f32)
            .ceil()
            .clamp(0.0, (rh - 1) as f32) as u32;

        for y in py0..=py1 {
            for x in px0..=px1 {
                rgb.put_pixel(x, y, image::Rgb([0, 0, 0]));
                modified = true;
            }
        }
    }

    if !modified {
        return false;
    }

    dyn_img = DynamicImage::ImageRgb8(rgb);

    if filter.as_deref() == Some(b"DCTDecode") {
        let mut jpeg_out = Vec::new();
        let rgb_final = dyn_img.to_rgb8();
        let mut enc = JpegEncoder::new_with_quality(Cursor::new(&mut jpeg_out), 85);
        if enc
            .encode(rgb_final.as_raw(), rw, rh, image::ExtendedColorType::Rgb8)
            .is_ok()
        {
            stream.content = jpeg_out;
            stream.allows_compression = false;
            stream.dict.set("ColorSpace", "DeviceRGB");
            stream.dict.set("Filter", "DCTDecode");
            stream.dict.set("Length", stream.content.len() as i64);
            return true;
        }
    }

    let raw_out = if is_gray {
        stream.dict.set("ColorSpace", "DeviceGray");
        dyn_img.to_luma8().into_raw()
    } else {
        stream.dict.set("ColorSpace", "DeviceRGB");
        dyn_img.to_rgb8().into_raw()
    };
    stream.dict.remove(b"Filter");
    stream.dict.remove(b"DecodeParms");
    stream.allows_compression = true;
    stream.set_plain_content(raw_out);
    let _ = stream.compress();
    true
}

fn remove_intersecting_page_annotations(
    doc: &mut Document,
    page_id: ObjectId,
    redaction_boxes: &[PdfBox],
) -> usize {
    let annots_list: Vec<Object> = {
        let Ok(dict) = doc.get_dictionary(page_id) else {
            return 0;
        };
        let Ok(annots_obj) = dict.get(b"Annots") else {
            return 0;
        };
        match annots_obj {
            Object::Array(arr) => arr.clone(),
            Object::Reference(ref_id) => match doc.get_object(*ref_id) {
                Ok(Object::Array(arr)) => arr.clone(),
                _ => return 0,
            },
            _ => return 0,
        }
    };

    let mut kept = Vec::with_capacity(annots_list.len());
    let mut removed = 0_usize;

    for item in annots_list {
        let annot_dict: Option<&Dictionary> = match &item {
            Object::Dictionary(d) => Some(d),
            Object::Reference(id) => doc.get_dictionary(*id).ok(),
            _ => None,
        };
        let intersects = annot_dict
            .and_then(|d| d.get(b"Rect").ok())
            .and_then(|o| o.as_array().ok())
            .filter(|arr| arr.len() >= 4)
            .is_some_and(|arr| {
                let x0 = obj_to_f32(&arr[0]).unwrap_or(0.0);
                let y0 = obj_to_f32(&arr[1]).unwrap_or(0.0);
                let x1 = obj_to_f32(&arr[2]).unwrap_or(0.0);
                let y1 = obj_to_f32(&arr[3]).unwrap_or(0.0);
                let abox = PdfBox {
                    x0: x0.min(x1),
                    y0: y0.min(y1),
                    x1: x0.max(x1),
                    y1: y0.max(y1),
                };
                redaction_boxes.iter().any(|rb| rb.intersects(abox, 0.5))
            });

        if intersects {
            removed += 1;
        } else {
            kept.push(item);
        }
    }

    if removed > 0
        && let Ok(page_obj) = doc.get_object_mut(page_id)
        && let Ok(dict) = page_obj.as_dict_mut()
    {
        if kept.is_empty() {
            dict.remove(b"Annots");
        } else {
            dict.set("Annots", Object::Array(kept));
        }
    }
    removed
}

/// Applies **true irreversible redaction** to `doc` for `(page_index_0based, rect)` pairs:
/// 1. Strips intersecting text-showing operators from content streams.
/// 2. Scrubs intersecting pixels in embedded image XObjects to solid black.
/// 3. Deletes intersecting annotations and form widgets.
/// 4. Burns in opaque solid-black redaction bars.
/// 5. Optionally sanitizes metadata and always prunes unreferenced objects.
pub(crate) fn apply_redactions_to_document(
    doc: &mut Document,
    redactions: &[(usize, NormalizedRect)],
    sanitize_metadata: bool,
) -> Result<RedactionSummary, StructError> {
    if redactions.is_empty() {
        return Ok(RedactionSummary::default());
    }

    let all_pages = doc.get_pages();
    let mut summary = RedactionSummary {
        regions_redacted: redactions.len(),
        ..Default::default()
    };

    for (page_num_1based, page_id) in all_pages {
        let page_idx = (page_num_1based as usize).saturating_sub(1);
        let page_rects: Vec<NormalizedRect> = redactions
            .iter()
            .filter(|(p, _)| *p == page_idx)
            .map(|(_, r)| *r)
            .collect();
        if page_rects.is_empty() {
            continue;
        }

        let media = get_page_media_box(doc, page_id);
        let pdf_boxes: Vec<PdfBox> = page_rects
            .iter()
            .map(|&r| PdfBox::from_normalized(r, media))
            .collect();

        let (stripped, scrubbed) =
            rewrite_page_content_removing_regions(doc, page_id, &pdf_boxes, true)?;
        summary.text_ops_stripped += stripped;
        summary.images_scrubbed += scrubbed;
        summary.annotations_removed +=
            remove_intersecting_page_annotations(doc, page_id, &pdf_boxes);

        // Burn in solid black opaque redaction rectangles.
        let mut burn_ops = vec![
            Operation::new("q", vec![]),
            Operation::new("rg", vec![0.0_f32.into(), 0.0_f32.into(), 0.0_f32.into()]),
        ];
        for b in &pdf_boxes {
            burn_ops.push(Operation::new(
                "re",
                vec![
                    b.x0.into(),
                    b.y0.into(),
                    b.width().into(),
                    b.height().into(),
                ],
            ));
            burn_ops.push(Operation::new("f", vec![]));
        }
        burn_ops.push(Operation::new("Q", vec![]));

        append_ops_to_page(doc, page_id, burn_ops)?;
    }

    if sanitize_metadata {
        let _ = sanitize_document(doc, &SanitizeOptions::default());
    } else {
        doc.prune_objects();
    }

    Ok(summary)
}

/// Applies true irreversible redactions from `input` and writes a clean redacted PDF to `output`.
pub fn apply_redactions_to_pdf(
    input: &Path,
    output: &Path,
    redactions: &[(usize, NormalizedRect)],
    sanitize_metadata: bool,
    password: Option<&str>,
) -> Result<RedactionSummary, StructError> {
    if redactions.is_empty() {
        return Err(StructError::EmptyInput);
    }

    let mut doc = Document::load(input)?;
    if doc.is_encrypted() {
        doc.decrypt(password.unwrap_or(""))?;
    }

    let summary = apply_redactions_to_document(&mut doc, redactions, sanitize_metadata)?;
    doc.compress();
    doc.save(output)?;
    Ok(summary)
}

/// Replaces occurrences of `find` with `replace` on a specific 1-based page (or all pages if
/// `page_1based` is `None`), using `lopdf::Document::replace_partial_text`.
pub fn replace_text_in_pdf(
    input: &Path,
    output: &Path,
    page_1based: Option<u32>,
    find: &str,
    replace: &str,
    password: Option<&str>,
) -> Result<usize, StructError> {
    if find.is_empty() {
        return Err(StructError::InvalidStructure(
            "il testo da cercare non può essere vuoto".to_owned(),
        ));
    }

    let mut doc = Document::load(input)?;
    if doc.is_encrypted() {
        doc.decrypt(password.unwrap_or(""))?;
    }

    let pages = doc.get_pages();
    let total = pages.len();
    let target_pages: Vec<u32> = match page_1based {
        Some(p) => {
            if !pages.contains_key(&p) {
                return Err(StructError::PageNotFound { page: p, total });
            }
            vec![p]
        }
        None => pages.keys().copied().collect(),
    };

    let mut replaced_total = 0_usize;
    for p in target_pages {
        let count = doc.replace_partial_text(p, find, replace, Some("?"))?;
        replaced_total += count;
    }

    doc.compress();
    doc.save(output)?;
    Ok(replaced_total)
}

/// Inserts an image file onto a specific 1-based PDF page at `rect` (normalized top-left coords).
pub fn insert_image_into_pdf(
    input: &Path,
    output: &Path,
    page_1based: u32,
    image_path: &Path,
    rect: NormalizedRect,
    password: Option<&str>,
) -> Result<(), StructError> {
    let raw_bytes = std::fs::read(image_path)?;
    let mut doc = Document::load(input)?;
    if doc.is_encrypted() {
        doc.decrypt(password.unwrap_or(""))?;
    }

    let pages = doc.get_pages();
    let total = pages.len();
    let &page_id = pages.get(&page_1based).ok_or(StructError::PageNotFound {
        page: page_1based,
        total,
    })?;

    let (img_id, _, _) = crate::images_pdf::embed_image_xobject(&mut doc, &raw_bytes)?;
    let xobj_name = format!("ImFP{}", img_id.0);
    crate::images_pdf::attach_page_xobject(&mut doc, page_id, &xobj_name, img_id);

    let media = get_page_media_box(&doc, page_id);
    let b = PdfBox::from_normalized(rect, media);
    let ops = vec![
        Operation::new("q", vec![]),
        Operation::new(
            "cm",
            vec![
                b.width().max(4.0).into(),
                0.into(),
                0.into(),
                b.height().max(4.0).into(),
                b.x0.into(),
                b.y0.into(),
            ],
        ),
        Operation::new("Do", vec![Object::Name(xobj_name.as_bytes().to_vec())]),
        Operation::new("Q", vec![]),
    ];
    append_ops_to_page(&mut doc, page_id, ops)?;

    doc.compress();
    doc.save(output)?;
    Ok(())
}

/// Helper used by `apply_annotations_to_pdf` to surgically remove original text under a
/// `TextReplace` rect and generate drawing operations for the replacement text.
pub(crate) fn apply_text_replacement_region(
    doc: &mut Document,
    page_id: ObjectId,
    rect: NormalizedRect,
    new_text: &str,
    font_size_pt: f32,
    color: AnnotationColor,
    out_ops: &mut Vec<Operation>,
) -> Result<(), StructError> {
    let media = get_page_media_box(doc, page_id);
    let b = PdfBox::from_normalized(rect, media);

    // 1. Remove intersecting original text-showing operators from the content stream.
    let _ = rewrite_page_content_removing_regions(doc, page_id, &[b], false)?;

    // 2. Paint a subtle white background patch (covers rasterized/vector outlines if any)
    //    and emit clean replacement text at the original baseline & font size.
    let (r, g, bl) = color.rgb_f32();
    out_ops.push(Operation::new("q", vec![]));
    out_ops.push(Operation::new(
        "rg",
        vec![1.0_f32.into(), 1.0_f32.into(), 1.0_f32.into()],
    ));
    out_ops.push(Operation::new(
        "re",
        vec![
            (b.x0 - 1.0).into(),
            (b.y0 - 1.0).into(),
            (b.width() + 2.0).into(),
            (b.height() + 2.0).into(),
        ],
    ));
    out_ops.push(Operation::new("f", vec![]));

    if !new_text.is_empty() {
        let baseline_y = b.y0 + (b.height() * 0.22).max(1.0);
        out_ops.push(Operation::new("BT", vec![]));
        out_ops.push(Operation::new("rg", vec![r.into(), g.into(), bl.into()]));
        out_ops.push(Operation::new(
            "Tf",
            vec!["F_FP_Reg".into(), font_size_pt.clamp(6.0, 72.0).into()],
        ));
        out_ops.push(Operation::new("Td", vec![b.x0.into(), baseline_y.into()]));
        out_ops.push(Operation::new(
            "Tj",
            vec![Object::string_literal(to_winansi_bytes(new_text))],
        ));
        out_ops.push(Operation::new("ET", vec![]));
    }
    out_ops.push(Operation::new("Q", vec![]));
    Ok(())
}

/// Injects an invisible searchable PDF text layer (`3 Tr` rendering mode) aligned to OCR word
/// bounding boxes onto each processed page so scanned PDFs become searchable & selectable (M6).
pub fn embed_ocr_text_layer(
    input: &Path,
    output: &Path,
    ocr_pages: &[OcrPageResult],
    password: Option<&str>,
) -> Result<usize, StructError> {
    let mut doc = Document::load(input)?;
    if doc.is_encrypted() {
        doc.decrypt(password.unwrap_or(""))?;
    }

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

    let all_pages = doc.get_pages();
    let mut total_words = 0_usize;

    for ocr_page in ocr_pages {
        if ocr_page.words.is_empty() {
            continue;
        }
        let page_num_1based = (ocr_page.page_index + 1) as u32;
        let Some(&page_id) = all_pages.get(&page_num_1based) else {
            continue;
        };

        ensure_page_fonts(&mut doc, page_id, font_reg, font_bold);
        let media = get_page_media_box(&doc, page_id);

        let mut ops: Vec<Operation> = Vec::with_capacity(ocr_page.words.len() * 6 + 4);
        ops.push(Operation::new("q", vec![]));
        ops.push(Operation::new("BT", vec![]));
        // PDF Text Rendering Mode 3 = invisible text (searchable & copyable, zero visual change).
        ops.push(Operation::new("Tr", vec![3_i64.into()]));

        for word in &ocr_page.words {
            let trimmed = word.text.trim();
            if trimmed.is_empty() {
                continue;
            }
            let b = PdfBox::from_normalized(word.rect, media);
            let font_pt = (b.height() * 0.85).clamp(5.0, 72.0);
            let baseline_y = b.y0 + (b.height() * 0.15);

            // Compute horizontal scaling (`Tz`) so selection width aligns closely with the OCR word box.
            let est_w = (trimmed.chars().count().max(1) as f32) * font_pt * 0.52;
            let h_scale = if est_w > 0.5 {
                ((b.width() / est_w) * 100.0).clamp(35.0, 260.0)
            } else {
                100.0
            };

            ops.push(Operation::new(
                "Tf",
                vec!["F_FP_Reg".into(), font_pt.into()],
            ));
            ops.push(Operation::new("Tz", vec![h_scale.into()]));
            ops.push(Operation::new(
                "Tm",
                vec![
                    1.0_f32.into(),
                    0.0_f32.into(),
                    0.0_f32.into(),
                    1.0_f32.into(),
                    b.x0.into(),
                    baseline_y.into(),
                ],
            ));
            let with_space = format!("{trimmed} ");
            ops.push(Operation::new(
                "Tj",
                vec![Object::string_literal(to_winansi_bytes(&with_space))],
            ));
            total_words += 1;
        }

        ops.push(Operation::new("ET", vec![]));
        ops.push(Operation::new("Q", vec![]));

        append_ops_to_page(&mut doc, page_id, ops)?;
    }

    doc.compress();
    doc.save(output)?;
    Ok(total_words)
}

pub(crate) fn append_ops_to_page(
    doc: &mut Document,
    page_id: ObjectId,
    ops: Vec<Operation>,
) -> Result<(), StructError> {
    if ops.is_empty() {
        return Ok(());
    }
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
    Ok(())
}
