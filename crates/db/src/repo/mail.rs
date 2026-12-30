use std::collections::{BTreeSet, HashMap, HashSet};

use diesel::dsl::{exists, not};
use diesel::prelude::*;
use diesel::sql_types::{BigInt, Text};
use diesel::upsert::excluded;
use paperplane_core::{
    AccountId, Attachment, CoreError, CoreResult, Label, LabelId, LabelKind, MailRepository,
    MessageAttachment, MessageBatch, MessageBody, MessageHeader, MessageId, NewLabel, NewMessage,
    ReplyHeaders, SystemLabel, Thread, ThreadAction, ThreadCursor, ThreadId, ThreadSummary,
    Timestamp,
};

use crate::error::DbError;
use crate::models::{
    BodyRow, LabelRow, MessageAttachmentRow, MessageRow, NewBodyRow, NewLabelRow,
    NewMessageAttachmentRow, NewMessageRow, NewThreadRow, ThreadRow,
};
use crate::pool::DbPool;
use crate::repo::{escape_like, search, sync_state};
use crate::schema::{bodies, labels, message_attachments, message_labels, messages, threads};

// CROSS JOIN fixes the join order. With a plain JOIN, SQLite rescans the whole label for
// every thread: 800 ms instead of 1 ms on 50,000 messages.
// Ties go by ascending id because that is the order the index already has.
const LIST_THREADS: &str = "
    SELECT t.id, t.subject, t.snippet, t.last_message_at, t.unread, t.starred, t.sender,
           t.recipients, t.has_attachments
    FROM threads t
    WHERE t.account_id = ?1
      AND t.last_message_at <= ?3
      AND (t.last_message_at < ?3 OR t.id > ?4)
      AND EXISTS (
          SELECT 1 FROM messages m
          CROSS JOIN message_labels ml ON ml.message_id = m.id AND ml.label_id = ?2
          WHERE m.thread_id = t.id
            AND NOT EXISTS (
                SELECT 1 FROM message_labels hidden
                WHERE hidden.message_id = m.id AND hidden.label_id IN (?6, ?7)
            )
      )
    ORDER BY t.last_message_at DESC, t.id
    LIMIT ?5";

/// In bytes. SQLite refuses a pattern or a list of conditions that is far longer than this.
const MAX_QUERY: usize = 1000;

const ROLL_UP_THREAD: &str = "
    UPDATE threads SET
        subject = (
            SELECT subject FROM messages WHERE thread_id = ?1 ORDER BY date, id LIMIT 1
        ),
        (snippet, last_message_at, recipients) = (
            SELECT snippet, date, to_addrs FROM messages WHERE thread_id = ?1
            ORDER BY date DESC, id DESC LIMIT 1
        ),
        sender = coalesce((
            SELECT m.from_addr FROM messages m
            WHERE m.thread_id = ?1 AND NOT EXISTS (
                SELECT 1 FROM message_labels ml
                CROSS JOIN labels l ON l.id = ml.label_id AND l.remote_id IN (?4, ?5)
                WHERE ml.message_id = m.id
            )
            ORDER BY m.date DESC, m.id DESC LIMIT 1
        ), ''),
        unread = EXISTS (
            SELECT 1 FROM messages m
            CROSS JOIN message_labels ml ON ml.message_id = m.id
            CROSS JOIN labels l ON l.id = ml.label_id AND l.remote_id = ?2
            WHERE m.thread_id = ?1
        ),
        starred = EXISTS (
            SELECT 1 FROM messages m
            CROSS JOIN message_labels ml ON ml.message_id = m.id
            CROSS JOIN labels l ON l.id = ml.label_id AND l.remote_id = ?3
            WHERE m.thread_id = ?1
        ),
        has_attachments = EXISTS (
            SELECT 1 FROM messages m
            LEFT JOIN bodies b ON b.message_id = m.id
            WHERE m.thread_id = ?1 AND CASE WHEN coalesce(b.attachments_known, 0)
                THEN EXISTS (
                    SELECT 1 FROM message_attachments a
                    WHERE a.message_id = m.id AND NOT a.inline
                )
                ELSE m.has_attachments
            END
        )
    WHERE id = ?1";

pub(crate) struct DieselMail {
    pool: DbPool,
}

impl DieselMail {
    pub(crate) fn new(pool: DbPool) -> Self {
        Self { pool }
    }

    fn write_labels(&self, account: AccountId, new: &[NewLabel]) -> Result<(), DbError> {
        let mut conn = self.pool.get()?;
        conn.immediate_transaction(|conn| {
            let keep: HashSet<_> = new.iter().map(|l| l.remote_id.as_str()).collect();
            for (remote_id, id) in LabelIds::load(conn, account.get())?.ids {
                if !keep.contains(remote_id.as_str()) {
                    diesel::delete(labels::table.find(id)).execute(conn)?;
                }
            }
            for label in new {
                upsert_label(conn, account, label)?;
            }
            Ok(())
        })
    }

    fn write_label(&self, account: AccountId, new: &NewLabel) -> Result<Label, DbError> {
        let mut conn = self.pool.get()?;
        let row = conn.immediate_transaction(|conn| {
            let id = upsert_label(conn, account, new)?;
            labels::table
                .find(id)
                .select(LabelRow::as_select())
                .first(conn)
        })?;
        row_to_label(row)
    }

    fn write_messages(&self, account: AccountId, batch: &MessageBatch) -> Result<(), DbError> {
        let account = account.get();
        let mut conn = self.pool.get()?;
        conn.immediate_transaction(|conn| {
            let mut thread_ids = HashMap::new();
            for message in &batch.messages {
                let remote_id = message.thread_remote_id.as_str();
                if !thread_ids.contains_key(remote_id) {
                    thread_ids.insert(remote_id, find_or_add_thread(conn, account, message)?);
                }
            }

            let mut stored = Vec::with_capacity(batch.messages.len());
            for message in &batch.messages {
                let thread = thread_ids[message.thread_remote_id.as_str()];
                stored.push(upsert_message(conn, account, thread, message)?);
            }

            let mut label_ids = LabelIds::load(conn, account)?;
            for (id, message) in stored.iter().zip(&batch.messages) {
                replace_labels(conn, &mut label_ids, *id, &message.label_remote_ids)?;
            }

            for id in &stored {
                search::index(conn, *id)?;
            }
            for thread in thread_ids.into_values() {
                roll_up_thread(conn, thread)?;
            }
            if let Some(history_id) = &batch.history_id {
                sync_state::store_history_id(conn, account, history_id)?;
            }
            Ok(())
        })
    }

    // False when the message is not stored.
    fn write_message_labels(
        &self,
        account: AccountId,
        message: &str,
        new: &[String],
    ) -> Result<bool, DbError> {
        let mut conn = self.pool.get()?;
        conn.immediate_transaction(|conn| {
            let Some((id, thread)) = find_message(conn, account.get(), message)? else {
                return Ok(false);
            };
            let mut label_ids = LabelIds::load(conn, account.get())?;
            replace_labels(conn, &mut label_ids, id, new)?;
            roll_up_thread(conn, thread)?;
            Ok(true)
        })
    }

    // False when the thread is not stored.
    fn relabel_thread(&self, id: ThreadId, action: ThreadAction) -> Result<bool, DbError> {
        let mut conn = self.pool.get()?;
        conn.immediate_transaction(|conn| {
            let newest_first = messages::table
                .filter(messages::thread_id.eq(id.get()))
                .select((messages::id, messages::account_id))
                .order((messages::date.desc(), messages::id.desc()))
                .load::<(i64, i64)>(conn)?;
            let Some((_, account)) = newest_first.first() else {
                return Ok(false);
            };
            let mut label_ids = LabelIds::load(conn, *account)?;
            for (i, (message, _)) in newest_first.iter().enumerate() {
                let mut remote_ids = message_labels::table
                    .inner_join(labels::table)
                    .filter(message_labels::message_id.eq(message))
                    .select(labels::remote_id)
                    .load::<String>(conn)?;
                action.relabel(&mut remote_ids, i == 0);
                replace_labels(conn, &mut label_ids, *message, &remote_ids)?;
            }
            roll_up_thread(conn, id.get())?;
            Ok(true)
        })
    }

    // What was not stored, if the thread or the label was not.
    fn put_label(
        &self,
        id: ThreadId,
        label: LabelId,
        on: bool,
    ) -> Result<Option<&'static str>, DbError> {
        let mut conn = self.pool.get()?;
        conn.immediate_transaction(|conn| {
            let Some(account) = threads::table
                .find(id.get())
                .select(threads::account_id)
                .first::<i64>(conn)
                .optional()?
            else {
                return Ok(Some("thread"));
            };
            let known = labels::table
                .find(label.get())
                .filter(labels::account_id.eq(account))
                .count()
                .get_result::<i64>(conn)?;
            if known == 0 {
                return Ok(Some("label"));
            }
            let its_messages = messages::table
                .filter(messages::thread_id.eq(id.get()))
                .select(messages::id)
                .load::<i64>(conn)?;
            if on {
                for message in its_messages {
                    diesel::insert_into(message_labels::table)
                        .values((
                            message_labels::message_id.eq(message),
                            message_labels::label_id.eq(label.get()),
                        ))
                        .on_conflict_do_nothing()
                        .execute(conn)?;
                }
            } else {
                diesel::delete(
                    message_labels::table
                        .filter(message_labels::label_id.eq(label.get()))
                        .filter(message_labels::message_id.eq_any(its_messages)),
                )
                .execute(conn)?;
            }
            Ok(None)
        })
    }

    fn remove_messages(&self, account: AccountId, remote_ids: &[String]) -> Result<(), DbError> {
        let mut conn = self.pool.get()?;
        conn.immediate_transaction(|conn| {
            let mut touched = BTreeSet::new();
            for remote_id in remote_ids {
                let Some((id, thread)) = find_message(conn, account.get(), remote_id)? else {
                    continue;
                };
                search::remove(conn, id)?;
                diesel::delete(messages::table.find(id)).execute(conn)?;
                touched.insert(thread);
            }
            for thread in touched {
                roll_up_thread(conn, thread)?;
            }
            Ok(())
        })
    }

    fn not_stored(
        &self,
        account: AccountId,
        remote_ids: &[String],
    ) -> Result<Vec<String>, DbError> {
        let mut conn = self.pool.get()?;
        let mut stored = HashSet::new();
        // In chunks, because SQLite limits how many parameters one query can have.
        for chunk in remote_ids.chunks(1000) {
            let found = messages::table
                .filter(messages::account_id.eq(account.get()))
                .filter(messages::remote_id.eq_any(chunk))
                .select(messages::remote_id)
                .load::<String>(&mut conn)?;
            stored.extend(found);
        }
        Ok(remote_ids
            .iter()
            .filter(|id| !stored.contains(*id))
            .cloned()
            .collect())
    }

    fn all_message_ids(&self, account: AccountId) -> Result<Vec<String>, DbError> {
        let mut conn = self.pool.get()?;
        let ids = messages::table
            .filter(messages::account_id.eq(account.get()))
            .select(messages::remote_id)
            .order((messages::date.desc(), messages::id))
            .load(&mut conn)?;
        Ok(ids)
    }

    fn all_labels(&self, account: AccountId) -> Result<Vec<Label>, DbError> {
        let mut conn = self.pool.get()?;
        labels::table
            .filter(labels::account_id.eq(account.get()))
            .select(LabelRow::as_select())
            .order((labels::name, labels::id))
            .load(&mut conn)?
            .into_iter()
            .map(row_to_label)
            .collect()
    }

    fn page(
        &self,
        account: AccountId,
        label: LabelId,
        limit: u32,
        before: Option<ThreadCursor>,
    ) -> Result<Vec<ThreadSummary>, DbError> {
        let mut conn = self.pool.get()?;
        let (time, id) = before.map_or((i64::MAX, 0), |c| {
            (c.last_message_at.as_millis(), c.id.get())
        });
        let ids = LabelIds::load(&mut conn, account.get())?.ids;
        let hidden = [SystemLabel::Trash, SystemLabel::Spam].map(|l| ids.get(l.remote_id()));
        let [trash, spam] = if hidden.contains(&Some(&label.get())) {
            [None, None]
        } else {
            hidden
        };
        // No label has the id 0.
        let rows = diesel::sql_query(LIST_THREADS)
            .bind::<BigInt, _>(account.get())
            .bind::<BigInt, _>(label.get())
            .bind::<BigInt, _>(time)
            .bind::<BigInt, _>(id)
            .bind::<BigInt, _>(i64::from(limit))
            .bind::<BigInt, _>(trash.copied().unwrap_or(0))
            .bind::<BigInt, _>(spam.copied().unwrap_or(0))
            .load::<ThreadRow>(&mut conn)?;
        Ok(summaries(&mut conn, rows)?)
    }

    fn with_subject(
        &self,
        account: AccountId,
        query: &str,
        limit: u32,
        before: Option<ThreadCursor>,
    ) -> Result<Vec<ThreadSummary>, DbError> {
        let mut words = query.split_whitespace().peekable();
        // No title is that long, so nothing has all of it.
        if words.peek().is_none() || query.len() > MAX_QUERY {
            return Ok(vec![]);
        }
        let mut conn = self.pool.get()?;
        let ids = LabelIds::load(&mut conn, account.get())?.ids;
        let hidden: Vec<i64> = [SystemLabel::Trash, SystemLabel::Spam]
            .iter()
            .filter_map(|label| ids.get(label.remote_id()).copied())
            .collect();
        let is_hidden = message_labels::table
            .filter(message_labels::message_id.eq(messages::id))
            .filter(message_labels::label_id.eq_any(hidden));
        let visible = messages::table
            .filter(messages::thread_id.eq(threads::id))
            .filter(not(exists(is_hidden)));
        let mut found = threads::table
            .filter(threads::account_id.eq(account.get()))
            .filter(exists(visible))
            .order((threads::last_message_at.desc(), threads::id))
            .limit(i64::from(limit))
            .select(ThreadRow::as_select())
            .into_boxed();
        if let Some(before) = before {
            let (time, id) = (before.last_message_at.as_millis(), before.id.get());
            found = found
                .filter(threads::last_message_at.le(time))
                .filter(threads::last_message_at.lt(time).or(threads::id.gt(id)));
        }
        // LIKE ignores case for ASCII only, so words in other scripts match as typed.
        for word in words {
            let pattern = format!("%{}%", escape_like(word));
            found = found.filter(threads::subject.like(pattern).escape('\\'));
        }
        let rows = found.load(&mut conn)?;
        Ok(summaries(&mut conn, rows)?)
    }

    fn find_thread(&self, id: ThreadId) -> Result<Option<Thread>, DbError> {
        let mut conn = self.pool.get()?;
        // One transaction, so a sync cannot commit between the two reads.
        conn.transaction(|conn| {
            let Some((account, remote_id, thread)) = threads::table
                .find(id.get())
                .select((
                    threads::account_id,
                    threads::remote_id,
                    ThreadRow::as_select(),
                ))
                .first::<(i64, String, ThreadRow)>(conn)
                .optional()?
            else {
                return Ok(None);
            };
            let messages = messages::table
                .filter(messages::thread_id.eq(id.get()))
                .select(MessageRow::as_select())
                .order((messages::date, messages::id))
                .load(conn)?;
            let labels = thread_labels(conn, &[id.get()])?
                .remove(&id.get())
                .unwrap_or_default();
            Ok(Some(Thread {
                account: AccountId::new(account),
                remote_id,
                summary: row_to_summary(thread, labels),
                messages: messages.into_iter().map(row_to_message).collect(),
            }))
        })
    }
}

impl DieselMail {
    fn newest(
        &self,
        account: AccountId,
        label: SystemLabel,
        limit: u32,
    ) -> Result<Vec<MessageHeader>, DbError> {
        let mut conn = self.pool.get()?;
        let rows = messages::table
            .inner_join(message_labels::table.inner_join(labels::table))
            .filter(labels::account_id.eq(account.get()))
            .filter(labels::remote_id.eq(label.remote_id()))
            .order((messages::date.desc(), messages::id))
            .limit(i64::from(limit))
            .select(MessageRow::as_select())
            .load(&mut conn)?;
        Ok(rows.into_iter().map(row_to_message).collect())
    }

    fn oldest(&self, account: AccountId, label: LabelId) -> Result<Option<Timestamp>, DbError> {
        let mut conn = self.pool.get()?;
        let date = messages::table
            .inner_join(message_labels::table)
            .filter(messages::account_id.eq(account.get()))
            .filter(message_labels::label_id.eq(label.get()))
            .select(diesel::dsl::min(messages::date))
            .first::<Option<i64>>(&mut conn)?;
        Ok(date.map(Timestamp::from_millis))
    }

    fn read_body(&self, account: AccountId, message: &str) -> Result<Option<MessageBody>, DbError> {
        let mut conn = self.pool.get()?;
        let row = bodies::table
            .inner_join(messages::table)
            .filter(messages::account_id.eq(account.get()))
            .filter(messages::remote_id.eq(message))
            .select(BodyRow::as_select())
            .first(&mut conn)
            .optional()?;
        let Some(row) = row else {
            return Ok(None);
        };
        let attachments = row
            .attachments_known
            .then(|| read_attachments(&mut conn, row.message_id))
            .transpose()?;
        Ok(Some(MessageBody {
            text: row.text.unwrap_or_default(),
            html: row.html,
            raw_size: row.raw_size,
            attachments,
        }))
    }

    // False when the message is not stored.
    fn write_body(
        &self,
        account: AccountId,
        message: &str,
        body: &MessageBody,
    ) -> Result<bool, DbError> {
        let mut conn = self.pool.get()?;
        conn.immediate_transaction(|conn| {
            let Some((id, thread)) = find_message(conn, account.get(), message)? else {
                return Ok(false);
            };
            // Not REPLACE, which would reset `attachments_known`.
            diesel::insert_into(bodies::table)
                .values(NewBodyRow {
                    message_id: id,
                    text: &body.text,
                    html: body.html.as_deref(),
                    raw_size: body.raw_size,
                })
                .on_conflict(bodies::message_id)
                .do_update()
                .set((
                    bodies::text.eq(excluded(bodies::text)),
                    bodies::html.eq(excluded(bodies::html)),
                    bodies::raw_size.eq(excluded(bodies::raw_size)),
                ))
                .execute(conn)?;
            if let Some(attachments) = &body.attachments {
                write_attachments(conn, id, attachments)?;
                roll_up_thread(conn, thread)?;
            }
            diesel::update(messages::table.find(id))
                .set(messages::has_body.eq(true))
                .execute(conn)?;
            search::index(conn, id)?;
            Ok(true)
        })
    }
}

impl MailRepository for DieselMail {
    fn replace_labels(&self, account: AccountId, labels: &[NewLabel]) -> CoreResult<()> {
        Ok(self.write_labels(account, labels)?)
    }

    fn add_label(&self, account: AccountId, label: &NewLabel) -> CoreResult<Label> {
        Ok(self.write_label(account, label)?)
    }

    // Its rows in `message_labels` go with it.
    fn remove_label(&self, account: AccountId, label: LabelId) -> CoreResult<()> {
        let mut conn = self.pool.get().map_err(DbError::from)?;
        let gone = labels::table
            .filter(labels::account_id.eq(account.get()))
            .find(label.get());
        diesel::delete(gone)
            .execute(&mut conn)
            .map_err(DbError::from)?;
        Ok(())
    }

    fn upsert_messages(&self, account: AccountId, batch: &MessageBatch) -> CoreResult<()> {
        Ok(self.write_messages(account, batch)?)
    }

    fn set_message_labels(
        &self,
        account: AccountId,
        message: &str,
        labels: &[String],
    ) -> CoreResult<()> {
        if !self.write_message_labels(account, message, labels)? {
            return Err(CoreError::NotFound("message"));
        }
        Ok(())
    }

    fn change_thread(&self, id: ThreadId, action: ThreadAction) -> CoreResult<()> {
        if !self.relabel_thread(id, action)? {
            return Err(CoreError::NotFound("thread"));
        }
        Ok(())
    }

    fn label_thread(&self, id: ThreadId, label: LabelId, on: bool) -> CoreResult<()> {
        match self.put_label(id, label, on)? {
            Some(missing) => Err(CoreError::NotFound(missing)),
            None => Ok(()),
        }
    }

    fn delete_messages(&self, account: AccountId, remote_ids: &[String]) -> CoreResult<()> {
        Ok(self.remove_messages(account, remote_ids)?)
    }

    fn missing_messages(
        &self,
        account: AccountId,
        remote_ids: &[String],
    ) -> CoreResult<Vec<String>> {
        Ok(self.not_stored(account, remote_ids)?)
    }

    fn message_ids(&self, account: AccountId) -> CoreResult<Vec<String>> {
        Ok(self.all_message_ids(account)?)
    }

    fn list_labels(&self, account: AccountId) -> CoreResult<Vec<Label>> {
        Ok(self.all_labels(account)?)
    }

    fn list_threads(
        &self,
        account: AccountId,
        label: LabelId,
        limit: u32,
        before: Option<ThreadCursor>,
    ) -> CoreResult<Vec<ThreadSummary>> {
        Ok(self.page(account, label, limit, before)?)
    }

    fn search_threads(
        &self,
        account: AccountId,
        query: &str,
        limit: u32,
        before: Option<ThreadCursor>,
    ) -> CoreResult<Vec<ThreadSummary>> {
        Ok(self.with_subject(account, query, limit, before)?)
    }

    fn get_thread(&self, id: ThreadId) -> CoreResult<Option<Thread>> {
        Ok(self.find_thread(id)?)
    }

    fn newest_messages(
        &self,
        account: AccountId,
        label: SystemLabel,
        limit: u32,
    ) -> CoreResult<Vec<MessageHeader>> {
        Ok(self.newest(account, label, limit)?)
    }

    fn oldest_message_at(
        &self,
        account: AccountId,
        label: LabelId,
    ) -> CoreResult<Option<Timestamp>> {
        Ok(self.oldest(account, label)?)
    }

    fn get_body(&self, account: AccountId, message: &str) -> CoreResult<Option<MessageBody>> {
        Ok(self.read_body(account, message)?)
    }

    fn set_body(&self, account: AccountId, message: &str, body: &MessageBody) -> CoreResult<()> {
        if !self.write_body(account, message, body)? {
            return Err(CoreError::NotFound("message"));
        }
        Ok(())
    }
}

/// An account's label ids by remote id.
struct LabelIds {
    account: i64,
    ids: HashMap<String, i64>,
}

impl LabelIds {
    fn load(conn: &mut SqliteConnection, account: i64) -> QueryResult<Self> {
        let ids = labels::table
            .filter(labels::account_id.eq(account))
            .select((labels::remote_id, labels::id))
            .load::<(String, i64)>(conn)?
            .into_iter()
            .collect();
        Ok(Self { account, ids })
    }

    // A message can carry a label made after the last label sync. A stand-in named by its
    // remote id keeps the link, and the next label sync fills in the real name.
    fn get_or_add(&mut self, conn: &mut SqliteConnection, remote_id: &str) -> QueryResult<i64> {
        if let Some(id) = self.ids.get(remote_id) {
            return Ok(*id);
        }
        let id = diesel::insert_into(labels::table)
            .values(NewLabelRow {
                account_id: self.account,
                remote_id,
                name: remote_id,
                kind: kind_to_str(LabelKind::User),
                unread_count: 0,
                color: None,
            })
            .returning(labels::id)
            .get_result(conn)?;
        self.ids.insert(remote_id.to_owned(), id);
        Ok(id)
    }
}

fn find_message(
    conn: &mut SqliteConnection,
    account: i64,
    remote_id: &str,
) -> QueryResult<Option<(i64, i64)>> {
    messages::table
        .filter(messages::account_id.eq(account))
        .filter(messages::remote_id.eq(remote_id))
        .select((messages::id, messages::thread_id))
        .first(conn)
        .optional()
}

fn find_or_add_thread(
    conn: &mut SqliteConnection,
    account: i64,
    message: &NewMessage,
) -> QueryResult<i64> {
    let found = threads::table
        .filter(threads::account_id.eq(account))
        .filter(threads::remote_id.eq(&message.thread_remote_id))
        .select(threads::id)
        .first(conn)
        .optional()?;
    if let Some(id) = found {
        return Ok(id);
    }
    diesel::insert_into(threads::table)
        .values(NewThreadRow {
            account_id: account,
            remote_id: &message.thread_remote_id,
            subject: &message.subject,
            snippet: &message.snippet,
            last_message_at: message.date.as_millis(),
        })
        .returning(threads::id)
        .get_result(conn)
}

fn read_attachments(
    conn: &mut SqliteConnection,
    message: i64,
) -> Result<Vec<MessageAttachment>, DbError> {
    message_attachments::table
        .filter(message_attachments::message_id.eq(message))
        .order(message_attachments::position)
        .select(MessageAttachmentRow::as_select())
        .load(conn)?
        .into_iter()
        .map(|row| {
            let position = u32::try_from(row.position).map_err(|_| {
                DbError::unknown_value("message_attachments.position", &row.position.to_string())
            })?;
            Ok(MessageAttachment {
                position,
                file: Attachment {
                    name: row.name,
                    mime_type: row.mime_type,
                    size: row.size,
                },
                inline: row.inline,
            })
        })
        .collect()
}

fn write_attachments(
    conn: &mut SqliteConnection,
    message: i64,
    attachments: &[MessageAttachment],
) -> Result<(), DbError> {
    let old = message_attachments::table.filter(message_attachments::message_id.eq(message));
    diesel::delete(old).execute(conn)?;
    let rows: Vec<_> = attachments
        .iter()
        .map(|attachment| NewMessageAttachmentRow {
            message_id: message,
            position: i64::from(attachment.position),
            name: &attachment.file.name,
            mime_type: &attachment.file.mime_type,
            size: attachment.file.size,
            inline: attachment.inline,
        })
        .collect();
    diesel::insert_into(message_attachments::table)
        .values(&rows)
        .execute(conn)?;
    diesel::update(bodies::table.find(message))
        .set(bodies::attachments_known.eq(true))
        .execute(conn)?;
    Ok(())
}

// Leaves `has_body` alone, so syncing a message again keeps its downloaded body.
fn upsert_message(
    conn: &mut SqliteConnection,
    account: i64,
    thread: i64,
    message: &NewMessage,
) -> QueryResult<i64> {
    diesel::insert_into(messages::table)
        .values(NewMessageRow {
            account_id: account,
            thread_id: thread,
            remote_id: &message.remote_id,
            from_addr: &message.from_addr,
            to_addrs: &message.to_addrs,
            subject: &message.subject,
            date: message.date.as_millis(),
            snippet: &message.snippet,
            size: message.size,
            cc_addrs: &message.reply_headers.cc_addrs,
            reply_to: &message.reply_headers.reply_to,
            message_id_header: &message.reply_headers.message_id,
            references_header: &message.reply_headers.references,
            has_attachments: message.has_attachments,
        })
        .on_conflict((messages::account_id, messages::remote_id))
        .do_update()
        .set((
            messages::from_addr.eq(excluded(messages::from_addr)),
            messages::to_addrs.eq(excluded(messages::to_addrs)),
            messages::subject.eq(excluded(messages::subject)),
            messages::date.eq(excluded(messages::date)),
            messages::snippet.eq(excluded(messages::snippet)),
            messages::size.eq(excluded(messages::size)),
            messages::cc_addrs.eq(excluded(messages::cc_addrs)),
            messages::reply_to.eq(excluded(messages::reply_to)),
            messages::message_id_header.eq(excluded(messages::message_id_header)),
            messages::references_header.eq(excluded(messages::references_header)),
            messages::has_attachments.eq(excluded(messages::has_attachments)),
        ))
        .returning(messages::id)
        .get_result(conn)
}

fn upsert_label(
    conn: &mut SqliteConnection,
    account: AccountId,
    label: &NewLabel,
) -> QueryResult<i64> {
    diesel::insert_into(labels::table)
        .values(NewLabelRow {
            account_id: account.get(),
            remote_id: &label.remote_id,
            name: &label.name,
            kind: kind_to_str(label.kind),
            unread_count: label.unread_count,
            color: label.color.as_deref(),
        })
        .on_conflict((labels::account_id, labels::remote_id))
        .do_update()
        .set((
            labels::name.eq(excluded(labels::name)),
            labels::kind.eq(excluded(labels::kind)),
            labels::unread_count.eq(excluded(labels::unread_count)),
            labels::color.eq(excluded(labels::color)),
        ))
        .returning(labels::id)
        .get_result(conn)
}

fn replace_labels(
    conn: &mut SqliteConnection,
    label_ids: &mut LabelIds,
    message: i64,
    remote_ids: &[String],
) -> QueryResult<()> {
    diesel::delete(message_labels::table.filter(message_labels::message_id.eq(message)))
        .execute(conn)?;
    for remote_id in remote_ids {
        let label = label_ids.get_or_add(conn, remote_id)?;
        diesel::insert_into(message_labels::table)
            .values((
                message_labels::message_id.eq(message),
                message_labels::label_id.eq(label),
            ))
            .on_conflict_do_nothing()
            .execute(conn)?;
    }
    Ok(())
}

// Recomputes what a thread shows from its messages, or deletes it when none are left.
fn roll_up_thread(conn: &mut SqliteConnection, thread: i64) -> QueryResult<()> {
    let its_messages = messages::table.filter(messages::thread_id.eq(thread));
    let deleted = diesel::delete(
        threads::table
            .find(thread)
            .filter(not(exists(its_messages))),
    )
    .execute(conn)?;
    if deleted == 0 {
        diesel::sql_query(ROLL_UP_THREAD)
            .bind::<BigInt, _>(thread)
            .bind::<Text, _>(SystemLabel::Unread.remote_id())
            .bind::<Text, _>(SystemLabel::Starred.remote_id())
            .bind::<Text, _>(SystemLabel::Sent.remote_id())
            .bind::<Text, _>(SystemLabel::Draft.remote_id())
            .execute(conn)?;
    }
    Ok(())
}

fn row_to_label(row: LabelRow) -> Result<Label, DbError> {
    Ok(Label {
        id: LabelId::new(row.id),
        remote_id: row.remote_id,
        name: row.name,
        kind: kind_from_str(&row.kind)?,
        unread_count: row.unread_count,
        color: row.color,
    })
}

// Each thread's labels: those any of its messages has.
fn thread_labels(
    conn: &mut SqliteConnection,
    threads: &[i64],
) -> QueryResult<HashMap<i64, Vec<LabelId>>> {
    let pairs = messages::table
        .inner_join(message_labels::table)
        .filter(messages::thread_id.eq_any(threads))
        .select((messages::thread_id, message_labels::label_id))
        .distinct()
        .order((messages::thread_id, message_labels::label_id))
        .load::<(i64, i64)>(conn)?;
    let mut labels: HashMap<i64, Vec<LabelId>> = HashMap::new();
    for (thread, label) in pairs {
        labels.entry(thread).or_default().push(LabelId::new(label));
    }
    Ok(labels)
}

fn summaries(conn: &mut SqliteConnection, rows: Vec<ThreadRow>) -> QueryResult<Vec<ThreadSummary>> {
    let ids: Vec<i64> = rows.iter().map(|row| row.id).collect();
    let mut labels = thread_labels(conn, &ids)?;
    Ok(rows
        .into_iter()
        .map(|row| {
            let labels = labels.remove(&row.id).unwrap_or_default();
            row_to_summary(row, labels)
        })
        .collect())
}

fn row_to_summary(row: ThreadRow, labels: Vec<LabelId>) -> ThreadSummary {
    ThreadSummary {
        id: ThreadId::new(row.id),
        subject: row.subject,
        snippet: row.snippet,
        last_message_at: Timestamp::from_millis(row.last_message_at),
        unread: row.unread,
        starred: row.starred,
        sender: row.sender,
        recipients: row.recipients,
        labels,
        has_attachments: row.has_attachments,
    }
}

fn row_to_message(row: MessageRow) -> MessageHeader {
    MessageHeader {
        id: MessageId::new(row.id),
        remote_id: row.remote_id,
        from_addr: row.from_addr,
        to_addrs: row.to_addrs,
        subject: row.subject,
        date: Timestamp::from_millis(row.date),
        snippet: row.snippet,
        size: row.size,
        has_body: row.has_body,
        // Sync writes all four together, so one missing means the message predates them.
        reply_headers: row.message_id_header.map(|message_id| ReplyHeaders {
            cc_addrs: row.cc_addrs.unwrap_or_default(),
            reply_to: row.reply_to.unwrap_or_default(),
            message_id,
            references: row.references_header.unwrap_or_default(),
        }),
    }
}

// Stored strings are part of the schema: never change an existing one.

fn kind_to_str(kind: LabelKind) -> &'static str {
    match kind {
        LabelKind::System => "system",
        LabelKind::User => "user",
    }
}

fn kind_from_str(value: &str) -> Result<LabelKind, DbError> {
    match value {
        "system" => Ok(LabelKind::System),
        "user" => Ok(LabelKind::User),
        _ => Err(DbError::unknown_value("labels.kind", value)),
    }
}

#[cfg(test)]
mod tests {
    use diesel::connection::SimpleConnection;

    use super::*;
    use crate::Database;
    use crate::test_util::{add_account, query_int, query_plan, query_text};

    fn strings(values: &[&str]) -> Vec<String> {
        values.iter().map(|v| (*v).to_owned()).collect()
    }

    fn message(id: &str, thread: &str, date: i64, labels: &[&str]) -> NewMessage {
        NewMessage {
            remote_id: id.to_owned(),
            thread_remote_id: thread.to_owned(),
            from_addr: "Bob <bob@example.com>".to_owned(),
            to_addrs: "ann@example.com".to_owned(),
            subject: format!("subject{id}"),
            date: Timestamp::from_millis(date),
            snippet: format!("snippet{id}"),
            size: 100,
            label_remote_ids: strings(labels),
            reply_headers: ReplyHeaders::default(),
            has_attachments: false,
        }
    }

    fn batch(messages: &[NewMessage]) -> MessageBatch {
        MessageBatch {
            messages: messages.to_vec(),
            history_id: None,
        }
    }

    fn body(text: &str) -> MessageBody {
        MessageBody {
            text: text.to_owned(),
            html: Some(format!("<p>{text}</p>")),
            raw_size: 100,
            attachments: None,
        }
    }

    fn label(remote_id: &str, name: &str, kind: LabelKind) -> NewLabel {
        NewLabel {
            remote_id: remote_id.to_owned(),
            name: name.to_owned(),
            kind,
            unread_count: 0,
            color: None,
        }
    }

    fn label_id(db: &Database, account: AccountId, remote_id: &str) -> LabelId {
        let labels = db.mail().list_labels(account).unwrap();
        labels.iter().find(|l| l.remote_id == remote_id).unwrap().id
    }

    fn inbox(db: &Database, account: AccountId) -> Vec<ThreadSummary> {
        let label = label_id(db, account, "INBOX");
        db.mail().list_threads(account, label, 100, None).unwrap()
    }

    fn hits(db: &Database, word: &str) -> i64 {
        query_int(
            &mut db.pool.get().unwrap(),
            &format!("SELECT count(*) AS v FROM messages_fts WHERE messages_fts MATCH '{word}'"),
        )
    }

    fn all_rows(db: &Database) -> Vec<String> {
        let mut conn = db.pool.get().unwrap();
        [
            "SELECT group_concat(concat_ws('|', id, remote_id, name, kind), ';') AS v FROM labels",
            "SELECT group_concat(concat_ws('|', id, remote_id, subject, snippet, last_message_at,
                unread, starred, sender, recipients), ';') AS v FROM threads",
            "SELECT group_concat(concat_ws('|', id, thread_id, remote_id, from_addr, to_addrs,
                subject, date, snippet, size, has_body), ';') AS v FROM messages",
            "SELECT group_concat(concat_ws('|', message_id, label_id), ';') AS v
                FROM message_labels",
            "SELECT group_concat(rowid, ';') AS v FROM messages_fts",
            "SELECT group_concat(concat_ws('|', account_id, history_id), ';') AS v
                FROM sync_state",
        ]
        .iter()
        .map(|sql| query_text(&mut conn, sql))
        .collect()
    }

    #[test]
    fn storing_the_same_batch_twice_changes_nothing() {
        let db = Database::open_in_memory().unwrap();
        let account = add_account(&db, "a@example.com");
        let labels = [
            label("INBOX", "Inbox", LabelKind::System),
            label("UNREAD", "Unread", LabelKind::System),
        ];
        let batch = MessageBatch {
            messages: vec![
                message("1", "t1", 1000, &["INBOX", "UNREAD"]),
                message("2", "t1", 2000, &["INBOX"]),
                message("3", "t2", 3000, &["INBOX"]),
            ],
            history_id: Some("42".to_owned()),
        };
        let store = || {
            db.mail().replace_labels(account, &labels).unwrap();
            db.mail().upsert_messages(account, &batch).unwrap();
            all_rows(&db)
        };
        let first = store();
        assert_eq!(store(), first);
        assert_eq!(hits(&db, "subject1"), 1);
    }

    #[test]
    fn the_cursor_commits_with_its_batch_or_not_at_all() {
        let db = Database::open_in_memory().unwrap();
        let account = add_account(&db, "a@example.com");
        let batch = MessageBatch {
            messages: vec![message("1", "t1", 1000, &["INBOX"])],
            history_id: Some("42".to_owned()),
        };
        let run = |sql: &str| db.pool.get().unwrap().batch_execute(sql).unwrap();

        run("CREATE TRIGGER fail BEFORE INSERT ON sync_state
             BEGIN SELECT raise(ABORT, 'disk full'); END;");
        assert!(db.mail().upsert_messages(account, &batch).is_err());
        assert_eq!(db.mail().list_labels(account), Ok(vec![]));
        assert_eq!(hits(&db, "subject1"), 0);

        run("DROP TRIGGER fail;");
        db.mail().upsert_messages(account, &batch).unwrap();
        assert_eq!(inbox(&db, account).len(), 1);
        let state = db.sync_state().get(account).unwrap();
        assert_eq!(state.history_id.as_deref(), Some("42"));
    }

    #[test]
    fn a_thread_shows_its_oldest_subject_and_newest_snippet_in_any_order() {
        let db = Database::open_in_memory().unwrap();
        let account = add_account(&db, "a@example.com");
        // Newest first, as the back-fill delivers them.
        for (id, date) in [("3", 3000), ("2", 2000), ("1", 1000)] {
            db.mail()
                .upsert_messages(account, &batch(&[message(id, "t1", date, &["INBOX"])]))
                .unwrap();
        }
        let threads = inbox(&db, account);
        assert_eq!(threads.len(), 1);
        assert_eq!(threads[0].subject, "subject1");
        assert_eq!(threads[0].snippet, "snippet3");
        assert_eq!(threads[0].last_message_at, Timestamp::from_millis(3000));

        let thread = db.mail().get_thread(threads[0].id).unwrap().unwrap();
        assert_eq!(thread.summary, threads[0]);
        let order: Vec<_> = thread.messages.iter().map(|m| &m.remote_id).collect();
        assert_eq!(order, ["1", "2", "3"]);
    }

    #[test]
    fn a_thread_is_unread_while_any_message_is() {
        let db = Database::open_in_memory().unwrap();
        let account = add_account(&db, "a@example.com");
        let mail = db.mail();
        mail.upsert_messages(
            account,
            &batch(&[
                message("1", "t1", 1000, &["INBOX", "UNREAD"]),
                message("2", "t1", 2000, &["INBOX"]),
            ]),
        )
        .unwrap();
        assert!(inbox(&db, account)[0].unread);

        mail.set_message_labels(account, "1", &strings(&["INBOX"]))
            .unwrap();
        assert!(!inbox(&db, account)[0].unread);

        mail.set_message_labels(account, "2", &strings(&["INBOX", "UNREAD"]))
            .unwrap();
        assert!(inbox(&db, account)[0].unread);
    }

    #[test]
    fn a_thread_leaves_a_label_when_its_last_message_does() {
        let db = Database::open_in_memory().unwrap();
        let account = add_account(&db, "a@example.com");
        let mail = db.mail();
        let both = [
            message("1", "t1", 1000, &["INBOX"]),
            message("2", "t1", 2000, &["INBOX"]),
        ];
        mail.upsert_messages(account, &batch(&both)).unwrap();
        mail.set_message_labels(account, "1", &[]).unwrap();
        assert_eq!(inbox(&db, account).len(), 1);
        mail.set_message_labels(account, "2", &[]).unwrap();
        assert_eq!(inbox(&db, account), []);
    }

    #[test]
    fn a_thread_names_who_last_wrote_to_the_account() {
        let db = Database::open_in_memory().unwrap();
        let account = add_account(&db, "ann@example.com");
        let mail = db.mail();
        let own = |id: &str, thread: &str, date: i64, to: &str, label: &str| {
            let mut message = message(id, thread, date, &[label]);
            message.from_addr = "ann@example.com".to_owned();
            message.to_addrs = to.to_owned();
            message
        };
        let people = |label: &str| {
            let label = label_id(&db, account, label);
            let threads = mail.list_threads(account, label, 10, None).unwrap();
            let people = threads.into_iter().map(|t| (t.sender, t.recipients));
            people.collect::<Vec<_>>()
        };
        let pair = |sender: &str, recipients: &str| (sender.to_owned(), recipients.to_owned());

        let received = message("1", "t1", 1000, &["INBOX"]);
        mail.upsert_messages(account, &batch(&[received])).unwrap();
        assert_eq!(
            people("INBOX"),
            [pair("Bob <bob@example.com>", "ann@example.com")]
        );
        // The account's own reply and draft change who the newest message is to, and no more.
        let reply = own("2", "t1", 2000, "bob@example.com", "SENT");
        let draft = own("3", "t1", 3000, "cy@example.com", "DRAFT");
        let alone = own("4", "t2", 4000, "dee@example.com", "SENT");
        let written = batch(&[reply, draft, alone]);
        mail.upsert_messages(account, &written).unwrap();
        assert_eq!(
            people("INBOX"),
            [pair("Bob <bob@example.com>", "cy@example.com")]
        );
        assert_eq!(
            people("SENT"),
            [
                pair("", "dee@example.com"),
                pair("Bob <bob@example.com>", "cy@example.com")
            ]
        );
    }

    #[test]
    fn actions_change_what_a_thread_shows_and_where() {
        let db = Database::open_in_memory().unwrap();
        let account = add_account(&db, "a@example.com");
        let mail = db.mail();
        mail.upsert_messages(
            account,
            &batch(&[
                message("1", "t1", 1000, &["INBOX", "UNREAD", "IMPORTANT"]),
                message("2", "t1", 2000, &["INBOX"]),
                message("3", "t2", 3000, &["INBOX", "SPAM", "TRASH", "STARRED"]),
            ]),
        )
        .unwrap();
        let listed = |label: &str| {
            let label = label_id(&db, account, label);
            let threads = mail.list_threads(account, label, 10, None).unwrap();
            threads.into_iter().map(|t| t.subject).collect::<Vec<_>>()
        };
        let both = [listed("TRASH"), listed("SPAM")].concat();
        assert_eq!(both, ["subject3", "subject3"]);
        assert_eq!(listed("INBOX"), ["subject1"], "trash and spam stay out");
        let id = inbox(&db, account)[0].id;
        let shown = || mail.get_thread(id).unwrap().unwrap().summary;

        mail.change_thread(id, ThreadAction::Star).unwrap();
        assert!(shown().starred && shown().unread);
        mail.change_thread(id, ThreadAction::MarkRead).unwrap();
        mail.change_thread(id, ThreadAction::Unstar).unwrap();
        assert!(!shown().starred && !shown().unread);

        mail.change_thread(id, ThreadAction::Archive).unwrap();
        assert!(listed("INBOX").is_empty());
        assert_eq!(listed("IMPORTANT"), ["subject1"]);
        mail.change_thread(id, ThreadAction::Trash).unwrap();
        assert!(listed("IMPORTANT").is_empty());
        assert_eq!(listed("TRASH"), ["subject3", "subject1"]);
        mail.change_thread(id, ThreadAction::Restore).unwrap();
        assert_eq!(listed("TRASH"), ["subject3"]);
        assert_eq!(listed("INBOX"), ["subject1"]);

        assert_eq!(
            mail.change_thread(ThreadId::new(9), ThreadAction::Star),
            Err(CoreError::NotFound("thread"))
        );
    }

    #[test]
    fn an_added_label_joins_the_others_and_keeps_its_id() {
        let db = Database::open_in_memory().unwrap();
        let account = add_account(&db, "a@example.com");
        let mail = db.mail();
        mail.replace_labels(account, &[label("INBOX", "INBOX", LabelKind::System)])
            .unwrap();
        let mut trips = label("Label_9", "Trips", LabelKind::User);
        trips.color = Some("#4a86e8".to_owned());
        let added = mail.add_label(account, &trips).unwrap();
        assert_eq!(
            (added.name.as_str(), added.color.as_deref()),
            ("Trips", Some("#4a86e8"))
        );
        assert_eq!(mail.list_labels(account).unwrap().len(), 2);
        trips.name = "Travel".to_owned();
        let renamed = mail.add_label(account, &trips).unwrap();
        assert_eq!((renamed.id, renamed.name.as_str()), (added.id, "Travel"));
    }

    #[test]
    fn a_label_goes_on_every_message_of_a_thread_and_comes_off_them_all() {
        let db = Database::open_in_memory().unwrap();
        let account = add_account(&db, "a@example.com");
        let other = add_account(&db, "b@example.com");
        let mail = db.mail();
        mail.replace_labels(account, &[label("Label_7", "Receipts", LabelKind::User)])
            .unwrap();
        mail.replace_labels(other, &[label("Label_8", "Theirs", LabelKind::User)])
            .unwrap();
        mail.upsert_messages(
            account,
            &batch(&[
                message("1", "t1", 1000, &["INBOX"]),
                message("2", "t1", 2000, &["INBOX", "UNREAD"]),
            ]),
        )
        .unwrap();
        let receipts = label_id(&db, account, "Label_7");
        let id = inbox(&db, account)[0].id;
        let listed = || {
            let threads = mail.list_threads(account, receipts, 10, None).unwrap();
            threads.into_iter().map(|t| t.labels).collect::<Vec<_>>()
        };
        let [inbox_id, unread] = ["INBOX", "UNREAD"].map(|l| label_id(&db, account, l));

        mail.label_thread(id, receipts, true).unwrap();
        // Twice does no harm.
        mail.label_thread(id, receipts, true).unwrap();
        let mut all = vec![inbox_id, unread, receipts];
        all.sort();
        assert_eq!(listed(), [all.clone()]);
        assert_eq!(mail.get_thread(id).unwrap().unwrap().summary.labels, all);

        mail.label_thread(id, receipts, false).unwrap();
        assert!(listed().is_empty());
        let mut left = vec![inbox_id, unread];
        left.sort();
        assert_eq!(mail.get_thread(id).unwrap().unwrap().summary.labels, left);

        let theirs = label_id(&db, other, "Label_8");
        assert_eq!(
            mail.label_thread(id, theirs, true),
            Err(CoreError::NotFound("label"))
        );
        assert_eq!(
            mail.label_thread(ThreadId::new(9), receipts, true),
            Err(CoreError::NotFound("thread"))
        );
    }

    #[test]
    fn a_removed_label_comes_off_its_mail_and_only_its_account_loses_it() {
        let db = Database::open_in_memory().unwrap();
        let account = add_account(&db, "a@example.com");
        let other = add_account(&db, "b@example.com");
        let mail = db.mail();
        mail.replace_labels(account, &[label("Label_7", "Receipts", LabelKind::User)])
            .unwrap();
        mail.replace_labels(other, &[label("Label_8", "Theirs", LabelKind::User)])
            .unwrap();
        mail.upsert_messages(account, &batch(&[message("1", "t1", 1000, &["INBOX"])]))
            .unwrap();
        let receipts = label_id(&db, account, "Label_7");
        let id = inbox(&db, account)[0].id;
        mail.label_thread(id, receipts, true).unwrap();
        let theirs = label_id(&db, other, "Label_8");

        mail.remove_label(other, receipts).unwrap();
        assert_eq!(mail.list_labels(account).unwrap().len(), 2, "not another's");
        mail.remove_label(account, receipts).unwrap();
        let names: Vec<_> = mail
            .list_labels(account)
            .unwrap()
            .into_iter()
            .map(|l| l.remote_id)
            .collect();
        assert_eq!(names, ["INBOX"]);
        let summary = mail.get_thread(id).unwrap().unwrap().summary;
        assert_eq!(summary.labels, [label_id(&db, account, "INBOX")]);
        // Again does no harm.
        mail.remove_label(account, receipts).unwrap();
        assert_eq!(mail.list_labels(other).unwrap()[0].id, theirs);
    }

    #[test]
    fn labelling_a_message_that_is_not_stored_is_not_found() {
        let db = Database::open_in_memory().unwrap();
        let account = add_account(&db, "a@example.com");
        assert_eq!(
            db.mail()
                .set_message_labels(account, "missing", &strings(&["INBOX"])),
            Err(CoreError::NotFound("message"))
        );
    }

    #[test]
    fn deleting_messages_rolls_the_thread_back_then_removes_it() {
        let db = Database::open_in_memory().unwrap();
        let account = add_account(&db, "a@example.com");
        let mail = db.mail();
        mail.upsert_messages(
            account,
            &batch(&[
                message("1", "t1", 1000, &["INBOX"]),
                message("2", "t1", 2000, &["INBOX", "UNREAD"]),
            ]),
        )
        .unwrap();
        let id = inbox(&db, account)[0].id;

        mail.delete_messages(account, &strings(&["2", "missing"]))
            .unwrap();
        let threads = inbox(&db, account);
        assert_eq!(threads[0].snippet, "snippet1");
        assert_eq!(threads[0].last_message_at, Timestamp::from_millis(1000));
        assert!(!threads[0].unread);
        assert_eq!((hits(&db, "subject2"), hits(&db, "subject1")), (0, 1));

        mail.delete_messages(account, &strings(&["1"])).unwrap();
        assert_eq!(mail.get_thread(id), Ok(None));
        assert_eq!(hits(&db, "subject1"), 0);
    }

    #[test]
    fn missing_messages_are_this_accounts_and_keep_their_order() {
        let db = Database::open_in_memory().unwrap();
        let ann = add_account(&db, "ann@example.com");
        let bob = add_account(&db, "bob@example.com");
        for (account, id) in [(ann, "2"), (bob, "3")] {
            db.mail()
                .upsert_messages(account, &batch(&[message(id, "t", 1000, &[])]))
                .unwrap();
        }
        let missing = db.mail().missing_messages(ann, &strings(&["3", "2", "1"]));
        assert_eq!(missing, Ok(strings(&["3", "1"])));
    }

    #[test]
    fn message_ids_are_this_accounts_newest_first() {
        let db = Database::open_in_memory().unwrap();
        let ann = add_account(&db, "ann@example.com");
        let bob = add_account(&db, "bob@example.com");
        for (account, id, date) in [(ann, "1", 1000), (bob, "2", 2000), (ann, "3", 3000)] {
            db.mail()
                .upsert_messages(account, &batch(&[message(id, "t", date, &[])]))
                .unwrap();
        }
        assert_eq!(db.mail().message_ids(ann), Ok(strings(&["3", "1"])));
    }

    #[test]
    fn syncing_a_message_again_keeps_its_body() {
        let db = Database::open_in_memory().unwrap();
        let account = add_account(&db, "a@example.com");
        let batch = batch(&[message("1", "t1", 1000, &["INBOX"])]);
        let mail = db.mail();
        mail.upsert_messages(account, &batch).unwrap();
        assert_eq!(mail.get_body(account, "1"), Ok(None));
        mail.set_body(account, "1", &body("tea")).unwrap();
        mail.set_body(account, "1", &body("cafe")).unwrap();

        mail.upsert_messages(account, &batch).unwrap();
        assert_eq!(mail.get_body(account, "1"), Ok(Some(body("cafe"))));
        let thread = mail.get_thread(inbox(&db, account)[0].id).unwrap().unwrap();
        assert_eq!(thread.account, account);
        assert!(thread.messages[0].has_body);
        assert_eq!((hits(&db, "tea"), hits(&db, "cafe")), (0, 1));
    }

    #[test]
    fn a_body_keeps_its_list_of_files_until_a_new_one_comes() {
        let db = Database::open_in_memory().unwrap();
        let account = add_account(&db, "a@example.com");
        let mail = db.mail();
        mail.upsert_messages(account, &batch(&[message("1", "t1", 1000, &[])]))
            .unwrap();
        let file = |position, name: &str, inline| MessageAttachment {
            position,
            file: Attachment {
                name: name.to_owned(),
                mime_type: "image/png".to_owned(),
                size: 7,
            },
            inline,
        };
        let with = |text: &str, attachments| MessageBody {
            attachments,
            ..body(text)
        };
        let stored = || mail.get_body(account, "1").unwrap().unwrap();

        mail.set_body(account, "1", &body("tea")).unwrap();
        assert_eq!(stored().attachments, None, "nobody has looked");

        let two = vec![file(0, "a.png", false), file(1, "b.png", true)];
        mail.set_body(account, "1", &with("tea", Some(two.clone())))
            .unwrap();
        let without_html = MessageBody {
            html: None,
            ..body("cafe")
        };
        mail.set_body(account, "1", &without_html).unwrap();
        assert_eq!(
            stored(),
            MessageBody {
                attachments: Some(two),
                ..without_html
            }
        );

        // As many as the parser finds in one message.
        let many = (0..10_000).map(|n| file(n, "x.png", false)).collect();
        for list in [many, vec![file(0, "c.png", false)], vec![]] {
            mail.set_body(account, "1", &with("cafe", Some(list.clone())))
                .unwrap();
            assert_eq!(stored().attachments, Some(list));
        }
    }

    #[test]
    fn a_thread_has_files_by_its_outline_until_its_body_lists_them() {
        let db = Database::open_in_memory().unwrap();
        let account = add_account(&db, "a@example.com");
        let mail = db.mail();
        let files = NewMessage {
            has_attachments: true,
            ..message("2", "t1", 2000, &["INBOX"])
        };
        mail.upsert_messages(
            account,
            &batch(&[message("1", "t1", 1000, &["INBOX"]), files]),
        )
        .unwrap();
        let marked = || inbox(&db, account)[0].has_attachments;
        assert!(marked(), "one of its messages looks like it has files");

        let picture = MessageAttachment {
            position: 0,
            file: Attachment {
                name: "logo.png".to_owned(),
                mime_type: "image/png".to_owned(),
                size: 7,
            },
            inline: true,
        };
        let listing = |attachments| MessageBody {
            attachments: Some(attachments),
            ..body("tea")
        };
        mail.set_body(account, "2", &listing(vec![picture.clone()]))
            .unwrap();
        assert!(!marked(), "a picture in the text is not a file");

        let file = MessageAttachment {
            inline: false,
            ..picture
        };
        mail.set_body(account, "1", &listing(vec![file])).unwrap();
        assert!(marked(), "a message the outline missed has one");
    }

    #[test]
    fn a_body_belongs_to_one_accounts_stored_message() {
        let db = Database::open_in_memory().unwrap();
        let ann = add_account(&db, "ann@example.com");
        let bob = add_account(&db, "bob@example.com");
        let mail = db.mail();
        for account in [ann, bob] {
            mail.upsert_messages(account, &batch(&[message("1", "t1", 1000, &[])]))
                .unwrap();
        }
        mail.set_body(ann, "1", &body("cafe")).unwrap();
        assert_eq!(mail.get_body(bob, "1"), Ok(None));
        assert_eq!(
            mail.set_body(ann, "missing", &body("cafe")),
            Err(CoreError::NotFound("message"))
        );
    }

    #[test]
    fn newest_messages_are_one_accounts_under_one_label() {
        let db = Database::open_in_memory().unwrap();
        let ann = add_account(&db, "ann@example.com");
        let bob = add_account(&db, "bob@example.com");
        let mail = db.mail();
        mail.upsert_messages(
            ann,
            &batch(&[
                message("1", "t1", 1000, &["INBOX"]),
                message("2", "t2", 4000, &["SENT"]),
                message("3", "t3", 3000, &["INBOX", "UNREAD"]),
                message("4", "t4", 2000, &["INBOX"]),
            ]),
        )
        .unwrap();
        mail.upsert_messages(bob, &batch(&[message("5", "t5", 5000, &["INBOX"])]))
            .unwrap();
        let newest = mail.newest_messages(ann, SystemLabel::Inbox, 2).unwrap();
        let ids: Vec<_> = newest.iter().map(|m| m.remote_id.as_str()).collect();
        assert_eq!(ids, ["3", "4"]);
    }

    #[test]
    fn the_oldest_message_is_one_accounts_under_one_label() {
        let db = Database::open_in_memory().unwrap();
        let ann = add_account(&db, "ann@example.com");
        let bob = add_account(&db, "bob@example.com");
        let mail = db.mail();
        mail.upsert_messages(
            ann,
            &batch(&[
                message("1", "t1", 3000, &["INBOX"]),
                message("2", "t2", 1000, &["SENT"]),
                message("3", "t1", 2000, &["INBOX", "UNREAD"]),
                message("4", "t4", 1500, &["Label_7"]),
            ]),
        )
        .unwrap();
        mail.upsert_messages(bob, &batch(&[message("5", "t5", 500, &["INBOX"])]))
            .unwrap();
        let oldest = |remote_id| {
            let label = label_id(&db, ann, remote_id);
            mail.oldest_message_at(ann, label).unwrap()
        };
        assert_eq!(oldest("INBOX"), Some(Timestamp::from_millis(2000)));
        assert_eq!(oldest("Label_7"), Some(Timestamp::from_millis(1500)));
        mail.delete_messages(ann, &["4".to_owned()]).unwrap();
        assert_eq!(oldest("Label_7"), None);
    }

    #[test]
    fn a_label_seen_first_on_a_message_is_completed_by_the_label_sync() {
        let db = Database::open_in_memory().unwrap();
        let account = add_account(&db, "a@example.com");
        let mail = db.mail();
        mail.upsert_messages(account, &batch(&[message("1", "t1", 1000, &["Label_7"])]))
            .unwrap();
        let id = label_id(&db, account, "Label_7");

        mail.replace_labels(account, &[label("Label_7", "Receipts", LabelKind::User)])
            .unwrap();
        let labels = mail.list_labels(account).unwrap();
        assert_eq!(labels.len(), 1);
        assert_eq!((labels[0].id, labels[0].name.as_str()), (id, "Receipts"));
        assert_eq!(mail.list_threads(account, id, 10, None).unwrap().len(), 1);
    }

    #[test]
    fn replacing_labels_drops_missing_ones_but_keeps_their_messages() {
        let db = Database::open_in_memory().unwrap();
        let ann = add_account(&db, "ann@example.com");
        let bob = add_account(&db, "bob@example.com");
        let mail = db.mail();
        let inbox_label = label("INBOX", "Inbox", LabelKind::System);
        let both = [
            inbox_label.clone(),
            label("Label_7", "Receipts", LabelKind::User),
        ];
        for account in [ann, bob] {
            mail.replace_labels(account, &both).unwrap();
            mail.upsert_messages(
                account,
                &batch(&[message("1", "t1", 1000, &["INBOX", "Label_7"])]),
            )
            .unwrap();
        }
        let before = label_id(&db, ann, "INBOX");

        mail.replace_labels(ann, &[inbox_label]).unwrap();

        assert_eq!(mail.list_labels(ann).unwrap().len(), 1);
        assert_eq!(label_id(&db, ann, "INBOX"), before);
        assert_eq!(inbox(&db, ann).len(), 1);
        assert_eq!(mail.list_labels(bob).unwrap().len(), 2);
    }

    #[test]
    fn accounts_with_the_same_remote_ids_stay_apart() {
        let db = Database::open_in_memory().unwrap();
        let ann = add_account(&db, "ann@example.com");
        let bob = add_account(&db, "bob@example.com");
        let same = batch(&[message("1", "t1", 1000, &["INBOX"])]);
        for account in [ann, bob] {
            db.mail().upsert_messages(account, &same).unwrap();
        }
        db.mail().delete_messages(ann, &strings(&["1"])).unwrap();
        assert_eq!(inbox(&db, ann), []);
        assert_eq!(inbox(&db, bob).len(), 1);
    }

    #[test]
    fn deleting_an_account_forgets_only_its_search_rows() {
        let db = Database::open_in_memory().unwrap();
        let ann = add_account(&db, "ann@example.com");
        let bob = add_account(&db, "bob@example.com");
        for (account, id) in [(ann, "1"), (bob, "2")] {
            db.mail()
                .upsert_messages(account, &batch(&[message(id, "t", 1000, &[])]))
                .unwrap();
        }
        db.accounts().delete(ann).unwrap();
        assert_eq!((hits(&db, "subject1"), hits(&db, "subject2")), (0, 1));
    }

    #[test]
    fn pages_cover_every_thread_once_even_when_times_are_equal() {
        let db = Database::open_in_memory().unwrap();
        let account = add_account(&db, "a@example.com");
        let messages: Vec<_> = [5000, 4000, 4000, 4000, 3000, 2000, 2000]
            .iter()
            .enumerate()
            .map(|(i, date)| message(&i.to_string(), &format!("t{i}"), *date, &["INBOX"]))
            .collect();
        db.mail()
            .upsert_messages(account, &batch(&messages))
            .unwrap();

        let label = label_id(&db, account, "INBOX");
        let (mut paged, mut before) = (vec![], None);
        loop {
            let page = db.mail().list_threads(account, label, 2, before).unwrap();
            let Some(last) = page.last() else { break };
            before = Some(last.cursor());
            paged.extend(page);
        }
        assert_eq!(paged.len(), messages.len());
        assert_eq!(paged, inbox(&db, account));
    }

    /// A message in a thread of its own.
    fn titled(id: &str, subject: &str, date: i64, labels: &[&str]) -> NewMessage {
        NewMessage {
            subject: subject.to_owned(),
            ..message(id, id, date, labels)
        }
    }

    fn found(db: &Database, account: AccountId, query: &str) -> Vec<String> {
        let threads = db.mail().search_threads(account, query, 100, None).unwrap();
        threads.into_iter().map(|t| t.subject).collect()
    }

    #[test]
    fn search_finds_titles_with_every_word_newest_first() {
        let db = Database::open_in_memory().unwrap();
        let account = add_account(&db, "a@example.com");
        let subjects = [
            "March invoice",
            "Invoice for March",
            "Lunch in March",
            r"50% off_now C:\new it's",
            "500 offers now",
            "請求書のご案内",
        ];
        let messages: Vec<_> = (0..)
            .zip(subjects)
            .map(|(i, subject)| titled(&i.to_string(), subject, i, &["INBOX"]))
            .collect();
        db.mail()
            .upsert_messages(account, &batch(&messages))
            .unwrap();

        let both = ["Invoice for March", "March invoice"];
        for query in ["invoice march", " MARCH\tinvoice ", "voice arc"] {
            assert_eq!(found(&db, account, query), both, "{query}");
        }
        for query in ["50%", "f_n", r":\n", "it's", "%", "_", r"\"] {
            assert_eq!(found(&db, account, query), [subjects[3]], "{query}");
        }
        assert_eq!(found(&db, account, "案内"), [subjects[5]]);
        for query in ["word ".repeat(10_000), "w".repeat(100_000)] {
            assert!(found(&db, account, &query).is_empty());
        }
        let longest = "a ".repeat(MAX_QUERY / 2);
        assert_eq!(found(&db, account, &longest).len(), 3);
        for query in ["", " \t ", "invoice lunch", "snippet0", "bob"] {
            assert!(found(&db, account, query).is_empty(), "{query}");
        }
    }

    #[test]
    fn search_covers_one_account_outside_trash_and_spam() {
        let db = Database::open_in_memory().unwrap();
        let ann = add_account(&db, "a@example.com");
        let ben = add_account(&db, "b@example.com");
        assert!(found(&db, ann, "plan").is_empty(), "no labels yet");
        let reply = NewMessage {
            subject: "Re: plan, now a budget".to_owned(),
            ..message("half2", "half", 7, &["INBOX"])
        };
        let messages = [
            titled("inbox", "plan inbox", 1, &["INBOX"]),
            titled("archived", "plan archived", 2, &[]),
            titled("trash", "plan trash", 3, &["TRASH"]),
            titled("spam", "plan spam", 4, &["SPAM"]),
            titled("half", "plan half", 5, &["TRASH"]),
            reply,
        ];
        db.mail().upsert_messages(ann, &batch(&messages)).unwrap();
        let other = titled("other", "plan of ben", 1, &["INBOX"]);
        db.mail().upsert_messages(ben, &batch(&[other])).unwrap();

        let expected = ["plan half", "plan archived", "plan inbox"];
        assert_eq!(found(&db, ann, "plan"), expected);
        assert_eq!(found(&db, ben, "plan"), ["plan of ben"]);
        assert!(
            found(&db, ann, "budget").is_empty(),
            "the row does not show a reply's subject"
        );
        let threads = db.mail().search_threads(ann, "inbox", 1, None).unwrap();
        assert_eq!(threads[0].labels, [label_id(&db, ann, "INBOX")]);
    }

    #[test]
    fn search_follows_a_title_that_changes() {
        let db = Database::open_in_memory().unwrap();
        let account = add_account(&db, "a@example.com");
        let store = |id: &str, subject: &str, date| {
            let message = NewMessage {
                subject: subject.to_owned(),
                ..message(id, "t1", date, &["INBOX"])
            };
            db.mail()
                .upsert_messages(account, &batch(&[message]))
                .unwrap();
        };
        store("m2", "Re: budget", 2);
        assert_eq!(found(&db, account, "budget"), ["Re: budget"]);

        // The message that began the thread arrives after its reply.
        store("m1", "Plan", 1);
        assert_eq!(found(&db, account, "plan"), ["Plan"]);
        assert!(found(&db, account, "budget").is_empty());

        db.mail()
            .delete_messages(account, &strings(&["m1"]))
            .unwrap();
        assert!(found(&db, account, "plan").is_empty());
        assert_eq!(found(&db, account, "budget"), ["Re: budget"]);
    }

    #[test]
    fn search_ignores_case_for_ascii_letters_only() {
        let db = Database::open_in_memory().unwrap();
        let account = add_account(&db, "a@example.com");
        let message = titled("m1", "ÉCOLE Lyon", 1, &["INBOX"]);
        db.mail()
            .upsert_messages(account, &batch(&[message]))
            .unwrap();
        for (query, count) in [("lyon", 1), ("École", 1), ("école", 0)] {
            assert_eq!(found(&db, account, query).len(), count, "{query}");
        }
    }

    #[test]
    fn search_pages_cover_every_match_once_even_when_times_are_equal() {
        let db = Database::open_in_memory().unwrap();
        let account = add_account(&db, "a@example.com");
        let messages: Vec<_> = [5000, 4000, 4000, 4000, 3000, 2000, 2000]
            .iter()
            .enumerate()
            .map(|(i, date)| titled(&i.to_string(), "plan", *date, &["INBOX"]))
            .collect();
        db.mail()
            .upsert_messages(account, &batch(&messages))
            .unwrap();

        let (mut paged, mut before) = (vec![], None);
        loop {
            let page = db
                .mail()
                .search_threads(account, "plan", 2, before)
                .unwrap();
            let Some(last) = page.last() else { break };
            before = Some(last.cursor());
            paged.extend(page);
        }
        assert_eq!(paged.len(), messages.len());
        assert_eq!(paged, inbox(&db, account));
    }

    #[test]
    fn search_stays_fast_with_50_000_messages() {
        let (db, account) = big_mailbox();
        for (query, expected) in [("subj", 100), ("subj zebra", 0)] {
            let started = std::time::Instant::now();
            let threads = db.mail().search_threads(account, query, 100, None);
            let took = started.elapsed();
            assert_eq!(threads.unwrap().len(), expected);
            assert!(took.as_millis() < 100, "{query} took {took:?}");
        }
    }

    #[test]
    fn listing_a_label_walks_threads_newest_first() {
        let db = Database::open_in_memory().unwrap();
        let sql = (1..=7).fold(LIST_THREADS.to_owned(), |sql, n| {
            sql.replace(&format!("?{n}"), "1")
        });
        let plan = query_plan(&mut db.pool.get().unwrap(), &sql);
        assert!(plan.contains("INDEX threads_by_newest"), "{plan}");
        assert!(plan.contains("INDEX messages_by_thread"), "{plan}");
        assert!(!plan.contains("SCAN"), "{plan}");
        assert!(!plan.contains("TEMP B-TREE"), "{plan}");
    }

    /// 25,000 threads of two messages each.
    fn big_mailbox() -> (Database, AccountId) {
        let db = Database::open_in_memory().unwrap();
        let account = add_account(&db, "a@example.com");
        db.pool
            .get()
            .unwrap()
            .batch_execute(
                "INSERT INTO labels (id, account_id, remote_id, name, kind) VALUES
                     (1, 1, 'INBOX', 'INBOX', 'system'),
                     (2, 1, 'Label_1', 'Oldest few', 'user'),
                     (3, 1, 'Label_2', 'Empty', 'user');
                 CREATE TEMP TABLE n AS
                     WITH RECURSIVE n (i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 50000)
                     SELECT i FROM n;
                 INSERT INTO threads (id, account_id, remote_id, subject, snippet, last_message_at)
                     SELECT i, 1, 't' || i, 'Subject', 'Snippet', i * 2 FROM n WHERE i <= 25000;
                 INSERT INTO messages (id, account_id, thread_id, remote_id, from_addr, to_addrs,
                                       subject, date, snippet, size)
                     SELECT i, 1, (i + 1) / 2, 'm' || i, 'a', 'b', 'Subject', i, 'Snippet', 1 FROM n;
                 INSERT INTO message_labels SELECT i, 1 FROM n WHERE i % 10 = 0;
                 INSERT INTO message_labels SELECT i, 2 FROM n WHERE i <= 10;",
            )
            .unwrap();
        (db, account)
    }

    // A plan can look right and still be slow, so this also times it.
    #[test]
    fn listing_stays_fast_with_50_000_messages() {
        let (db, account) = big_mailbox();
        for (label, expected) in [(1, 100), (2, 5), (3, 0)] {
            let started = std::time::Instant::now();
            let threads = db
                .mail()
                .list_threads(account, LabelId::new(label), 100, None);
            let took = started.elapsed();
            assert_eq!(threads.unwrap().len(), expected);
            // It takes under 10 ms; the plain JOIN took 800.
            assert!(took.as_millis() < 100, "label {label} took {took:?}");
        }
    }

    #[test]
    fn reply_headers_read_back_and_are_unknown_for_older_rows() {
        let db = Database::open_in_memory().unwrap();
        let mail = db.mail();
        let account = add_account(&db, "ann@example.com");
        let mut stored = message("m1", "t1", 1000, &["INBOX"]);
        stored.reply_headers = ReplyHeaders {
            cc_addrs: "cy@example.com".to_owned(),
            reply_to: String::new(),
            message_id: "<m1@example.com>".to_owned(),
            references: "<m0@example.com>".to_owned(),
        };
        mail.upsert_messages(account, &batch(&[stored.clone()]))
            .unwrap();
        let read = |db: &Database| {
            let thread = db
                .mail()
                .get_thread(inbox(db, account)[0].id)
                .unwrap()
                .unwrap();
            thread.messages[0].reply_headers.clone()
        };
        assert_eq!(read(&db), Some(stored.reply_headers));

        db.pool
            .get()
            .unwrap()
            .batch_execute("UPDATE messages SET message_id_header = NULL")
            .unwrap();
        assert_eq!(read(&db), None);
    }
}
