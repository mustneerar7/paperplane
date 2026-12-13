//! Tracing output to stderr and to `<logs>/paperplane.log`.
//!
//! Never log tokens, auth codes or full message bodies. Secret types (M1) print `***` in
//! `Debug`, so `?field` stays safe even when someone forgets.

use std::fs::{File, OpenOptions};
use std::io;
use std::path::Path;
use std::sync::Arc;

use anyhow::{Context as _, Result};
use tracing::Subscriber;
use tracing_subscriber::layer::SubscriberExt as _;
use tracing_subscriber::registry::LookupSpan;
use tracing_subscriber::util::SubscriberInitExt as _;
use tracing_subscriber::{EnvFilter, Layer, fmt};

use crate::paths::AppPaths;

// Targets match by prefix, so `paperplane` covers every `paperplane_*` crate too.
const DEFAULT_FILTER: &str = "warn,paperplane=info";

pub fn init(paths: &AppPaths) -> Result<()> {
    let log_file = paths.log_file();
    let file = open_log_file(&log_file)
        .with_context(|| format!("could not open the log file {}", log_file.display()))?;

    // `try_init` also routes the `log` crate into tracing, which is how GPUI's own
    // warnings (such as a missing text backend) reach us.
    tracing_subscriber::registry()
        .with(filter())
        .with(fmt::layer().with_writer(io::stderr))
        .with(file_layer(file))
        .try_init()
        .context("could not start logging")?;

    install_panic_hook();
    Ok(())
}

fn filter() -> EnvFilter {
    match std::env::var("RUST_LOG") {
        Ok(directives) => EnvFilter::try_new(&directives).unwrap_or_else(|error| {
            // Logging isn't up yet, so stderr is the only place this can go.
            eprintln!("ignoring RUST_LOG={directives:?} ({error}); using {DEFAULT_FILTER:?}");
            EnvFilter::new(DEFAULT_FILTER)
        }),
        Err(_) => EnvFilter::new(DEFAULT_FILTER),
    }
}

// Appends, so the log from a run that crashed survives the next launch.
fn open_log_file(path: &Path) -> io::Result<File> {
    OpenOptions::new().create(true).append(true).open(path)
}

// Generic because a layer's type names everything stacked beneath it.
fn file_layer<S>(file: File) -> impl Layer<S>
where
    S: Subscriber + for<'span> LookupSpan<'span>,
{
    fmt::layer().with_writer(Arc::new(file)).with_ansi(false)
}

// A panic on a background thread otherwise only reaches the terminal, and a launched app
// has none. Logging first puts it in the file; the default hook then prints as usual.
fn install_panic_hook() {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let message = info.payload_as_str().unwrap_or("non-string panic payload");
        match info.location() {
            Some(location) => tracing::error!(%location, "panic: {message}"),
            None => tracing::error!("panic: {message}"),
        }
        default_hook(info);
    }));
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn the_default_filter_keeps_our_info_and_only_warnings_from_others() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("paperplane.log");
        let subscriber = tracing_subscriber::registry()
            .with(EnvFilter::new(DEFAULT_FILTER))
            .with(file_layer(open_log_file(&path).unwrap()));

        tracing::subscriber::with_default(subscriber, || {
            tracing::info!(target: "paperplane", "app info");
            tracing::info!(target: "paperplane_core::services", "core info");
            tracing::debug!(target: "paperplane_db", "db debug");
            tracing::info!(target: "gpui::window", "gpui info");
            tracing::warn!(target: "gpui::window", "gpui warning");
        });

        let log = fs::read_to_string(&path).unwrap();
        assert!(log.contains("app info"));
        assert!(log.contains("core info"));
        assert!(log.contains("gpui warning"));
        assert!(!log.contains("db debug"));
        assert!(!log.contains("gpui info"));
        // The file is for reading in an editor, so no colour codes.
        assert!(!log.contains('\u{1b}'));
    }

    #[test]
    fn the_log_file_is_appended_to_across_runs() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("paperplane.log");
        for run in ["first run", "second run"] {
            let subscriber =
                tracing_subscriber::registry().with(file_layer(open_log_file(&path).unwrap()));
            tracing::subscriber::with_default(subscriber, || tracing::warn!("{run}"));
        }
        let log = fs::read_to_string(&path).unwrap();
        assert!(log.contains("first run") && log.contains("second run"));
    }
}
