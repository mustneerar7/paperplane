//! Saves, loads and sends drafts, attaches files to them, keeps signatures, and finds contacts for autocomplete.

use std::path::PathBuf;
use std::sync::PoisonError;

use crate::Inner;
use crate::attach;
use crate::error::{CoreError, CoreResult};
use crate::events::CoreEvent;
use crate::mime;
use crate::model::{
    AccountId, Answer, Attachment, CarriedFiles, Contact, ContactUse, Draft, DraftAttachment,
    DraftAttachmentId, DraftId, MAX_ATTACHMENTS_SIZE, MessageHeader, MessageId, MessageKind,
    NewMessage, Original, ReplyKind, RichDoc, SavedDraft, Signature, SignatureId, Thread, ThreadId,
    Timestamp,
};
use crate::ports::{ComposeRepository, MailRepository};
use crate::runtime::{CoreTask, blocking};
use crate::services::sync::SyncPorts;
use crate::services::{MailService, SyncService};

#[derive(Debug, Clone, Copy)]
pub struct ComposeService<'a> {
    inner: &'a Inner,
}

impl<'a> ComposeService<'a> {
    pub(crate) fn new(inner: &'a Inner) -> Self {
        Self { inner }
    }

    /// Stores the draft under `id`, or as a new one when `id` is `None`, and returns its id.
    pub fn save_draft(&self, id: Option<DraftId>, draft: Draft) -> CoreTask<DraftId> {
        self.change(CoreEvent::DraftsChanged, move |compose| {
            compose.save_draft(id, &draft)
        })
    }

    pub fn draft(&self, id: DraftId) -> CoreTask<Option<SavedDraft>> {
        let compose = self.inner.compose.clone();
        self.inner
            .runtime
            .spawn_blocking(move || compose.get_draft(id))
    }

    /// The account's drafts, most recently saved first.
    pub fn drafts(&self, account: AccountId) -> CoreTask<Vec<SavedDraft>> {
        let compose = self.inner.compose.clone();
        self.inner
            .runtime
            .spawn_blocking(move || compose.list_drafts(account))
    }

    pub fn discard_draft(&self, id: DraftId) -> CoreTask<()> {
        self.change(CoreEvent::DraftsChanged, move |compose| {
            compose.delete_draft(id)
        })
    }

    /// Puts a copy of the file at `path` on the stored draft. Fails with
    /// `CoreError::FileUnreadable` for a folder, and with `CoreError::TooLarge` if the draft's
    /// files would be over [`MAX_ATTACHMENTS_SIZE`] together.
    pub fn attach(&self, draft: DraftId, path: PathBuf) -> CoreTask<DraftAttachment> {
        self.add_file(draft, move |room| attach::read(&path, room))
    }

    /// Like [`Self::attach`], for content that is not in a file. The size is taken from the
    /// content.
    pub fn attach_bytes(
        &self,
        draft: DraftId,
        file: Attachment,
        content: Vec<u8>,
    ) -> CoreTask<DraftAttachment> {
        self.add_file(draft, move |room| {
            if attach::size_of(&content) > room {
                return Err(CoreError::TooLarge);
            }
            let size = i64::try_from(content.len()).unwrap_or(i64::MAX);
            Ok((Attachment { size, ..file }, content))
        })
    }

    /// `read` gets how many bytes still fit on the draft.
    fn add_file(
        &self,
        draft: DraftId,
        read: impl FnOnce(u64) -> CoreResult<(Attachment, Vec<u8>)> + Send + 'static,
    ) -> CoreTask<DraftAttachment> {
        let lock = self.inner.attach_lock.clone();
        self.change(CoreEvent::DraftsChanged, move |compose| {
            // One at a time, or files added together could each fit but not all of them.
            let _guard = lock.lock().unwrap_or_else(PoisonError::into_inner);
            let (file, content) = read(room_on(compose, draft)?)?;
            compose.add_draft_attachment(draft, &file, &content)
        })
    }

    /// Puts copies of a received message's files on the stored draft, in their order, with one
    /// download. Puts none there if one of them fails, or if together they do not fit.
    pub fn attach_from_message(
        &self,
        draft: DraftId,
        carried: CarriedFiles,
    ) -> CoreTask<Vec<DraftAttachment>> {
        let size = carried.size();
        let message = MailService::new(self.inner).files(carried.account, carried.message);
        let files = carried.files;
        let (compose, bus) = (self.inner.compose.clone(), self.inner.bus.clone());
        let lock = self.inner.attach_lock.clone();
        self.inner.runtime.spawn(async move {
            // Not worth the download.
            if size > MAX_ATTACHMENTS_SIZE {
                return Err(CoreError::TooLarge);
            }
            let contents = message.contents(&files).await?;
            blocking(move || {
                let _guard = lock.lock().unwrap_or_else(PoisonError::into_inner);
                if size > room_on(&*compose, draft)? {
                    return Err(CoreError::TooLarge);
                }
                let mut added: Vec<DraftAttachment> = Vec::new();
                for (file, content) in files.iter().zip(&contents) {
                    match compose.add_draft_attachment(draft, &file.file, content) {
                        Ok(file) => added.push(file),
                        Err(error) => {
                            // Trying again would otherwise add these twice.
                            for file in added {
                                let _ = compose.remove_draft_attachment(file.id);
                            }
                            return Err(error);
                        }
                    }
                }
                bus.emit(CoreEvent::DraftsChanged);
                Ok(added)
            })
            .await
        })
    }

    /// Takes a file off its draft.
    pub fn detach(&self, id: DraftAttachmentId) -> CoreTask<()> {
        self.change(CoreEvent::DraftsChanged, move |compose| {
            compose.remove_draft_attachment(id)
        })
    }

    /// Sends the stored draft with its files and then deletes it. When it fails, the draft is
    /// still there to send again. Fails with `CoreError::AttachmentMissing`, without sending
    /// anything, if the copy of a file is gone.
    pub fn send(&self, id: DraftId) -> CoreTask<()> {
        let compose = self.inner.compose.clone();
        let sync = SyncPorts::new(self.inner);
        let (scheduler, bus) = (self.inner.scheduler.clone(), self.inner.bus.clone());
        self.inner.runtime.spawn(async move {
            let (drafts, accounts) = (compose.clone(), sync.accounts.clone());
            let now = Timestamp::now();
            let (draft, sender, raw) = blocking(move || {
                let draft = drafts.get_draft(id)?.ok_or(CoreError::NotFound("draft"))?;
                let draft = draft.draft;
                let sender = accounts
                    .get(draft.account)?
                    .ok_or(CoreError::NotFound("account"))?;
                let files = drafts.draft_attachment_contents(id)?;
                // Encoding big files takes a while, so it is done here too.
                let raw = mime::build(&draft, &files, &sender, now);
                Ok((draft, sender, raw))
            })
            .await?;

            let (size, files) = (raw.len(), draft.attachments.len());
            let thread = draft
                .reply
                .as_ref()
                .and_then(|r| r.thread_remote_id.clone());
            sync.prepare(sender.id).await?.send(raw, thread).await?;
            tracing::info!(account = sender.id.get(), size, files, "sent a message");

            // It is out, so from here on nothing may look like a failed send.
            let stored = blocking(move || {
                compose.delete_draft(id)?;
                bus.emit(CoreEvent::DraftsChanged);
                compose.record_contacts(sender.id, &uses_sync_misses(&draft, now))
            });
            if let Err(error) = stored.await {
                tracing::warn!(%error, "could not tidy up after sending a message");
            }
            // Brings in the sent message.
            scheduler.refresh();
            Ok(())
        })
    }

    /// A draft that answers or forwards a message of the thread, the newest one for `None`.
    /// It is not stored, and has no signature yet. `format_date` writes the date the quote
    /// shows, which depends on the user's time zone. A forward also names the files to carry
    /// along, without the pictures in the message's text, for [`Self::attach_from_message`].
    pub fn reply(
        &self,
        thread: ThreadId,
        message: Option<MessageId>,
        kind: ReplyKind,
        format_date: fn(Timestamp) -> String,
    ) -> CoreTask<Answer> {
        let sync = SyncPorts::new(self.inner);
        self.inner.runtime.spawn(async move {
            let mail = sync.mail.clone();
            let find = move || find_message(&*mail, thread, message);
            let (mut thread, mut message) = blocking(find.clone()).await?;
            let account = thread.account;
            // Mail stored before replies existed lacks the headers they need.
            if message.reply_headers.is_none() {
                let sync = sync.clone().prepare(account).await?;
                sync.fetch_message(message.remote_id).await?;
                (thread, message) = blocking(find).await?;
            }
            let accounts = sync.accounts.clone();
            let own = blocking(move || accounts.get(account))
                .await?
                .ok_or(CoreError::NotFound("account"))?;
            let body = sync.clone().body(account, message.remote_id.clone());
            let body = body.await?;
            let mut files = match (kind, body.attachments) {
                (ReplyKind::Reply | ReplyKind::ReplyAll, _) => Vec::new(),
                (ReplyKind::Forward, Some(files)) => files,
                // Stored before Paperplane looked for files.
                (ReplyKind::Forward, None) => {
                    sync.attachments(account, message.remote_id.clone()).await?
                }
            };
            files.retain(|file| !file.inline);
            let headers = message.reply_headers.clone().unwrap_or_default();
            let original = Original {
                account,
                own_email: &own.email,
                thread_remote_id: &thread.remote_id,
                message: &message,
                headers: &headers,
                text: &body.text,
                date: &format_date(message.date),
            };
            let draft = Draft::answering(kind, &original);
            let carried = CarriedFiles {
                account,
                message: message.remote_id,
                files,
            };
            Ok(Answer { draft, carried })
        })
    }

    /// Every account's signatures, in the order they were added.
    pub fn signatures(&self) -> CoreTask<Vec<Signature>> {
        let compose = self.inner.compose.clone();
        self.inner
            .runtime
            .spawn_blocking(move || compose.list_signatures())
    }

    /// Stores a new signature. An account's first one becomes its default for every message.
    pub fn add_signature(
        &self,
        account: AccountId,
        name: String,
        body: RichDoc,
    ) -> CoreTask<SignatureId> {
        self.change_signatures(move |compose| compose.add_signature(account, &name, &body))
    }

    pub fn update_signature(&self, id: SignatureId, name: String, body: RichDoc) -> CoreTask<()> {
        self.change_signatures(move |compose| compose.update_signature(id, &name, &body))
    }

    /// Sets which signature messages of this kind start with, where `None` is no signature.
    pub fn set_default_signature(
        &self,
        account: AccountId,
        kind: MessageKind,
        signature: Option<SignatureId>,
    ) -> CoreTask<()> {
        self.change_signatures(move |compose| {
            compose.set_default_signature(account, kind, signature)
        })
    }

    pub fn delete_signature(&self, id: SignatureId) -> CoreTask<()> {
        self.change_signatures(move |compose| compose.delete_signature(id))
    }

    fn change_signatures<T: Send + 'static>(
        &self,
        change: impl FnOnce(&dyn ComposeRepository) -> CoreResult<T> + Send + 'static,
    ) -> CoreTask<T> {
        self.change(CoreEvent::SignaturesChanged, change)
    }

    /// Makes the change and then says so with `event`.
    fn change<T: Send + 'static>(
        &self,
        event: CoreEvent,
        change: impl FnOnce(&dyn ComposeRepository) -> CoreResult<T> + Send + 'static,
    ) -> CoreTask<T> {
        let compose = self.inner.compose.clone();
        let bus = self.inner.bus.clone();
        self.inner.runtime.spawn_blocking(move || {
            let result = change(&*compose)?;
            bus.emit(event);
            Ok(result)
        })
    }

    /// The HTML of the signature the account has at its provider, which nothing here stores.
    pub fn provider_signature(&self, account: AccountId) -> CoreTask<Option<String>> {
        let sync = SyncService::new(self.inner).prepare(account);
        self.inner
            .runtime
            .spawn(async move { sync.await?.signature().await })
    }

    /// Up to `limit` contacts matching what the user has typed so far, best first.
    pub fn contacts(
        &self,
        account: AccountId,
        query: String,
        limit: u32,
    ) -> CoreTask<Vec<Contact>> {
        let compose = self.inner.compose.clone();
        self.inner.runtime.spawn_blocking(move || {
            let query = query.trim();
            if query.is_empty() {
                return Ok(Vec::new());
            }
            compose.search_contacts(account, query, limit)
        })
    }
}

/// How many bytes of files still fit on the stored draft.
fn room_on(compose: &dyn ComposeRepository, draft: DraftId) -> CoreResult<u64> {
    let saved = compose
        .get_draft(draft)?
        .ok_or(CoreError::NotFound("draft"))?;
    Ok(MAX_ATTACHMENTS_SIZE.saturating_sub(saved.draft.attachments_size()))
}

fn find_message(
    mail: &dyn MailRepository,
    thread: ThreadId,
    message: Option<MessageId>,
) -> CoreResult<(Thread, MessageHeader)> {
    let thread = mail
        .get_thread(thread)?
        .ok_or(CoreError::NotFound("thread"))?;
    let found = match message {
        Some(id) => thread.messages.iter().find(|m| m.id == id),
        None => thread.messages.last(),
    };
    let message = found.cloned().ok_or(CoreError::NotFound("message"))?;
    Ok((thread, message))
}

/// Sync counts the people in To and Cc once it finds the sent message. It never sees Bcc, so
/// those count here.
fn uses_sync_misses(sent: &Draft, at: Timestamp) -> Vec<ContactUse> {
    let uses = sent.bcc.iter().map(|address| ContactUse {
        address: address.clone(),
        sent: true,
        at,
    });
    uses.collect()
}

pub(crate) fn contact_uses(message: &NewMessage) -> Vec<ContactUse> {
    ContactUse::of_message(
        &message.from_addr,
        &message.to_addrs,
        &message.reply_headers.cc_addrs,
        message.date,
        &message.label_remote_ids,
    )
}

#[cfg(test)]
mod tests {
    use futures::executor::block_on;

    use super::*;
    use crate::error::CoreError;
    use crate::model::{Address, MessageAttachment, MessageBody, ReplyContext, ReplyHeaders};
    use crate::services::fixture::{Fixture, signed_in};
    use crate::test_support::MailCall;

    fn message(labels: &[&str]) -> NewMessage {
        NewMessage {
            remote_id: "m1".to_owned(),
            thread_remote_id: "t1".to_owned(),
            from_addr: "Ada <ada@example.com>".to_owned(),
            to_addrs: "Bo <bo@example.com>, not-an-address".to_owned(),
            subject: "Hi".to_owned(),
            date: Timestamp::from_millis(7),
            snippet: String::new(),
            size: 1,
            label_remote_ids: labels.iter().map(|l| (*l).to_owned()).collect(),
            reply_headers: ReplyHeaders {
                cc_addrs: "cy@example.com".to_owned(),
                ..ReplyHeaders::default()
            },
            has_attachments: false,
        }
    }

    fn emails(uses: &[ContactUse]) -> Vec<(&str, bool)> {
        uses.iter()
            .map(|u| (u.address.email.as_str(), u.sent))
            .collect()
    }

    #[test]
    fn received_mail_counts_its_sender() {
        let uses = contact_uses(&message(&["INBOX"]));
        assert_eq!(emails(&uses), [("ada@example.com", false)]);
        assert_eq!(uses[0].at, Timestamp::from_millis(7));
        assert_eq!(uses[0].address.name.as_deref(), Some("Ada"));
    }

    #[test]
    fn sent_mail_counts_every_valid_recipient() {
        let uses = contact_uses(&message(&["SENT"]));
        assert_eq!(
            emails(&uses),
            [("bo@example.com", true), ("cy@example.com", true)]
        );
    }

    #[test]
    fn drafts_count_for_no_one() {
        assert!(contact_uses(&message(&["DRAFT", "SENT"])).is_empty());
    }

    #[test]
    fn drafts_round_trip_through_the_service() {
        let fixture = Fixture::new();
        let compose = fixture.core.compose();
        let account = AccountId::new(1);
        let mut draft = Draft::new(account);
        draft.subject = "Launch notes".to_owned();
        draft.body = RichDoc::from_plain_text("Monday works.");

        let mut events = fixture.core.events();
        let id = block_on(compose.save_draft(None, draft.clone())).unwrap();
        assert_eq!(block_on(events.recv()), Ok(CoreEvent::DraftsChanged));
        draft.to = Address::parse_list("ana@example.com");
        assert_eq!(
            block_on(compose.save_draft(Some(id), draft.clone())),
            Ok(id)
        );

        let saved = block_on(compose.draft(id)).unwrap().unwrap();
        assert_eq!(saved.draft, draft);
        assert_eq!(block_on(compose.drafts(account)).unwrap().len(), 1);

        let mut events = fixture.core.events();
        block_on(compose.discard_draft(id)).unwrap();
        assert_eq!(block_on(events.recv()), Ok(CoreEvent::DraftsChanged));
        assert_eq!(block_on(compose.draft(id)), Ok(None));
    }

    #[test]
    fn files_are_put_on_a_draft_and_taken_off() {
        let f = Fixture::new();
        let compose = f.core.compose();
        let draft = Draft::new(AccountId::new(1));
        let id = block_on(compose.save_draft(None, draft)).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("notes.txt");
        std::fs::write(&path, "hello").unwrap();

        let mut events = f.core.events();
        let picked = block_on(compose.attach(id, path.clone())).unwrap();
        assert_eq!(block_on(events.recv()), Ok(CoreEvent::DraftsChanged));
        assert_eq!(picked.file.name, "notes.txt");
        std::fs::remove_file(&path).unwrap();
        // The size is the content's, whatever the caller says.
        let file = Attachment {
            size: 99,
            ..picked.file.clone()
        };
        let given = block_on(compose.attach_bytes(id, file, b"hey".to_vec())).unwrap();
        assert_eq!(given.file.size, 3);
        assert_eq!(
            f.compose.draft_attachment_contents(id).unwrap(),
            [
                (picked.clone(), b"hello".to_vec()),
                (given.clone(), b"hey".to_vec()),
            ]
        );

        let mut events = f.core.events();
        block_on(compose.detach(picked.id)).unwrap();
        assert_eq!(block_on(events.recv()), Ok(CoreEvent::DraftsChanged));
        let saved = block_on(compose.draft(id)).unwrap().unwrap();
        assert_eq!(saved.draft.attachments, [given]);

        let gone = block_on(compose.attach(id, path));
        assert!(matches!(gone, Err(CoreError::FileUnreadable(_))));
        block_on(compose.discard_draft(id)).unwrap();
        let file = picked.file;
        assert_eq!(
            block_on(compose.attach_bytes(id, file, Vec::new())),
            Err(CoreError::NotFound("draft"))
        );
    }

    #[test]
    fn files_added_together_stay_within_the_limit() {
        let f = Fixture::new();
        let compose = f.core.compose();
        let draft = Draft::new(AccountId::new(1));
        let id = block_on(compose.save_draft(None, draft)).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let sized = |name: &str, size| {
            let path = dir.path().join(name);
            let file = std::fs::File::create(&path).unwrap();
            file.set_len(size).unwrap();
            path
        };

        // Any two of these are too much.
        let big = sized("big.mov", MAX_ATTACHMENTS_SIZE - 10);
        let tasks = [(); 4].map(|()| compose.attach(id, big.clone()));
        let results = tasks.map(block_on);
        assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 1);
        let refused = |r: &&CoreResult<_>| **r == Err(CoreError::TooLarge);
        assert_eq!(results.iter().filter(refused).count(), 3);

        let over = block_on(compose.attach(id, sized("over.txt", 11)));
        assert_eq!(over, Err(CoreError::TooLarge));
        block_on(compose.attach(id, sized("fits.txt", 10))).unwrap();
        block_on(compose.attach(id, sized("empty.txt", 0))).unwrap();
        let saved = block_on(compose.draft(id)).unwrap().unwrap();
        assert_eq!(saved.draft.attachments.len(), 3);
        assert_eq!(saved.draft.attachments_size(), MAX_ATTACHMENTS_SIZE);
    }

    #[test]
    fn a_failed_send_keeps_the_draft_and_the_next_one_deletes_it() {
        let f = Fixture::new();
        let account = signed_in(&f);
        let compose = f.core.compose();
        let draft = Draft {
            to: Address::parse_list("bo@example.com"),
            bcc: Address::parse_list("dee@example.com"),
            subject: "Lunch".to_owned(),
            reply: Some(ReplyContext {
                thread_remote_id: Some("t1".to_owned()),
                in_reply_to: "<one@example.com>".to_owned(),
                references: vec!["<one@example.com>".to_owned()],
            }),
            ..Draft::new(account)
        };
        let id = block_on(compose.save_draft(None, draft.clone())).unwrap();

        let offline = CoreError::Network("offline".to_owned());
        f.mail_provider.expect_send(Err(offline.clone()));
        assert_eq!(block_on(compose.send(id)), Err(offline));
        assert_eq!(
            block_on(compose.draft(id)).unwrap().unwrap().draft,
            draft,
            "nothing is lost"
        );
        assert_eq!(f.compose.contacts(account), []);

        f.mail_provider.take_calls();
        let mut events = f.core.events();
        block_on(compose.send(id)).unwrap();
        assert_eq!(block_on(events.recv()), Ok(CoreEvent::DraftsChanged));
        let calls = f.mail_provider.take_calls();
        let [MailCall::Send(raw, thread)] = calls.as_slice() else {
            panic!("not one send: {calls:?}");
        };
        let raw = String::from_utf8_lossy(raw);
        assert!(raw.contains("From: \"Ada\" <ada@example.com>"), "{raw}");
        assert!(raw.contains("Bcc: <dee@example.com>"), "{raw}");
        assert_eq!(thread.as_deref(), Some("t1"));
        assert_eq!(block_on(compose.draft(id)), Ok(None));
        let contacts = f.compose.contacts(account);
        assert_eq!(contacts.len(), 1, "sync counts the others");
        assert_eq!(contacts[0].address.email, "dee@example.com");
        assert_eq!(contacts[0].sent_count, 1);

        assert_eq!(
            block_on(compose.send(id)),
            Err(CoreError::NotFound("draft"))
        );
    }

    #[test]
    fn a_draft_is_sent_with_its_files_or_not_at_all() {
        let f = Fixture::new();
        let account = signed_in(&f);
        let compose = f.core.compose();
        let draft = Draft {
            to: Address::parse_list("bo@example.com"),
            subject: "Report".to_owned(),
            ..Draft::new(account)
        };
        let id = block_on(compose.save_draft(None, draft)).unwrap();
        let file = Attachment {
            name: "report.pdf".to_owned(),
            mime_type: "application/pdf".to_owned(),
            size: 0,
        };
        let attach = |content: &[u8]| {
            block_on(compose.attach_bytes(id, file.clone(), content.to_vec())).unwrap()
        };
        let lost = attach(b"lost");
        f.compose.lose_attachment(lost.id);
        assert_eq!(
            block_on(compose.send(id)),
            Err(CoreError::AttachmentMissing)
        );
        assert_eq!(f.mail_provider.take_calls(), []);
        assert!(block_on(compose.draft(id)).unwrap().is_some());

        block_on(compose.detach(lost.id)).unwrap();
        attach(b"%PDF one");
        attach(b"%PDF two");
        block_on(compose.send(id)).unwrap();
        let calls = f.mail_provider.take_calls();
        let [MailCall::Send(raw, None)] = calls.as_slice() else {
            panic!("not one send: {calls:?}");
        };
        let message = mail_parser::MessageParser::default().parse(raw).unwrap();
        let sent: Vec<_> = message
            .attachments()
            .map(|p| p.decoded().into_owned())
            .collect();
        assert_eq!(sent, [b"%PDF one", b"%PDF two"]);
        assert_eq!(block_on(compose.draft(id)), Ok(None));
    }

    fn one_message(f: &Fixture) -> (AccountId, NewMessage) {
        let account = signed_in(f);
        let mut message = message(&["INBOX"]);
        message.from_addr = "Bo <bo@example.com>".to_owned();
        message.to_addrs = "ada@example.com".to_owned();
        message.reply_headers.message_id = "<one@example.com>".to_owned();
        f.store(account, vec![message.clone()]);
        (account, message)
    }

    fn reply(f: &Fixture, message: Option<MessageId>) -> CoreResult<Draft> {
        let date = |_| "today".to_owned();
        let compose = f.core.compose();
        let answer = block_on(compose.reply(ThreadId::new(1), message, ReplyKind::Reply, date))?;
        assert_eq!(answer.carried.files, [], "only a forward carries files");
        Ok(answer.draft)
    }

    /// Stores a message's body with the files `a.pdf`, `logo.png` in its text, and `b.txt`.
    /// The provider has their content, which is their names.
    fn give_files(f: &Fixture, account: AccountId) {
        let names = ["a.pdf", "logo.png", "b.txt"];
        let files = (0..).zip(names).map(|(position, name)| MessageAttachment {
            position,
            file: Attachment::received(Some(name), "application/pdf", name.len()),
            inline: name == "logo.png",
        });
        let body = MessageBody {
            attachments: Some(files.collect()),
            ..MessageBody::default()
        };
        f.mail.set_body(account, "m1", &body).unwrap();
        let contents = names.map(|name| name.as_bytes().to_vec());
        f.mail_provider.set_files("m1", contents.to_vec());
    }

    fn forward(f: &Fixture) -> Answer {
        let date = |_| "today".to_owned();
        let compose = f.core.compose();
        block_on(compose.reply(ThreadId::new(1), None, ReplyKind::Forward, date)).unwrap()
    }

    #[test]
    fn a_forward_carries_the_files_that_are_not_in_the_text() {
        let f = Fixture::new();
        let (account, _) = one_message(&f);
        give_files(&f, account);
        reply(&f, None).unwrap();
        let Answer { draft, carried } = forward(&f);
        assert!(draft.attachments.is_empty());
        assert_eq!(f.mail_provider.take_calls(), [], "the list was stored");

        let compose = f.core.compose();
        let id = block_on(compose.save_draft(None, draft)).unwrap();
        let added = block_on(compose.attach_from_message(id, carried)).unwrap();
        let calls = f.mail_provider.take_calls();
        assert_eq!(calls, [MailCall::Attachments("m1".to_owned(), vec![0, 2])]);
        let stored = f.compose.draft_attachment_contents(id).unwrap();
        let contents: Vec<_> = stored
            .iter()
            .map(|(_, content)| content.as_slice())
            .collect();
        assert_eq!(contents, [b"a.pdf", b"b.txt"]);
        let files: Vec<_> = stored.into_iter().map(|(file, _)| file).collect();
        assert_eq!(added, files);
        assert_eq!(added[0].file.name, "a.pdf");
        assert_eq!(added[0].file.mime_type, "application/pdf");
    }

    #[test]
    fn a_forward_asks_for_files_that_are_not_listed_yet() {
        let f = Fixture::new();
        let (account, _) = one_message(&f);
        give_files(&f, account);
        let listed = f.mail.get_body(account, "m1").unwrap().unwrap();
        let unlisted = MessageBody {
            attachments: None,
            ..listed.clone()
        };
        f.mail.set_body(account, "m1", &unlisted).unwrap();
        f.mail_provider.set_body("m1", listed);
        assert_eq!(forward(&f).carried.files.len(), 2);
    }

    #[test]
    fn carried_files_are_added_together_or_not_at_all() {
        let f = Fixture::new();
        let (account, _) = one_message(&f);
        give_files(&f, account);
        let Answer { draft, carried } = forward(&f);
        let compose = f.core.compose();
        let id = block_on(compose.save_draft(None, draft)).unwrap();
        let add =
            |carried: &CarriedFiles| block_on(compose.attach_from_message(id, carried.clone()));
        let on_draft = || {
            block_on(compose.draft(id))
                .unwrap()
                .unwrap()
                .draft
                .attachments
        };

        let mut big = carried.clone();
        big.files[0].file.size = i64::try_from(MAX_ATTACHMENTS_SIZE).unwrap();
        assert_eq!(add(&big), Err(CoreError::TooLarge));
        assert_eq!(f.mail_provider.take_calls(), [], "it was not downloaded");

        f.mail_provider.set_files("m1", vec![b"a.pdf".to_vec()]);
        assert_eq!(add(&carried), Err(CoreError::NotFound("attachment")));
        assert_eq!(on_draft(), []);

        give_files(&f, account);
        f.compose.refuse_attachments_after(Some(1));
        assert!(matches!(add(&carried), Err(CoreError::Storage(_))));
        assert_eq!(on_draft(), [], "the first one was taken back");
        f.compose.refuse_attachments_after(None);

        // What is on the draft already counts too.
        let file = carried.files[0].file.clone();
        let size = usize::try_from(MAX_ATTACHMENTS_SIZE).unwrap() - 9;
        let own = block_on(compose.attach_bytes(id, file, vec![0; size])).unwrap();
        assert_eq!(add(&carried), Err(CoreError::TooLarge));
        assert_eq!(on_draft().len(), 1);
        block_on(compose.detach(own.id)).unwrap();
        assert_eq!(add(&carried).unwrap().len(), 2);

        block_on(compose.discard_draft(id)).unwrap();
        assert_eq!(add(&carried), Err(CoreError::NotFound("draft")));
    }

    #[test]
    fn a_reply_answers_the_newest_message_or_the_chosen_one() {
        let f = Fixture::new();
        let (account, first) = one_message(&f);
        let second = NewMessage {
            remote_id: "m2".to_owned(),
            from_addr: "cy@example.com".to_owned(),
            date: Timestamp::from_millis(8),
            ..first
        };
        f.store(account, vec![second]);
        for id in ["m1", "m2"] {
            let body = MessageBody {
                text: format!("Text of {id}"),
                ..MessageBody::default()
            };
            f.mail.set_body(account, id, &body).unwrap();
        }

        let newest = reply(&f, None).unwrap();
        assert_eq!(newest.account, account);
        assert_eq!(newest.to, Address::parse_list("cy@example.com"));
        let text = newest.body.plain_text();
        assert_eq!(text, "\n\nOn today, cy@example.com wrote:\nText of m2");
        assert_eq!(newest.reply.unwrap().in_reply_to, "<one@example.com>");

        let chosen = reply(&f, Some(MessageId::new(1))).unwrap();
        assert_eq!(chosen.to, Address::parse_list("Bo <bo@example.com>"));
        assert_eq!(f.mail_provider.take_calls(), [], "all of it was stored");

        let unknown = reply(&f, Some(MessageId::new(9)));
        assert_eq!(unknown, Err(CoreError::NotFound("message")));
    }

    #[test]
    fn missing_headers_and_body_are_downloaded_once() {
        let f = Fixture::new();
        let (_, message) = one_message(&f);
        f.mail.forget_reply_headers();
        f.mail_provider.set_messages(vec![message]);
        f.mail_provider.set_body("m1", MessageBody::default());

        for _ in 0..2 {
            let context = reply(&f, None).unwrap().reply.unwrap();
            assert_eq!(context.in_reply_to, "<one@example.com>");
        }
        assert_eq!(
            f.mail_provider.take_calls(),
            [
                MailCall::Fetch(vec!["m1".to_owned()]),
                MailCall::Body("m1".to_owned())
            ]
        );
    }

    #[test]
    fn a_message_deleted_at_the_provider_cannot_be_answered() {
        let f = Fixture::new();
        one_message(&f);
        f.mail.forget_reply_headers();
        assert!(matches!(reply(&f, None), Err(CoreError::NotFound(_))));
    }

    #[test]
    fn changing_signatures_tells_listeners() {
        let fixture = Fixture::new();
        let compose = fixture.core.compose();
        let account = AccountId::new(1);
        let mut events = fixture.core.events();
        let mut changed = || {
            let event = block_on(events.recv());
            assert_eq!(event, Ok(CoreEvent::SignaturesChanged));
            block_on(compose.signatures()).unwrap()
        };

        let body = RichDoc::from_plain_text("Sam Lee");
        let id = block_on(compose.add_signature(account, "Work".to_owned(), body.clone())).unwrap();
        let listed = changed();
        assert_eq!(listed[0].body, body);
        assert!(listed[0].default_new && listed[0].default_reply);

        block_on(compose.set_default_signature(account, MessageKind::Reply, None)).unwrap();
        let listed = changed();
        assert!(listed[0].is_default(MessageKind::New));
        assert!(!listed[0].is_default(MessageKind::Reply));

        block_on(compose.update_signature(id, "Office".to_owned(), body.clone())).unwrap();
        assert_eq!(changed()[0].name, "Office");

        block_on(compose.delete_signature(id)).unwrap();
        assert_eq!(changed(), []);
        assert_eq!(
            block_on(compose.update_signature(id, "Office".to_owned(), body)),
            Err(CoreError::NotFound("signature"))
        );
    }

    #[test]
    fn the_provider_signature_is_read_but_not_stored() {
        let fixture = Fixture::new();
        let account = signed_in(&fixture);
        let compose = fixture.core.compose();
        assert_eq!(block_on(compose.provider_signature(account)), Ok(None));
        fixture.mail_provider.set_signature("<b>Sam</b>");
        assert_eq!(
            block_on(compose.provider_signature(account)),
            Ok(Some("<b>Sam</b>".to_owned()))
        );
        assert_eq!(block_on(compose.signatures()), Ok(Vec::new()));
    }

    #[test]
    fn a_blank_query_finds_no_contacts() {
        let fixture = Fixture::new();
        let compose = fixture.core.compose();
        let found = block_on(compose.contacts(AccountId::new(1), "  ".to_owned(), 6));
        assert_eq!(found, Ok(Vec::new()));
    }
}
