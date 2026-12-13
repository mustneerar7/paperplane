use diesel::prelude::*;
use paperplane_core::{
    Account, AccountId, AccountRepository, AccountStatus, CoreError, CoreResult, NewAccount,
    ProviderKind, Timestamp,
};

use crate::error::DbError;
use crate::models::{AccountRow, NewAccountRow};
use crate::pool::DbPool;
use crate::schema::accounts;

pub(crate) struct DieselAccounts {
    pool: DbPool,
}

impl DieselAccounts {
    pub(crate) fn new(pool: DbPool) -> Self {
        Self { pool }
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
        };
        // Signing in again keeps the id and created_at, and refreshes everything else.
        let stored = conn.immediate_transaction(|conn| {
            diesel::insert_into(accounts::table)
                .values(&row)
                .on_conflict((accounts::provider, accounts::email))
                .do_update()
                .set((
                    accounts::display_name.eq(row.display_name),
                    accounts::scopes.eq(row.scopes),
                    accounts::status.eq(row.status),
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
        conn.immediate_transaction(|conn| {
            diesel::delete(accounts::table.find(id.get())).execute(conn)
        })?;
        Ok(())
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
