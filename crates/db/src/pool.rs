//! The r2d2 connection pool and the pragmas applied to every connection.
//!
//! Every write must go through `conn.immediate_transaction(...)`: taking the write lock up
//! front avoids the deadlock where two readers both try to upgrade to writers.

use std::path::Path;

use diesel::connection::SimpleConnection;
use diesel::prelude::*;
use diesel::r2d2::{ConnectionManager, CustomizeConnection, Pool};
use diesel::sql_types::{Integer, Text};

use crate::error::DbError;

pub(crate) type DbPool = Pool<ConnectionManager<SqliteConnection>>;

const FILE_POOL_SIZE: u32 = 4;

const CONNECTION_PRAGMAS: &str = "
    PRAGMA busy_timeout = 5000;
    PRAGMA foreign_keys = ON;
    PRAGMA synchronous = NORMAL;
    PRAGMA secure_delete = ON;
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

/// Rewrites the database without the space that deleted rows left behind.
pub(crate) fn vacuum(conn: &mut SqliteConnection) -> Result<(), DbError> {
    Ok(conn.batch_execute("VACUUM")?)
}

/// Moves the WAL file's content into the database and empties it, as it can still hold rows
/// deleted since.
pub(crate) fn empty_wal(conn: &mut SqliteConnection) -> Result<(), DbError> {
    let checkpoint =
        diesel::sql_query("PRAGMA wal_checkpoint(TRUNCATE)").get_result::<Checkpoint>(conn)?;
    if checkpoint.busy != 0 {
        return Err(DbError::WalInUse);
    }
    Ok(())
}

/// The part of the row `PRAGMA wal_checkpoint` returns that says whether it was held up.
#[derive(QueryableByName)]
struct Checkpoint {
    #[diesel(sql_type = Integer)]
    busy: i32,
}

/// The row `PRAGMA journal_mode` returns.
#[derive(QueryableByName)]
struct JournalMode {
    #[diesel(sql_type = Text)]
    journal_mode: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::{query_int, query_text, temp_db_path};

    #[test]
    fn file_database_creates_missing_folders() {
        let (dir, _) = temp_db_path();
        let path = dir
            .path()
            .join("nested")
            .join("folder")
            .join("paperplane.db");
        open_file(&path).unwrap();
        assert!(path.exists());
    }

    #[test]
    fn journal_mode_is_wal() {
        let (_dir, path) = temp_db_path();
        let pool = open_file(&path).unwrap();
        let mode = query_text(
            &mut pool.get().unwrap(),
            "SELECT journal_mode AS v FROM pragma_journal_mode",
        );
        assert_eq!(mode, "wal");
    }

    #[test]
    fn every_pooled_connection_has_the_pragmas() {
        let (_dir, path) = temp_db_path();
        let pool = open_file(&path).unwrap();
        // Hold them all at once so each is a distinct connection.
        let mut conns: Vec<_> = (0..FILE_POOL_SIZE).map(|_| pool.get().unwrap()).collect();
        for conn in &mut conns {
            assert_eq!(
                query_int(conn, "SELECT foreign_keys AS v FROM pragma_foreign_keys"),
                1
            );
            assert_eq!(
                query_int(conn, "SELECT timeout AS v FROM pragma_busy_timeout"),
                5000
            );
            // 1 is NORMAL.
            assert_eq!(
                query_int(conn, "SELECT synchronous AS v FROM pragma_synchronous"),
                1
            );
            assert_eq!(
                query_int(conn, "SELECT secure_delete AS v FROM pragma_secure_delete"),
                1
            );
        }
    }

    #[test]
    fn in_memory_database_keeps_data_between_checkouts() {
        let pool = open_in_memory().unwrap();
        pool.get()
            .unwrap()
            .batch_execute("CREATE TABLE t (x INTEGER); INSERT INTO t VALUES (7);")
            .unwrap();
        assert_eq!(
            query_int(&mut pool.get().unwrap(), "SELECT x AS v FROM t"),
            7
        );
    }
}
