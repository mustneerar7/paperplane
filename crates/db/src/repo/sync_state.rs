use diesel::prelude::*;
use paperplane_core::{AccountId, CoreResult, SyncState, SyncStateRepository, Timestamp};

use crate::error::DbError;
use crate::models::SyncStateRow;
use crate::pool::DbPool;
use crate::schema::sync_state;

pub(crate) struct DieselSyncState {
    pool: DbPool,
}

impl DieselSyncState {
    pub(crate) fn new(pool: DbPool) -> Self {
        Self { pool }
    }

    fn read(&self, account: AccountId) -> Result<SyncState, DbError> {
        let mut conn = self.pool.get()?;
        let row = sync_state::table
            .find(account.get())
            .select(SyncStateRow::as_select())
            .first(&mut conn)
            .optional()?;
        Ok(row.map_or_else(SyncState::default, |row| SyncState {
            history_id: row.history_id,
            last_full_sync_at: row.last_full_sync_at.map(Timestamp::from_millis),
            last_error: row.last_error,
        }))
    }

    fn write_history_id(&self, account: AccountId, history_id: &str) -> Result<(), DbError> {
        let mut conn = self.pool.get()?;
        conn.immediate_transaction(|conn| store_history_id(conn, account.get(), history_id))?;
        Ok(())
    }

    fn write_error(&self, account: AccountId, message: &str) -> Result<(), DbError> {
        let mut conn = self.pool.get()?;
        conn.immediate_transaction(|conn| {
            diesel::insert_into(sync_state::table)
                .values((
                    sync_state::account_id.eq(account.get()),
                    sync_state::last_error.eq(message),
                ))
                .on_conflict(sync_state::account_id)
                .do_update()
                .set(sync_state::last_error.eq(message))
                .execute(conn)
        })?;
        Ok(())
    }
}

/// Runs inside the caller's transaction, so the cursor commits with the mail it covers.
pub(crate) fn store_history_id(
    conn: &mut SqliteConnection,
    account: i64,
    history_id: &str,
) -> QueryResult<()> {
    diesel::insert_into(sync_state::table)
        .values((
            sync_state::account_id.eq(account),
            sync_state::history_id.eq(history_id),
        ))
        .on_conflict(sync_state::account_id)
        .do_update()
        .set((
            sync_state::history_id.eq(history_id),
            sync_state::last_error.eq(None::<String>),
        ))
        .execute(conn)?;
    Ok(())
}

impl SyncStateRepository for DieselSyncState {
    fn get(&self, account: AccountId) -> CoreResult<SyncState> {
        Ok(self.read(account)?)
    }

    fn set_history_id(&self, account: AccountId, history_id: &str) -> CoreResult<()> {
        Ok(self.write_history_id(account, history_id)?)
    }

    fn record_error(&self, account: AccountId, message: &str) -> CoreResult<()> {
        Ok(self.write_error(account, message)?)
    }
}

#[cfg(test)]
mod tests {
    use paperplane_core::SyncState;

    use crate::Database;
    use crate::test_util::add_account;

    #[test]
    fn an_account_that_never_synced_has_an_empty_state() {
        let db = Database::open_in_memory().unwrap();
        let account = add_account(&db, "a@example.com");
        assert_eq!(db.sync_state().get(account), Ok(SyncState::default()));
    }

    #[test]
    fn an_error_keeps_the_cursor_and_the_next_cursor_clears_the_error() {
        let db = Database::open_in_memory().unwrap();
        let account = add_account(&db, "a@example.com");
        let state = db.sync_state();

        state.set_history_id(account, "100").unwrap();
        state.record_error(account, "offline").unwrap();
        let failed = state.get(account).unwrap();
        assert_eq!(failed.history_id.as_deref(), Some("100"));
        assert_eq!(failed.last_error.as_deref(), Some("offline"));

        state.set_history_id(account, "200").unwrap();
        let recovered = state.get(account).unwrap();
        assert_eq!(recovered.history_id.as_deref(), Some("200"));
        assert_eq!(recovered.last_error, None);
    }

    #[test]
    fn an_error_before_the_first_sync_leaves_no_cursor() {
        let db = Database::open_in_memory().unwrap();
        let account = add_account(&db, "a@example.com");
        db.sync_state().record_error(account, "offline").unwrap();
        let state = db.sync_state().get(account).unwrap();
        assert_eq!(state.history_id, None);
        assert_eq!(state.last_error.as_deref(), Some("offline"));
    }
}
