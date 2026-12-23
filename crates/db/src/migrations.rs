//! SQL migrations compiled into the binary and applied when the database opens.
//!
//! Rules for `migrations/`: every migration has an `up.sql` and a working `down.sql`; a
//! migration that has shipped is never edited, only followed by a new one; folders use
//! Diesel's timestamp prefix plus a short snake_case description.

use std::collections::HashSet;
use std::fs;
use std::io;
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

pub(crate) fn back_up(conn: &mut SqliteConnection, db_file: &Path) -> Result<(), DbError> {
    remove_backup(db_file)?;
    let target = backup_path(db_file);
    let target_str = target
        .to_str()
        .ok_or_else(|| DbError::InvalidPath(target.clone()))?;

    diesel::sql_query("VACUUM INTO ?")
        .bind::<Text, _>(target_str)
        .execute(conn)?;
    tracing::info!(backup = %target.display(), "backed up database before upgrading");
    Ok(())
}

/// Deletes the copy made before the last upgrade, if there is one.
pub(crate) fn remove_backup(db_file: &Path) -> io::Result<()> {
    match fs::remove_file(backup_path(db_file)) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

pub(crate) fn backup_path(db_file: &Path) -> PathBuf {
    // `paperplane.db` becomes `paperplane.db.bak`.
    let mut name = db_file.file_name().unwrap_or_default().to_owned();
    name.push(".bak");
    db_file.with_file_name(name)
}

#[cfg(test)]
mod tests {
    use diesel::connection::SimpleConnection;

    use super::*;
    use crate::Database;
    use crate::test_util::{query_int, query_text, schema_snapshot, temp_db_path};

    const ONE_MESSAGE: &str = "
        INSERT INTO accounts (id, provider, email, scopes, created_at, updated_at)
            VALUES (1, 'gmail', 'a@example.com', '', 0, 0);
        INSERT INTO labels (id, account_id, remote_id, name, kind)
            VALUES (1, 1, 'INBOX', 'Inbox', 'system');
        INSERT INTO threads (id, account_id, remote_id, subject, snippet, last_message_at)
            VALUES (1, 1, 't1', 'Lunch', 'Noon?', 1000);
        INSERT INTO messages
            (id, account_id, thread_id, remote_id, from_addr, to_addrs, subject, date, snippet, size)
            VALUES (1, 1, 1, 'm1', 'b@example.com', 'a@example.com', 'Lunch', 1000, 'Noon?', 10);
        INSERT INTO message_labels (message_id, label_id) VALUES (1, 1);
        INSERT INTO bodies (message_id, text, raw_size) VALUES (1, 'Noon at the cafe?', 10);
        INSERT INTO sync_state (account_id, history_id) VALUES (1, '42');
    ";

    fn migration_count() -> i64 {
        let all = MigrationSource::<Sqlite>::migrations(&MIGRATIONS).unwrap();
        i64::try_from(all.len()).unwrap()
    }

    #[test]
    fn migrations_apply_cleanly_to_an_empty_database() {
        let db = Database::open_in_memory().unwrap();
        let mut conn = db.pool.get().unwrap();
        assert!(conn.pending_migrations(MIGRATIONS).unwrap().is_empty());
        let tables = schema_snapshot(&mut conn).join("\n");
        assert!(tables.contains("table settings"));
        assert!(tables.contains("table accounts"));
    }

    #[test]
    fn opening_twice_runs_migrations_once() {
        let (_dir, path) = temp_db_path();
        drop(Database::open(&path).unwrap());
        let db = Database::open(&path).unwrap();
        let applied = query_int(
            &mut db.pool.get().unwrap(),
            "SELECT count(*) AS v FROM __diesel_schema_migrations",
        );
        assert_eq!(applied, migration_count());
        // Nothing was pending on the second open, so nothing was backed up.
        assert!(!backup_path(&path).exists());
    }

    #[test]
    fn down_then_up_ends_at_the_same_schema() {
        let db = Database::open_in_memory().unwrap();
        let mut conn = db.pool.get().unwrap();
        let before = schema_snapshot(&mut conn);
        conn.revert_all_migrations(MIGRATIONS).unwrap();
        assert!(
            schema_snapshot(&mut conn).is_empty(),
            "down.sql left tables behind"
        );
        conn.run_pending_migrations(MIGRATIONS).unwrap();
        assert_eq!(schema_snapshot(&mut conn), before);
    }

    #[test]
    fn threads_starred_before_the_column_existed_are_found() {
        let db = Database::open_in_memory().unwrap();
        let mut conn = db.pool.get().unwrap();
        // Back to before `add_thread_starred`, undoing the compose tables, signatures,
        // attachments, thread senders, label colors and attachment flags that came after it.
        for _ in 0..7 {
            conn.revert_last_migration(MIGRATIONS).unwrap();
        }
        conn.batch_execute(ONE_MESSAGE).unwrap();
        conn.batch_execute(
            "INSERT INTO threads (id, account_id, remote_id, subject, snippet, last_message_at)
                 VALUES (2, 1, 't2', 'Dinner', 'Seven?', 2000);
             UPDATE labels SET remote_id = 'STARRED';",
        )
        .unwrap();
        conn.run_pending_migrations(MIGRATIONS).unwrap();
        let starred = "SELECT group_concat(id) + 0 AS v FROM threads WHERE starred";
        assert_eq!(query_int(&mut conn, starred), 1);
    }

    #[test]
    fn bodies_from_before_attachments_do_not_know_theirs() {
        let db = Database::open_in_memory().unwrap();
        let mut conn = db.pool.get().unwrap();
        // Back to before `add_attachments`, undoing the thread senders, label colors and
        // attachment flags that came after it.
        for _ in 0..4 {
            conn.revert_last_migration(MIGRATIONS).unwrap();
        }
        conn.batch_execute(ONE_MESSAGE).unwrap();
        conn.run_pending_migrations(MIGRATIONS).unwrap();
        let unknown = "SELECT count(*) AS v FROM bodies WHERE NOT attachments_known";
        assert_eq!(query_int(&mut conn, unknown), 1);
    }

    #[test]
    fn threads_from_before_senders_were_kept_name_theirs() {
        let db = Database::open_in_memory().unwrap();
        let mut conn = db.pool.get().unwrap();
        // Back to before `add_thread_sender`, undoing the label colors and attachment flags
        // that came after it.
        for _ in 0..3 {
            conn.revert_last_migration(MIGRATIONS).unwrap();
        }
        conn.batch_execute(ONE_MESSAGE).unwrap();
        // A second thread, which the account wrote all of.
        conn.batch_execute(
            "INSERT INTO labels (id, account_id, remote_id, name, kind)
                 VALUES (2, 1, 'SENT', 'Sent', 'system');
             INSERT INTO threads (id, account_id, remote_id, subject, snippet, last_message_at)
                 VALUES (2, 1, 't2', 'Dinner', 'Seven?', 2000);
             INSERT INTO messages (id, account_id, thread_id, remote_id, from_addr, to_addrs,
                                   subject, date, snippet, size)
                 VALUES (2, 1, 2, 'm2', 'a@example.com', 'c@example.com', 'Dinner', 2000,
                         'Seven?', 10);
             INSERT INTO message_labels (message_id, label_id) VALUES (2, 2);",
        )
        .unwrap();
        conn.run_pending_migrations(MIGRATIONS).unwrap();
        let people = "SELECT group_concat(concat_ws('|', sender, recipients), ';') AS v
            FROM (SELECT sender, recipients FROM threads ORDER BY id)";
        assert_eq!(
            query_text(&mut conn, people),
            "b@example.com|a@example.com;|c@example.com"
        );
    }

    #[test]
    fn threads_with_files_already_downloaded_are_marked() {
        let db = Database::open_in_memory().unwrap();
        let mut conn = db.pool.get().unwrap();
        conn.revert_last_migration(MIGRATIONS).unwrap();
        conn.batch_execute(ONE_MESSAGE).unwrap();
        // A second thread whose only file is a picture shown in its text.
        conn.batch_execute(
            "INSERT INTO threads (id, account_id, remote_id, subject, snippet, last_message_at)
                 VALUES (2, 1, 't2', 'Dinner', 'Seven?', 2000);
             INSERT INTO messages (id, account_id, thread_id, remote_id, from_addr, to_addrs,
                                   subject, date, snippet, size)
                 VALUES (2, 1, 2, 'm2', 'b@example.com', 'a@example.com', 'Dinner', 2000,
                         'Seven?', 10);
             INSERT INTO message_attachments VALUES (1, 0, 'menu.pdf', 'application/pdf', 5, 0);
             INSERT INTO message_attachments VALUES (2, 0, 'logo.png', 'image/png', 5, 1);",
        )
        .unwrap();
        conn.run_pending_migrations(MIGRATIONS).unwrap();
        let marked = "SELECT group_concat(id) + 0 AS v FROM threads WHERE has_attachments";
        assert_eq!(query_int(&mut conn, marked), 1);
    }

    #[test]
    fn database_from_a_newer_version_is_refused() {
        let (_dir, path) = temp_db_path();
        let db = Database::open(&path).unwrap();
        db.pool
            .get()
            .unwrap()
            .batch_execute(
                "INSERT INTO __diesel_schema_migrations (version) VALUES ('29991231235959');",
            )
            .unwrap();
        drop(db);
        let err = Database::open(&path).unwrap_err().to_string();
        assert!(err.contains("newer version of Paperplane"), "{err}");
    }

    #[test]
    fn backup_is_a_complete_copy() {
        let (_dir, path) = temp_db_path();
        let db = Database::open(&path).unwrap();
        let mut conn = db.pool.get().unwrap();
        // Still in the WAL file, not yet checkpointed into the main file.
        conn.batch_execute("INSERT INTO settings VALUES ('counter', '42', 0);")
            .unwrap();
        back_up(&mut conn, &path).unwrap();
        let mut copy = SqliteConnection::establish(backup_path(&path).to_str().unwrap()).unwrap();
        assert_eq!(
            query_int(
                &mut copy,
                "SELECT CAST(value AS INTEGER) AS v FROM settings"
            ),
            42
        );
        // Windows does not delete a file that is open.
        drop(copy);
        // A second backup replaces the first instead of failing.
        back_up(&mut conn, &path).unwrap();
    }

    #[test]
    fn backup_name_appends_bak() {
        assert_eq!(
            backup_path(Path::new("/data/paperplane.db")),
            Path::new("/data/paperplane.db.bak")
        );
    }

    #[test]
    fn deleting_an_account_deletes_its_mail() {
        let db = Database::open_in_memory().unwrap();
        let mut conn = db.pool.get().unwrap();
        conn.batch_execute(ONE_MESSAGE).unwrap();
        conn.batch_execute(
            "INSERT INTO drafts (account_id, to_addrs, cc_addrs, bcc_addrs, subject, body_json,
                                 updated_at)
                 VALUES (1, '', '', '', 'Hi', '{\"blocks\":[]}', 0);
             INSERT INTO contacts (account_id, email_key, email, last_used_at)
                 VALUES (1, 'b@example.com', 'b@example.com', 0);
             INSERT INTO signatures (account_id, name, body_json, updated_at)
                 VALUES (1, 'Work', '{\"blocks\":[]}', 0);
             INSERT INTO draft_attachments (draft_id, position, name, mime_type, size, file)
                 SELECT id, 0, 'a.txt', 'text/plain', 1, 'f1' FROM drafts;
             INSERT INTO message_attachments VALUES (1, 0, 'a.txt', 'text/plain', 1, 0);",
        )
        .unwrap();
        conn.batch_execute("DELETE FROM accounts;").unwrap();
        for table in [
            "labels",
            "threads",
            "messages",
            "message_labels",
            "bodies",
            "sync_state",
            "drafts",
            "contacts",
            "signatures",
            "draft_attachments",
            "message_attachments",
        ] {
            let left = query_int(&mut conn, &format!("SELECT count(*) AS v FROM {table}"));
            assert_eq!(left, 0, "{table}");
        }
    }

    #[test]
    fn search_rows_can_be_replaced_and_deleted() {
        let db = Database::open_in_memory().unwrap();
        let mut conn = db.pool.get().unwrap();
        let mut hits = |change: &str, word: &str| {
            conn.batch_execute(change).unwrap();
            query_int(
                &mut conn,
                &format!(
                    "SELECT count(*) AS v FROM messages_fts WHERE messages_fts MATCH '{word}'"
                ),
            )
        };
        let insert = "INSERT INTO messages_fts (rowid, subject, from_addr, snippet, body)
                      VALUES (1, 'Lunch', 'b@example.com', 'Noon?', '');";
        let replace =
            "INSERT OR REPLACE INTO messages_fts (rowid, subject, from_addr, snippet, body)
                       VALUES (1, 'Dinner', 'b@example.com', 'Seven?', 'At the cafe');";
        assert_eq!(hits(insert, "lunch"), 1);
        assert_eq!(hits(replace, "cafe"), 1);
        assert_eq!(hits("", "lunch"), 0);
        assert_eq!(hits("DELETE FROM messages_fts WHERE rowid = 1;", "cafe"), 0);
    }
}
