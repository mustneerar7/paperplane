//! Reads and changes mail, and downloads message bodies the first time they are opened.

use crate::Inner;
use crate::error::CoreError;
use crate::model::{
    AccountId, Label, LabelId, MessageAttachment, MessageBody, Thread, ThreadAction, ThreadCursor,
    ThreadId, ThreadSummary,
};
use crate::runtime::{CoreTask, blocking};
use crate::services::sync::SyncPorts;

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
        let sync = SyncPorts::new(self.inner);
        self.inner.runtime.spawn(sync.body(account, message))
    }

    /// The files of the message with this remote id. A message opened before Paperplane looked
    /// for files has no stored list, so it is downloaded once more, which can take a while.
    /// Its text does not wait for that: [`Self::body`] answers with what is stored.
    pub fn attachments(
        &self,
        account: AccountId,
        message: String,
    ) -> CoreTask<Vec<MessageAttachment>> {
        let sync = SyncPorts::new(self.inner);
        self.inner.runtime.spawn(sync.attachments(account, message))
    }

    /// Does `action` at the provider, and in storage once that worked. Storage never gets
    /// ahead, or a change that failed would show until the next full sync.
    pub fn change(&self, thread: ThreadId, action: ThreadAction) -> CoreTask<()> {
        let mail = self.inner.mail.clone();
        let sync = SyncPorts::new(self.inner);
        let scheduler = self.inner.scheduler.clone();
        self.inner.runtime.spawn(async move {
            let thread = blocking(move || mail.get_thread(thread))
                .await?
                .ok_or(CoreError::NotFound("thread"))?;
            let sync = sync.prepare(thread.account).await?;
            sync.change_thread(thread, action).await?;
            // For the unread counts, which only the provider knows.
            scheduler.refresh();
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use futures::executor::block_on;

    use super::*;
    use crate::error::AuthError;
    use crate::events::CoreEvent;
    use crate::model::{Attachment, LabelKind, NewLabel};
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
    fn a_body_stored_without_its_files_gets_them_when_asked() {
        let f = Fixture::new();
        let account = signed_in(&f);
        f.store(account, mailbox(1));
        f.mail.set_body(account, "m0", &body("Hello")).unwrap();
        let read = || block_on(f.core.mail().body(account, "m0".to_owned()));
        let files = || block_on(f.core.mail().attachments(account, "m0".to_owned()));

        assert_eq!(read(), Ok(body("Hello")));
        assert_eq!(f.mail_provider.take_calls(), [], "the text does not wait");

        // Nothing serves the message yet, and the text is still there after that.
        assert_eq!(files(), Err(CoreError::NotFound("message")));
        assert_eq!(read(), Ok(body("Hello")));

        let file = MessageAttachment {
            position: 0,
            file: Attachment::received(Some("a.pdf"), "application/pdf", 3),
            inline: false,
        };
        let whole = MessageBody {
            attachments: Some(vec![file.clone()]),
            ..body("Hello")
        };
        f.mail_provider.set_body("m0", whole.clone());
        f.mail_provider.take_calls();
        for _ in 0..2 {
            assert_eq!(files().as_deref(), Ok([file.clone()].as_slice()));
        }
        let calls = f.mail_provider.take_calls();
        assert_eq!(calls, [MailCall::Body("m0".to_owned())], "downloaded once");
        assert_eq!(read(), Ok(whole));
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
    fn an_action_is_stored_once_the_provider_did_it() {
        let f = Fixture::new();
        let account = signed_in(&f);
        f.store(account, mailbox(1));
        let labels = || f.mail.messages(account)[0].label_remote_ids.clone();
        let thread = ThreadId::new(1);

        f.mail_provider
            .expect_change(Err(AuthError::MissingScope.into()));
        let refused = block_on(f.core.mail().change(thread, ThreadAction::Archive));
        assert_eq!(refused, Err(AuthError::MissingScope.into()));
        assert_eq!(labels(), ["INBOX"]);

        f.mail_provider.take_calls();
        let mut events = f.core.events();
        block_on(f.core.mail().change(thread, ThreadAction::Archive)).unwrap();
        assert!(labels().is_empty());
        assert_eq!(block_on(events.recv()), Ok(CoreEvent::MailChanged(account)));
        let call = MailCall::Change("t0".to_owned(), "m0".to_owned(), ThreadAction::Archive);
        assert_eq!(f.mail_provider.take_calls(), [call]);

        let unknown = block_on(f.core.mail().change(ThreadId::new(9), ThreadAction::Star));
        assert_eq!(unknown, Err(CoreError::NotFound("thread")));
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
