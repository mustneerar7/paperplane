//! Paperplane storage: SQLite through Diesel, migrations and repositories.
//!
//! Layer rule: only this crate knows table names, Diesel types or SQL. It implements core's
//! ports and hands back core domain types.
#![cfg_attr(test, allow(clippy::unwrap_used))]

mod error;
mod migrations;
mod models;
mod pool;
mod repo;
mod schema;

use std::fmt;
use std::path::Path;
use std::sync::Arc;

use paperplane_core::{AccountRepository, CoreResult, SettingsRepository};

use crate::error::DbError;
use crate::pool::DbPool;
use crate::repo::{DieselAccounts, DieselSettings};

#[derive(Clone)]
pub struct Database {
    pool: DbPool,
}

impl Database {
    pub fn open(path: &Path) -> CoreResult<Self> {
        let pool = pool::open_file(path)?;
        migrations::run(&mut *pool.get().map_err(DbError::from)?, Some(path))?;
        Ok(Self { pool })
    }

    pub fn open_in_memory() -> CoreResult<Self> {
        let pool = pool::open_in_memory()?;
        migrations::run(&mut *pool.get().map_err(DbError::from)?, None)?;
        Ok(Self { pool })
    }

    pub fn settings(&self) -> Arc<dyn SettingsRepository> {
        Arc::new(DieselSettings::new(self.pool.clone()))
    }

    pub fn accounts(&self) -> Arc<dyn AccountRepository> {
        Arc::new(DieselAccounts::new(self.pool.clone()))
    }
}

impl fmt::Debug for Database {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Database").finish_non_exhaustive()
    }
}
