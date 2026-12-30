//! Reads and changes mail, and downloads message bodies the first time they are opened, and the
//! files in them when the user wants one.

use std::path::PathBuf;

use crate::Inner;
use crate::error::{CoreError, CoreResult};
use crate::model::{
    AccountId, Label, LabelColor, LabelId, MessageAttachment, MessageBody, Thread, ThreadAction,
    ThreadCursor, ThreadId, ThreadSummary,
};
use crate::received::{self, OpenedFiles};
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

    /// One page of the account's stored threads with every word of `query` in their subject,
    /// newest first. Trash and Spam are left out, and a query without words finds nothing.
    pub fn search(
        &self,
        account: AccountId,
        query: String,
        limit: u32,
        before: Option<ThreadCursor>,
    ) -> CoreTask<Vec<ThreadSummary>> {
        let mail = self.inner.mail.clone();
        self.inner
            .runtime
            .spawn_blocking(move || mail.search_threads(account, &query, limit, before))
    }

    /// Downloads the next page of the label's mail, older than any stored, for when
    /// [`Self::threads`] has run out. Returns whether there may be more after it.
    pub fn fetch_older(&self, account: AccountId, label: LabelId) -> CoreTask<bool> {
        let mail = self.inner.mail.clone();
        let sync = SyncPorts::new(self.inner);
        self.inner.runtime.spawn(async move {
            let label = blocking(move || mail.list_labels(account))
                .await?
                .into_iter()
                .find(|l| l.id == label)
                .ok_or(CoreError::NotFound("label"))?;
            sync.prepare(account).await?.fetch_older(label).await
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

    /// Puts a copy of one file where another app can open it, and returns its path. The copy is
    /// read-only and only lasts until the next start. Open it only if
    /// [`Attachment::may_open`](crate::Attachment::may_open) says so, and otherwise show it in
    /// its folder.
    pub fn open_attachment(
        &self,
        account: AccountId,
        message: String,
        position: u32,
    ) -> CoreTask<PathBuf> {
        let files = self.files(account, message);
        self.inner.runtime.spawn(files.open(position))
    }

    /// Saves files into a folder, next to what is there: a name that is taken gets a number.
    /// Returns the paths in the order of `positions`. If one fails, none is left there.
    pub fn save_attachments(
        &self,
        account: AccountId,
        message: String,
        positions: Vec<u32>,
        folder: PathBuf,
    ) -> CoreTask<Vec<PathBuf>> {
        let files = self.files(account, message);
        self.inner.runtime.spawn(files.save(positions, folder))
    }

    /// Saves one file at the path the user chose, in place of any file there.
    pub fn save_attachment_as(
        &self,
        account: AccountId,
        message: String,
        position: u32,
        path: PathBuf,
    ) -> CoreTask<()> {
        let files = self.files(account, message);
        self.inner.runtime.spawn(files.save_as(position, path))
    }

    pub(super) fn files(&self, account: AccountId, message: String) -> MessageFiles {
        MessageFiles {
            sync: SyncPorts::new(self.inner),
            opened: self.inner.opened_files.clone(),
            account,
            message,
        }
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

    /// Makes a label of the user's own, at the provider and then in storage. A name that only
    /// differs in case from one of the account's labels is taken already.
    pub fn create_label(
        &self,
        account: AccountId,
        name: String,
        color: Option<LabelColor>,
    ) -> CoreTask<Label> {
        let mail = self.inner.mail.clone();
        let sync = SyncPorts::new(self.inner);
        self.inner.runtime.spawn(async move {
            let name = name.trim().to_owned();
            if name.is_empty() {
                return Err(CoreError::Refused("a label needs a name".to_owned()));
            }
            let wanted = name.clone();
            let taken = blocking(move || {
                let labels = mail.list_labels(account)?;
                CoreResult::Ok(labels.iter().any(|l| l.name.eq_ignore_ascii_case(&wanted)))
            })
            .await?;
            if taken {
                return Err(CoreError::AlreadyExists(name));
            }
            sync.prepare(account).await?.create_label(name, color).await
        })
    }

    /// Renames one of the user's own labels and gives it `color`, at the provider and then in
    /// storage. Its name is checked as [`MailService::create_label`] checks a new one's.
    pub fn update_label(
        &self,
        account: AccountId,
        label: LabelId,
        name: String,
        color: Option<LabelColor>,
    ) -> CoreTask<Label> {
        let mail = self.inner.mail.clone();
        let sync = SyncPorts::new(self.inner);
        self.inner.runtime.spawn(async move {
            let name = name.trim().to_owned();
            if name.is_empty() {
                return Err(CoreError::Refused("a label needs a name".to_owned()));
            }
            let wanted = name.clone();
            let (label, taken) = blocking(move || {
                let labels = mail.list_labels(account)?;
                let taken = labels
                    .iter()
                    .any(|l| l.id != label && l.name.eq_ignore_ascii_case(&wanted));
                let label = own_label(labels, label)?;
                CoreResult::Ok((label, taken))
            })
            .await?;
            if taken {
                return Err(CoreError::AlreadyExists(name));
            }
            let sync = sync.prepare(account).await?;
            sync.update_label(label, name, color).await
        })
    }

    /// Deletes one of the user's own labels, at the provider and then in storage. Its mail stays.
    pub fn delete_label(&self, account: AccountId, label: LabelId) -> CoreTask<()> {
        let mail = self.inner.mail.clone();
        let sync = SyncPorts::new(self.inner);
        self.inner.runtime.spawn(async move {
            let label = blocking(move || own_label(mail.list_labels(account)?, label)).await?;
            sync.prepare(account).await?.delete_label(label).await
        })
    }

    /// Puts `label` on the thread, or takes it off, at the provider and then in storage, as
    /// [`MailService::change`] does.
    pub fn label(&self, thread: ThreadId, label: LabelId, on: bool) -> CoreTask<()> {
        let mail = self.inner.mail.clone();
        let sync = SyncPorts::new(self.inner);
        let scheduler = self.inner.scheduler.clone();
        self.inner.runtime.spawn(async move {
            let (thread, label) = blocking(move || {
                let thread = mail
                    .get_thread(thread)?
                    .ok_or(CoreError::NotFound("thread"))?;
                let label = mail
                    .list_labels(thread.account)?
                    .into_iter()
                    .find(|l| l.id == label)
                    .ok_or(CoreError::NotFound("label"))?;
                Ok((thread, label))
            })
            .await?;
            let sync = sync.prepare(thread.account).await?;
            sync.label_thread(thread, label, on).await?;
            scheduler.refresh();
            Ok(())
        })
    }
}

// One of the account's labels that the user made, which they may change.
fn own_label(labels: Vec<Label>, id: LabelId) -> CoreResult<Label> {
    let label = labels
        .into_iter()
        .find(|l| l.id == id)
        .ok_or(CoreError::NotFound("label"))?;
    if label.system().is_some() {
        return Err(CoreError::Refused(format!("{} is Gmail's own", label.name)));
    }
    Ok(label)
}

/// The files of one message, for tasks that put them on disk.
pub(super) struct MessageFiles {
    sync: SyncPorts,
    opened: Option<OpenedFiles>,
    account: AccountId,
    message: String,
}

impl MessageFiles {
    async fn open(self, position: u32) -> CoreResult<PathBuf> {
        let opened = self
            .opened
            .clone()
            .ok_or_else(|| CoreError::FileNotSaved("no folder for opened files".to_owned()))?;
        let file = self.pick(&[position]).await?.remove(0);
        let (cache, account, message) = (opened.clone(), self.account, self.message.clone());
        let wanted = file.clone();
        let found = blocking(move || cache.find(account, &message, &wanted)).await?;
        if let Some(path) = found {
            return Ok(path);
        }
        let content = self.download(std::slice::from_ref(&file)).await?.remove(0);
        let message = self.message;
        blocking(move || opened.add(account, &message, &file, &content)).await
    }

    async fn save(self, positions: Vec<u32>, folder: PathBuf) -> CoreResult<Vec<PathBuf>> {
        let files = self.pick(&positions).await?;
        let contents = self.contents(&files).await?;
        blocking(move || {
            let mut saved = Vec::new();
            for (file, content) in files.iter().zip(contents) {
                match received::save_new(&folder, &file.file.name, &content) {
                    Ok(path) => saved.push(path),
                    Err(error) => {
                        // Trying again would otherwise save these twice.
                        for path in saved {
                            let _ = std::fs::remove_file(path);
                        }
                        return Err(error);
                    }
                }
            }
            Ok(saved)
        })
        .await
    }

    async fn save_as(self, position: u32, path: PathBuf) -> CoreResult<()> {
        let files = self.pick(&[position]).await?;
        let content = self.contents(&files).await?.remove(0);
        blocking(move || received::save_over(&path, &content)).await
    }

    /// What is stored about the files at these positions, in the same order.
    async fn pick(&self, positions: &[u32]) -> CoreResult<Vec<MessageAttachment>> {
        let sync = self.sync.clone();
        let files = sync.attachments(self.account, self.message.clone()).await?;
        let find = |position: &u32| files.iter().find(|f| f.position == *position).cloned();
        let picked: Option<_> = positions.iter().map(find).collect();
        picked.ok_or(CoreError::NotFound("attachment"))
    }

    /// The content of each file, from the copies already opened if they are all there.
    pub(super) async fn contents(&self, files: &[MessageAttachment]) -> CoreResult<Vec<Vec<u8>>> {
        if let Some(opened) = self.opened.clone() {
            let (account, message, files) = (self.account, self.message.clone(), files.to_vec());
            let read = move || {
                let read = |file| std::fs::read(opened.find(account, &message, file).ok()??).ok();
                Ok(files.iter().map(read).collect::<Option<_>>())
            };
            if let Some(contents) = blocking(read).await? {
                return Ok(contents);
            }
        }
        self.download(files).await
    }

    async fn download(&self, files: &[MessageAttachment]) -> CoreResult<Vec<Vec<u8>>> {
        let sync = self.sync.clone().prepare(self.account).await?;
        let positions = files.iter().map(|file| file.position).collect();
        let contents = sync
            .fetch_attachments(self.message.clone(), positions)
            .await?;
        let sizes = files.iter().map(|file| file.file.size);
        // The stored list could come from a version that counted the files differently, and then
        // this would be another file under the wrong name.
        if !contents
            .iter()
            .map(|content| i64::try_from(content.len()).unwrap_or(i64::MAX))
            .eq(sizes)
        {
            tracing::warn!("a message's files are not the ones listed for it");
            return Err(CoreError::NotFound("attachment"));
        }
        Ok(contents)
    }
}

#[cfg(test)]
mod tests {
    use futures::executor::block_on;

    use super::*;
    use crate::error::AuthError;
    use crate::events::CoreEvent;
    use crate::model::{Attachment, LabelKind, NewLabel, SystemLabel};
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
    fn search_finds_stored_titles_a_page_at_a_time_without_the_provider() {
        let f = Fixture::new();
        let account = signed_in(&f);
        let mut messages = mailbox(4);
        for (message, subject) in messages.iter_mut().zip([
            "March invoice",
            "Invoice for March",
            "Invoice for May",
            "march INVOICE",
        ]) {
            message.subject = subject.to_owned();
        }
        messages[3].label_remote_ids = vec![SystemLabel::Trash.remote_id().to_owned()];
        f.store(account, messages);
        f.mail_provider.take_calls();
        let search = |query: &str, limit, before| {
            block_on(
                f.core
                    .mail()
                    .search(account, query.to_owned(), limit, before),
            )
            .unwrap()
        };

        let all = search("invoice march", 10, None);
        assert_eq!(all.len(), 2);
        let first = search("invoice march", 1, None);
        let second = search("invoice march", 1, Some(first[0].cursor()));
        assert_eq!([first, second].concat(), all);
        assert_eq!(search("  ", 10, None), []);
        assert_eq!(f.mail_provider.take_calls(), []);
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

    /// A message with the files `a.pdf` and `b.txt` at the provider, whose list is stored.
    fn with_files(f: &Fixture) -> AccountId {
        let account = signed_in(f);
        f.store(account, mailbox(1));
        let files = [("a.pdf", "application/pdf"), ("b.txt", "text/plain")];
        let files = (0..).zip(files).map(|(position, (name, mime_type))| {
            let file = Attachment::received(Some(name), mime_type, 3);
            MessageAttachment {
                position,
                file,
                inline: false,
            }
        });
        let body = MessageBody {
            attachments: Some(files.collect()),
            ..body("Hello")
        };
        f.mail.set_body(account, "m0", &body).unwrap();
        f.mail_provider
            .set_files("m0", vec![b"PDF".to_vec(), b"TXT".to_vec()]);
        account
    }

    fn downloaded(positions: &[u32]) -> MailCall {
        MailCall::Attachments("m0".to_owned(), positions.to_vec())
    }

    #[test]
    fn an_opened_file_is_kept_read_only_until_its_account_signs_out() {
        let f = Fixture::new();
        let account = with_files(&f);
        let open = |position| {
            let mail = f.core.mail();
            block_on(mail.open_attachment(account, "m0".to_owned(), position))
        };
        let path = open(1).unwrap();
        assert!(path.ends_with(format!("opened/{}/m0/1/b.txt", account.get())));
        assert_eq!(std::fs::read(&path).unwrap(), b"TXT");
        assert!(path.metadata().unwrap().permissions().readonly());
        assert_eq!(open(1), Ok(path.clone()));
        assert_eq!(f.mail_provider.take_calls(), [downloaded(&[1])]);
        assert_eq!(open(2), Err(CoreError::NotFound("attachment")));

        // Half a copy is downloaded again.
        std::fs::remove_file(&path).unwrap();
        std::fs::write(&path, "T").unwrap();
        assert_eq!(open(1), Ok(path.clone()));
        assert_eq!(std::fs::read(&path).unwrap(), b"TXT");

        block_on(f.core.accounts().sign_out(account)).unwrap();
        assert!(!path.exists());
    }

    #[test]
    fn saving_several_files_downloads_the_message_once() {
        let f = Fixture::new();
        let account = with_files(&f);
        let folder = f.folder.path().to_path_buf();
        let save = || {
            let (message, folder) = ("m0".to_owned(), folder.clone());
            let mail = f.core.mail();
            block_on(mail.save_attachments(account, message, vec![1, 0], folder))
        };
        let paths = |names: [&str; 2]| names.map(|name| folder.join(name)).to_vec();
        assert_eq!(save(), Ok(paths(["b.txt", "a.pdf"])));
        assert_eq!(f.mail_provider.take_calls(), [downloaded(&[1, 0])]);
        assert_eq!(save(), Ok(paths(["b 2.txt", "a 2.pdf"])));
        assert_eq!(std::fs::read(folder.join("a 2.pdf")).unwrap(), b"PDF");
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 4);
    }

    #[test]
    fn if_one_file_cannot_be_saved_the_others_are_taken_back() {
        let f = Fixture::new();
        let account = with_files(&f);
        let mut body = f.mail.get_body(account, "m0").unwrap().unwrap();
        // No cleaned name looks like this, and the disk is hard to fill.
        let files = body.attachments.as_mut().unwrap();
        files[1].file.name = "no/folder.txt".to_owned();
        f.mail.set_body(account, "m0", &body).unwrap();
        let folder = f.folder.path().to_path_buf();
        std::fs::write(folder.join("a.pdf"), "mine").unwrap();

        let mail = f.core.mail();
        let save = mail.save_attachments(account, "m0".to_owned(), vec![0, 1], folder.clone());
        assert!(matches!(block_on(save), Err(CoreError::FileNotSaved(_))));
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);
        assert_eq!(std::fs::read(folder.join("a.pdf")).unwrap(), b"mine");
    }

    #[test]
    fn an_opened_file_is_saved_without_another_download() {
        let f = Fixture::new();
        let account = with_files(&f);
        let mail = f.core.mail();
        block_on(mail.open_attachment(account, "m0".to_owned(), 0)).unwrap();
        f.mail_provider.take_calls();
        let path = f.folder.path().join("mine.pdf");
        std::fs::write(&path, "old").unwrap();
        block_on(mail.save_attachment_as(account, "m0".to_owned(), 0, path.clone())).unwrap();
        assert_eq!(f.mail_provider.take_calls(), []);
        assert_eq!(std::fs::read(&path).unwrap(), b"PDF");
        assert!(!path.metadata().unwrap().permissions().readonly());
    }

    #[test]
    fn a_failed_download_or_another_file_saves_nothing() {
        let f = Fixture::new();
        let account = with_files(&f);
        let folder = f.folder.path();
        let save = || {
            let path = folder.join("a.pdf");
            let mail = f.core.mail();
            block_on(mail.save_attachment_as(account, "m0".to_owned(), 0, path))
        };
        f.mail_provider.set_files("m0", vec![b"other".to_vec()]);
        assert_eq!(save(), Err(CoreError::NotFound("attachment")));
        f.mail_provider.set_files("m0", vec![]);
        assert_eq!(save(), Err(CoreError::NotFound("attachment")));
        assert_eq!(std::fs::read_dir(folder).unwrap().count(), 0);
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
    fn a_new_label_is_stored_unless_its_name_is_taken() {
        let f = Fixture::new();
        let account = signed_in(&f);
        let mut events = f.core.events();
        let color = Some(LabelColor::PALETTE[3]);
        let made = block_on(
            f.core
                .mail()
                .create_label(account, "  Trips ".to_owned(), color),
        );
        let made = made.unwrap();
        assert_eq!((made.name.as_str(), made.kind), ("Trips", LabelKind::User));
        assert_eq!(made.color.as_deref(), Some("#16a766"));
        assert_eq!(f.mail.list_labels(account).unwrap(), [made]);
        assert_eq!(block_on(events.recv()), Ok(CoreEvent::MailChanged(account)));
        let call = MailCall::CreateLabel("Trips".to_owned(), color);
        assert_eq!(f.mail_provider.take_calls(), [call]);

        let again = block_on(
            f.core
                .mail()
                .create_label(account, "trips".to_owned(), None),
        );
        assert_eq!(again, Err(CoreError::AlreadyExists("trips".to_owned())));
        let blank = block_on(f.core.mail().create_label(account, " ".to_owned(), None));
        assert!(matches!(blank, Err(CoreError::Refused(_))));
        assert!(
            f.mail_provider.take_calls().is_empty(),
            "neither reached the provider"
        );
    }

    #[test]
    fn a_label_of_the_users_own_is_changed_or_deleted_once_the_provider_did_it() {
        let f = Fixture::new();
        let account = signed_in(&f);
        let label = |remote_id: &str, name: &str, kind| NewLabel {
            remote_id: remote_id.to_owned(),
            name: name.to_owned(),
            kind,
            unread_count: 3,
            color: None,
        };
        let labels = [
            label("INBOX", "INBOX", LabelKind::System),
            label("Label_7", "Receipts", LabelKind::User),
            label("Label_8", "Trips", LabelKind::User),
        ];
        f.mail.replace_labels(account, &labels).unwrap();
        let id = |remote_id: &str| {
            let labels = f.mail.list_labels(account).unwrap();
            labels
                .iter()
                .find(|l| l.remote_id == remote_id)
                .map(|l| l.id)
        };
        let (inbox, receipts) = (id("INBOX").unwrap(), id("Label_7").unwrap());
        f.store(account, mailbox(1));
        let mail = f.core.mail();
        let update = |label, name: &str, color| {
            block_on(mail.update_label(account, label, name.to_owned(), color))
        };

        let color = Some(LabelColor::PALETTE[5]);
        let changed = update(receipts, " Bills ", color).unwrap();
        assert_eq!((changed.id, changed.name.as_str()), (receipts, "Bills"));
        assert_eq!(changed.color.as_deref(), Some("#4a86e8"));
        assert_eq!(changed.unread_count, 3, "the unread count stays");
        let call = MailCall::UpdateLabel("Label_7".to_owned(), "Bills".to_owned(), color);
        assert_eq!(f.mail_provider.take_calls(), [call]);
        // Its own name in other letters is no clash.
        update(receipts, "BILLS", color).unwrap();
        f.mail_provider.take_calls();

        let taken = update(receipts, "trips", None);
        assert_eq!(taken, Err(CoreError::AlreadyExists("trips".to_owned())));
        assert!(matches!(
            update(receipts, " ", None),
            Err(CoreError::Refused(_))
        ));
        assert!(matches!(
            update(inbox, "Mine", None),
            Err(CoreError::Refused(_))
        ));
        assert!(matches!(
            block_on(mail.delete_label(account, inbox)),
            Err(CoreError::Refused(_))
        ));
        assert!(
            f.mail_provider.take_calls().is_empty(),
            "none reached the provider"
        );

        let thread = ThreadId::new(1);
        block_on(mail.label(thread, receipts, true)).unwrap();
        f.mail_provider.take_calls();
        let mut events = f.core.events();
        block_on(mail.delete_label(account, receipts)).unwrap();
        assert_eq!(id("Label_7"), None);
        assert_eq!(f.mail.messages(account)[0].label_remote_ids, ["INBOX"]);
        assert_eq!(block_on(events.recv()), Ok(CoreEvent::MailChanged(account)));
        let call = MailCall::DeleteLabel("Label_7".to_owned());
        assert_eq!(f.mail_provider.take_calls(), [call]);
        let gone = block_on(mail.delete_label(account, receipts));
        assert_eq!(gone, Err(CoreError::NotFound("label")));
    }

    #[test]
    fn a_label_is_put_on_and_taken_off_once_the_provider_did_it() {
        let f = Fixture::new();
        let account = signed_in(&f);
        let receipts = NewLabel {
            remote_id: "Label_7".to_owned(),
            name: "Receipts".to_owned(),
            kind: LabelKind::User,
            unread_count: 0,
            color: None,
        };
        f.mail.replace_labels(account, &[receipts]).unwrap();
        let label = f.mail.list_labels(account).unwrap()[0].id;
        f.store(account, mailbox(1));
        let thread = ThreadId::new(1);
        let labels = || f.mail.messages(account)[0].label_remote_ids.clone();

        f.mail_provider
            .expect_change(Err(AuthError::MissingScope.into()));
        let refused = block_on(f.core.mail().label(thread, label, true));
        assert_eq!(refused, Err(AuthError::MissingScope.into()));
        assert_eq!(labels(), ["INBOX"]);

        f.mail_provider.take_calls();
        block_on(f.core.mail().label(thread, label, true)).unwrap();
        assert_eq!(labels(), ["INBOX", "Label_7"]);
        let summary = block_on(f.core.mail().thread(thread))
            .unwrap()
            .unwrap()
            .summary;
        assert_eq!(summary.labels, [label]);
        block_on(f.core.mail().label(thread, label, false)).unwrap();
        assert_eq!(labels(), ["INBOX"]);
        let calls =
            [true, false].map(|on| MailCall::Label("t0".to_owned(), "Label_7".to_owned(), on));
        assert_eq!(f.mail_provider.take_calls(), calls);

        let unknown = block_on(f.core.mail().label(thread, LabelId::new(99), true));
        assert_eq!(unknown, Err(CoreError::NotFound("label")));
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
            color: None,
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
