//! The parts of Gmail's replies that Paperplane reads. Gmail leaves empty lists out.

use serde::{Deserialize, Deserializer, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GmailProfile {
    pub email_address: String,
    pub history_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GmailLabel {
    pub id: String,
    pub name: String,
    /// `system` or `user`.
    #[serde(rename = "type")]
    pub kind: String,
    /// Only `labels.get` sends this, never `labels.list`.
    pub messages_unread: Option<i64>,
    /// Only on user labels given a color.
    pub color: Option<GmailLabelColor>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GmailLabelColor {
    pub background_color: Option<String>,
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct LabelEdit<'a> {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(super) add_label_ids: Vec<&'a str>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(super) remove_label_ids: Vec<&'a str>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageRef {
    pub id: String,
    pub thread_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GmailMessage {
    pub id: String,
    pub thread_id: String,
    #[serde(default)]
    pub label_ids: Vec<String>,
    /// HTML-escaped, as Gmail sends it.
    #[serde(default)]
    pub snippet: String,
    /// When Gmail received the message, in unix milliseconds.
    #[serde(deserialize_with = "number_in_string")]
    pub internal_date: i64,
    #[serde(default)]
    pub size_estimate: i64,
    #[serde(default)]
    payload: Payload,
}

impl GmailMessage {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.payload
            .headers
            .iter()
            .find(|h| h.name.eq_ignore_ascii_case(name))
            .map(|h| h.value.as_str())
    }
}

/// A whole message as it was sent, attachments included.
#[derive(Deserialize)]
pub struct RawMessage {
    /// RFC 822 bytes in base64url.
    pub raw: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
struct Payload {
    #[serde(default)]
    headers: Vec<Header>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
struct Header {
    name: String,
    value: String,
}

/// Everything that changed since a cursor, oldest first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct History {
    pub records: Vec<HistoryRecord>,
    /// The cursor to continue from next time.
    pub history_id: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct HistoryRecord {
    pub messages_added: Vec<MessageChange>,
    pub messages_deleted: Vec<MessageChange>,
    pub labels_added: Vec<LabelChange>,
    pub labels_removed: Vec<LabelChange>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct MessageChange {
    pub message: MessageRef,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LabelChange {
    pub message: MessageRef,
    /// Only the labels added or removed, not all the message has.
    #[serde(default)]
    pub label_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SendAs {
    /// HTML, and empty when the user set none.
    #[serde(default)]
    pub signature: String,
    /// The address the account signs in with.
    #[serde(default)]
    pub is_primary: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct SendAsList {
    #[serde(default)]
    pub(super) send_as: Vec<SendAs>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Outgoing<'a> {
    /// In base64url. `None` when the message itself follows in an upload.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) raw: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) thread_id: Option<&'a str>,
}

#[derive(Deserialize)]
pub(super) struct LabelList {
    // No default: every mailbox has system labels, and reading a reply without any as "no
    // labels" would delete the stored ones.
    pub(super) labels: Vec<GmailLabel>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct MessagePage {
    #[serde(default)]
    pub(super) messages: Vec<MessageRef>,
    pub(super) next_page_token: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct HistoryPage {
    #[serde(default)]
    pub(super) history: Vec<HistoryRecord>,
    pub(super) next_page_token: Option<String>,
    pub(super) history_id: String,
}

// Google sends 64-bit integers as JSON strings.
fn number_in_string<'de, D: Deserializer<'de>>(deserializer: D) -> Result<i64, D::Error> {
    String::deserialize(deserializer)?
        .parse()
        .map_err(serde::de::Error::custom)
}
