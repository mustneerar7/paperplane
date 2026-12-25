//! Paperplane binary: wires core, db, gmail, secrets and ui together.
#![cfg_attr(test, allow(clippy::unwrap_used))]
// Or Windows opens a console beside the app. `cargo run` keeps it, to show the log.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod instance;
mod logging;
mod paths;

use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result};
use futures::channel::mpsc;
use paperplane_core::{Core, CoreBuilder, CoreRuntime};
use paperplane_db::Database;
use paperplane_gmail::{GmailApi, GoogleAuth, GoogleClientConfig};
use paperplane_secrets::KeychainSecretStore;
use paperplane_updater::{ReleaseUpdater, UpdateConfig};

use crate::paths::AppPaths;

/// Set by build.rs: it ends with the number of commits when the app was built.
const VERSION: &str = env!("PAPERPLANE_VERSION");

/// Set by the Release workflow.
const RELEASE_NOTES: Option<&str> = option_env!("PAPERPLANE_RELEASE_NOTES");

fn main() -> ExitCode {
    #[cfg(target_os = "macos")]
    if std::env::args_os()
        .nth(1)
        .is_some_and(|arg| arg == paperplane_updater::TAKE_OVER)
    {
        return take_over();
    }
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

/// The old version reads what this prints when it fails.
#[cfg(target_os = "macos")]
fn take_over() -> ExitCode {
    let taken = std::io::read_to_string(std::io::stdin())
        .map_err(anyhow::Error::from)
        .and_then(|sign_ins| Ok(KeychainSecretStore::new().take_over(&sign_ins)?));
    if let Err(error) = taken {
        eprintln!("{error:#}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

fn run(started: Instant) -> Result<()> {
    let paths = AppPaths::resolve().context("could not find Paperplane's folders")?;
    paths.create()?;

    logging::init(&paths)?;
    tracing::info!(
        version = VERSION,
        data_dir = %paths.data_dir().display(),
        "starting Paperplane"
    );

    // Before anything opens the database or empties a folder that another copy may be using.
    let (sender, shows) = mpsc::unbounded();
    let show = move || sender.unbounded_send(()).is_ok();
    let Some(_instance) = instance::claim(paths.data_dir(), show)? else {
        tracing::info!(
            "Paperplane is already open, so its window comes to the front instead. To start \
             another copy, quit that one or set PAPERPLANE_HOME to another folder."
        );
        return Ok(());
    };

    let http = http_client()?;
    let gmail = gmail_auth(&paths, http.clone());
    let core = build_core(&paths, gmail, GmailApi::new(http))?;
    tracing::info!(
        elapsed_ms = started.elapsed().as_millis(),
        "core ready, opening the window"
    );

    paperplane_ui::run(core, shows);

    // macOS never gets here: AppKit exits inside `run`, once the UI's quit hook has stopped
    // core (which logs "core stopped"). Other platforms return normally.
    tracing::info!("shutdown complete");
    Ok(())
}

// `db` is dropped on return, leaving core with the only handle to the pool, so SQLite
// closes cleanly when core stops at quit.
fn build_core(paths: &AppPaths, gmail: Option<GoogleAuth>, api: GmailApi) -> Result<Core> {
    let db_file = paths.db_file();
    let db = Database::open(&db_file)
        .with_context(|| format!("could not open the database at {}", db_file.display()))?;
    let runtime = CoreRuntime::new().context("could not start core's async runtime")?;
    let mut builder = CoreBuilder::new(runtime)
        .version(VERSION)
        .release_notes(RELEASE_NOTES.unwrap_or_default())
        .settings(db.settings())
        .accounts(db.accounts())
        .mail(db.mail())
        .compose(db.compose())
        .sync_state(db.sync_state())
        .secrets(Arc::new(KeychainSecretStore::new()))
        .opened_files(paths.opened_files())
        .mail_provider(Arc::new(api));
    if let Some(gmail) = gmail {
        builder = builder.auth_provider(Arc::new(gmail));
    }
    if let Some(updater) = updater(paths) {
        builder = builder.updater(Arc::new(updater));
    }
    builder.build().context("could not build core")
}

// Only a release build has an updater. The app is still useful without one, so a broken setting
// does not keep it from starting.
fn updater(paths: &AppPaths) -> Option<ReleaseUpdater> {
    let config = match UpdateConfig::built_in() {
        Ok(Some(config)) => config,
        Ok(None) => {
            tracing::info!("this build has no updater");
            return None;
        }
        Err(error) => {
            tracing::warn!(%error, "the update settings are broken, so updates are off");
            return None;
        }
    };
    // Only the Keychain ties what it holds to one build of the app.
    let sign_ins = || {
        #[cfg(target_os = "macos")]
        return KeychainSecretStore::new().hand_over();
        #[cfg(not(target_os = "macos"))]
        String::new()
    };
    ReleaseUpdater::new(config, VERSION, paths.updates(), Arc::new(sign_ins))
        .inspect_err(|error| tracing::warn!(%error, "updates are off"))
        .ok()
}

fn http_client() -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .user_agent(concat!("Paperplane/", env!("PAPERPLANE_VERSION")))
        .connect_timeout(Duration::from_secs(10))
        .build()
        .context("could not create the HTTP client")
}

// google-client.toml wins over the client built into a release. With neither, or with a broken
// file, Gmail sign-in is off but the app still starts, so the UI can say how to set it up
// (06-gmail-auth step 11).
fn gmail_auth(paths: &AppPaths, http: reqwest::Client) -> Option<GoogleAuth> {
    let path = paths.config_dir().join(GoogleClientConfig::FILE_NAME);
    let config =
        GoogleClientConfig::load(&path).map(|config| config.or_else(GoogleClientConfig::built_in));
    match config {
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

#[cfg(test)]
mod tests {
    use futures::executor::block_on;
    use futures::future::{Either, select};
    use paperplane_core::{CoreEvent, ProviderKind, SecretStore, SystemLabel};

    use super::*;

    #[test]
    fn the_version_ends_with_the_number_of_commits() {
        let numbers = |version: &str| -> Vec<u32> {
            version.split('.').map(|n| n.parse().unwrap()).collect()
        };
        let (built, cargo) = (numbers(VERSION), numbers(env!("CARGO_PKG_VERSION")));
        assert_eq!(built.len(), 3, "{VERSION}");
        assert_eq!(built[..2], cargo[..2]);
    }

    /// Run by hand to check a whole real sign-in through core: Google, the account row in
    /// a throwaway database, and the refresh token in the real Keychain under a test
    /// service, which the test deletes again. It then runs the first full sync into that
    /// database, then an incremental one, and prints counts and times only. Reads the app's own `google-client.toml`.
    /// `cargo test -p paperplane -- --ignored --nocapture manual`
    #[test]
    #[ignore = "opens a browser for a real Google sign-in and writes to the Keychain"]
    fn manual_gmail_sign_in_saves_the_account_and_syncs_its_mail() {
        let _ = tracing_subscriber::fmt()
            .with_env_filter("paperplane=debug,paperplane_core=debug,paperplane_gmail=debug")
            .with_test_writer()
            .try_init();
        let paths = AppPaths::resolve().unwrap();
        let http = http_client().unwrap();
        let gmail = gmail_auth(&paths, http.clone()).expect("no google-client.toml");
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("test.db")).unwrap();
        let secrets = Arc::new(KeychainSecretStore::with_service(
            "dev.paperplane.Paperplane.tests",
        ));
        let core = CoreBuilder::new(CoreRuntime::new().unwrap())
            .settings(db.settings())
            .accounts(db.accounts())
            .mail(db.mail())
            .compose(db.compose())
            .sync_state(db.sync_state())
            .secrets(secrets.clone())
            .auth_provider(Arc::new(gmail))
            .mail_provider(Arc::new(GmailApi::new(http)))
            .build()
            .unwrap();
        let mut events = core.events();

        let login = block_on(core.accounts().begin_login(ProviderKind::Gmail, None)).unwrap();
        eprintln!("If no browser opens, visit:\n{}", login.url);
        let _ = std::process::Command::new("open").arg(&login.url).status();
        let account = block_on(login.task).unwrap();

        let stored = secrets.get(account.id).unwrap();
        let started = Instant::now();
        let mut sync = core.sync().sync(account.id);
        let (mut seen, mut inbox_shown) = (vec![], None);
        let synced = block_on(async {
            loop {
                match select(sync, Box::pin(events.recv())).await {
                    Either::Left((result, _)) => break result,
                    Either::Right((event, unfinished)) => {
                        sync = unfinished;
                        seen.push(event.unwrap());
                        // The sign-in, the start and the labels come first, then the newest
                        // inbox mail.
                        if seen.len() == 4 {
                            inbox_shown = Some(started.elapsed());
                        }
                    }
                }
            }
        });
        let took = started.elapsed();
        // The second sync goes through Gmail's history instead.
        let started = Instant::now();
        let again = block_on(core.sync().sync(account.id));
        let again_took = started.elapsed();
        // The sync fetched the newest inbox bodies, so open one it left out.
        let ids = db.mail().message_ids(account.id).unwrap();
        let not_fetched = ids
            .iter()
            .find(|id| db.mail().get_body(account.id, id).unwrap().is_none());
        let started = Instant::now();
        let opened = not_fetched.map(|id| block_on(core.mail().body(account.id, id.clone())));
        let opened_in = started.elapsed();
        // Clean up before asserting, so a failure leaves nothing in the Keychain.
        secrets.delete(account.id).unwrap();
        assert!(stored.is_some(), "no refresh token in the Keychain");
        assert_eq!(synced, Ok(()));
        assert_eq!(again, Ok(()));
        assert!(opened.is_none_or(|body| body.is_ok()));
        assert_eq!(
            block_on(core.accounts().list()).unwrap(),
            vec![account.clone()]
        );
        assert_eq!(
            seen[..3],
            [
                CoreEvent::AccountsChanged,
                CoreEvent::SyncStarted(account.id),
                CoreEvent::MailChanged(account.id)
            ]
        );
        let state = db.sync_state().get(account.id).unwrap();
        assert!(state.history_id.is_some() && state.full_sync_history_id.is_none());

        let labels = db.mail().list_labels(account.id).unwrap();
        let inbox = labels
            .iter()
            .find(|l| l.system() == Some(SystemLabel::Inbox))
            .unwrap();
        let threads = db
            .mail()
            .list_threads(account.id, inbox.id, 5000, None)
            .unwrap();
        let messages: Vec<_> = threads
            .iter()
            .flat_map(|t| db.mail().get_thread(t.id).unwrap().unwrap().messages)
            .collect();
        let encoded = messages
            .iter()
            .filter(|m| m.subject.contains("=?") || m.from_addr.contains("=?"))
            .count();
        let total = ids.len();
        let texts: Vec<_> = messages
            .iter()
            .filter_map(|m| db.mail().get_body(account.id, &m.remote_id).unwrap())
            .collect();
        let empty = texts.iter().filter(|body| body.text.is_empty()).count();
        // Only the email, counts and times: never a token, nor anything from the mail.
        eprintln!(
            "Signed in as {}: {} labels; inbox shown after {inbox_shown:?}; {total} messages \
             in {took:?}, then up to date in {again_took:?}; {} inbox threads holding {} messages, {encoded} with encoded headers; \
             {} inbox bodies stored, {empty} without text; another opened in {opened_in:?}.",
            account.email,
            labels.len(),
            threads.len(),
            messages.len(),
            texts.len(),
        );
    }
}
