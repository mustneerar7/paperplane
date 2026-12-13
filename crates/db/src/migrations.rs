//! SQL migrations compiled into the binary and applied when the database opens.
//!
//! Rules for `migrations/`: every migration has an `up.sql` and a working `down.sql`; a
//! migration that has shipped is never edited, only followed by a new one; folders use
//! Diesel's timestamp prefix plus a short snake_case description.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use diesel::migration::MigrationSource;
use diesel::prelude::*;
use diesel::sql_types::Text;
use diesel::sqlite::Sqlite;
use diesel_migrations::{EmbeddedMigrations, MigrationHarness, embed_migrations};

use crate::error::DbError;

const MIGRATIONS: EmbeddedMigrations = embed_migrations!("migrations");

// `backup` is the database file to copy before upgrading, or `None` when in memory.
pub(crate) fn run(conn: &mut SqliteConnection, backup: Option<&Path>) -> Result<(), DbError> {
    let applied = conn.applied_migrations().map_err(DbError::migration)?;

    let known: HashSet<String> = MigrationSource::<Sqlite>::migrations(&MIGRATIONS)
        .map_err(DbError::migration)?
        .iter()
        .map(|m| m.name().version().to_string())
        .collect();

    let unknown: Vec<String> = applied
        .iter()
        .map(ToString::to_string)
        .filter(|v| !known.contains(v))
        .collect();

    if !unknown.is_empty() {
        return Err(DbError::NewerSchema(unknown));
    }

    let pending = conn
        .pending_migrations(MIGRATIONS)
        .map_err(DbError::migration)?;
    if pending.is_empty() {
        return Ok(());
    }

    if let Some(db_file) = backup.filter(|_| !applied.is_empty()) {
        back_up(conn, db_file)?;
    }

    for migration in pending {
        conn.run_migration(&*migration)
            .map_err(DbError::migration)?;
        tracing::info!(migration = %migration.name(), "applied migration");
    }
    Ok(())
}

fn back_up(conn: &mut SqliteConnection, db_file: &Path) -> Result<(), DbError> {
    let target = backup_path(db_file);

    match std::fs::remove_file(&target) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
        _ => {}
    }
    let target_str = target
        .to_str()
        .ok_or_else(|| DbError::InvalidPath(target.clone()))?;

    diesel::sql_query("VACUUM INTO ?")
        .bind::<Text, _>(target_str)
        .execute(conn)?;
    tracing::info!(backup = %target.display(), "backed up database before upgrading");
    Ok(())
}

fn backup_path(db_file: &Path) -> PathBuf {
    // `paperplane.db` becomes `paperplane.db.bak`.
    let mut name = db_file.file_name().unwrap_or_default().to_owned();
    name.push(".bak");
    db_file.with_file_name(name)
}
