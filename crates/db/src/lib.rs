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

use paperplane_core::CoreResult;

use crate::error::DbError;
use crate::pool::DbPool;

#[derive(Clone)]
pub struct Database {
    #[expect(dead_code, reason = "read by the repositories from step 05")]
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
}

impl fmt::Debug for Database {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Database").finish_non_exhaustive()
    }
}
