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
}

impl From<DbError> for CoreError {
    fn from(e: DbError) -> Self {
        // The boundary is where the full detail is still known, so log it here.
        tracing::error!(error = %e, "storage error");
        CoreError::Storage(e.to_string())
    }
}
