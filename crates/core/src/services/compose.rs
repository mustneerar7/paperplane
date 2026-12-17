//! Saves and loads drafts, and finds contacts for autocomplete. Sending comes in a later step.

use crate::Inner;
use crate::model::{
    AccountId, Address, Contact, ContactUse, Draft, DraftId, NewMessage, SavedDraft, SystemLabel,
};
use crate::runtime::CoreTask;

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

/// Who a synced message says the user has mail with: the people the user sent it to, or else
/// its sender. Drafts count for no one, since nothing was sent yet.
pub(crate) fn contact_uses(message: &NewMessage) -> Vec<ContactUse> {
    let has = |label: SystemLabel| {
        message
            .label_remote_ids
            .iter()
            .any(|id| id == label.remote_id())
    };
    if has(SystemLabel::Draft) {
        return Vec::new();
    }
    let sent = has(SystemLabel::Sent);
    let addresses = if sent {
        let mut addresses = Address::parse_list(&message.to_addrs);
        addresses.extend(Address::parse_list(&message.reply_headers.cc_addrs));
        addresses
    } else {
        Address::parse_list(&message.from_addr)
    };
    addresses
        .into_iter()
        .filter(Address::is_valid)
        .map(|address| ContactUse {
            address,
            sent,
            at: message.date,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use futures::executor::block_on;

    use super::*;
    use crate::model::{ReplyHeaders, RichDoc, Timestamp};
    use crate::services::fixture::Fixture;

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
    fn a_blank_query_finds_no_contacts() {
        let fixture = Fixture::new();
        let compose = fixture.core.compose();
        let found = block_on(compose.contacts(AccountId::new(1), "  ".to_owned(), 6));
        assert_eq!(found, Ok(Vec::new()));
    }
}
