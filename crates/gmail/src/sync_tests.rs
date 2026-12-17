//! Whole syncs: the real client, sync engine and database against recorded Gmail replies.
//! Everything in the replies, which are under `tests/fixtures`, is made up.

use std::sync::Arc;
use std::time::{Duration, Instant};

use paperplane_core::test_support::{FakeAuthProvider, InMemorySecretStore};
use paperplane_core::{
    AccessGrant, AccountId, AccountStatus, Core, CoreBuilder, CoreError, CoreRuntime, Label,
    NewAccount, ProviderKind, Secret, SecretStore, ThreadSummary,
};
use paperplane_db::Database;
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, MockBuilder, MockServer, ResponseTemplate};

use crate::test_util::api_for;

/// Beats the replies of [`Synced::start`], which have wiremock's default of 5.
const OVERRIDE: u8 = 1;

struct Synced {
    server: MockServer,
    db: Database,
    core: Core,
    account: AccountId,
}

impl Synced {
    /// An account that has not synced yet, with the fixtures' mailbox of five messages.
    async fn start() -> Self {
        let server = MockServer::start().await;
        for (route, fixture) in [
            ("profile", "profile"),
            ("labels", "labels"),
            ("labels/INBOX", "label-INBOX"),
            ("labels/UNREAD", "label-UNREAD"),
            ("labels/Label_7", "label-Label_7"),
        ] {
            get(route).respond_with(reply(fixture)).mount(&server).await;
        }
        get("messages")
            .and(query_param("labelIds", "INBOX"))
            .respond_with(reply("list-inbox"))
            .mount(&server)
            .await;
        get("messages")
            .and(query_param("q", "newer_than:90d"))
            .respond_with(reply("list-recent"))
            .mount(&server)
            .await;
        for id in ["m1", "m2", "m3", "m4", "m5", "m6"] {
            message(id)
                .respond_with(reply(&format!("message-{id}")))
                .mount(&server)
                .await;
        }
        get("messages/m1")
            .and(query_param("format", "raw"))
            .respond_with(reply("message-m1-raw"))
            .mount(&server)
            .await;

        let db = Database::open_in_memory().unwrap();
        let account = db.accounts().insert(&NewAccount {
            provider: ProviderKind::Gmail,
            email: "ada@example.com".to_owned(),
            display_name: None,
            avatar: None,
            scopes: vec![],
            status: AccountStatus::Active,
        });
        let account = account.unwrap().id;
        let secrets = InMemorySecretStore::new();
        secrets.put(account, &Secret::new("1//refresh")).unwrap();
        let auth = FakeAuthProvider::new();
        auth.expect_refresh(Ok(AccessGrant {
            access_token: Secret::new("ya29.access"),
            expires_at: Instant::now() + Duration::from_secs(3600),
            refresh_token: None,
        }));
        let core = CoreBuilder::new(CoreRuntime::new().unwrap())
            .settings(db.settings())
            .accounts(db.accounts())
            .mail(db.mail())
            .compose(db.compose())
            .sync_state(db.sync_state())
            .secrets(Arc::new(secrets))
            .auth_provider(Arc::new(auth))
            .mail_provider(Arc::new(api_for(&server)))
            .build()
            .unwrap();
        Self {
            server,
            db,
            core,
            account,
        }
    }

    async fn sync(&self) -> Result<(), CoreError> {
        let sync = self.core.sync().sync(self.account);
        let limit = Duration::from_secs(20);
        tokio::time::timeout(limit, sync).await.expect("a hang")
    }

    async fn answer_history(&self, fixture: &str) {
        get("history")
            .and(query_param("startHistoryId", "1000"))
            .respond_with(reply(fixture))
            .mount(&self.server)
            .await;
    }

    fn messages(&self) -> Vec<String> {
        let mut ids = self.db.mail().message_ids(self.account).unwrap();
        ids.sort();
        ids
    }

    fn label(&self, remote_id: &str) -> Label {
        let labels = self.db.mail().list_labels(self.account).unwrap();
        let found = labels.into_iter().find(|l| l.remote_id == remote_id);
        found.unwrap()
    }

    fn threads(&self, label: &str) -> Vec<ThreadSummary> {
        let label = self.label(label).id;
        let threads = self.db.mail().list_threads(self.account, label, 100, None);
        threads.unwrap()
    }

    fn cursor(&self) -> Option<String> {
        self.db.sync_state().get(self.account).unwrap().history_id
    }

    fn last_error(&self) -> Option<String> {
        self.db.sync_state().get(self.account).unwrap().last_error
    }

    async fn times_fetched(&self, id: &str) -> usize {
        let requests = self.server.received_requests().await.unwrap();
        let fetches = requests.iter().filter(|r| {
            r.url.path() == format!("/me/messages/{id}")
                && r.url.query().is_some_and(|q| q.contains("format=metadata"))
        });
        fetches.count()
    }
}

fn get(route: &str) -> MockBuilder {
    Mock::given(method("GET")).and(path(format!("/me/{route}")))
}

fn message(id: &str) -> MockBuilder {
    get(&format!("messages/{id}")).and(query_param("format", "metadata"))
}

/// A reply from `tests/fixtures`, whose name says whether it is an error.
fn reply(fixture: &str) -> ResponseTemplate {
    let status = match fixture {
        "error-not-found" => 404,
        "error-rate-limit" => 429,
        _ => 200,
    };
    let file = format!(
        "{}/tests/fixtures/{fixture}.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let body = std::fs::read(&file).unwrap_or_else(|e| panic!("{file}: {e}"));
    ResponseTemplate::new(status).set_body_raw(body, "application/json")
}

fn subjects(threads: &[ThreadSummary]) -> Vec<&str> {
    threads.iter().map(|t| t.subject.as_str()).collect()
}

#[tokio::test]
async fn a_first_sync_stores_the_whole_mailbox() {
    let s = Synced::start().await;
    s.sync().await.unwrap();

    assert_eq!(s.messages(), ["m1", "m2", "m3", "m4", "m5"]);
    let inbox = s.threads("INBOX");
    assert_eq!(subjects(&inbox), ["Meeting notes", "Lunch on Friday?"]);
    assert_eq!((inbox[0].unread, inbox[1].unread), (false, true));
    assert_eq!(subjects(&s.threads("SENT")), ["Holiday photos"]);
    assert_eq!(subjects(&s.threads("Label_7")), ["Your receipt"]);
    assert_eq!(s.label("INBOX").unread_count, 1);
    assert_eq!(
        (s.cursor().as_deref(), s.last_error()),
        (Some("1000"), None)
    );

    // Prefetched with the rest of the inbox, so opening it needs no request.
    let body = s.db.mail().get_body(s.account, "m1").unwrap().unwrap();
    assert_eq!(body.text, "Are you free at noon?");
}

#[tokio::test]
async fn a_first_sync_cut_short_carries_on_without_duplicates() {
    let s = Synced::start().await;
    // One try and six retries, so the outage lasts exactly one sync. Not a scoped mock:
    // wiremock 0.6.5 removes the wrong one once priorities have reordered them.
    message("m5")
        .respond_with(ResponseTemplate::new(503))
        .up_to_n_times(7)
        .with_priority(OVERRIDE)
        .mount(&s.server)
        .await;
    assert!(matches!(s.sync().await, Err(CoreError::Network(_))));
    assert_eq!(s.messages(), ["m1", "m2", "m3"], "the inbox was stored");
    assert_eq!(s.cursor(), None);

    s.sync().await.unwrap();
    assert_eq!(s.messages(), ["m1", "m2", "m3", "m4", "m5"]);
    assert_eq!(s.threads("INBOX").len(), 2);
    assert_eq!(s.times_fetched("m1").await, 1, "stored mail is kept");
    assert_eq!(
        (s.cursor().as_deref(), s.last_error()),
        (Some("1000"), None)
    );
}

#[tokio::test]
async fn new_mail_is_added() {
    let s = Synced::start().await;
    s.sync().await.unwrap();
    s.answer_history("history-added").await;
    s.sync().await.unwrap();

    assert_eq!(s.messages(), ["m1", "m2", "m3", "m4", "m5", "m6"]);
    let inbox = s.threads("INBOX");
    assert_eq!(subjects(&inbox), ["Meeting notes", "Lunch on Friday?"]);
    assert_eq!(inbox[0].snippet, "Snippet of m6");
    assert!(inbox[0].unread);
    assert_eq!(s.cursor().as_deref(), Some("1200"));
}

#[tokio::test]
async fn deleted_mail_is_removed() {
    let s = Synced::start().await;
    s.sync().await.unwrap();
    s.answer_history("history-deleted").await;
    s.sync().await.unwrap();

    assert_eq!(s.messages(), ["m1", "m3", "m4", "m5"]);
    let inbox = s.threads("INBOX");
    assert_eq!(inbox[1].snippet, "Snippet of m1");
    assert!(!inbox[1].unread);
    assert_eq!(s.cursor().as_deref(), Some("1200"));
}

#[tokio::test]
async fn relabelled_mail_moves() {
    let s = Synced::start().await;
    s.sync().await.unwrap();
    assert!(s.threads("STARRED").is_empty());
    s.answer_history("history-relabelled").await;
    message("m2")
        .respond_with(reply("message-m2-read"))
        .with_priority(OVERRIDE)
        .mount(&s.server)
        .await;
    s.sync().await.unwrap();

    assert_eq!(subjects(&s.threads("STARRED")), ["Lunch on Friday?"]);
    assert!(s.threads("UNREAD").is_empty());
    assert!(!s.threads("INBOX")[1].unread);
    assert_eq!(s.cursor().as_deref(), Some("1200"));
}

#[tokio::test]
async fn an_expired_cursor_syncs_everything_and_removes_stale_mail() {
    let s = Synced::start().await;
    s.sync().await.unwrap();
    s.answer_history("error-not-found").await;
    for (mock, fixture) in [
        (get("profile"), "profile-later"),
        (message("m4"), "error-not-found"),
        (
            get("messages").and(query_param("q", "newer_than:90d")),
            "list-recent-later",
        ),
    ] {
        mock.respond_with(reply(fixture))
            .with_priority(OVERRIDE)
            .mount(&s.server)
            .await;
    }
    s.sync().await.unwrap();

    assert_eq!(s.messages(), ["m1", "m2", "m3", "m5"]);
    assert!(s.threads("SENT").is_empty());
    assert_eq!(s.cursor().as_deref(), Some("3000"));
}

#[tokio::test]
async fn a_rate_limit_that_passes_goes_unnoticed() {
    let s = Synced::start().await;
    get("labels")
        .respond_with(reply("error-rate-limit"))
        .up_to_n_times(2)
        .with_priority(OVERRIDE)
        .mount(&s.server)
        .await;
    s.sync().await.unwrap();
    assert_eq!((s.messages().len(), s.last_error()), (5, None));
}

#[tokio::test]
async fn a_rate_limit_that_stays_ends_in_a_recorded_error() {
    let s = Synced::start().await;
    get("labels")
        .respond_with(reply("error-rate-limit"))
        .with_priority(OVERRIDE)
        .mount(&s.server)
        .await;
    let error = s.sync().await.unwrap_err();
    assert!(matches!(error, CoreError::Network(_)), "{error:?}");
    assert_eq!(s.last_error().as_deref(), Some(error.user_message()));
    assert_eq!(s.cursor(), None);
}
