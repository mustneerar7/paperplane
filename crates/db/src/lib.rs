//! Paperplane storage: SQLite through Diesel, migrations and repositories.
//!
//! Layer rule: only this crate knows table names, Diesel types or SQL. It implements core's
//! ports and hands back core domain types.
#![cfg_attr(test, allow(clippy::unwrap_used))]

mod data_steps;
mod error;
mod files;
mod migrations;
mod models;
mod pool;
mod repo;
mod schema;
#[cfg(test)]
mod test_util;

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use paperplane_core::{
    AccountRepository, ComposeRepository, CoreResult, MailRepository, SettingsRepository,
    SyncStateRepository,
};

use crate::error::DbError;
use crate::files::DraftFiles;
use crate::pool::DbPool;
use crate::repo::{DieselAccounts, DieselCompose, DieselMail, DieselSettings, DieselSyncState};

#[derive(Clone)]
pub struct Database {
    pool: DbPool,
    files: DraftFiles,
    /// `None` when in memory.
    path: Option<PathBuf>,
}

impl Database {
    /// Opens the database at `path`. The files on drafts are in a folder beside it.
    pub fn open(path: &Path) -> CoreResult<Self> {
        let pool = pool::open_file(path)?;
        let mut conn = pool.get().map_err(DbError::from)?;
        migrations::run(&mut conn, Some(path))?;
        data_steps::run(&mut conn)?;
        let files = DraftFiles::beside(path);
        // Stray files only take up space, so they must not stop the app from starting.
        if let Err(error) = files.sweep(&mut conn) {
            tracing::warn!(%error, "could not clean up the attachments folder");
        }
        let path = Some(path.to_owned());
        Ok(Self { pool, files, path })
    }

    pub fn open_in_memory() -> CoreResult<Self> {
        let pool = pool::open_in_memory()?;
        let mut conn = pool.get().map_err(DbError::from)?;
        migrations::run(&mut conn, None)?;
        data_steps::run(&mut conn)?;
        let files = DraftFiles::in_memory();
        Ok(Self {
            pool,
            files,
            path: None,
        })
    }

    pub fn settings(&self) -> Arc<dyn SettingsRepository> {
        Arc::new(DieselSettings::new(self.pool.clone()))
    }

    pub fn accounts(&self) -> Arc<dyn AccountRepository> {
        Arc::new(DieselAccounts::new(
            self.pool.clone(),
            self.files.clone(),
            self.path.clone(),
        ))
    }

    pub fn mail(&self) -> Arc<dyn MailRepository> {
        Arc::new(DieselMail::new(self.pool.clone()))
    }

    pub fn compose(&self) -> Arc<dyn ComposeRepository> {
        Arc::new(DieselCompose::new(self.pool.clone(), self.files.clone()))
    }

    pub fn sync_state(&self) -> Arc<dyn SyncStateRepository> {
        Arc::new(DieselSyncState::new(self.pool.clone()))
    }
}

impl fmt::Debug for Database {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Database").finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use diesel::connection::SimpleConnection;

    use super::*;
    use crate::test_util::query_int;

    // Mail search in M2 relies on FTS5 being compiled into the bundled SQLite.
    #[test]
    fn fts5_is_available() {
        let db = Database::open_in_memory().unwrap();
        let mut conn = db.pool.get().unwrap();
        conn.batch_execute(
            "CREATE VIRTUAL TABLE search USING fts5(body);
             INSERT INTO search (body) VALUES ('hello paperplane'), ('other mail');",
        )
        .unwrap();
        assert_eq!(
            query_int(
                &mut conn,
                "SELECT count(*) AS v FROM search WHERE search MATCH 'paperplane'"
            ),
            1
        );
    }
}
