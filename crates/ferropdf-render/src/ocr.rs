//! Deterministic 100% offline OCR backend (M6 — Zero AI generativa).
//!
//! On Windows, uses the built-in OS `Windows.Media.Ocr` WinRT engine (Microsoft-signed,
//! zero external model downloads, zero antivirus/Windows Security false positives).

use ferropdf_core::{OcrPageResult, RenderedBitmap};

use crate::RenderError;

/// Trait abstracting deterministic local OCR backends across platforms.
pub trait OfflineOcrEngine {
    fn recognize_bitmap(
        &self,
        bitmap: &RenderedBitmap,
        page_index: usize,
        language_tag: Option<&str>,
    ) -> Result<OcrPageResult, RenderError>;
}

/// Returns `true` if the platform's built-in offline OCR engine is available.
#[must_use]
pub fn is_native_ocr_available() -> bool {
    #[cfg(windows)]
    {
        win_ocr::has_available_languages()
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Runs deterministic offline OCR on a rendered RGBA8 page bitmap, returning recognized text
/// and exact word-level normalized bounding boxes.
pub fn recognize_bitmap_offline(
    bitmap: &RenderedBitmap,
    page_index: usize,
    language_tag: Option<&str>,
) -> Result<OcrPageResult, RenderError> {
    #[cfg(windows)]
    {
        win_ocr::WindowsOcrEngine.recognize_bitmap(bitmap, page_index, language_tag)
    }
    #[cfg(not(windows))]
    {
        let _ = (bitmap, page_index, language_tag);
        Err(RenderError::OcrUnavailable(
            "OCR offline nativo (Windows.Media.Ocr) disponibile su Windows 10/11.".to_owned(),
        ))
    }
}

#[cfg(windows)]
mod win_ocr {
    use ferropdf_core::{NormalizedRect, OcrPageResult, OcrWord, RenderedBitmap};
    use image::RgbaImage;
    use image::imageops::FilterType;
    use windows::Globalization::Language;
    use windows::Graphics::Imaging::{BitmapAlphaMode, BitmapPixelFormat, SoftwareBitmap};
    use windows::Media::Ocr::OcrEngine;
    use windows::Storage::Streams::DataWriter;
    use windows::core::HSTRING;

    use super::OfflineOcrEngine;
    use crate::RenderError;

    pub struct WindowsOcrEngine;

    pub fn has_available_languages() -> bool {
        OcrEngine::AvailableRecognizerLanguages()
            .and_then(|langs| langs.Size())
            .map(|sz| sz > 0)
            .unwrap_or(false)
    }

    fn resolve_engine(language_tag: Option<&str>) -> Result<OcrEngine, RenderError> {
        if let Some(tag) = language_tag.filter(|t| !t.trim().is_empty())
            && let Ok(lang) = Language::CreateLanguage(&HSTRING::from(tag.trim()))
            && let Ok(engine) = OcrEngine::TryCreateFromLanguage(&lang)
        {
            return Ok(engine);
        }

        if let Ok(engine) = OcrEngine::TryCreateFromUserProfileLanguages() {
            return Ok(engine);
        }

        let langs = OcrEngine::AvailableRecognizerLanguages()
            .map_err(|e| RenderError::OcrFailed(format!("Windows OCR non disponibile: {e}")))?;
        let count = langs.Size().unwrap_or(0);
        for i in 0..count {
            if let Ok(lang) = langs.GetAt(i)
                && let Ok(engine) = OcrEngine::TryCreateFromLanguage(&lang)
            {
                return Ok(engine);
            }
        }

        Err(RenderError::OcrUnavailable(
            "Nessun pacchetto lingua OCR installato in Windows (Impostazioni > Data/ora e lingua)."
                .to_owned(),
        ))
    }

    impl OfflineOcrEngine for WindowsOcrEngine {
        fn recognize_bitmap(
            &self,
            bitmap: &RenderedBitmap,
            page_index: usize,
            language_tag: Option<&str>,
        ) -> Result<OcrPageResult, RenderError> {
            if bitmap.width == 0 || bitmap.height == 0 {
                return Ok(OcrPageResult {
                    page_index,
                    full_text: String::new(),
                    words: Vec::new(),
                });
            }

            let engine = resolve_engine(language_tag)?;
            let max_dim = OcrEngine::MaxImageDimension().unwrap_or(2600).max(512);

            let (w, h, rgba_bytes): (u32, u32, Vec<u8>) = if bitmap.width > max_dim
                || bitmap.height > max_dim
            {
                let Some(src_img) =
                    RgbaImage::from_raw(bitmap.width, bitmap.height, bitmap.rgba.as_ref().clone())
                else {
                    return Err(RenderError::Image(
                        "buffer RGBA non valido per ridimensionamento OCR".to_owned(),
                    ));
                };
                let scale = (max_dim as f32 / bitmap.width.max(bitmap.height) as f32).min(1.0);
                let nw = ((bitmap.width as f32 * scale).round() as u32).max(1);
                let nh = ((bitmap.height as f32 * scale).round() as u32).max(1);
                let resized = image::imageops::resize(&src_img, nw, nh, FilterType::Triangle);
                (nw, nh, resized.into_raw())
            } else {
                (bitmap.width, bitmap.height, bitmap.rgba.as_ref().clone())
            };

            let writer = DataWriter::new()
                .map_err(|e| RenderError::OcrFailed(format!("DataWriter init fallito: {e}")))?;
            writer
                .WriteBytes(&rgba_bytes)
                .map_err(|e| RenderError::OcrFailed(format!("DataWriter write fallito: {e}")))?;
            let buffer = writer
                .DetachBuffer()
                .map_err(|e| RenderError::OcrFailed(format!("DetachBuffer fallito: {e}")))?;

            let soft_bitmap = SoftwareBitmap::CreateCopyWithAlphaFromBuffer(
                &buffer,
                BitmapPixelFormat::Rgba8,
                w as i32,
                h as i32,
                BitmapAlphaMode::Ignore,
            )
            .map_err(|e| RenderError::OcrFailed(format!("SoftwareBitmap fallito: {e}")))?;

            let result = engine
                .RecognizeAsync(&soft_bitmap)
                .map_err(|e| RenderError::OcrFailed(format!("RecognizeAsync fallito: {e}")))?
                .join()
                .map_err(|e| RenderError::OcrFailed(format!("OCR join fallito: {e}")))?;

            let wf = w.max(1) as f32;
            let hf = h.max(1) as f32;
            let mut words = Vec::new();
            let mut line_texts = Vec::new();

            if let Ok(lines) = result.Lines() {
                let line_count = lines.Size().unwrap_or(0);
                for li in 0..line_count {
                    let Ok(line) = lines.GetAt(li) else {
                        continue;
                    };
                    if let Ok(lt) = line.Text() {
                        let s = lt.to_string_lossy();
                        if !s.trim().is_empty() {
                            line_texts.push(s);
                        }
                    }
                    if let Ok(line_words) = line.Words() {
                        let w_count = line_words.Size().unwrap_or(0);
                        for wi in 0..w_count {
                            let Ok(word) = line_words.GetAt(wi) else {
                                continue;
                            };
                            let Ok(txt) = word.Text() else {
                                continue;
                            };
                            let Ok(rect) = word.BoundingRect() else {
                                continue;
                            };
                            let word_str = txt.to_string_lossy();
                            if word_str.trim().is_empty() {
                                continue;
                            }
                            let nr = NormalizedRect::new(
                                rect.X / wf,
                                rect.Y / hf,
                                (rect.X + rect.Width) / wf,
                                (rect.Y + rect.Height) / hf,
                            );
                            words.push(OcrWord {
                                text: word_str,
                                rect: nr,
                            });
                        }
                    }
                }
            }

            let full_text = if line_texts.is_empty() {
                result
                    .Text()
                    .map(|t| t.to_string_lossy())
                    .unwrap_or_default()
            } else {
                line_texts.join("\n")
            };

            Ok(OcrPageResult {
                page_index,
                full_text,
                words,
            })
        }
    }
}
