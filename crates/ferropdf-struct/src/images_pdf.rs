//! Image XObject embedding (with `/SMask` alpha preservation) and multi-image to PDF conversion.

use std::path::{Path, PathBuf};

use image::{GenericImageView, ImageFormat};
use lopdf::content::{Content, Operation};
use lopdf::{Dictionary, Document, Object, ObjectId, Stream, dictionary};

use crate::StructError;

/// Embeds raw image bytes (JPEG, PNG, TIFF, BMP, WebP) as a PDF Image XObject.
///
/// - JPEG images are embedded directly as `/DCTDecode` without lossy re-encoding.
/// - Images with an alpha channel preserve full transparency via a separate `/SMask` stream.
///
/// Returns `(image_xobject_id, pixel_width, pixel_height)`.
pub fn embed_image_xobject(
    doc: &mut Document,
    raw_bytes: &[u8],
) -> Result<(ObjectId, u32, u32), StructError> {
    let guessed = image::guess_format(raw_bytes).ok();
    let img = image::load_from_memory(raw_bytes)
        .map_err(|e| StructError::InvalidStructure(format!("immagine non valida: {e}")))?;
    let (width, height) = img.dimensions();
    if width == 0 || height == 0 {
        return Err(StructError::InvalidStructure(
            "dimensioni immagine non valide (0x0)".to_owned(),
        ));
    }

    if guessed == Some(ImageFormat::Jpeg) {
        let color_space = if matches!(img.color(), image::ColorType::L8 | image::ColorType::L16) {
            "DeviceGray"
        } else {
            "DeviceRGB"
        };
        let dict = dictionary! {
            "Type" => "XObject",
            "Subtype" => "Image",
            "Width" => i64::from(width),
            "Height" => i64::from(height),
            "ColorSpace" => color_space,
            "BitsPerComponent" => 8_i64,
            "Filter" => "DCTDecode",
        };
        let img_id = doc.add_object(Stream::new(dict, raw_bytes.to_vec()));
        return Ok((img_id, width, height));
    }

    let has_alpha = img.color().has_alpha();
    let mut dict = dictionary! {
        "Type" => "XObject",
        "Subtype" => "Image",
        "Width" => i64::from(width),
        "Height" => i64::from(height),
        "BitsPerComponent" => 8_i64,
    };

    let pixel_data = if has_alpha {
        let rgba = img.to_rgba8();
        let px_count = (width as usize).saturating_mul(height as usize);
        let mut rgb = Vec::with_capacity(px_count * 3);
        let mut alpha = Vec::with_capacity(px_count);
        let mut has_transparency = false;

        for p in rgba.pixels() {
            rgb.push(p[0]);
            rgb.push(p[1]);
            rgb.push(p[2]);
            alpha.push(p[3]);
            if p[3] < 255 {
                has_transparency = true;
            }
        }

        if has_transparency {
            let smask_dict = dictionary! {
                "Type" => "XObject",
                "Subtype" => "Image",
                "Width" => i64::from(width),
                "Height" => i64::from(height),
                "ColorSpace" => "DeviceGray",
                "BitsPerComponent" => 8_i64,
            };
            let mut smask_stream = Stream::new(smask_dict, alpha);
            let _ = smask_stream.compress();
            let smask_id = doc.add_object(smask_stream);
            dict.set("SMask", smask_id);
        }

        dict.set("ColorSpace", "DeviceRGB");
        rgb
    } else if matches!(img.color(), image::ColorType::L8 | image::ColorType::L16) {
        dict.set("ColorSpace", "DeviceGray");
        img.to_luma8().into_raw()
    } else {
        dict.set("ColorSpace", "DeviceRGB");
        img.to_rgb8().into_raw()
    };

    let mut stream = Stream::new(dict, pixel_data);
    let _ = stream.compress();
    let img_id = doc.add_object(stream);
    Ok((img_id, width, height))
}

/// Attaches an Image XObject name (`xobj_name`) into a page's `/Resources /XObject` dictionary,
/// cloning any inherited `/Resources` safely onto the page object.
pub fn attach_page_xobject(
    doc: &mut Document,
    page_id: ObjectId,
    xobj_name: &str,
    xobj_id: ObjectId,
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

    let mut xobj_dict = match res_dict.get(b"XObject") {
        Ok(Object::Dictionary(d)) => d.clone(),
        Ok(Object::Reference(x_id)) => doc
            .get_object(*x_id)
            .ok()
            .and_then(|o| o.as_dict().ok())
            .cloned()
            .unwrap_or_default(),
        _ => Dictionary::new(),
    };

    xobj_dict.set(xobj_name, xobj_id);
    res_dict.set("XObject", Object::Dictionary(xobj_dict));

    let new_res_id = doc.add_object(Object::Dictionary(res_dict));
    if let Ok(page_obj) = doc.get_object_mut(page_id)
        && let Ok(dict) = page_obj.as_dict_mut()
    {
        dict.set("Resources", new_res_id);
    }
}

/// Converts one or more raster images (PNG, JPEG, TIFF, BMP, WebP) into a clean multi-page PDF.
///
/// Each page is sized proportionally to fit A4 width (`595 pt`) while preserving the image's exact
/// aspect ratio. Returns the number of pages created.
pub fn images_to_pdf(image_paths: &[PathBuf], output: &Path) -> Result<usize, StructError> {
    if image_paths.is_empty() {
        return Err(StructError::EmptyInput);
    }

    let mut doc = Document::with_version("1.5");
    let pages_id = doc.new_object_id();
    let mut kids: Vec<Object> = Vec::with_capacity(image_paths.len());

    for (idx, img_path) in image_paths.iter().enumerate() {
        let raw_bytes = std::fs::read(img_path)?;
        let (img_id, px_w, px_h) = embed_image_xobject(&mut doc, &raw_bytes)?;

        // Fit width to A4 (595 pt) while maintaining exact aspect ratio (clamped to sane bounds).
        let page_w = 595.0_f32;
        let aspect = (px_h as f32 / px_w.max(1) as f32).clamp(0.15, 6.0);
        let page_h = (page_w * aspect).clamp(120.0, 2400.0);

        let xobj_name = format!("Im{}", idx + 1);
        let ops = vec![
            Operation::new("q", vec![]),
            Operation::new(
                "cm",
                vec![
                    page_w.into(),
                    0.into(),
                    0.into(),
                    page_h.into(),
                    0.into(),
                    0.into(),
                ],
            ),
            Operation::new("Do", vec![Object::Name(xobj_name.as_bytes().to_vec())]),
            Operation::new("Q", vec![]),
        ];
        let content_bytes = Content { operations: ops }.encode()?;
        let content_id = doc.add_object(Stream::new(dictionary! {}, content_bytes));
        let resources_id = doc.add_object(dictionary! {
            "XObject" => dictionary! {
                xobj_name.as_str() => img_id,
            },
        });

        let page_id = doc.add_object(dictionary! {
            "Type" => "Page",
            "Parent" => pages_id,
            "MediaBox" => vec![0.into(), 0.into(), page_w.into(), page_h.into()],
            "Contents" => content_id,
            "Resources" => resources_id,
        });
        kids.push(Object::Reference(page_id));
    }

    let page_count = kids.len();
    doc.objects.insert(
        pages_id,
        Object::Dictionary(dictionary! {
            "Type" => "Pages",
            "Kids" => kids,
            "Count" => page_count as i64,
        }),
    );

    let info_id = doc.add_object(dictionary! {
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
    Ok(page_count)
}
