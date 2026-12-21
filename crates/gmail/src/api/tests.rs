use std::time::Instant;

use wiremock::matchers::{header, method, path, query_param, query_param_is_missing};
use wiremock::{Mock, MockBuilder, MockServer, ResponseTemplate};

use super::*;
use crate::test_util::{FakeTokens, api_for};

fn account() -> AccountId {
    AccountId::new(1)
}

const RATE_LIMITED: &str = r#"{"error":{"code":403,"message":"Quota exceeded",
    "errors":[{"domain":"usageLimits","reason":"userRateLimitExceeded","message":"Quota exceeded"}]}}"#;
const API_DISABLED: &str = r#"{"error":{"code":403,"message":"Gmail API is disabled",
    "errors":[{"domain":"usageLimits","reason":"accessNotConfigured"}]}}"#;

fn mailbox(server: &MockServer) -> Mailbox {
    api_for(server).mailbox(account(), Arc::new(FakeTokens::default()))
}

fn get(route: &str) -> MockBuilder {
    Mock::given(method("GET")).and(path(format!("/me/{route}")))
}

fn json(status: u16, body: &str) -> ResponseTemplate {
    ResponseTemplate::new(status).set_body_raw(body, "application/json")
}

async fn requests(server: &MockServer) -> usize {
    server.received_requests().await.unwrap().len()
}

fn ids(refs: &[MessageRef]) -> Vec<&str> {
    refs.iter().map(|r| r.id.as_str()).collect()
}

fn message_json(id: &str) -> String {
    format!(r#"{{"id":"{id}","threadId":"t{id}","internalDate":"1765843200000"}}"#)
}

#[tokio::test]
async fn labels_and_their_unread_counts() {
    let server = MockServer::start().await;
    get("labels")
        .respond_with(json(
            200,
            r#"{"labels":[{"id":"INBOX","name":"INBOX","type":"system"},
                {"id":"Label_7","name":"Receipts","type":"user","color":{"textColor":"x"}}]}"#,
        ))
        .mount(&server)
        .await;
    get("labels/Label_7")
        .respond_with(json(
            200,
            r##"{"id":"Label_7","name":"Receipts","type":"user","messagesUnread":3,
                "color":{"textColor":"#ffffff","backgroundColor":"#16a766"}}"##,
        ))
        .mount(&server)
        .await;

    let mailbox = mailbox(&server);
    let labels = mailbox.labels().await.unwrap();
    assert_eq!(labels.len(), 2);
    assert_eq!(
        (labels[0].id.as_str(), labels[0].kind.as_str()),
        ("INBOX", "system")
    );
    assert_eq!(labels[1].messages_unread, None);
    assert_eq!(labels[1].color.as_ref().unwrap().background_color, None);
    let one = mailbox.label("Label_7").await.unwrap().unwrap();
    assert_eq!(one.messages_unread, Some(3));
    assert_eq!(
        one.color.unwrap().background_color.as_deref(),
        Some("#16a766")
    );
    assert_eq!(mailbox.label("gone").await, Ok(None));
}

#[tokio::test]
async fn the_profile_gives_the_cursor() {
    let server = MockServer::start().await;
    get("profile")
        .respond_with(json(200, crate::test_util::GMAIL_PROFILE_RESPONSE))
        .mount(&server)
        .await;
    let profile = mailbox(&server).profile().await.unwrap();
    assert_eq!(profile.history_id, "123456");
}

#[tokio::test]
async fn message_metadata_is_read() {
    let server = MockServer::start().await;
    get("messages/m1")
        .and(query_param("format", "metadata"))
        .respond_with(json(
            200,
            r#"{"id":"m1","threadId":"t1","labelIds":["INBOX","UNREAD"],"snippet":"See you",
                "historyId":"9","internalDate":"1765843200000","sizeEstimate":2048,
                "payload":{"mimeType":"text/plain","headers":[
                    {"name":"SUBJECT","value":"Lunch"},{"name":"From","value":"bob@example.com"}]}}"#,
        ))
        .mount(&server)
        .await;

    let message = mailbox(&server).message("m1").await.unwrap().unwrap();
    assert_eq!(message.label_ids, ["INBOX", "UNREAD"]);
    assert_eq!(message.internal_date, 1_765_843_200_000);
    assert_eq!(message.size_estimate, 2048);
    assert_eq!(message.header("Subject"), Some("Lunch"));
    assert_eq!(message.header("To"), None);

    let request = &server.received_requests().await.unwrap()[0];
    let asked: Vec<_> = request
        .url
        .query_pairs()
        .filter(|(name, _)| name == "metadataHeaders")
        .map(|(_, value)| value.into_owned())
        .collect();
    assert_eq!(
        asked,
        [
            "From",
            "To",
            "Subject",
            "Date",
            "Cc",
            "Reply-To",
            "Message-ID",
            "References"
        ]
    );
}

#[tokio::test]
async fn messages_keep_their_order_and_skip_deleted_ones() {
    let server = MockServer::start().await;
    for (id, wait) in [("m1", 50), ("m3", 0)] {
        get(&format!("messages/{id}"))
            .respond_with(json(200, &message_json(id)).set_delay(Duration::from_millis(wait)))
            .mount(&server)
            .await;
    }
    let wanted = ["m1", "m2", "m3"].map(str::to_owned);
    let messages = mailbox(&server).messages(&wanted).await.unwrap();
    let got: Vec<_> = messages.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(got, ["m1", "m3"]);
}

#[tokio::test]
async fn listing_follows_pages_until_the_last() {
    let server = MockServer::start().await;
    get("messages")
        .and(query_param("labelIds", "INBOX"))
        .and(query_param("q", "newer_than:90d"))
        .and(query_param_is_missing("pageToken"))
        .respond_with(json(
            200,
            r#"{"messages":[{"id":"a","threadId":"t"}],"nextPageToken":"p2"}"#,
        ))
        .expect(1)
        .mount(&server)
        .await;
    get("messages")
        .and(query_param("labelIds", "INBOX"))
        .and(query_param("pageToken", "p2"))
        .respond_with(json(200, r#"{"messages":[{"id":"b","threadId":"t"}]}"#))
        .expect(1)
        .mount(&server)
        .await;

    let refs = mailbox(&server)
        .message_refs(Some("INBOX"), Some("newer_than:90d"), 2000)
        .await
        .unwrap();
    assert_eq!(ids(&refs), ["a", "b"]);
}

#[tokio::test]
async fn listing_stops_at_the_limit() {
    let server = MockServer::start().await;
    get("messages")
        .respond_with(json(
            200,
            r#"{"messages":[{"id":"a","threadId":"t"},{"id":"b","threadId":"t"}],"nextPageToken":"more"}"#,
        ))
        .mount(&server)
        .await;
    let refs = mailbox(&server).message_refs(None, None, 3).await.unwrap();
    assert_eq!(ids(&refs), ["a", "b", "a"]);

    let sizes: Vec<_> = server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .flat_map(|r| r.url.query_pairs().into_owned().collect::<Vec<_>>())
        .filter(|(name, _)| name == "maxResults")
        .map(|(_, value)| value)
        .collect();
    assert_eq!(sizes, ["3", "1"]);
}

#[tokio::test]
async fn an_empty_mailbox_lists_nothing() {
    let server = MockServer::start().await;
    get("messages")
        .respond_with(json(200, r#"{"resultSizeEstimate":0}"#))
        .mount(&server)
        .await;
    assert_eq!(
        mailbox(&server).message_refs(None, None, 100).await,
        Ok(vec![])
    );
}

#[tokio::test]
async fn history_joins_its_pages_and_ends_on_the_last_cursor() {
    let server = MockServer::start().await;
    get("history")
        .and(query_param("startHistoryId", "10"))
        .and(query_param_is_missing("pageToken"))
        .respond_with(json(
            200,
            r#"{"history":[
                {"id":"11","messages":[{"id":"a","threadId":"t"}],
                 "messagesAdded":[{"message":{"id":"a","threadId":"t","labelIds":["INBOX"]}}]},
                {"id":"12","labelsRemoved":[{"message":{"id":"a","threadId":"t"},"labelIds":["UNREAD"]}]}
            ],"nextPageToken":"p2","historyId":"19"}"#,
        ))
        .mount(&server)
        .await;
    get("history")
        .and(query_param("pageToken", "p2"))
        .respond_with(json(
            200,
            r#"{"history":[{"id":"13","messagesDeleted":[{"message":{"id":"a","threadId":"t"}}]}],
                "historyId":"20"}"#,
        ))
        .mount(&server)
        .await;

    let history = mailbox(&server).history("10").await.unwrap().unwrap();
    assert_eq!(history.history_id, "20");
    assert_eq!(history.records.len(), 3);
    assert_eq!(history.records[0].messages_added[0].message.id, "a");
    assert_eq!(history.records[1].labels_removed[0].label_ids, ["UNREAD"]);
    assert_eq!(history.records[2].messages_deleted[0].message.id, "a");

    let first = &server.received_requests().await.unwrap()[0];
    let types: Vec<_> = first
        .url
        .query_pairs()
        .filter(|(name, _)| name == "historyTypes")
        .map(|(_, value)| value.into_owned())
        .collect();
    assert_eq!(
        types,
        [
            "messageAdded",
            "messageDeleted",
            "labelAdded",
            "labelRemoved"
        ]
    );
}

#[tokio::test]
async fn no_changes_and_an_expired_cursor_are_told_apart() {
    let server = MockServer::start().await;
    get("history")
        .and(query_param("startHistoryId", "10"))
        .respond_with(json(200, r#"{"historyId":"10"}"#))
        .mount(&server)
        .await;
    let mailbox = mailbox(&server);
    let current = mailbox.history("10").await.unwrap().unwrap();
    assert_eq!(
        (current.records.len(), current.history_id.as_str()),
        (0, "10")
    );
    assert_eq!(mailbox.history("1").await, Ok(None));
}

#[tokio::test]
async fn a_rejected_token_is_replaced_once() {
    let server = MockServer::start().await;
    get("messages/m1")
        .and(header("authorization", "Bearer token-0"))
        .respond_with(json(401, r#"{"error":{"code":401,"message":"Invalid"}}"#))
        .expect(1)
        .mount(&server)
        .await;
    get("messages/m1")
        .and(header("authorization", "Bearer token-1"))
        .respond_with(json(200, &message_json("m1")))
        .expect(1)
        .mount(&server)
        .await;
    assert!(mailbox(&server).message("m1").await.unwrap().is_some());
}

#[tokio::test]
async fn a_second_rejection_gives_up() {
    let server = MockServer::start().await;
    get("profile")
        .respond_with(json(401, r#"{"error":{"code":401,"message":"Invalid"}}"#))
        .mount(&server)
        .await;
    let result = mailbox(&server).profile().await;
    assert_eq!(result, Err(CoreError::Auth(AuthError::Rejected)));
    assert_eq!(requests(&server).await, 2);
}

#[tokio::test]
async fn busy_replies_are_retried() {
    for (status, body) in [(429, "{}"), (403, RATE_LIMITED), (503, "oops")] {
        let server = MockServer::start().await;
        get("profile")
            .respond_with(json(status, body))
            .up_to_n_times(2)
            .mount(&server)
            .await;
        get("profile")
            .respond_with(json(200, crate::test_util::GMAIL_PROFILE_RESPONSE))
            .mount(&server)
            .await;
        assert!(mailbox(&server).profile().await.is_ok(), "{status}");
        assert_eq!(requests(&server).await, 3, "{status}");
    }
}

#[tokio::test]
async fn a_gmail_that_stays_busy_ends_in_a_network_error() {
    for (status, body) in [(429, "{}"), (403, RATE_LIMITED)] {
        let server = MockServer::start().await;
        get("profile")
            .respond_with(json(status, body))
            .mount(&server)
            .await;
        let result = mailbox(&server).profile().await;
        assert!(matches!(result, Err(CoreError::Network(_))), "{result:?}");
        assert_eq!(requests(&server).await, 1 + MAX_RETRIES as usize);
    }
}

#[tokio::test]
async fn a_real_refusal_is_not_retried() {
    let server = MockServer::start().await;
    get("profile")
        .respond_with(json(403, API_DISABLED))
        .mount(&server)
        .await;
    let result = mailbox(&server).profile().await;
    assert_eq!(result, Err(CoreError::Auth(AuthError::Rejected)));
    assert_eq!(requests(&server).await, 1);
}

#[tokio::test]
async fn changing_mail_without_permission_says_so() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/me/threads/t1/trash"))
        .respond_with(json(
            403,
            r#"{"error":{"code":403,"message":"Request had insufficient authentication scopes.",
                "errors":[{"domain":"global","reason":"insufficientPermissions"}],
                "status":"PERMISSION_DENIED"}}"#,
        ))
        .mount(&server)
        .await;
    let mailbox = mailbox(&server);
    let refused = mailbox.trash_thread("t1").await;
    assert_eq!(refused, Err(CoreError::Auth(AuthError::MissingScope)));
    assert_eq!(requests(&server).await, 1);
    let gone = mailbox.trash_thread("gone").await;
    assert_eq!(gone, Err(CoreError::NotFound("thread")));
}

async fn send_route(server: &MockServer, reply: ResponseTemplate, times: u64) {
    Mock::given(method("POST"))
        .and(path("/me/messages/send"))
        .respond_with(reply)
        .up_to_n_times(times)
        .mount(server)
        .await;
}

#[tokio::test]
async fn sending_waits_for_a_busy_gmail() {
    for (status, body) in [(429, "{}"), (403, RATE_LIMITED)] {
        let server = MockServer::start().await;
        send_route(&server, json(status, body), 1).await;
        send_route(&server, json(200, r#"{"id":"m1","threadId":"t1"}"#), 1).await;
        let sent = mailbox(&server).send_message(b"raw", None).await;
        assert_eq!(sent, Ok(Some(())), "{status}");
        assert_eq!(requests(&server).await, 2, "{status}");
    }
}

#[tokio::test]
async fn a_message_that_may_be_out_is_not_sent_again() {
    let server = MockServer::start().await;
    send_route(&server, json(503, "oops"), 9).await;
    let sent = mailbox(&server).send_message(b"raw", None).await;
    assert!(
        matches!(sent, Err(CoreError::SendUnconfirmed(_))),
        "{sent:?}"
    );
    assert_eq!(requests(&server).await, 1);
}

#[tokio::test]
async fn uploads_are_repeated_only_when_gmail_did_not_take_them() {
    let big = vec![b'a'; MAX_JSON_MESSAGE + 1];
    let answer = async |replies: &[(u16, &str)]| {
        let server = MockServer::start().await;
        for (status, body) in replies {
            Mock::given(method("POST"))
                .and(path("/upload/me/messages/send"))
                .respond_with(json(*status, body))
                .up_to_n_times(1)
                .mount(&server)
                .await;
        }
        let sent = mailbox(&server).send_message(&big, None).await;
        let bodies = server.received_requests().await.unwrap();
        (sent, bodies.into_iter().map(|r| r.body).collect::<Vec<_>>())
    };

    let (sent, bodies) = answer(&[(429, "{}"), (403, RATE_LIMITED), (200, "oops")]).await;
    assert_eq!(sent, Ok(Some(())));
    assert_eq!(bodies.len(), 3);
    assert!(bodies.iter().all(|b| *b == bodies[0]));

    let (sent, bodies) = answer(&[(503, "oops"), (200, "{}")]).await;
    assert!(
        matches!(sent, Err(CoreError::SendUnconfirmed(_))),
        "{sent:?}"
    );
    assert_eq!(bodies.len(), 1);

    let (sent, bodies) = answer(&[(413, "too big"), (200, "{}")]).await;
    assert!(matches!(sent, Err(CoreError::Refused(_))), "{sent:?}");
    assert_eq!(bodies.len(), 1);
}

#[test]
fn uploads_go_to_google_s_upload_address_with_time_for_their_size() {
    let api = GmailApi::new(reqwest::Client::new());
    assert_eq!(
        endpoint(&api.upload_base, &["messages", "send"]).as_str(),
        "https://gmail.googleapis.com/upload/gmail/v1/users/me/messages/send"
    );
    assert_eq!(upload_timeout(1_000_000), Duration::from_secs(40));
    assert_eq!(upload_timeout(34_000_000), Duration::from_secs(370));
}

#[tokio::test]
async fn an_accepted_message_is_sent_even_if_the_reply_is_unreadable() {
    let server = MockServer::start().await;
    send_route(&server, json(200, "oops"), 1).await;
    let sent = mailbox(&server).send_message(b"raw", None).await;
    assert_eq!(sent, Ok(Some(())));
}

#[tokio::test]
async fn a_failed_send_says_whether_gmail_got_the_message() {
    let send = |address| async move {
        let base = Url::parse(&format!("http://{address}/me")).unwrap();
        let api = GmailApi::with_base(reqwest::Client::new(), base, FIRST_DELAY);
        let mailbox = api.mailbox(account(), Arc::new(FakeTokens::default()));
        mailbox.send_message(b"raw", None).await
    };

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let mut attempts = 0;
    let hang_up = async {
        use tokio::io::AsyncReadExt;
        loop {
            let (mut stream, _) = listener.accept().await.unwrap();
            stream.read_exact(&mut [0; 16]).await.unwrap();
            attempts += 1;
        }
    };
    let cut_off = tokio::select! {
        result = send(address) => result,
        () = hang_up => unreachable!("it hangs up on every attempt"),
    };
    assert_eq!(attempts, 1);
    assert!(
        matches!(cut_off, Err(CoreError::SendUnconfirmed(_))),
        "{cut_off:?}"
    );

    drop(listener);
    let offline = send(address).await;
    assert!(matches!(offline, Err(CoreError::Network(_))), "{offline:?}");
}

#[tokio::test]
async fn a_message_gmail_does_not_accept_is_refused() {
    let server = MockServer::start().await;
    let body = r#"{"error":{"code":400,"message":"Invalid To header"}}"#;
    send_route(&server, json(400, body), 1).await;
    let sent = mailbox(&server).send_message(b"raw", None).await;
    assert!(matches!(sent, Err(CoreError::Refused(_))), "{sent:?}");
}

#[tokio::test]
async fn an_unreadable_reply_is_a_network_error_without_its_content() {
    let server = MockServer::start().await;
    get("messages/m1")
        .respond_with(json(
            200,
            r#"{"id":"m1","threadId":"t1","internalDate":"private"}"#,
        ))
        .mount(&server)
        .await;
    let error = mailbox(&server).message("m1").await.unwrap_err();
    assert!(matches!(error, CoreError::Network(_)), "{error:?}");
    assert!(!error.to_string().contains("private"), "{error}");
}

#[tokio::test]
async fn ids_cannot_escape_their_place_in_the_path() {
    let server = MockServer::start().await;
    let _ = mailbox(&server).message("../labels?x=1").await;
    let request = &server.received_requests().await.unwrap()[0];
    assert_eq!(request.url.path(), "/me/messages/..%2Flabels%3Fx=1");
}

#[tokio::test]
async fn an_account_never_has_more_than_ten_requests_in_flight() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(json(200, &message_json("m")).set_delay(Duration::from_millis(400)))
        .mount(&server)
        .await;
    let api = api_for(&server);
    // Two handles for one account, as the sync and an opened thread would have.
    let first = api.mailbox(account(), Arc::new(FakeTokens::default()));
    let second = api.mailbox(account(), Arc::new(FakeTokens::default()));
    let wanted: Vec<String> = (0..8).map(|i| i.to_string()).collect();

    let work = tokio::spawn(async move {
        futures::future::try_join(first.messages(&wanted), second.messages(&wanted)).await
    });
    let start = Instant::now();
    while requests(&server).await < MAX_IN_FLIGHT && start.elapsed() < Duration::from_secs(5) {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(requests(&server).await, MAX_IN_FLIGHT);

    let (a, b) = work.await.unwrap().unwrap();
    assert_eq!(a.len() + b.len(), 16);
}

#[test]
fn delays_double_to_32_seconds_and_jitter_only_shortens() {
    let first = Duration::from_secs(1);
    let full: Vec<_> = (0..MAX_RETRIES)
        .map(|n| delay(first, n, 0.0).as_secs())
        .collect();
    assert_eq!(full, [1, 2, 4, 8, 16, 32]);
    assert_eq!(delay(first, 5, 1.0), Duration::from_secs(16));
}
