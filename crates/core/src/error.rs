use thiserror::Error;

/// Domain and infrastructure errors shared across all Sektor layers.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum CoreError {
    #[error("validation error: {0}")]
    Validation(String),

    #[error("configuration error: {0}")]
    Config(String),

    #[error("storage error: {0}")]
    Storage(String),

    #[error("scan error: {0}")]
    Scan(String),

    #[error("platform error: {0}")]
    Platform(String),

    #[error("scan canceled")]
    Canceled,

    #[error("not found: {0}")]
    NotFound(String),
}
