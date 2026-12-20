use std::path::PathBuf;

use diesel::prelude::*;
use diesel::sql_types::{Binary, Nullable};
use diesel::upsert::excluded;
use paperplane_core::{
    Account, AccountId, AccountRepository, AccountStatus, Avatar, CoreError, CoreResult,
    NewAccount, ProviderKind, Timestamp,
};

use crate::error::DbError;
use crate::files::DraftFiles;
use crate::migrations;
use crate::models::{AccountRow, NewAccountRow};
use crate::pool::{self, DbPool};
use crate::repo::search;
use crate::schema::{accounts, draft_attachments, drafts};

define_sql_function! {
    fn coalesce(first: Nullable<Binary>, second: Nullable<Binary>) -> Nullable<Binary>;
}

pub(crate) struct DieselAccounts {
    pool: DbPool,
    files: DraftFiles,
    db_file: Option<PathBuf>,
}

impl DieselAccounts {
    pub(crate) fn new(pool: DbPool, files: DraftFiles, db_file: Option<PathBuf>) -> Self {
        Self {
            pool,
            files,
            db_file,
        }
    }

    fn upsert(&self, account: &NewAccount) -> Result<Account, DbError> {
        let mut conn = self.pool.get()?;
        let now = Timestamp::now().as_millis();
        let scopes = account.scopes.join(" ");
        let row = NewAccountRow {
            provider: provider_to_str(account.provider),
            email: &account.email,
            display_name: account.display_name.as_deref(),
            scopes: &scopes,
            status: status_to_str(account.status),
            created_at: now,
            updated_at: now,
            avatar: account.avatar.as_ref().map(Avatar::bytes),
        };
        // Signing in again keeps the id and created_at, and refreshes everything else. A
        // picture that could not be downloaded this time keeps the one from before.
        let stored = conn.immediate_transaction(|conn| {
            diesel::insert_into(accounts::table)
                .values(&row)
                .on_conflict((accounts::provider, accounts::email))
                .do_update()
                .set((
                    accounts::display_name.eq(row.display_name),
                    accounts::scopes.eq(row.scopes),
                    accounts::status.eq(row.status),
                    accounts::avatar.eq(coalesce(excluded(accounts::avatar), accounts::avatar)),
                    accounts::updated_at.eq(now),
                ))
                .returning(AccountRow::as_returning())
                .get_result(conn)
        })?;
        row_to_account(stored)
    }

    fn find(&self, id: AccountId) -> Result<Option<Account>, DbError> {
        let mut conn = self.pool.get()?;
        accounts::table
            .find(id.get())
            .select(AccountRow::as_select())
            .first(&mut conn)
            .optional()?
            .map(row_to_account)
            .transpose()
    }

    fn all(&self) -> Result<Vec<Account>, DbError> {
        let mut conn = self.pool.get()?;
        accounts::table
            .select(AccountRow::as_select())
            .order((accounts::created_at.asc(), accounts::id.asc()))
            .load(&mut conn)?
            .into_iter()
            .map(row_to_account)
            .collect()
    }

    fn set_status(&self, id: AccountId, status: AccountStatus) -> Result<usize, DbError> {
        let mut conn = self.pool.get()?;
        let now = Timestamp::now().as_millis();
        let changed = conn.immediate_transaction(|conn| {
            diesel::update(accounts::table.find(id.get()))
                .set((
                    accounts::status.eq(status_to_str(status)),
                    accounts::updated_at.eq(now),
                ))
                .execute(conn)
        })?;
        Ok(changed)
    }

    fn remove(&self, id: AccountId) -> Result<(), DbError> {
        let mut conn = self.pool.get()?;
        let files: Vec<String> = conn.immediate_transaction(|conn| {
            let files = draft_attachments::table
                .inner_join(drafts::table)
                .filter(drafts::account_id.eq(id.get()))
                .select(draft_attachments::file)
                .load(conn)?;
            search::remove_account(conn, id.get())?;
            diesel::delete(accounts::table.find(id.get())).execute(conn)?;
            diesel::QueryResult::Ok(files)
        })?;
        self.files.remove(&files);
        self.erase_traces(&mut conn);
        Ok(())
    }

    /// Clears what deleting an account's rows leaves on the disk: the copy from before the last
    /// upgrade, the words in the search index, and old content in the database and WAL files.
    /// The account is already gone, so a failure is only logged.
    fn erase_traces(&self, conn: &mut SqliteConnection) {
        if let Some(db_file) = &self.db_file
            && let Err(error) = migrations::remove_backup(db_file)
        {
            tracing::warn!(%error, "could not delete the database backup after removing an account");
        }
        // In this order, as each step leaves its old content for the next one to clear.
        let steps = [
            search::purge_deleted(conn).map_err(DbError::from),
            pool::vacuum(conn),
            pool::empty_wal(conn),
        ];
        for error in steps.into_iter().filter_map(Result::err) {
            tracing::warn!(%error, "could not erase all traces of a removed account");
        }
    }
}

impl AccountRepository for DieselAccounts {
    fn insert(&self, account: &NewAccount) -> CoreResult<Account> {
        Ok(self.upsert(account)?)
    }

    fn get(&self, id: AccountId) -> CoreResult<Option<Account>> {
        Ok(self.find(id)?)
    }

    fn list(&self) -> CoreResult<Vec<Account>> {
        Ok(self.all()?)
    }

    fn update_status(&self, id: AccountId, status: AccountStatus) -> CoreResult<()> {
        if self.set_status(id, status)? == 0 {
            return Err(CoreError::NotFound("account"));
        }
        Ok(())
    }

    fn delete(&self, id: AccountId) -> CoreResult<()> {
        Ok(self.remove(id)?)
    }
}

fn row_to_account(row: AccountRow) -> Result<Account, DbError> {
    Ok(Account {
        id: AccountId::new(row.id),
        provider: provider_from_str(&row.provider)?,
        email: row.email,
        display_name: row.display_name,
        avatar: row.avatar.map(Avatar::new),
        scopes: row.scopes.split_whitespace().map(str::to_owned).collect(),
        status: status_from_str(&row.status)?,
        created_at: Timestamp::from_millis(row.created_at),
    })
}

// Stored strings are part of the schema: never change an existing one.

fn provider_to_str(provider: ProviderKind) -> &'static str {
    match provider {
        ProviderKind::Gmail => "gmail",
    }
}

fn provider_from_str(value: &str) -> Result<ProviderKind, DbError> {
    match value {
        "gmail" => Ok(ProviderKind::Gmail),
        _ => Err(DbError::unknown_value("accounts.provider", value)),
    }
}

fn status_to_str(status: AccountStatus) -> &'static str {
    match status {
        AccountStatus::Active => "active",
        AccountStatus::NeedsReauth => "needs_reauth",
        AccountStatus::Disabled => "disabled",
    }
}

fn status_from_str(value: &str) -> Result<AccountStatus, DbError> {
    match value {
        "active" => Ok(AccountStatus::Active),
        "needs_reauth" => Ok(AccountStatus::NeedsReauth),
        "disabled" => Ok(AccountStatus::Disabled),
        _ => Err(DbError::unknown_value("accounts.status", value)),
    }
}

#[cfg(test)]
mod tests {
    use diesel::connection::SimpleConnection;
    use paperplane_core::{AccountId, AccountStatus, Avatar, CoreError, NewAccount, ProviderKind};

    use crate::Database;
    use crate::migrations::{back_up, backup_path};
    use crate::repo::search;
    use crate::test_util::{add_account, query_int, temp_db_path};

    /// Stores messages with `word` in their subject, snippet and, `repeat` times, their body.
    /// A draft and a contact have it too.
    fn add_mail(db: &Database, account: AccountId, word: &str, messages: i64, repeat: usize) {
        let mut conn = db.pool.get().unwrap();
        let account = account.get();
        let body = format!("{word} ").repeat(repeat);
        for n in 1..=messages {
            let id = account * 1000 + n;
            conn.batch_execute(&format!(
                "INSERT INTO threads (id, account_id, remote_id, subject, snippet, last_message_at)
                     VALUES ({id}, {account}, 't{id}', '{word}', '{word}', 0);
                 INSERT INTO messages (id, account_id, thread_id, remote_id, from_addr, to_addrs,
                                       subject, date, snippet, size)
                     VALUES ({id}, {account}, {id}, 'm{id}', 'b@example.com', '', '{word}', 0,
                             '{word}', 1);
                 INSERT INTO bodies (message_id, text, raw_size) VALUES ({id}, '{body}', 1);"
            ))
            .unwrap();
            search::index(&mut conn, id).unwrap();
        }
        conn.batch_execute(&format!(
            "INSERT INTO drafts (account_id, to_addrs, cc_addrs, bcc_addrs, subject, body_json,
                                 updated_at)
                 VALUES ({account}, '', '', '', '{word}', '{{\"blocks\":[]}}', 0);
             INSERT INTO contacts (account_id, email_key, email, last_used_at)
                 VALUES ({account}, '{word}@example.com', '{word}@example.com', 0);"
        ))
        .unwrap();
    }

    fn files_with(folder: &std::path::Path, word: &str) -> Vec<String> {
        let mut found: Vec<_> = std::fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| {
                let content = std::fs::read(path).unwrap();
                content.windows(word.len()).any(|w| w == word.as_bytes())
            })
            .map(|path| path.file_name().unwrap().to_str().unwrap().to_owned())
            .collect();
        found.sort();
        found
    }

    fn new_account(email: &str, name: &str, scopes: &[&str]) -> NewAccount {
        NewAccount {
            provider: ProviderKind::Gmail,
            email: email.to_owned(),
            display_name: Some(name.to_owned()),
            avatar: None,
            scopes: scopes.iter().map(|s| (*s).to_owned()).collect(),
            status: AccountStatus::Active,
        }
    }

    #[test]
    fn insert_returns_the_stored_account() {
        let db = Database::open_in_memory().unwrap();
        let account = db
            .accounts()
            .insert(&new_account(
                "a@example.com",
                "Ann",
                &["gmail.readonly", "openid"],
            ))
            .unwrap();
        assert_eq!(account.email, "a@example.com");
        assert_eq!(account.scopes, ["gmail.readonly", "openid"]);
        assert_eq!(db.accounts().get(account.id), Ok(Some(account)));
    }

    // Also the spec's "upsert with RETURNING works on the bundled SQLite" check.
    #[test]
    fn signing_in_again_updates_the_same_row() {
        let db = Database::open_in_memory().unwrap();
        let accounts = db.accounts();
        let first = accounts
            .insert(&new_account("a@example.com", "Ann", &["one"]))
            .unwrap();
        accounts
            .update_status(first.id, AccountStatus::NeedsReauth)
            .unwrap();

        let again = accounts
            .insert(&new_account("a@example.com", "Ann B", &["one", "two"]))
            .unwrap();
        assert_eq!(again.id, first.id);
        assert_eq!(again.created_at, first.created_at);
        assert_eq!(again.display_name.as_deref(), Some("Ann B"));
        assert_eq!(again.scopes, ["one", "two"]);
        assert_eq!(again.status, AccountStatus::Active);
        assert_eq!(accounts.list().unwrap().len(), 1);
    }

    #[test]
    fn the_avatar_is_stored_and_replaced_on_sign_in() {
        let db = Database::open_in_memory().unwrap();
        let accounts = db.accounts();
        let mut account = new_account("a@example.com", "Ann", &[]);
        account.avatar = Some(Avatar::new(vec![1, 2, 3]));
        let stored = accounts.insert(&account).unwrap();
        assert_eq!(stored.avatar, account.avatar);
        assert_eq!(
            accounts.get(stored.id).unwrap().unwrap().avatar,
            account.avatar
        );

        account.avatar = Some(Avatar::new(vec![4, 5]));
        assert_eq!(accounts.insert(&account).unwrap().avatar, account.avatar);

        let kept = account.avatar.take();
        assert_eq!(accounts.insert(&account).unwrap().avatar, kept);
    }

    #[test]
    fn list_is_oldest_first() {
        let db = Database::open_in_memory().unwrap();
        let accounts = db.accounts();
        for email in ["a@example.com", "b@example.com", "c@example.com"] {
            accounts.insert(&new_account(email, "x", &[])).unwrap();
        }
        let emails: Vec<_> = accounts
            .list()
            .unwrap()
            .into_iter()
            .map(|a| a.email)
            .collect();
        assert_eq!(emails, ["a@example.com", "b@example.com", "c@example.com"]);
    }

    #[test]
    fn missing_ids() {
        let db = Database::open_in_memory().unwrap();
        let accounts = db.accounts();
        let missing = AccountId::new(999);
        assert_eq!(accounts.get(missing), Ok(None));
        assert_eq!(
            accounts.update_status(missing, AccountStatus::Disabled),
            Err(CoreError::NotFound("account"))
        );
        assert_eq!(accounts.delete(missing), Ok(()));
    }

    #[test]
    fn delete_removes_the_account() {
        let db = Database::open_in_memory().unwrap();
        let accounts = db.accounts();
        let account = accounts
            .insert(&new_account("a@example.com", "Ann", &[]))
            .unwrap();
        accounts.delete(account.id).unwrap();
        assert_eq!(accounts.get(account.id), Ok(None));
    }

    #[test]
    fn a_deleted_account_leaves_nothing_in_the_files() {
        let (dir, path) = temp_db_path();
        let db = Database::open(&path).unwrap();
        let gone = add_account(&db, "ann@example.com");
        let kept = add_account(&db, "bo@example.com");
        // Few but long messages: SQLite cleans the search index by itself once enough of its
        // rows are deleted, and this has to work below that too.
        add_mail(&db, gone, "xylophone", 5, 20_000);
        add_mail(&db, kept, "marmalade", 200, 200);
        search::purge_deleted(&mut db.pool.get().unwrap()).unwrap();
        back_up(&mut db.pool.get().unwrap(), &path).unwrap();
        crate::pool::empty_wal(&mut db.pool.get().unwrap()).unwrap();
        let size = std::fs::metadata(&path).unwrap().len();
        let everywhere = ["paperplane.db", "paperplane.db.bak"];
        assert_eq!(files_with(dir.path(), "xylophone"), everywhere);

        db.accounts().delete(gone).unwrap();

        // The database is still open, so this covers the WAL file as well.
        let none: [&str; 0] = [];
        assert_eq!(files_with(dir.path(), "xylophone"), none);
        assert_eq!(files_with(dir.path(), "ann@example.com"), none);
        assert!(!backup_path(&path).exists());
        assert!(std::fs::metadata(&path).unwrap().len() < size * 3 / 4);

        let mut conn = db.pool.get().unwrap();
        for count in [
            "SELECT count(*) AS v FROM bodies WHERE text LIKE 'marmalade%'",
            "SELECT count(*) AS v FROM messages_fts WHERE messages_fts MATCH 'marmalade'",
        ] {
            assert_eq!(query_int(&mut conn, count), 200, "{count}");
        }
    }

    #[test]
    fn every_status_round_trips() {
        let db = Database::open_in_memory().unwrap();
        let accounts = db.accounts();
        let account = accounts
            .insert(&new_account("a@example.com", "Ann", &[]))
            .unwrap();
        for status in [
            AccountStatus::NeedsReauth,
            AccountStatus::Disabled,
            AccountStatus::Active,
        ] {
            accounts.update_status(account.id, status).unwrap();
            assert_eq!(
                accounts.get(account.id).unwrap().map(|a| a.status),
                Some(status)
            );
        }
    }

    #[test]
    fn unknown_stored_status_is_an_error_not_a_default() {
        let db = Database::open_in_memory().unwrap();
        let account = db
            .accounts()
            .insert(&new_account("a@example.com", "Ann", &[]))
            .unwrap();
        db.pool
            .get()
            .unwrap()
            .batch_execute("UPDATE accounts SET status = 'banana';")
            .unwrap();
        let err = db.accounts().get(account.id).unwrap_err();
        assert!(
            matches!(err, CoreError::Storage(ref m) if m.contains("banana")),
            "{err:?}"
        );
    }
}
