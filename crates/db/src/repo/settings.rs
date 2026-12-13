use diesel::prelude::*;
use paperplane_core::{CoreResult, SettingKey, SettingsRepository, Timestamp};

use crate::error::DbError;
use crate::models::NewSettingRow;
use crate::pool::DbPool;
use crate::schema::settings;

pub(crate) struct DieselSettings {
    pool: DbPool,
}

impl DieselSettings {
    pub(crate) fn new(pool: DbPool) -> Self {
        Self { pool }
    }

    fn read(&self, key: SettingKey) -> Result<Option<String>, DbError> {
        let mut conn = self.pool.get()?;
        let value = settings::table
            .find(key.as_str())
            .select(settings::value)
            .first::<String>(&mut conn)
            .optional()?;
        Ok(value)
    }

    fn write(&self, key: SettingKey, value: &str) -> Result<(), DbError> {
        let mut conn = self.pool.get()?;
        let now = Timestamp::now().as_millis();
        let row = NewSettingRow {
            key: key.as_str(),
            value,
            updated_at: now,
        };
        // Immediate: take the write lock up front so two writers cannot deadlock.
        conn.immediate_transaction(|conn| {
            diesel::insert_into(settings::table)
                .values(&row)
                .on_conflict(settings::key)
                .do_update()
                .set((settings::value.eq(value), settings::updated_at.eq(now)))
                .execute(conn)
        })?;
        Ok(())
    }
}

impl SettingsRepository for DieselSettings {
    fn get(&self, key: SettingKey) -> CoreResult<Option<String>> {
        Ok(self.read(key)?)
    }

    fn set(&self, key: SettingKey, value: &str) -> CoreResult<()> {
        Ok(self.write(key, value)?)
    }
}
