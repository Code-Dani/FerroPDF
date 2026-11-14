//! FerroPDF CLI for fast batch operations and end-to-end verification.

use std::path::PathBuf;
use std::sync::Arc;

use clap::{Parser, Subcommand};
use ferropdf_core::PageCache;
use ferropdf_render::PdfiumBackend;
use ferropdf_struct::{create_sample_pdf, extract_pages, inspect_pdf, merge_pdfs, rotate_pages};

#[derive(Debug, Parser)]
#[command(
    name = "ferropdf-cli",
    version,
    about = "Fast open-source PDF structural & rendering CLI powered by Rust"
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
    },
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
        Commands::RenderCheck { file, page, width } => {
            let cache = Arc::new(PageCache::new(64 * 1024 * 1024));
            let backend = PdfiumBackend::bind_default(cache)?;
            let bitmap = backend.render_page(1, &file, page, width, 0)?;
            println!(
                "Rendered page {} -> {}x{} RGBA ({} bytes)",
                page + 1,
                bitmap.width,
                bitmap.height,
                bitmap.byte_size()
            );
        }
    }

    Ok(())
}
