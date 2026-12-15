use std::path::PathBuf;

use diesel::prelude::*;
use diesel::sql_types::{BigInt, Text};
use paperplane_core::{AccountId, AccountStatus, NewAccount, ProviderKind};
use tempfile::TempDir;

use crate::Database;

// The folder is deleted when the TempDir drops, so tests leave no files behind.
pub(crate) fn temp_db_path() -> (TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("paperplane.db");
    (dir, path)
}

pub(crate) fn add_account(db: &Database, email: &str) -> AccountId {
    let account = NewAccount {
        provider: ProviderKind::Gmail,
        email: email.to_owned(),
        display_name: None,
        avatar: None,
        scopes: vec![],
        status: AccountStatus::Active,
    };
    db.accounts().insert(&account).unwrap().id
}

#[derive(QueryableByName)]
struct IntRow {
    #[diesel(sql_type = BigInt)]
    v: i64,
}

#[derive(QueryableByName)]
struct TextRow {
    #[diesel(sql_type = Text)]
    v: String,
}

// `sql` must return one row with one column named `v`.
pub(crate) fn query_int(conn: &mut SqliteConnection, sql: &str) -> i64 {
    diesel::sql_query(sql).get_result::<IntRow>(conn).unwrap().v
}

pub(crate) fn query_text(conn: &mut SqliteConnection, sql: &str) -> String {
    diesel::sql_query(sql)
        .get_result::<TextRow>(conn)
        .unwrap()
        .v
}

#[derive(QueryableByName)]
struct PlanRow {
    #[diesel(sql_type = Text)]
    detail: String,
}

pub(crate) fn query_plan(conn: &mut SqliteConnection, sql: &str) -> String {
    diesel::sql_query(format!("EXPLAIN QUERY PLAN {sql}"))
        .load::<PlanRow>(conn)
        .unwrap()
        .into_iter()
        .map(|r| r.detail)
        .collect::<Vec<_>>()
        .join("\n")
}

// Every table, index and trigger with its SQL, ignoring SQLite's own and Diesel's bookkeeping.
pub(crate) fn schema_snapshot(conn: &mut SqliteConnection) -> Vec<String> {
    diesel::sql_query(
        "SELECT type || ' ' || name || ': ' || coalesce(sql, '') AS v FROM sqlite_master \
         WHERE name NOT LIKE 'sqlite_%' AND name != '__diesel_schema_migrations' ORDER BY type, name",
    )
    .load::<TextRow>(conn)
    .unwrap()
    .into_iter()
    .map(|r| r.v)
    .collect()
}
