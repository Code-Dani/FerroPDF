//! Deterministic offline PDF optimization: object garbage collection, image downsampling/JPEG
//! recompression, Flate compression, and PDF Object Streams (M6).

use std::fs::File;
use std::io::Cursor;
use std::path::Path;

use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::{DynamicImage, GrayImage, RgbImage};
use lopdf::{Document, Object, SaveOptions, Stream};

use crate::StructError;
use crate::security::{SanitizeOptions, sanitize_document};

/// Tuning knobs for deterministic PDF optimization.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OptimizeOptions {
    /// Target maximum DPI (used to compute maximum pixel dimension on standard A4 pages).
    pub max_image_dpi: u32,
    /// JPEG encoder quality (`35..=95`).
    pub jpeg_quality: u8,
    /// Optionally strip `/Info`, XMP metadata, and `/PieceInfo` for additional size savings.
    pub strip_metadata: bool,
}

impl Default for OptimizeOptions {
    fn default() -> Self {
        Self {
            max_image_dpi: 150,
            jpeg_quality: 80,
            strip_metadata: false,
        }
    }
}

/// Size and compression statistics produced by [`optimize_pdf`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct OptimizeSummary {
    pub original_bytes: u64,
    pub optimized_bytes: u64,
    pub images_recompressed: usize,
    pub objects_pruned: usize,
}

impl OptimizeSummary {
    /// Percentage reduction (`0.0..=100.0`), clamped at `0.0` if file grew.
    #[must_use]
    pub fn saved_percent(&self) -> f32 {
        if self.original_bytes == 0 || self.optimized_bytes >= self.original_bytes {
            return 0.0;
        }
        let diff = self.original_bytes - self.optimized_bytes;
        (diff as f32 / self.original_bytes as f32) * 100.0
    }
}

/// Optimizes `input` and writes a compact PDF to `output`.
pub fn optimize_pdf(
    input: &Path,
    output: &Path,
    options: &OptimizeOptions,
    password: Option<&str>,
) -> Result<OptimizeSummary, StructError> {
    let original_bytes = std::fs::metadata(input)?.len();
    let mut doc = Document::load(input)?;
    if doc.is_encrypted() {
        doc.decrypt(password.unwrap_or(""))?;
    }

    if options.strip_metadata {
        let _ = sanitize_document(&mut doc, &SanitizeOptions::default());
    }

    // 1. Prune unused objects and empty streams.
    let zero_streams = doc.delete_zero_length_streams();
    let pruned = doc.prune_objects();
    let objects_pruned = zero_streams.len() + pruned.len();

    // 2. Downsample & JPEG-recompress oversized opaque RGB/Gray image XObjects.
    let max_dim = (options.max_image_dpi.clamp(72, 600)).saturating_mul(11);
    let jpeg_quality = options.jpeg_quality.clamp(35, 95);
    let mut images_recompressed = 0_usize;

    let all_ids: Vec<_> = doc.objects.keys().copied().collect();
    for id in all_ids {
        let Some(Object::Stream(stream)) = doc.objects.get_mut(&id) else {
            continue;
        };
        if try_recompress_image_stream(stream, max_dim, jpeg_quality) {
            images_recompressed += 1;
        }
    }

    // 3. Compress remaining streams & save with Object Streams + XRef Streams (PDF 1.5+).
    doc.compress();
    if doc.version.as_str() < "1.5" {
        doc.version = "1.5".to_owned();
    }
    doc.renumber_objects();

    let save_opts = SaveOptions::builder()
        .use_object_streams(true)
        .use_xref_streams(true)
        .compression_level(9)
        .build();

    let saved_with_opts = File::create(output)
        .ok()
        .and_then(|mut f| doc.save_with_options(&mut f, save_opts).ok())
        .is_some();
    if !saved_with_opts {
        doc.save(output)?;
    }

    let optimized_bytes = std::fs::metadata(output)?.len();
    Ok(OptimizeSummary {
        original_bytes,
        optimized_bytes,
        images_recompressed,
        objects_pruned,
    })
}

fn try_recompress_image_stream(stream: &mut Stream, max_dim: u32, jpeg_quality: u8) -> bool {
    let is_image = stream
        .dict
        .get(b"Subtype")
        .ok()
        .and_then(|o| o.as_name().ok())
        == Some(b"Image".as_slice());
    if !is_image {
        return false;
    }

    // Never touch masked / transparent / 1-bit stencil images.
    if stream.dict.has(b"SMask")
        || stream.dict.has(b"Mask")
        || stream.dict.has(b"ImageMask")
        || stream.dict.has(b"Decode")
    {
        return false;
    }

    let bpc = stream
        .dict
        .get(b"BitsPerComponent")
        .ok()
        .and_then(|o| o.as_i64().ok())
        .unwrap_or(0);
    if bpc != 8 {
        return false;
    }

    let color_space = stream
        .dict
        .get(b"ColorSpace")
        .ok()
        .and_then(|o| o.as_name().ok())
        .map(<[u8]>::to_vec);
    let is_rgb = color_space.as_deref() == Some(b"DeviceRGB".as_slice());
    let is_gray = color_space.as_deref() == Some(b"DeviceGray".as_slice());
    if !is_rgb && !is_gray {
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
    if width < 64 || height < 64 {
        return false;
    }

    let original_len = stream.content.len();
    if original_len < 4_096 {
        return false;
    }

    let filter_name = stream
        .dict
        .get(b"Filter")
        .ok()
        .and_then(|o| o.as_name().ok())
        .map(<[u8]>::to_vec);

    let decoded_img: DynamicImage = match filter_name.as_deref() {
        Some(b"DCTDecode") => {
            let Ok(img) = image::load_from_memory(&stream.content) else {
                return false;
            };
            img
        }
        Some(b"FlateDecode") | None => {
            let raw = match stream.decompressed_content() {
                Ok(b) => b,
                Err(_) if filter_name.is_none() => stream.content.clone(),
                Err(_) => return false,
            };
            if is_rgb {
                let Some(rgb) = RgbImage::from_raw(width, height, raw) else {
                    return false;
                };
                DynamicImage::ImageRgb8(rgb)
            } else {
                let Some(gray) = GrayImage::from_raw(width, height, raw) else {
                    return false;
                };
                DynamicImage::ImageLuma8(gray)
            }
        }
        _ => return false,
    };

    let (new_w, new_h, resized) = if width > max_dim || height > max_dim {
        let r = decoded_img.resize(max_dim, max_dim, FilterType::Triangle);
        (r.width(), r.height(), r)
    } else {
        (width, height, decoded_img)
    };

    let mut jpeg_buf = Vec::new();
    let encoded_ok = if is_gray {
        let gray = resized.to_luma8();
        let mut enc = JpegEncoder::new_with_quality(Cursor::new(&mut jpeg_buf), jpeg_quality);
        enc.encode(gray.as_raw(), new_w, new_h, image::ExtendedColorType::L8)
            .is_ok()
    } else {
        let rgb = resized.to_rgb8();
        let mut enc = JpegEncoder::new_with_quality(Cursor::new(&mut jpeg_buf), jpeg_quality);
        enc.encode(rgb.as_raw(), new_w, new_h, image::ExtendedColorType::Rgb8)
            .is_ok()
    };

    if !encoded_ok || jpeg_buf.is_empty() || jpeg_buf.len() >= original_len {
        return false;
    }

    stream.content = jpeg_buf;
    stream.allows_compression = false;
    stream.dict.set("Width", i64::from(new_w));
    stream.dict.set("Height", i64::from(new_h));
    stream.dict.set("Filter", "DCTDecode");
    stream.dict.remove(b"DecodeParms");
    stream.dict.set("Length", stream.content.len() as i64);
    true
}
