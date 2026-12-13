//! Paperplane binary: wires core, db and ui together.
#![cfg_attr(test, allow(clippy::unwrap_used))]

mod logging;
mod paths;

use std::process::ExitCode;
use std::time::Instant;

use anyhow::{Context as _, Result};
use paperplane_core::{Core, CoreBuilder, CoreRuntime};
use paperplane_db::Database;

use crate::paths::AppPaths;

fn main() -> ExitCode {
    let started = Instant::now();
    match run(started) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            // Once logging is up this reaches stderr and the log file, which is the only
            // place a user launching from Finder could find it. Before that, stderr is all.
            if tracing::dispatcher::has_been_set() {
                tracing::error!("Paperplane could not start: {error:#}");
            } else {
                eprintln!("Paperplane could not start: {error:#}");
            }
            ExitCode::FAILURE
        }
    }
}

fn run(started: Instant) -> Result<()> {
    let paths = AppPaths::resolve().context("could not find Paperplane's folders")?;
    paths.create()?;

    logging::init(&paths)?;
    tracing::info!(
        version = env!("CARGO_PKG_VERSION"),
        data_dir = %paths.data_dir().display(),
        "starting Paperplane"
    );

    let core = build_core(&paths)?;
    tracing::info!(
        elapsed_ms = started.elapsed().as_millis(),
        "core ready, opening the window"
    );

    paperplane_ui::run(core);

    // macOS never gets here: AppKit exits inside `run`, once the UI's quit hook has stopped
    // core (which logs "core stopped"). Other platforms return normally.
    tracing::info!("shutdown complete");
    Ok(())
}

// `db` is dropped on return, leaving core with the only handle to the pool, so SQLite
// closes cleanly when core stops at quit.
fn build_core(paths: &AppPaths) -> Result<Core> {
    let db_file = paths.db_file();
    let db = Database::open(&db_file)
        .with_context(|| format!("could not open the database at {}", db_file.display()))?;
    let runtime = CoreRuntime::new().context("could not start core's async runtime")?;
    CoreBuilder::new(runtime)
        .settings(db.settings())
        .build()
        .context("could not build core")
}
