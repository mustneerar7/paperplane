//! Drafts, signatures and contacts. A draft's addresses are stored as header text, and its
//! formatted body as JSON, like a signature's; the JSON shapes below are part of the schema, so change them only in ways old
//! rows still read.

use std::collections::HashMap;

use diesel::dsl::max;
use diesel::prelude::*;
use diesel::sql_types::{BigInt, Nullable, Text};
use paperplane_core::{
    AccountId, Address, Attachment, Block, BlockKind, BlockRole, ComposeRepository, Contact,
    ContactUse, CoreError, CoreResult, Draft, DraftAttachment, DraftAttachmentId, DraftId, Marks,
    MessageKind, ReplyContext, RichDoc, Run, SavedDraft, Signature, SignatureId, Timestamp,
};
use serde::{Deserialize, Serialize};

use crate::error::DbError;
use crate::files::DraftFiles;
use crate::models::{
    ContactRow, DraftAttachmentRow, DraftRow, NewDraftAttachmentRow, NewDraftRow, NewSignatureRow,
    SignatureRow,
};
use crate::pool::DbPool;
use crate::schema::{draft_attachments, drafts, signatures};

pub(crate) struct DieselCompose {
    pool: DbPool,
    files: DraftFiles,
}

impl DieselCompose {
    pub(crate) fn new(pool: DbPool, files: DraftFiles) -> Self {
        Self { pool, files }
    }

    // `None` when `id` names no draft.
    fn write_draft(&self, id: Option<DraftId>, draft: &Draft) -> Result<Option<DraftId>, DbError> {
        let body_json = serde_json::to_string(&DocJson::from(&draft.body))?;
        let (to, cc, bcc) = (
            Address::format_list(&draft.to),
            Address::format_list(&draft.cc),
            Address::format_list(&draft.bcc),
        );
        let references = draft.reply.as_ref().map(|r| r.references.join(" "));
        let row = NewDraftRow {
            account_id: draft.account.get(),
            to_addrs: &to,
            cc_addrs: &cc,
            bcc_addrs: &bcc,
            subject: &draft.subject,
            body_json: &body_json,
            reply_thread: draft
                .reply
                .as_ref()
                .and_then(|r| r.thread_remote_id.as_deref()),
            in_reply_to: draft.reply.as_ref().map(|r| r.in_reply_to.as_str()),
            references_header: references.as_deref(),
            updated_at: Timestamp::now().as_millis(),
            signature_id: draft.signature.map(SignatureId::get),
        };
        let mut conn = self.pool.get()?;
        let id = match id {
            Some(id) => {
                let changed = diesel::update(drafts::table.find(id.get()))
                    .set(&row)
                    .execute(&mut conn)?;
                (changed > 0).then_some(id)
            }
            None => Some(DraftId::new(
                diesel::insert_into(drafts::table)
                    .values(&row)
                    .returning(drafts::id)
                    .get_result(&mut conn)?,
            )),
        };
        Ok(id)
    }

    fn read_draft(&self, id: DraftId) -> Result<Option<SavedDraft>, DbError> {
        let mut conn = self.pool.get()?;
        let row = drafts::table
            .find(id.get())
            .select(DraftRow::as_select())
            .first(&mut conn)
            .optional()?;
        Ok(rows_to_drafts(&mut conn, row.into_iter().collect())?.pop())
    }

    fn read_drafts(&self, account: AccountId) -> Result<Vec<SavedDraft>, DbError> {
        let mut conn = self.pool.get()?;
        let rows = drafts::table
            .filter(drafts::account_id.eq(account.get()))
            .order((drafts::updated_at.desc(), drafts::id.desc()))
            .select(DraftRow::as_select())
            .load(&mut conn)?;
        rows_to_drafts(&mut conn, rows)
    }

    fn remove_draft(&self, id: DraftId) -> Result<(), DbError> {
        let mut conn = self.pool.get()?;
        let files: Vec<String> = conn.immediate_transaction(|conn| {
            let files = draft_attachments::table
                .filter(draft_attachments::draft_id.eq(id.get()))
                .select(draft_attachments::file)
                .load(conn)?;
            diesel::delete(drafts::table.find(id.get())).execute(conn)?;
            diesel::QueryResult::Ok(files)
        })?;
        self.files.remove(&files);
        Ok(())
    }

    // `None` when `draft` names no draft.
    fn insert_attachment(
        &self,
        draft: DraftId,
        file: &Attachment,
        content: &[u8],
    ) -> Result<Option<DraftAttachment>, DbError> {
        // Before the transaction, so a big file does not hold up other writes.
        let stored = self.files.write(content)?;
        let added = self.insert_attachment_row(draft, file, &stored);
        if !matches!(added, Ok(Some(_))) {
            self.files.remove(&[stored]);
        }
        added
    }

    fn insert_attachment_row(
        &self,
        draft: DraftId,
        file: &Attachment,
        stored: &str,
    ) -> Result<Option<DraftAttachment>, DbError> {
        let mut conn = self.pool.get()?;
        conn.immediate_transaction(|conn| {
            let found = drafts::table.find(draft.get()).select(drafts::id);
            if found.first::<i64>(conn).optional()?.is_none() {
                return Ok(None);
            }
            let last: Option<i64> = draft_attachments::table
                .filter(draft_attachments::draft_id.eq(draft.get()))
                .select(max(draft_attachments::position))
                .first(conn)?;
            let id = diesel::insert_into(draft_attachments::table)
                .values(NewDraftAttachmentRow {
                    draft_id: draft.get(),
                    position: last.map_or(0, |last| last + 1),
                    name: &file.name,
                    mime_type: &file.mime_type,
                    size: file.size,
                    file: stored,
                })
                .returning(draft_attachments::id)
                .get_result(conn)?;
            Ok(Some(DraftAttachment {
                id: DraftAttachmentId::new(id),
                file: file.clone(),
            }))
        })
    }

    fn remove_attachment(&self, id: DraftAttachmentId) -> Result<(), DbError> {
        let mut conn = self.pool.get()?;
        let files: Vec<String> = diesel::delete(draft_attachments::table.find(id.get()))
            .returning(draft_attachments::file)
            .get_results(&mut conn)?;
        self.files.remove(&files);
        Ok(())
    }

    fn read_contents(&self, draft: DraftId) -> Result<Vec<(DraftAttachment, Vec<u8>)>, DbError> {
        let mut conn = self.pool.get()?;
        let rows: Vec<(DraftAttachmentRow, String)> = draft_attachments::table
            .filter(draft_attachments::draft_id.eq(draft.get()))
            .order(draft_attachments::position)
            .select((DraftAttachmentRow::as_select(), draft_attachments::file))
            .load(&mut conn)?;
        // Other work can have the connection while the files are read.
        drop(conn);
        rows.into_iter()
            .map(|(row, file)| Ok((row.into(), self.files.read(&file)?)))
            .collect()
    }

    fn read_signatures(&self) -> Result<Vec<Signature>, DbError> {
        let mut conn = self.pool.get()?;
        signatures::table
            .order((signatures::account_id, signatures::id))
            .select(SignatureRow::as_select())
            .load(&mut conn)?
            .into_iter()
            .map(|row| {
                let body: DocJson = serde_json::from_str(&row.body_json)?;
                Ok(Signature {
                    id: SignatureId::new(row.id),
                    account: AccountId::new(row.account_id),
                    name: row.name,
                    body: body.into(),
                    default_new: row.default_new,
                    default_reply: row.default_reply,
                })
            })
            .collect()
    }

    fn insert_signature(
        &self,
        account: AccountId,
        name: &str,
        body: &RichDoc,
    ) -> Result<SignatureId, DbError> {
        let body_json = serde_json::to_string(&DocJson::from(body))?;
        let mut conn = self.pool.get()?;
        conn.immediate_transaction(|conn| {
            let others: i64 = signatures::table
                .filter(signatures::account_id.eq(account.get()))
                .count()
                .get_result(conn)?;
            let row = NewSignatureRow {
                account_id: account.get(),
                name,
                body_json: &body_json,
                default_new: others == 0,
                default_reply: others == 0,
                updated_at: Timestamp::now().as_millis(),
            };
            let id = diesel::insert_into(signatures::table)
                .values(&row)
                .returning(signatures::id)
                .get_result(conn)?;
            Ok(SignatureId::new(id))
        })
    }

    // False when `id` names no signature.
    fn write_signature(
        &self,
        id: SignatureId,
        name: &str,
        body: &RichDoc,
    ) -> Result<bool, DbError> {
        let body_json = serde_json::to_string(&DocJson::from(body))?;
        let mut conn = self.pool.get()?;
        let changed = diesel::update(signatures::table.find(id.get()))
            .set((
                signatures::name.eq(name),
                signatures::body_json.eq(body_json),
                signatures::updated_at.eq(Timestamp::now().as_millis()),
            ))
            .execute(&mut conn)?;
        Ok(changed > 0)
    }

    fn choose_signature(
        &self,
        account: AccountId,
        kind: MessageKind,
        signature: Option<SignatureId>,
    ) -> Result<(), DbError> {
        let mut conn = self.pool.get()?;
        conn.immediate_transaction(|conn| {
            let of_account = signatures::account_id.eq(account.get());
            // The old default goes first, since there can only be one at a time.
            let all = diesel::update(signatures::table.filter(of_account));
            match kind {
                MessageKind::New => all.set(signatures::default_new.eq(false)).execute(conn)?,
                MessageKind::Reply => all.set(signatures::default_reply.eq(false)).execute(conn)?,
            };
            if let Some(id) = signature {
                let chosen = signatures::table
                    .filter(of_account)
                    .filter(signatures::id.eq(id.get()));
                let chosen = diesel::update(chosen);
                match kind {
                    MessageKind::New => {
                        chosen.set(signatures::default_new.eq(true)).execute(conn)?
                    }
                    MessageKind::Reply => chosen
                        .set(signatures::default_reply.eq(true))
                        .execute(conn)?,
                };
            }
            Ok(())
        })
    }

    fn remove_signature(&self, id: SignatureId) -> Result<(), DbError> {
        let mut conn = self.pool.get()?;
        diesel::delete(signatures::table.find(id.get())).execute(&mut conn)?;
        Ok(())
    }

    fn count_uses(&self, account: AccountId, uses: &[ContactUse]) -> Result<(), DbError> {
        let mut conn = self.pool.get()?;
        conn.immediate_transaction(|conn| add_uses(conn, account, uses))
    }

    fn find_contacts(
        &self,
        account: AccountId,
        query: &str,
        limit: u32,
    ) -> Result<Vec<Contact>, DbError> {
        let escaped = query
            .to_lowercase()
            .replace('\\', "\\\\")
            .replace('%', "\\%")
            .replace('_', "\\_");
        let (starts, word_starts) = (format!("{escaped}%"), format!("% {escaped}%"));
        let mut conn = self.pool.get()?;
        // LIKE ignores case for ASCII only, so names in other scripts match as typed.
        let rows = diesel::sql_query(
            "SELECT email, name, use_count, sent_count, last_used_at FROM contacts
             WHERE account_id = ?
               AND (email_key LIKE ? ESCAPE '\\' OR name LIKE ? ESCAPE '\\'
                    OR name LIKE ? ESCAPE '\\')
             ORDER BY sent_count > 0 DESC, use_count DESC, last_used_at DESC
             LIMIT ?",
        )
        .bind::<BigInt, _>(account.get())
        .bind::<Text, _>(&starts)
        .bind::<Text, _>(&starts)
        .bind::<Text, _>(&word_starts)
        .bind::<BigInt, _>(i64::from(limit))
        .load::<ContactRow>(&mut conn)?;
        Ok(rows
            .into_iter()
            .map(|row| Contact {
                address: Address::new(row.name.as_deref(), &row.email),
                use_count: row.use_count,
                sent_count: row.sent_count,
                last_used_at: Timestamp::from_millis(row.last_used_at),
            })
            .collect())
    }
}

impl ComposeRepository for DieselCompose {
    fn save_draft(&self, id: Option<DraftId>, draft: &Draft) -> CoreResult<DraftId> {
        self.write_draft(id, draft)?
            .ok_or(CoreError::NotFound("draft"))
    }

    fn get_draft(&self, id: DraftId) -> CoreResult<Option<SavedDraft>> {
        Ok(self.read_draft(id)?)
    }

    fn list_drafts(&self, account: AccountId) -> CoreResult<Vec<SavedDraft>> {
        Ok(self.read_drafts(account)?)
    }

    fn delete_draft(&self, id: DraftId) -> CoreResult<()> {
        Ok(self.remove_draft(id)?)
    }

    fn add_draft_attachment(
        &self,
        draft: DraftId,
        file: &Attachment,
        content: &[u8],
    ) -> CoreResult<DraftAttachment> {
        self.insert_attachment(draft, file, content)?
            .ok_or(CoreError::NotFound("draft"))
    }

    fn remove_draft_attachment(&self, id: DraftAttachmentId) -> CoreResult<()> {
        Ok(self.remove_attachment(id)?)
    }

    fn draft_attachment_contents(
        &self,
        draft: DraftId,
    ) -> CoreResult<Vec<(DraftAttachment, Vec<u8>)>> {
        Ok(self.read_contents(draft)?)
    }

    fn list_signatures(&self) -> CoreResult<Vec<Signature>> {
        Ok(self.read_signatures()?)
    }

    fn add_signature(
        &self,
        account: AccountId,
        name: &str,
        body: &RichDoc,
    ) -> CoreResult<SignatureId> {
        Ok(self.insert_signature(account, name, body)?)
    }

    fn update_signature(&self, id: SignatureId, name: &str, body: &RichDoc) -> CoreResult<()> {
        self.write_signature(id, name, body)?
            .then_some(())
            .ok_or(CoreError::NotFound("signature"))
    }

    fn set_default_signature(
        &self,
        account: AccountId,
        kind: MessageKind,
        signature: Option<SignatureId>,
    ) -> CoreResult<()> {
        Ok(self.choose_signature(account, kind, signature)?)
    }

    fn delete_signature(&self, id: SignatureId) -> CoreResult<()> {
        Ok(self.remove_signature(id)?)
    }

    fn record_contacts(&self, account: AccountId, uses: &[ContactUse]) -> CoreResult<()> {
        Ok(self.count_uses(account, uses)?)
    }

    fn search_contacts(
        &self,
        account: AccountId,
        query: &str,
        limit: u32,
    ) -> CoreResult<Vec<Contact>> {
        Ok(self.find_contacts(account, query, limit)?)
    }
}

fn add_uses(
    conn: &mut SqliteConnection,
    account: AccountId,
    uses: &[ContactUse],
) -> Result<(), DbError> {
    for used in uses {
        // SQLite reads every column on the right as it was before this update, so the
        // name and address change only when this use is at least as new as the last.
        diesel::sql_query(
            "INSERT INTO contacts
                 (account_id, email_key, email, name, use_count, sent_count, last_used_at)
             VALUES (?, ?, ?, ?, 1, ?, ?)
             ON CONFLICT (account_id, email_key) DO UPDATE SET
                 use_count = use_count + 1,
                 sent_count = sent_count + excluded.sent_count,
                 email = iif(excluded.last_used_at >= last_used_at, excluded.email, email),
                 name = iif(excluded.last_used_at >= last_used_at,
                            coalesce(excluded.name, name), name),
                 last_used_at = max(last_used_at, excluded.last_used_at)",
        )
        .bind::<BigInt, _>(account.get())
        .bind::<Text, _>(used.address.key())
        .bind::<Text, _>(&used.address.email)
        .bind::<Nullable<Text>, _>(used.address.name.as_deref())
        .bind::<BigInt, _>(i64::from(used.sent))
        .bind::<BigInt, _>(used.at.as_millis())
        .execute(conn)?;
    }
    Ok(())
}

/// Counts the contacts of every stored message again, from nothing.
pub(crate) fn recount_contacts(conn: &mut SqliteConnection) -> Result<(), DbError> {
    diesel::sql_query("DELETE FROM contacts").execute(conn)?;
    let messages = diesel::sql_query(
        "SELECT account_id, from_addr, to_addrs, coalesce(cc_addrs, '') AS cc_addrs, date,
                coalesce((SELECT group_concat(remote_id, char(10)) FROM message_labels
                          JOIN labels ON labels.id = label_id
                          WHERE message_id = messages.id), '') AS labels
         FROM messages",
    )
    .load::<ContactSource>(conn)?;
    for message in messages {
        let labels: Vec<_> = message.labels.lines().collect();
        let uses = ContactUse::of_message(
            &message.from_addr,
            &message.to_addrs,
            &message.cc_addrs,
            Timestamp::from_millis(message.date),
            &labels,
        );
        add_uses(conn, AccountId::new(message.account_id), &uses)?;
    }
    Ok(())
}

#[derive(QueryableByName)]
struct ContactSource {
    #[diesel(sql_type = BigInt)]
    account_id: i64,
    #[diesel(sql_type = Text)]
    from_addr: String,
    #[diesel(sql_type = Text)]
    to_addrs: String,
    #[diesel(sql_type = Text)]
    cc_addrs: String,
    #[diesel(sql_type = BigInt)]
    date: i64,
    #[diesel(sql_type = Text)]
    labels: String,
}

impl From<DraftAttachmentRow> for DraftAttachment {
    fn from(row: DraftAttachmentRow) -> Self {
        Self {
            id: DraftAttachmentId::new(row.id),
            file: Attachment {
                name: row.name,
                mime_type: row.mime_type,
                size: row.size,
            },
        }
    }
}

// Keeps the order of `rows`.
fn rows_to_drafts(
    conn: &mut SqliteConnection,
    rows: Vec<DraftRow>,
) -> Result<Vec<SavedDraft>, DbError> {
    let ids: Vec<i64> = rows.iter().map(|row| row.id).collect();
    let files = draft_attachments::table
        .filter(draft_attachments::draft_id.eq_any(ids))
        .order(draft_attachments::position)
        .select(DraftAttachmentRow::as_select())
        .load(conn)?;
    let mut by_draft: HashMap<i64, Vec<DraftAttachment>> = HashMap::new();
    for file in files {
        by_draft.entry(file.draft_id).or_default().push(file.into());
    }
    rows.into_iter()
        .map(|row| {
            let attachments = by_draft.remove(&row.id).unwrap_or_default();
            row_to_draft(row, attachments)
        })
        .collect()
}

fn row_to_draft(row: DraftRow, attachments: Vec<DraftAttachment>) -> Result<SavedDraft, DbError> {
    let body: DocJson = serde_json::from_str(&row.body_json)?;
    let reply = row.in_reply_to.map(|in_reply_to| ReplyContext {
        thread_remote_id: row.reply_thread,
        in_reply_to,
        references: row
            .references_header
            .unwrap_or_default()
            .split_whitespace()
            .map(str::to_owned)
            .collect(),
    });
    Ok(SavedDraft {
        id: DraftId::new(row.id),
        updated_at: Timestamp::from_millis(row.updated_at),
        draft: Draft {
            account: AccountId::new(row.account_id),
            to: Address::parse_list(&row.to_addrs),
            cc: Address::parse_list(&row.cc_addrs),
            bcc: Address::parse_list(&row.bcc_addrs),
            subject: row.subject,
            body: body.into(),
            signature: row.signature_id.map(SignatureId::new),
            reply,
            attachments,
        },
    })
}

#[derive(Serialize, Deserialize)]
struct DocJson {
    blocks: Vec<BlockJson>,
}

#[derive(Serialize, Deserialize)]
struct BlockJson {
    #[serde(flatten)]
    kind: KindJson,
    runs: Vec<RunJson>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    signature: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    quoted: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum KindJson {
    Paragraph,
    Heading1,
    Heading2,
    ListItem { ordered: bool, depth: u8 },
    Quote,
}

#[derive(Serialize, Deserialize)]
struct RunJson {
    text: String,
    #[serde(default, skip_serializing_if = "is_zero")]
    marks: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    link: Option<String>,
}

fn is_zero(bits: &u8) -> bool {
    *bits == 0
}

impl From<&RichDoc> for DocJson {
    fn from(doc: &RichDoc) -> Self {
        let blocks = doc
            .blocks
            .iter()
            .map(|block| BlockJson {
                kind: match block.kind {
                    BlockKind::Paragraph => KindJson::Paragraph,
                    BlockKind::Heading1 => KindJson::Heading1,
                    BlockKind::Heading2 => KindJson::Heading2,
                    BlockKind::ListItem { ordered, depth } => KindJson::ListItem { ordered, depth },
                    BlockKind::Quote => KindJson::Quote,
                },
                runs: block
                    .runs
                    .iter()
                    .map(|run| RunJson {
                        text: run.text.clone(),
                        marks: run.marks.bits(),
                        link: run.link.clone(),
                    })
                    .collect(),
                signature: block.role == BlockRole::Signature,
                quoted: block.role == BlockRole::Quoted,
            })
            .collect();
        Self { blocks }
    }
}

impl From<DocJson> for RichDoc {
    fn from(doc: DocJson) -> Self {
        let blocks = doc
            .blocks
            .into_iter()
            .map(|block| Block {
                kind: match block.kind {
                    KindJson::Paragraph => BlockKind::Paragraph,
                    KindJson::Heading1 => BlockKind::Heading1,
                    KindJson::Heading2 => BlockKind::Heading2,
                    KindJson::ListItem { ordered, depth } => BlockKind::ListItem { ordered, depth },
                    KindJson::Quote => BlockKind::Quote,
                },
                runs: block
                    .runs
                    .into_iter()
                    .map(|run| Run {
                        text: run.text,
                        marks: Marks::from_bits(run.marks),
                        link: run.link,
                    })
                    .collect(),
                role: match (block.signature, block.quoted) {
                    (true, _) => BlockRole::Signature,
                    (_, true) => BlockRole::Quoted,
                    _ => BlockRole::Written,
                },
            })
            .collect();
        Self { blocks }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Database;
    use crate::test_util::add_account;

    fn draft(account: AccountId) -> Draft {
        let mut heading = Block::paragraph("Launch notes");
        heading.kind = BlockKind::Heading1;
        let mut signature = Block::paragraph("Sam");
        signature.role = BlockRole::Signature;
        let mut quoted = Block::paragraph("See you there");
        quoted.role = BlockRole::Quoted;
        let mut item = Block::paragraph("");
        item.kind = BlockKind::ListItem {
            ordered: true,
            depth: 1,
        };
        item.runs = vec![
            Run {
                text: "Invites ".to_owned(),
                marks: Marks::BOLD.with(Marks::ITALIC),
                link: None,
            },
            Run {
                text: "here".to_owned(),
                marks: Marks::NONE,
                link: Some("https://example.com".to_owned()),
            },
        ];
        Draft {
            account,
            to: Address::parse_list(r#""Ruiz, Ana" <ana@example.com>, half@typed"#),
            cc: Address::parse_list("bo@example.com"),
            bcc: vec![],
            subject: "Launch".to_owned(),
            body: RichDoc {
                blocks: vec![heading, item, signature, quoted],
            },
            signature: None,
            reply: Some(ReplyContext {
                thread_remote_id: Some("t1".to_owned()),
                in_reply_to: "<b@example.com>".to_owned(),
                references: vec!["<a@example.com>".to_owned(), "<b@example.com>".to_owned()],
            }),
            attachments: vec![],
        }
    }

    fn uses(entries: &[(&str, &str, bool, i64)]) -> Vec<ContactUse> {
        entries
            .iter()
            .map(|(name, email, sent, at)| ContactUse {
                address: Address::new(Some(name), email),
                sent: *sent,
                at: Timestamp::from_millis(*at),
            })
            .collect()
    }

    fn emails(found: &[Contact]) -> Vec<&str> {
        found.iter().map(|c| c.address.email.as_str()).collect()
    }

    #[test]
    fn a_draft_reads_back_exactly_as_saved() {
        let db = Database::open_in_memory().unwrap();
        let compose = db.compose();
        let account = add_account(&db, "sam@example.com");
        let mut saved = draft(account);

        let id = compose.save_draft(None, &saved).unwrap();
        assert_eq!(compose.get_draft(id).unwrap().unwrap().draft, saved);

        // As a forward has it.
        saved.reply.as_mut().unwrap().thread_remote_id = None;
        compose.save_draft(Some(id), &saved).unwrap();
        assert_eq!(compose.get_draft(id).unwrap().unwrap().draft, saved);

        saved.reply = None;
        saved.body = RichDoc::default();
        assert_eq!(compose.save_draft(Some(id), &saved).unwrap(), id);
        assert_eq!(compose.get_draft(id).unwrap().unwrap().draft, saved);
    }

    #[test]
    fn drafts_list_newest_first_and_can_be_deleted() {
        let db = Database::open_in_memory().unwrap();
        let compose = db.compose();
        let account = add_account(&db, "sam@example.com");
        let other = add_account(&db, "kim@example.com");
        let first = compose.save_draft(None, &Draft::new(account)).unwrap();
        let second = compose.save_draft(None, &Draft::new(account)).unwrap();
        compose.save_draft(None, &Draft::new(other)).unwrap();

        let listed: Vec<_> = compose
            .list_drafts(account)
            .unwrap()
            .iter()
            .map(|d| d.id)
            .collect();
        assert_eq!(listed, [second, first]);

        compose.delete_draft(first).unwrap();
        compose.delete_draft(first).unwrap();
        assert_eq!(compose.get_draft(first).unwrap(), None);
        assert_eq!(
            compose.save_draft(Some(first), &Draft::new(account)),
            Err(CoreError::NotFound("draft"))
        );
    }

    #[test]
    fn a_draft_keeps_its_files_in_order_until_they_are_removed() {
        let db = Database::open_in_memory().unwrap();
        let compose = db.compose();
        let account = add_account(&db, "sam@example.com");
        let mut draft = draft(account);
        let id = compose.save_draft(None, &draft).unwrap();
        let other = compose.save_draft(None, &Draft::new(account)).unwrap();
        let add = |draft, name: &str, content: &[u8]| {
            let file = Attachment {
                name: name.to_owned(),
                mime_type: "application/pdf".to_owned(),
                size: i64::try_from(content.len()).unwrap(),
            };
            compose.add_draft_attachment(draft, &file, content)
        };
        let saved = || compose.get_draft(id).unwrap().unwrap().draft;

        let first = add(id, "r\u{e9}sum\u{e9}.pdf", b"\0\xff one").unwrap();
        let elsewhere = add(other, "notes.pdf", b"x").unwrap();
        let second = add(id, "empty.pdf", b"").unwrap();
        let third = add(id, "empty.pdf", b"").unwrap();
        // Saving does not touch the files, whatever the draft says about them.
        compose.save_draft(Some(id), &draft).unwrap();
        draft.attachments = vec![first.clone(), second.clone(), third.clone()];
        assert_eq!(saved(), draft);

        compose.remove_draft_attachment(second.id).unwrap();
        compose.remove_draft_attachment(second.id).unwrap();
        let fourth = add(id, "late.pdf", b"4").unwrap();
        draft.attachments = vec![first.clone(), third.clone(), fourth.clone()];
        assert_eq!(saved(), draft);
        assert_eq!(
            compose.draft_attachment_contents(id).unwrap(),
            [
                (first, b"\0\xff one".to_vec()),
                (third, vec![]),
                (fourth, b"4".to_vec()),
            ]
        );

        compose.delete_draft(id).unwrap();
        assert!(compose.draft_attachment_contents(id).unwrap().is_empty());
        assert_eq!(add(id, "late.pdf", b"4"), Err(CoreError::NotFound("draft")));
        let listed = compose.list_drafts(account).unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].draft.attachments, [elsewhere]);
    }

    #[test]
    fn each_account_has_one_default_signature_per_kind() {
        let db = Database::open_in_memory().unwrap();
        let compose = db.compose();
        let (ada, bob) = (
            add_account(&db, "ada@example.com"),
            add_account(&db, "bob@example.com"),
        );
        let body = draft(ada).body;
        let work = compose.add_signature(ada, "Work", &body).unwrap();
        let short = compose
            .add_signature(ada, "Short", &RichDoc::from_plain_text("A."))
            .unwrap();
        let other = compose.add_signature(bob, "Bob", &body).unwrap();
        let defaults = || {
            let listed = compose.list_signatures().unwrap();
            let of = |kind| {
                let chosen = listed.iter().filter(move |s| s.is_default(kind));
                chosen.map(|s| s.id).collect::<Vec<_>>()
            };
            (of(MessageKind::New), of(MessageKind::Reply))
        };

        assert_eq!(compose.list_signatures().unwrap()[0].body, body);
        assert_eq!(defaults(), (vec![work, other], vec![work, other]));

        compose
            .set_default_signature(ada, MessageKind::Reply, Some(short))
            .unwrap();
        assert_eq!(defaults(), (vec![work, other], vec![short, other]));
        compose
            .set_default_signature(ada, MessageKind::New, None)
            .unwrap();
        assert_eq!(defaults(), (vec![other], vec![short, other]));
        // Another account's signature cannot become the default.
        compose
            .set_default_signature(ada, MessageKind::New, Some(other))
            .unwrap();
        assert_eq!(defaults(), (vec![other], vec![short, other]));

        compose.update_signature(short, "Brief", &body).unwrap();
        compose.delete_signature(work).unwrap();
        let left = compose.list_signatures().unwrap();
        assert_eq!(left[0].name, "Brief");
        assert!(left[0].default_reply);
        assert_eq!(
            compose.update_signature(work, "Work", &body),
            Err(CoreError::NotFound("signature"))
        );
    }

    #[test]
    fn a_draft_outlives_its_signature() {
        let db = Database::open_in_memory().unwrap();
        let compose = db.compose();
        let account = add_account(&db, "ada@example.com");
        let body = RichDoc::from_plain_text("Sam");
        let signature = compose.add_signature(account, "Work", &body).unwrap();
        let mut draft = draft(account);
        draft.signature = Some(signature);
        let id = compose.save_draft(None, &draft).unwrap();
        assert_eq!(compose.get_draft(id).unwrap().unwrap().draft, draft);

        compose.delete_signature(signature).unwrap();
        draft.signature = None;
        assert_eq!(compose.get_draft(id).unwrap().unwrap().draft, draft);
    }

    #[test]
    fn contacts_count_uses_and_keep_the_newest_name() {
        let db = Database::open_in_memory().unwrap();
        let compose = db.compose();
        let account = add_account(&db, "sam@example.com");
        compose
            .record_contacts(
                account,
                &uses(&[
                    ("Ana", "ana@example.com", false, 20),
                    ("Old Name", "ANA@example.com", true, 10),
                ]),
            )
            .unwrap();

        let found = compose.search_contacts(account, "ana", 6).unwrap();
        assert_eq!(found.len(), 1);
        let ana = &found[0];
        assert_eq!(ana.address, Address::new(Some("Ana"), "ana@example.com"));
        assert_eq!((ana.use_count, ana.sent_count), (2, 1));
        assert_eq!(ana.last_used_at, Timestamp::from_millis(20));
    }

    #[test]
    fn search_matches_starts_of_addresses_and_name_words_and_ranks_sent_first() {
        let db = Database::open_in_memory().unwrap();
        let compose = db.compose();
        let account = add_account(&db, "sam@example.com");
        compose
            .record_contacts(
                account,
                &uses(&[
                    ("Lee Park", "lee@example.com", false, 1),
                    ("Lee Park", "lee@example.com", false, 2),
                    ("Kim Lee", "kim@example.com", true, 3),
                    ("Bo", "bo.lee@example.com", false, 4),
                    ("Percent", "100%@example.com", false, 5),
                ]),
            )
            .unwrap();

        let found = compose.search_contacts(account, "LEE", 6).unwrap();
        assert_eq!(emails(&found), ["kim@example.com", "lee@example.com"]);
        assert_eq!(compose.search_contacts(account, "lee", 1).unwrap().len(), 1);
        assert!(compose.search_contacts(account, "%", 6).unwrap().is_empty());
        assert_eq!(
            emails(&compose.search_contacts(account, "100%", 6).unwrap()),
            ["100%@example.com"]
        );
    }
}
