//! Paperplane binary: wires core, db, gmail, secrets and ui together.
#![cfg_attr(test, allow(clippy::unwrap_used))]

mod logging;
mod paths;

use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result};
use paperplane_core::{Core, CoreBuilder, CoreRuntime};
use paperplane_db::Database;
use paperplane_gmail::{GmailApi, GoogleAuth, GoogleClientConfig};
use paperplane_secrets::KeychainSecretStore;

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

    let http = http_client()?;
    let gmail = gmail_auth(&paths, http.clone());
    let core = build_core(&paths, gmail, GmailApi::new(http))?;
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
fn build_core(paths: &AppPaths, gmail: Option<GoogleAuth>, api: GmailApi) -> Result<Core> {
    let db_file = paths.db_file();
    let db = Database::open(&db_file)
        .with_context(|| format!("could not open the database at {}", db_file.display()))?;
    let runtime = CoreRuntime::new().context("could not start core's async runtime")?;
    let mut builder = CoreBuilder::new(runtime)
        .settings(db.settings())
        .accounts(db.accounts())
        .mail(db.mail())
        .secrets(Arc::new(KeychainSecretStore::new()))
        .mail_provider(Arc::new(api));
    if let Some(gmail) = gmail {
        builder = builder.auth_provider(Arc::new(gmail));
    }
    builder.build().context("could not build core")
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

#[cfg(test)]
mod tests {
    use futures::executor::block_on;
    use paperplane_core::{CoreEvent, ProviderKind, SecretStore, SystemLabel};

    use super::*;

    /// Run by hand to check a whole real sign-in through core: Google, the account row in
    /// a throwaway database, and the refresh token in the real Keychain under a test
    /// service, which the test deletes again. It then syncs the mailbox's labels into that
    /// database and prints how many there are. Reads the app's own `google-client.toml`.
    /// `cargo test -p paperplane -- --ignored --nocapture manual`
    #[test]
    #[ignore = "opens a browser for a real Google sign-in and writes to the Keychain"]
    fn manual_gmail_sign_in_saves_the_account_and_syncs_its_labels() {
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
        let synced = block_on(core.sync().sync_labels(account.id));
        // Clean up before asserting, so a failure leaves nothing in the Keychain.
        secrets.delete(account.id).unwrap();
        assert!(stored.is_some(), "no refresh token in the Keychain");
        assert_eq!(
            block_on(core.accounts().list()).unwrap(),
            vec![account.clone()]
        );
        assert_eq!(block_on(events.recv()), Ok(CoreEvent::AccountsChanged));
        assert_eq!(synced, Ok(()));
        assert_eq!(
            block_on(events.recv()),
            Ok(CoreEvent::MailChanged(account.id))
        );
        let labels = db.mail().list_labels(account.id).unwrap();
        assert!(
            labels
                .iter()
                .any(|l| l.system() == Some(SystemLabel::Inbox))
        );
        // Only the email and counts: never a token, nor more of the account than needed.
        eprintln!(
            "Signed in as {}, with {} labels, {} of them for the sidebar.",
            account.email,
            labels.len(),
            labels.iter().filter(|l| l.in_sidebar()).count()
        );
    }
}
