use thiserror::Error;

/// Errors originating from the core document session and history layer.
#[derive(Debug, Error)]
pub enum CoreError {
    #[error("page index {index} out of bounds (total pages: {total})")]
    PageOutOfBounds { index: usize, total: usize },

    #[error("command execution failed: {0}")]
    CommandFailed(String),

    #[error("invalid zoom factor: {0}")]
    InvalidZoom(f32),
}
