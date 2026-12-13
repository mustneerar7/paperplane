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

#[cfg(test)]
mod tests {
    use paperplane_core::SettingKey;

    use crate::Database;
    use crate::test_util::temp_db_path;

    #[test]
    fn get_on_a_missing_key_returns_none() {
        let db = Database::open_in_memory().unwrap();
        assert_eq!(db.settings().get(SettingKey::Counter), Ok(None));
    }

    #[test]
    fn set_twice_keeps_the_last_value() {
        let db = Database::open_in_memory().unwrap();
        let settings = db.settings();
        settings.set(SettingKey::Counter, "1").unwrap();
        settings.set(SettingKey::Counter, "2").unwrap();
        assert_eq!(settings.get(SettingKey::Counter), Ok(Some("2".to_owned())));
    }

    #[test]
    fn value_survives_closing_and_reopening_the_file() {
        let (_dir, path) = temp_db_path();
        let db = Database::open(&path).unwrap();
        db.settings().set(SettingKey::Counter, "42").unwrap();
        drop(db);
        let reopened = Database::open(&path).unwrap();
        assert_eq!(
            reopened.settings().get(SettingKey::Counter),
            Ok(Some("42".to_owned()))
        );
    }
}
