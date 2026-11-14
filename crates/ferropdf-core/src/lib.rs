//! Core document state, command history, and LRU render cache for FerroPDF.

pub mod cache;
pub mod command;
pub mod document;
pub mod error;

pub use cache::{PageCache, RenderKey, RenderedBitmap};
pub use command::{CommandHistory, DocumentCommand};
pub use document::{DocumentMetadata, DocumentSession, PageDimension, ViewMode};
pub use error::CoreError;
