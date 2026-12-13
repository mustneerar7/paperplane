//! The r2d2 connection pool and the pragmas applied to every connection.
//!
//! Every write must go through `conn.immediate_transaction(...)`: taking the write lock up
//! front avoids the deadlock where two readers both try to upgrade to writers.

use std::path::Path;

use diesel::connection::SimpleConnection;
use diesel::prelude::*;
use diesel::r2d2::{ConnectionManager, CustomizeConnection, Pool};
use diesel::sql_types::Text;

use crate::error::DbError;

pub(crate) type DbPool = Pool<ConnectionManager<SqliteConnection>>;

const FILE_POOL_SIZE: u32 = 4;

const CONNECTION_PRAGMAS: &str = "
    PRAGMA busy_timeout = 5000;
    PRAGMA foreign_keys = ON;
    PRAGMA synchronous = NORMAL;
";

/// Applies [`CONNECTION_PRAGMAS`] to each connection when the pool opens it.
#[derive(Debug)]
struct ConnectionOptions;

impl CustomizeConnection<SqliteConnection, diesel::r2d2::Error> for ConnectionOptions {
    fn on_acquire(&self, conn: &mut SqliteConnection) -> Result<(), diesel::r2d2::Error> {
        conn.batch_execute(CONNECTION_PRAGMAS)
            .map_err(diesel::r2d2::Error::QueryError)
    }
}

/// Opens a pool on a database file, creating the file and its folder if needed.
pub(crate) fn open_file(path: &Path) -> Result<DbPool, DbError> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    let url = path
        .to_str()
        .ok_or_else(|| DbError::InvalidPath(path.to_owned()))?;

    let pool = Pool::builder()
        .max_size(FILE_POOL_SIZE)
        .connection_customizer(Box::new(ConnectionOptions))
        .build(ConnectionManager::new(url))?;

    // WAL is stored in the file, so setting it once covers every connection, now and later.
    let mut conn = pool.get()?;
    let mode =
        diesel::sql_query("PRAGMA journal_mode = WAL").get_result::<JournalMode>(&mut conn)?;
    if !mode.journal_mode.eq_ignore_ascii_case("wal") {
        tracing::warn!(mode = %mode.journal_mode, "SQLite refused WAL mode; concurrent reads will block");
    }
    Ok(pool)
}

/// Opens a pool on a fresh in-memory database.
pub(crate) fn open_in_memory() -> Result<DbPool, DbError> {
    // Each in-memory connection is its own database, so the pool holds exactly one and
    // never closes it: closing it would throw the data away.
    let pool = Pool::builder()
        .max_size(1)
        .idle_timeout(None)
        .max_lifetime(None)
        .connection_customizer(Box::new(ConnectionOptions))
        .build(ConnectionManager::new(":memory:"))?;
    Ok(pool)
}

/// The row `PRAGMA journal_mode` returns.
#[derive(QueryableByName)]
struct JournalMode {
    #[diesel(sql_type = Text)]
    journal_mode: String,
}
