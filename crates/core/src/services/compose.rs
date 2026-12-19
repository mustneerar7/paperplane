//! Saves, loads and sends drafts, keeps signatures, and finds contacts for autocomplete.

use crate::Inner;
use crate::error::{CoreError, CoreResult};
use crate::events::CoreEvent;
use crate::mime;
use crate::model::{
    AccountId, Contact, ContactUse, Draft, DraftId, MessageKind, NewMessage, RichDoc, SavedDraft,
    Signature, SignatureId, Timestamp,
};
use crate::ports::ComposeRepository;
use crate::runtime::{CoreTask, blocking};
use crate::services::SyncService;
use crate::services::sync::SyncPorts;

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
        let compose = self.inner.compose.clone();
        self.inner
            .runtime
            .spawn_blocking(move || compose.save_draft(id, &draft))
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
        let compose = self.inner.compose.clone();
        self.inner
            .runtime
            .spawn_blocking(move || compose.delete_draft(id))
    }

    /// Sends the stored draft and then deletes it. When it fails, the draft is still there to
    /// send again.
    pub fn send(&self, id: DraftId) -> CoreTask<()> {
        let compose = self.inner.compose.clone();
        let sync = SyncPorts::new(self.inner);
        let scheduler = self.inner.scheduler.clone();
        self.inner.runtime.spawn(async move {
            let (drafts, accounts) = (compose.clone(), sync.accounts.clone());
            let (draft, sender) = blocking(move || {
                let draft = drafts.get_draft(id)?.ok_or(CoreError::NotFound("draft"))?;
                let sender = accounts
                    .get(draft.draft.account)?
                    .ok_or(CoreError::NotFound("account"))?;
                Ok((draft.draft, sender))
            })
            .await?;

            let now = Timestamp::now();
            let raw = mime::build(&draft, &sender, now);
            let size = raw.len();
            let thread = draft.reply.as_ref().map(|r| r.thread_remote_id.clone());
            sync.prepare(sender.id).await?.send(raw, thread).await?;
            tracing::info!(account = sender.id.get(), size, "sent a message");

            // It is out, so from here on nothing may look like a failed send.
            let stored = blocking(move || {
                compose.delete_draft(id)?;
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
        let compose = self.inner.compose.clone();
        let bus = self.inner.bus.clone();
        self.inner.runtime.spawn_blocking(move || {
            let result = change(&*compose)?;
            bus.emit(CoreEvent::SignaturesChanged);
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
    use crate::model::{Address, ReplyContext, ReplyHeaders};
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

        let id = block_on(compose.save_draft(None, draft.clone())).unwrap();
        draft.to = Address::parse_list("ana@example.com");
        assert_eq!(
            block_on(compose.save_draft(Some(id), draft.clone())),
            Ok(id)
        );

        let saved = block_on(compose.draft(id)).unwrap().unwrap();
        assert_eq!(saved.draft, draft);
        assert_eq!(block_on(compose.drafts(account)).unwrap().len(), 1);

        block_on(compose.discard_draft(id)).unwrap();
        assert_eq!(block_on(compose.draft(id)), Ok(None));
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
                thread_remote_id: "t1".to_owned(),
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
        block_on(compose.send(id)).unwrap();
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
