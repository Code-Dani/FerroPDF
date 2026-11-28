//! FerroPDF CLI for fast batch operations, M4 editing/redaction, M6 security/optimization/OCR,
//! and end-to-end verification.

use std::path::PathBuf;
use std::sync::Arc;

use clap::{Parser, Subcommand, ValueEnum};
use ferropdf_core::{NormalizedRect, PageCache};
use ferropdf_render::{ExportImageFormat, PdfiumBackend};
use ferropdf_struct::{
    EncryptionAlgorithm, EncryptionOptions, OptimizeOptions, PdfPermissions, SanitizeOptions,
    apply_redactions_to_pdf, create_sample_pdf, decrypt_pdf, embed_ocr_text_layer, encrypt_pdf,
    extract_pages, images_to_pdf, insert_image_into_pdf, inspect_pdf, merge_pdfs, optimize_pdf,
    replace_text_in_pdf, rotate_pages, sanitize_pdf,
};

#[derive(Debug, Clone, Copy, ValueEnum)]
enum CliImageFormat {
    Png,
    Jpeg,
    Tiff,
}

impl From<CliImageFormat> for ExportImageFormat {
    fn from(value: CliImageFormat) -> Self {
        match value {
            CliImageFormat::Png => Self::Png,
            CliImageFormat::Jpeg => Self::Jpeg,
            CliImageFormat::Tiff => Self::Tiff,
        }
    }
}

#[derive(Debug, Parser)]
#[command(
    name = "ferropdf-cli",
    version,
    about = "Fast open-source PDF structural, editing, redaction, security, and offline OCR CLI in Rust"
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Print metadata and page count for a PDF file
    Info { file: PathBuf },

    /// Merge multiple PDFs into a single output file
    Merge {
        #[arg(short, long)]
        output: PathBuf,
        #[arg(required = true)]
        inputs: Vec<PathBuf>,
    },

    /// Extract specific 1-based page numbers into a new PDF
    Extract {
        file: PathBuf,
        #[arg(short, long)]
        output: PathBuf,
        #[arg(short, long, value_delimiter = ',', required = true)]
        pages: Vec<u32>,
    },

    /// Permanently rotate pages (in 90-degree increments)
    Rotate {
        file: PathBuf,
        #[arg(short, long)]
        output: PathBuf,
        #[arg(short, long)]
        degrees: i64,
        #[arg(short, long, value_delimiter = ',')]
        pages: Vec<u32>,
    },

    /// Generate a valid multi-page sample PDF for testing
    Sample {
        #[arg(short, long, default_value = "samples/minimal_sample.pdf")]
        output: PathBuf,
        #[arg(short, long, default_value_t = 3)]
        pages: usize,
        #[arg(short, long, default_value = "FerroPDF Sample Document")]
        title: String,
    },

    /// Render a single PDF page to verify PDFium availability and output dimensions
    RenderCheck {
        file: PathBuf,
        #[arg(short, long, default_value_t = 0)]
        page: usize,
        #[arg(short, long, default_value_t = 1200)]
        width: u32,
        #[arg(long)]
        password: Option<String>,
    },

    /// [M4] Insert an image (PNG/JPEG/TIFF/BMP/WebP) onto a 1-based page at normalized rect x0,y0,x1,y1
    InsertImage {
        file: PathBuf,
        #[arg(short, long)]
        output: PathBuf,
        #[arg(long)]
        image: PathBuf,
        #[arg(short, long, default_value_t = 1)]
        page: u32,
        #[arg(long, default_value = "0.1,0.1,0.45,0.35")]
        rect: String,
        #[arg(long)]
        password: Option<String>,
    },

    /// [M4] Replace text in a PDF content stream (specific 1-based page or all pages)
    ReplaceText {
        file: PathBuf,
        #[arg(short, long)]
        output: PathBuf,
        #[arg(short, long)]
        page: Option<u32>,
        #[arg(long)]
        find: String,
        #[arg(long)]
        replace: String,
        #[arg(long)]
        password: Option<String>,
    },

    /// [M4] Permanently and irreversibly redact normalized regions (x0,y0,x1,y1) on a 1-based page
    Redact {
        file: PathBuf,
        #[arg(short, long)]
        output: PathBuf,
        #[arg(short, long, default_value_t = 1)]
        page: u32,
        #[arg(long, required = true)]
        rect: Vec<String>,
        #[arg(long, default_value_t = true)]
        sanitize: bool,
        #[arg(long)]
        password: Option<String>,
    },

    /// [M6] Encrypt a PDF with AES-256 (default) or AES-128 and granular permissions
    Encrypt {
        file: PathBuf,
        #[arg(short, long)]
        output: PathBuf,
        #[arg(long, default_value = "")]
        user_password: String,
        #[arg(long, default_value = "")]
        owner_password: String,
        #[arg(long)]
        aes128: bool,
        #[arg(long)]
        no_print: bool,
        #[arg(long)]
        no_copy: bool,
        #[arg(long)]
        allow_modify: bool,
        #[arg(long)]
        existing_password: Option<String>,
    },

    /// [M6] Decrypt a password-protected PDF
    Decrypt {
        file: PathBuf,
        #[arg(short, long)]
        output: PathBuf,
        #[arg(short, long)]
        password: String,
    },

    /// [M6] Sanitize PDF metadata (/Info, XMP, PieceInfo, JavaScript/actions) and prune unused objects
    Sanitize {
        file: PathBuf,
        #[arg(short, long)]
        output: PathBuf,
        #[arg(long)]
        strip_embedded_files: bool,
        #[arg(long)]
        password: Option<String>,
    },

    /// [M6] Optimize and compress PDF (object pruning, image downsampling/JPEG, object streams)
    Optimize {
        file: PathBuf,
        #[arg(short, long)]
        output: PathBuf,
        #[arg(long, default_value_t = 150)]
        max_dpi: u32,
        #[arg(long, default_value_t = 80)]
        jpeg_quality: u8,
        #[arg(long)]
        strip_metadata: bool,
        #[arg(long)]
        password: Option<String>,
    },

    /// [M6] Export PDF pages as PNG, JPEG, or TIFF images
    ExportImages {
        file: PathBuf,
        #[arg(short, long)]
        output_dir: PathBuf,
        #[arg(short, long, value_enum, default_value_t = CliImageFormat::Png)]
        format: CliImageFormat,
        #[arg(long, default_value_t = 150)]
        dpi: u32,
        #[arg(short, long, value_delimiter = ',')]
        pages: Vec<usize>,
        #[arg(long)]
        password: Option<String>,
    },

    /// [M6] Export plain UTF-8 text from all pages of a PDF
    ExportText {
        file: PathBuf,
        #[arg(short, long)]
        output: PathBuf,
        #[arg(long)]
        password: Option<String>,
    },

    /// [M6] Import one or more images (PNG/JPEG/TIFF/BMP/WebP) into a multi-page PDF
    ImportImages {
        #[arg(short, long)]
        output: PathBuf,
        #[arg(required = true)]
        inputs: Vec<PathBuf>,
    },

    /// [M6] Run deterministic 100% offline OCR and produce a searchable PDF (and/or .txt output)
    Ocr {
        file: PathBuf,
        #[arg(short, long)]
        output: Option<PathBuf>,
        #[arg(long)]
        text_out: Option<PathBuf>,
        #[arg(long, default_value_t = 200)]
        dpi: u32,
        #[arg(long)]
        lang: Option<String>,
        #[arg(short, long, value_delimiter = ',')]
        pages: Vec<usize>,
        #[arg(long)]
        password: Option<String>,
    },
}

fn parse_normalized_rect(spec: &str) -> Result<NormalizedRect, String> {
    let parts: Vec<f32> = spec
        .split(',')
        .map(|s| s.trim().parse::<f32>())
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| format!("rettangolo non valido '{spec}' (atteso: x0,y0,x1,y1)"))?;
    if parts.len() != 4 {
        return Err(format!(
            "rettangolo non valido '{spec}' (attesi 4 numeri: x0,y0,x1,y1)"
        ));
    }
    Ok(NormalizedRect::new(parts[0], parts[1], parts[2], parts[3]))
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();

    let cli = Cli::parse();
    match cli.command {
        Commands::Info { file } => {
            let info = inspect_pdf(&file)?;
            println!("File: {}", info.path.display());
            println!("PDF Version: {}", info.metadata.pdf_version);
            println!("Pages: {}", info.page_count);
            println!("Encrypted: {}", info.metadata.is_encrypted);
            if let Some(title) = info.metadata.title {
                println!("Title: {title}");
            }
            if let Some(author) = info.metadata.author {
                println!("Author: {author}");
            }
        }
        Commands::Merge { output, inputs } => {
            let summary = merge_pdfs(&inputs, &output)?;
            println!(
                "Merged {} files ({} total pages) -> {}",
                summary.source_files,
                summary.total_pages,
                summary.output_path.display()
            );
        }
        Commands::Extract {
            file,
            output,
            pages,
        } => {
            let count = extract_pages(&file, &output, &pages)?;
            println!("Extracted {count} pages -> {}", output.display());
        }
        Commands::Rotate {
            file,
            output,
            degrees,
            pages,
        } => {
            let count = rotate_pages(&file, &output, &pages, degrees)?;
            println!(
                "Rotated {count} pages by {degrees}° -> {}",
                output.display()
            );
        }
        Commands::Sample {
            output,
            pages,
            title,
        } => {
            if let Some(parent) = output.parent()
                && !parent.as_os_str().is_empty()
            {
                std::fs::create_dir_all(parent)?;
            }
            create_sample_pdf(&output, pages, &title)?;
            println!("Generated {pages}-page sample PDF at {}", output.display());
        }
        Commands::RenderCheck {
            file,
            page,
            width,
            password,
        } => {
            let cache = Arc::new(PageCache::new(64 * 1024 * 1024));
            let backend = PdfiumBackend::bind_default(cache)?;
            let bitmap =
                backend.render_page_with_password(1, &file, password.as_deref(), page, width, 0)?;
            println!(
                "Rendered page {} -> {}x{} RGBA ({} bytes)",
                page + 1,
                bitmap.width,
                bitmap.height,
                bitmap.byte_size()
            );
        }
        Commands::InsertImage {
            file,
            output,
            image,
            page,
            rect,
            password,
        } => {
            let r = parse_normalized_rect(&rect)?;
            insert_image_into_pdf(&file, &output, page, &image, r, password.as_deref())?;
            println!(
                "Inserted image {} onto page {page} -> {}",
                image.display(),
                output.display()
            );
        }
        Commands::ReplaceText {
            file,
            output,
            page,
            find,
            replace,
            password,
        } => {
            let count =
                replace_text_in_pdf(&file, &output, page, &find, &replace, password.as_deref())?;
            println!("Replaced {count} occurrences -> {}", output.display());
        }
        Commands::Redact {
            file,
            output,
            page,
            rect,
            sanitize,
            password,
        } => {
            let page_idx = usize::try_from(page.saturating_sub(1)).unwrap_or(0);
            let mut regions = Vec::with_capacity(rect.len());
            for spec in &rect {
                regions.push((page_idx, parse_normalized_rect(spec)?));
            }
            let summary =
                apply_redactions_to_pdf(&file, &output, &regions, sanitize, password.as_deref())?;
            println!(
                "Redacted {} regions (stripped {} text ops, scrubbed {} images, removed {} annotations) -> {}",
                summary.regions_redacted,
                summary.text_ops_stripped,
                summary.images_scrubbed,
                summary.annotations_removed,
                output.display()
            );
        }
        Commands::Encrypt {
            file,
            output,
            user_password,
            owner_password,
            aes128,
            no_print,
            no_copy,
            allow_modify,
            existing_password,
        } => {
            let opts = EncryptionOptions {
                user_password,
                owner_password,
                algorithm: if aes128 {
                    EncryptionAlgorithm::Aes128
                } else {
                    EncryptionAlgorithm::Aes256
                },
                permissions: PdfPermissions {
                    allow_print: !no_print,
                    allow_high_quality_print: !no_print,
                    allow_copy: !no_copy,
                    allow_modify,
                    allow_annotations_and_forms: true,
                },
                encrypt_metadata: true,
            };
            encrypt_pdf(&file, &output, &opts, existing_password.as_deref())?;
            println!(
                "Encrypted PDF ({:?}) -> {}",
                opts.algorithm,
                output.display()
            );
        }
        Commands::Decrypt {
            file,
            output,
            password,
        } => {
            let was_enc = decrypt_pdf(&file, &output, &password)?;
            if was_enc {
                println!("Decrypted PDF -> {}", output.display());
            } else {
                println!(
                    "PDF was already unencrypted; copied to {}",
                    output.display()
                );
            }
        }
        Commands::Sanitize {
            file,
            output,
            strip_embedded_files,
            password,
        } => {
            let opts = SanitizeOptions {
                strip_embedded_files,
                ..SanitizeOptions::default()
            };
            let summary = sanitize_pdf(&file, &output, &opts, password.as_deref())?;
            println!(
                "Sanitized PDF (info={}, xmp={}, scripts/actions={}, pruned={}) -> {}",
                summary.info_removed,
                summary.xmp_streams_removed,
                summary.scripts_or_actions_removed,
                summary.objects_pruned,
                output.display()
            );
        }
        Commands::Optimize {
            file,
            output,
            max_dpi,
            jpeg_quality,
            strip_metadata,
            password,
        } => {
            let opts = OptimizeOptions {
                max_image_dpi: max_dpi,
                jpeg_quality,
                strip_metadata,
            };
            let summary = optimize_pdf(&file, &output, &opts, password.as_deref())?;
            println!(
                "Optimized PDF: {} -> {} bytes (-{:.1}%, {} images recompressed, {} objects pruned) -> {}",
                summary.original_bytes,
                summary.optimized_bytes,
                summary.saved_percent(),
                summary.images_recompressed,
                summary.objects_pruned,
                output.display()
            );
        }
        Commands::ExportImages {
            file,
            output_dir,
            format,
            dpi,
            pages,
            password,
        } => {
            let cache = Arc::new(PageCache::new(64 * 1024 * 1024));
            let backend = PdfiumBackend::bind_default(cache)?;
            let page_indices: Option<Vec<usize>> = if pages.is_empty() {
                None
            } else {
                Some(pages.into_iter().map(|p| p.saturating_sub(1)).collect())
            };
            let files = backend.export_pages_as_images(
                &file,
                password.as_deref(),
                &output_dir,
                format.into(),
                dpi,
                page_indices.as_deref(),
            )?;
            println!(
                "Exported {} page image(s) to {}",
                files.len(),
                output_dir.display()
            );
        }
        Commands::ExportText {
            file,
            output,
            password,
        } => {
            let cache = Arc::new(PageCache::new(64 * 1024 * 1024));
            let backend = PdfiumBackend::bind_default(cache)?;
            let pages = backend.export_document_text(&file, password.as_deref(), &output)?;
            println!(
                "Exported plain text from {pages} pages -> {}",
                output.display()
            );
        }
        Commands::ImportImages { output, inputs } => {
            let count = images_to_pdf(&inputs, &output)?;
            println!(
                "Created {count}-page PDF from images -> {}",
                output.display()
            );
        }
        Commands::Ocr {
            file,
            output,
            text_out,
            dpi,
            lang,
            pages,
            password,
        } => {
            let cache = Arc::new(PageCache::new(64 * 1024 * 1024));
            let backend = PdfiumBackend::bind_default(cache)?;
            let page_indices: Option<Vec<usize>> = if pages.is_empty() {
                None
            } else {
                Some(pages.into_iter().map(|p| p.saturating_sub(1)).collect())
            };
            let ocr_pages = backend.ocr_document_pages(
                &file,
                password.as_deref(),
                page_indices.as_deref(),
                dpi,
                lang.as_deref(),
            )?;

            if let Some(txt_path) = text_out {
                let mut combined = String::new();
                for p in &ocr_pages {
                    if !combined.is_empty() {
                        combined.push_str("\n\n");
                    }
                    combined.push_str(&format!("--- Pagina {} ---\n", p.page_index + 1));
                    combined.push_str(&p.full_text);
                }
                std::fs::write(&txt_path, combined)?;
                println!("Saved OCR text -> {}", txt_path.display());
            }

            if let Some(pdf_out) = output {
                let words = embed_ocr_text_layer(&file, &pdf_out, &ocr_pages, password.as_deref())?;
                println!(
                    "Embedded {words} searchable OCR words across {} pages -> {}",
                    ocr_pages.len(),
                    pdf_out.display()
                );
            } else {
                for p in &ocr_pages {
                    println!(
                        "=== Pagina {} ({} parole) ===",
                        p.page_index + 1,
                        p.words.len()
                    );
                    println!("{}", p.full_text);
                }
            }
        }
    }

    Ok(())
}
