//! Core document state, command history, annotations, and LRU render cache for FerroPDF.

pub mod annotation;
pub mod cache;
pub mod command;
pub mod document;
pub mod error;
pub mod preferences;

pub use annotation::{
    AnnotationColor, AnnotationKind, DetectedFormField, EditableTextBlock, FormFieldKind,
    NormalizedPoint, NormalizedRect, OcrPageResult, OcrWord, PageAnnotation, TextGlyphBox,
    find_search_highlight_rects, group_glyphs_into_text_blocks, render_annotations_overlay,
    snap_highlight_to_text,
};
pub use cache::{PageCache, RenderKey, RenderedBitmap};
pub use command::{
    AddAnnotationCommand, ClearPageAnnotationsCommand, CommandHistory, DocumentCommand,
    RemoveAnnotationCommand,
};
pub use document::{DocumentMetadata, DocumentSession, PageDimension, ViewMode};
pub use error::CoreError;
pub use preferences::UserPreferences;
