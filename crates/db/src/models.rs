//! Row structs that map tables to Rust, converted to core domain types in the repositories.

use diesel::prelude::*;
use diesel::sqlite::Sqlite;

use crate::schema::{
    accounts, bodies, contacts, draft_attachments, drafts, labels, message_attachments, messages,
    settings, signatures, sync_state, threads,
};

#[derive(Debug, Queryable, Selectable)]
#[diesel(table_name = settings, check_for_backend(Sqlite))]
#[expect(
    dead_code,
    reason = "settings reads select only `value`; kept for whole-row reads"
)]
pub(crate) struct SettingRow {
    pub(crate) key: String,
    pub(crate) value: String,
    pub(crate) updated_at: i64,
}

#[derive(Debug, Insertable)]
#[diesel(table_name = settings)]
pub(crate) struct NewSettingRow<'a> {
    pub(crate) key: &'a str,
    pub(crate) value: &'a str,
    pub(crate) updated_at: i64,
}

#[derive(Debug, Queryable, Selectable)]
#[diesel(table_name = accounts, check_for_backend(Sqlite))]
pub(crate) struct AccountRow {
    pub(crate) id: i64,
    pub(crate) provider: String,
    pub(crate) email: String,
    pub(crate) display_name: Option<String>,
    pub(crate) scopes: String,
    pub(crate) status: String,
    pub(crate) created_at: i64,
    pub(crate) avatar: Option<Vec<u8>>,
}

#[derive(Debug, Insertable)]
#[diesel(table_name = accounts)]
pub(crate) struct NewAccountRow<'a> {
    pub(crate) provider: &'a str,
    pub(crate) email: &'a str,
    pub(crate) display_name: Option<&'a str>,
    pub(crate) scopes: &'a str,
    pub(crate) status: &'a str,
    pub(crate) created_at: i64,
    pub(crate) updated_at: i64,
    pub(crate) avatar: Option<&'a [u8]>,
}

#[derive(Debug, Queryable, Selectable)]
#[diesel(table_name = labels, check_for_backend(Sqlite))]
pub(crate) struct LabelRow {
    pub(crate) id: i64,
    pub(crate) remote_id: String,
    pub(crate) name: String,
    pub(crate) kind: String,
    pub(crate) unread_count: i64,
    pub(crate) color: Option<String>,
}

#[derive(Debug, Insertable)]
#[diesel(table_name = labels)]
pub(crate) struct NewLabelRow<'a> {
    pub(crate) account_id: i64,
    pub(crate) remote_id: &'a str,
    pub(crate) name: &'a str,
    pub(crate) kind: &'a str,
    pub(crate) unread_count: i64,
    pub(crate) color: Option<&'a str>,
}

#[derive(Debug, Queryable, Selectable, QueryableByName)]
#[diesel(table_name = threads, check_for_backend(Sqlite))]
pub(crate) struct ThreadRow {
    pub(crate) id: i64,
    pub(crate) subject: String,
    pub(crate) snippet: String,
    pub(crate) last_message_at: i64,
    pub(crate) unread: bool,
    pub(crate) starred: bool,
    pub(crate) sender: String,
    pub(crate) recipients: String,
    pub(crate) has_attachments: bool,
}

#[derive(Debug, Insertable)]
#[diesel(table_name = threads)]
pub(crate) struct NewThreadRow<'a> {
    pub(crate) account_id: i64,
    pub(crate) remote_id: &'a str,
    pub(crate) subject: &'a str,
    pub(crate) snippet: &'a str,
    pub(crate) last_message_at: i64,
}

#[derive(Debug, Queryable, Selectable)]
#[diesel(table_name = messages, check_for_backend(Sqlite))]
pub(crate) struct MessageRow {
    pub(crate) id: i64,
    pub(crate) remote_id: String,
    pub(crate) from_addr: String,
    pub(crate) to_addrs: String,
    pub(crate) subject: String,
    pub(crate) date: i64,
    pub(crate) snippet: String,
    pub(crate) size: i64,
    pub(crate) has_body: bool,
    pub(crate) cc_addrs: Option<String>,
    pub(crate) reply_to: Option<String>,
    pub(crate) message_id_header: Option<String>,
    pub(crate) references_header: Option<String>,
}

#[derive(Debug, Insertable)]
#[diesel(table_name = messages)]
pub(crate) struct NewMessageRow<'a> {
    pub(crate) account_id: i64,
    pub(crate) thread_id: i64,
    pub(crate) remote_id: &'a str,
    pub(crate) from_addr: &'a str,
    pub(crate) to_addrs: &'a str,
    pub(crate) subject: &'a str,
    pub(crate) date: i64,
    pub(crate) snippet: &'a str,
    pub(crate) size: i64,
    pub(crate) cc_addrs: &'a str,
    pub(crate) reply_to: &'a str,
    pub(crate) message_id_header: &'a str,
    pub(crate) references_header: &'a str,
    pub(crate) has_attachments: bool,
}

#[derive(Debug, Queryable, Selectable)]
#[diesel(table_name = sync_state, check_for_backend(Sqlite))]
pub(crate) struct SyncStateRow {
    pub(crate) history_id: Option<String>,
    pub(crate) full_sync_history_id: Option<String>,
    pub(crate) last_full_sync_at: Option<i64>,
    pub(crate) last_error: Option<String>,
}

#[derive(Debug, Queryable, Selectable)]
#[diesel(table_name = bodies, check_for_backend(Sqlite))]
pub(crate) struct BodyRow {
    pub(crate) message_id: i64,
    pub(crate) text: Option<String>,
    pub(crate) html: Option<String>,
    pub(crate) raw_size: i64,
    pub(crate) attachments_known: bool,
}

#[derive(Debug, Insertable)]
#[diesel(table_name = bodies)]
pub(crate) struct NewBodyRow<'a> {
    pub(crate) message_id: i64,
    pub(crate) text: &'a str,
    pub(crate) html: Option<&'a str>,
    pub(crate) raw_size: i64,
}

#[derive(Debug, Queryable, Selectable)]
#[diesel(table_name = message_attachments, check_for_backend(Sqlite))]
pub(crate) struct MessageAttachmentRow {
    pub(crate) position: i64,
    pub(crate) name: String,
    pub(crate) mime_type: String,
    pub(crate) size: i64,
    pub(crate) inline: bool,
}

#[derive(Debug, Insertable)]
#[diesel(table_name = message_attachments)]
pub(crate) struct NewMessageAttachmentRow<'a> {
    pub(crate) message_id: i64,
    pub(crate) position: i64,
    pub(crate) name: &'a str,
    pub(crate) mime_type: &'a str,
    pub(crate) size: i64,
    pub(crate) inline: bool,
}

#[derive(Debug, Queryable, Selectable)]
#[diesel(table_name = drafts, check_for_backend(Sqlite))]
pub(crate) struct DraftRow {
    pub(crate) id: i64,
    pub(crate) account_id: i64,
    pub(crate) to_addrs: String,
    pub(crate) cc_addrs: String,
    pub(crate) bcc_addrs: String,
    pub(crate) subject: String,
    pub(crate) body_json: String,
    pub(crate) reply_thread: Option<String>,
    pub(crate) in_reply_to: Option<String>,
    pub(crate) references_header: Option<String>,
    pub(crate) updated_at: i64,
    pub(crate) signature_id: Option<i64>,
}

#[derive(Debug, Insertable, AsChangeset)]
#[diesel(table_name = drafts, treat_none_as_null = true)]
pub(crate) struct NewDraftRow<'a> {
    pub(crate) account_id: i64,
    pub(crate) to_addrs: &'a str,
    pub(crate) cc_addrs: &'a str,
    pub(crate) bcc_addrs: &'a str,
    pub(crate) subject: &'a str,
    pub(crate) body_json: &'a str,
    pub(crate) reply_thread: Option<&'a str>,
    pub(crate) in_reply_to: Option<&'a str>,
    pub(crate) references_header: Option<&'a str>,
    pub(crate) updated_at: i64,
    pub(crate) signature_id: Option<i64>,
}

#[derive(Debug, Queryable, Selectable)]
#[diesel(table_name = draft_attachments, check_for_backend(Sqlite))]
pub(crate) struct DraftAttachmentRow {
    pub(crate) id: i64,
    pub(crate) draft_id: i64,
    pub(crate) name: String,
    pub(crate) mime_type: String,
    pub(crate) size: i64,
}

#[derive(Debug, Insertable)]
#[diesel(table_name = draft_attachments)]
pub(crate) struct NewDraftAttachmentRow<'a> {
    pub(crate) draft_id: i64,
    pub(crate) position: i64,
    pub(crate) name: &'a str,
    pub(crate) mime_type: &'a str,
    pub(crate) size: i64,
    pub(crate) file: &'a str,
}

#[derive(Debug, Queryable, Selectable)]
#[diesel(table_name = signatures, check_for_backend(Sqlite))]
pub(crate) struct SignatureRow {
    pub(crate) id: i64,
    pub(crate) account_id: i64,
    pub(crate) name: String,
    pub(crate) body_json: String,
    pub(crate) default_new: bool,
    pub(crate) default_reply: bool,
}

#[derive(Debug, Insertable)]
#[diesel(table_name = signatures)]
pub(crate) struct NewSignatureRow<'a> {
    pub(crate) account_id: i64,
    pub(crate) name: &'a str,
    pub(crate) body_json: &'a str,
    pub(crate) default_new: bool,
    pub(crate) default_reply: bool,
    pub(crate) updated_at: i64,
}

#[derive(Debug, QueryableByName)]
#[diesel(table_name = contacts, check_for_backend(Sqlite))]
pub(crate) struct ContactRow {
    pub(crate) email: String,
    pub(crate) name: Option<String>,
    pub(crate) use_count: i64,
    pub(crate) sent_count: i64,
    pub(crate) last_used_at: i64,
}
