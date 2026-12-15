//! Row structs that map tables to Rust, converted to core domain types in the repositories.

use diesel::prelude::*;
use diesel::sqlite::Sqlite;

use crate::schema::{accounts, settings};

#[derive(Debug, Queryable, Selectable)]
#[diesel(table_name = settings, check_for_backend(Sqlite))]
#[expect(
    dead_code,
    reason = "settings reads select only `value`; kept for whole-row reads"
)]
pub(crate) struct SettingRow {
    pub(crate) key: String,
    pub(crate) value: String,
    pub(crate) updated_at: i64,
}

#[derive(Debug, Insertable)]
#[diesel(table_name = settings)]
pub(crate) struct NewSettingRow<'a> {
    pub(crate) key: &'a str,
    pub(crate) value: &'a str,
    pub(crate) updated_at: i64,
}

#[derive(Debug, Queryable, Selectable)]
#[diesel(table_name = accounts, check_for_backend(Sqlite))]
pub(crate) struct AccountRow {
    pub(crate) id: i64,
    pub(crate) provider: String,
    pub(crate) email: String,
    pub(crate) display_name: Option<String>,
    pub(crate) scopes: String,
    pub(crate) status: String,
    pub(crate) created_at: i64,
    pub(crate) avatar: Option<Vec<u8>>,
}

#[derive(Debug, Insertable)]
#[diesel(table_name = accounts)]
pub(crate) struct NewAccountRow<'a> {
    pub(crate) provider: &'a str,
    pub(crate) email: &'a str,
    pub(crate) display_name: Option<&'a str>,
    pub(crate) scopes: &'a str,
    pub(crate) status: &'a str,
    pub(crate) created_at: i64,
    pub(crate) updated_at: i64,
    pub(crate) avatar: Option<&'a [u8]>,
}
