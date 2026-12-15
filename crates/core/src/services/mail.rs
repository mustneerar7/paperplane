//! Reads stored mail, and downloads message bodies the first time they are opened.

use std::cmp::Reverse;

use crate::Inner;
use crate::model::{AccountId, MessageBody, SystemLabel, Thread, ThreadId, ThreadSummary};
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

    /// The newest inbox threads of all accounts together, newest first.
    pub fn inbox(&self, limit: u32) -> CoreTask<Vec<ThreadSummary>> {
        let accounts = self.inner.accounts.clone();
        let mail = self.inner.mail.clone();
        self.inner.runtime.spawn_blocking(move || {
            let mut threads = vec![];
            for account in accounts.list()? {
                let labels = mail.list_labels(account.id)?;
                let inbox = labels
                    .iter()
                    .find(|l| l.remote_id == SystemLabel::Inbox.remote_id());
                if let Some(inbox) = inbox {
                    threads.extend(mail.list_threads(account.id, inbox.id, limit, None)?);
                }
            }
            threads.sort_by_key(|t| Reverse(t.last_message_at));
            threads.truncate(usize::try_from(limit).unwrap_or(usize::MAX));
            Ok(threads)
        })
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
    fn the_inbox_lists_only_inbox_threads_newest_first() {
        let f = Fixture::new();
        let account = signed_in(&f);
        f.mail
            .replace_labels(
                account,
                &[NewLabel {
                    remote_id: "INBOX".to_owned(),
                    name: "INBOX".to_owned(),
                    kind: LabelKind::System,
                    unread_count: 0,
                }],
            )
            .unwrap();
        let mut messages = mailbox(6);
        messages.reverse();
        f.store(account, messages);

        let subjects = |limit| -> Vec<String> {
            let threads = block_on(f.core.mail().inbox(limit)).unwrap();
            threads.into_iter().map(|t| t.subject).collect()
        };
        assert_eq!(subjects(10), ["subject 0", "subject 2", "subject 4"]);
        assert_eq!(subjects(2), ["subject 0", "subject 2"]);
    }
}
