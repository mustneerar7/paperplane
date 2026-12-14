//! Paperplane binary: wires core, db and ui together.
#![cfg_attr(test, allow(clippy::unwrap_used))]

mod logging;
mod paths;

use std::process::ExitCode;
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result};
use paperplane_core::{Core, CoreBuilder, CoreRuntime};
use paperplane_db::Database;
use paperplane_gmail::{GoogleAuth, GoogleClientConfig};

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
    let http = http_client()?;
    // Registered with core's provider registry once it exists (06-gmail-auth step 08).
    let _gmail = gmail_auth(&paths, http);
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

fn http_client() -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .user_agent(concat!("Paperplane/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(10))
        .build()
        .context("could not create the HTTP client")
}

// A missing or broken google-client.toml leaves Gmail sign-in off but still starts the app,
// so the UI can say how to set it up (06-gmail-auth step 11).
fn gmail_auth(paths: &AppPaths, http: reqwest::Client) -> Option<GoogleAuth> {
    let path = paths.config_dir().join(GoogleClientConfig::FILE_NAME);
    match GoogleClientConfig::load(&path) {
        Ok(Some(config)) => {
            let auth = GoogleAuth::new(config, http);
            tracing::info!(client_id = auth.client_id(), "Gmail sign-in is configured");
            Some(auth)
        }
        Ok(None) => {
            tracing::info!(
                path = %path.display(),
                "no Google client config, so Gmail sign-in is off"
            );
            None
        }
        Err(error) => {
            let error = anyhow::Error::new(error);
            tracing::warn!("{error:#}, so Gmail sign-in is off");
            None
        }
    }
}
