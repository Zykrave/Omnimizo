//! Top-level error types.

use std::io;
use std::path::PathBuf;

use thiserror::Error;

/// Errors that can stop Omnimizo from starting or running.
#[derive(Debug, Error)]
pub enum OmnimizoError {
    /// A filesystem operation failed for a specific path.
    #[error("I/O error at {path}: {source}")]
    Io {
        /// Path involved in the failed operation.
        path: PathBuf,
        /// Underlying I/O error.
        #[source]
        source: io::Error,
    },

    /// Configuration handling failed.
    #[error(transparent)]
    Config(#[from] ConfigError),

    /// Logging could not be initialized.
    #[error("logging initialization failed: {0}")]
    Logging(String),

    /// A second copy of the application is already running.
    #[error("another instance of Omnimizo is already running")]
    AlreadyRunning,

    /// A general application error.
    #[error("{0}")]
    App(String),

    /// The windowing backend failed.
    #[error("window backend error: {0}")]
    Window(#[from] eframe::Error),
}

impl OmnimizoError {
    /// Build an I/O error tied to a path.
    pub fn io(path: impl Into<PathBuf>, source: io::Error) -> Self {
        Self::Io {
            path: path.into(),
            source,
        }
    }
}

/// Errors produced while validating, reading, migrating, or writing configuration.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum ConfigError {
    /// The file declares a schema version newer than this build understands.
    #[error(
        "unsupported configuration schema version {found}; this build supports up to {supported}"
    )]
    UnsupportedVersion {
        /// Version found in the file.
        found: u32,
        /// Highest version supported by this build.
        supported: u32,
    },

    /// The configuration is semantically invalid.
    #[error("invalid configuration: {0}")]
    Validation(String),

    /// The JSON could not be parsed.
    #[error("failed to parse configuration: {0}")]
    Parse(String),

    /// The configuration could not be serialized.
    #[error("failed to serialize configuration: {0}")]
    Serialize(String),

    /// A filesystem operation failed.
    #[error("configuration I/O failed: {0}")]
    Io(String),
}
