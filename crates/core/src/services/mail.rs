//! Reads stored mail, and downloads message bodies the first time they are opened.

use crate::Inner;
use crate::model::{
    AccountId, Label, LabelId, MessageBody, Thread, ThreadCursor, ThreadId, ThreadSummary,
};
use crate::runtime::{CoreTask, blocking};
use crate::services::SyncService;

#[derive(Debug, Clone, Copy)]
pub struct MailService<'a> {
    inner: &'a Inner,
}

impl<'a> MailService<'a> {
    pub(crate) fn new(inner: &'a Inner) -> Self {
        Self { inner }
    }

    /// The account's labels, without the ones that stay out of the sidebar.
    pub fn labels(&self, account: AccountId) -> CoreTask<Vec<Label>> {
        let mail = self.inner.mail.clone();
        self.inner.runtime.spawn_blocking(move || {
            let mut labels = mail.list_labels(account)?;
            labels.retain(Label::in_sidebar);
            Ok(labels)
        })
    }

    /// One page of a label's threads, newest first. `before` is where the last page ended.
    pub fn threads(
        &self,
        account: AccountId,
        label: LabelId,
        limit: u32,
        before: Option<ThreadCursor>,
    ) -> CoreTask<Vec<ThreadSummary>> {
        let mail = self.inner.mail.clone();
        self.inner
            .runtime
            .spawn_blocking(move || mail.list_threads(account, label, limit, before))
    }

    pub fn thread(&self, id: ThreadId) -> CoreTask<Option<Thread>> {
        let mail = self.inner.mail.clone();
        self.inner
            .runtime
            .spawn_blocking(move || mail.get_thread(id))
    }

    /// The body of the message with this remote id: the stored one, or else downloaded and
    /// stored. Fails with `CoreError::NotFound` if the message no longer exists.
    pub fn body(&self, account: AccountId, message: String) -> CoreTask<MessageBody> {
        let mail = self.inner.mail.clone();
        let sync = SyncService::new(self.inner).prepare(account);
        self.inner.runtime.spawn(async move {
            let id = message.clone();
            if let Some(body) = blocking(move || mail.get_body(account, &id)).await? {
                return Ok(body);
            }
            sync.await?.fetch_body(message).await
        })
    }
}

#[cfg(test)]
mod tests {
    use futures::executor::block_on;

    use super::*;
    use crate::error::CoreError;
    use crate::model::{LabelKind, NewLabel};
    use crate::ports::MailRepository;
    use crate::services::fixture::{Fixture, mailbox, signed_in};
    use crate::test_support::MailCall;

    fn body(text: &str) -> MessageBody {
        MessageBody {
            text: text.to_owned(),
            ..MessageBody::default()
        }
    }

    #[test]
    fn a_body_is_downloaded_once_then_read_from_storage() {
        let f = Fixture::new();
        let account = signed_in(&f);
        f.store(account, mailbox(1));
        f.mail_provider.set_messages(mailbox(1));
        f.mail_provider.set_body("m0", body("Hello"));

        for _ in 0..2 {
            let read = block_on(f.core.mail().body(account, "m0".to_owned()));
            assert_eq!(read, Ok(body("Hello")));
        }
        assert_eq!(
            f.mail_provider.take_calls(),
            [MailCall::Body("m0".to_owned())]
        );
    }

    #[test]
    fn the_body_of_a_deleted_message_is_not_found() {
        let f = Fixture::new();
        let account = signed_in(&f);
        f.store(account, mailbox(1));
        let read = block_on(f.core.mail().body(account, "m0".to_owned()));
        assert_eq!(read, Err(CoreError::NotFound("message")));
    }

    #[test]
    fn labels_and_pages_of_their_threads_can_be_read() {
        let f = Fixture::new();
        let account = signed_in(&f);
        let labels = ["INBOX", "CATEGORY_SOCIAL"].map(|id| NewLabel {
            remote_id: id.to_owned(),
            name: id.to_owned(),
            kind: LabelKind::System,
            unread_count: 0,
        });
        f.mail.replace_labels(account, &labels).unwrap();
        f.store(account, mailbox(6));

        let shown = block_on(f.core.mail().labels(account)).unwrap();
        assert_eq!(shown.len(), 1, "categories stay hidden");
        let page = |before| {
            let threads = f.core.mail().threads(account, shown[0].id, 2, before);
            block_on(threads).unwrap()
        };
        let subjects = |threads: &[ThreadSummary]| -> Vec<String> {
            threads.iter().map(|t| t.subject.clone()).collect()
        };
        let first = page(None);
        assert_eq!(subjects(&first), ["subject 0", "subject 2"]);
        let second = page(Some(first[1].cursor()));
        assert_eq!(subjects(&second), ["subject 4"]);
    }
}
