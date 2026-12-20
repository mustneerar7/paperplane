//! `DbError` stays inside this crate and becomes `CoreError::Storage` at the boundary.

use std::path::PathBuf;

use paperplane_core::CoreError;

#[derive(Debug, thiserror::Error)]
pub(crate) enum DbError {
    #[error("database path is not valid UTF-8: {0:?}")]
    InvalidPath(PathBuf),

    #[error("could not create the database folder: {0}")]
    Io(#[from] std::io::Error),

    #[error("connection pool error: {0}")]
    Pool(#[from] diesel::r2d2::PoolError),

    #[error("query failed: {0}")]
    Query(#[from] diesel::result::Error),

    #[error("database migration failed: {0}")]
    Migration(String),

    #[error(
        "this database was created by a newer version of Paperplane; \
         update Paperplane to open it (unknown migrations: {})",
        .0.join(", ")
    )]
    NewerSchema(Vec<String>),

    #[error("unreadable JSON: {0}")]
    Json(#[from] serde_json::Error),

    #[error("the WAL file could not be emptied while another connection was using it")]
    WalInUse,

    #[error("could not store or read the file of an attachment: {0}")]
    AttachmentFile(std::io::Error),

    #[error("the file of an attachment is missing")]
    AttachmentMissing,

    // Never fall back to a default silently: a bad value means a bug or a damaged file.
    #[error("unrecognised value {value:?} stored in {column}")]
    UnknownValue { column: &'static str, value: String },
}

impl DbError {
    pub(crate) fn unknown_value(column: &'static str, value: &str) -> Self {
        Self::UnknownValue {
            column,
            value: value.to_owned(),
        }
    }

    pub(crate) fn migration(e: Box<dyn std::error::Error + Send + Sync>) -> Self {
        Self::Migration(e.to_string())
    }
}

impl From<DbError> for CoreError {
    fn from(e: DbError) -> Self {
        // The boundary is where the full detail is still known, so log it here.
        tracing::error!(error = %e, "storage error");
        match e {
            DbError::AttachmentMissing => CoreError::AttachmentMissing,
            e => CoreError::Storage(e.to_string()),
        }
    }
}
