//! The content of the files on drafts, kept in a folder beside the database.
//!
//! A file is written before its row in `draft_attachments` and deleted after it, so a crash
//! can only leave a file without a row, which [`DraftFiles::sweep`] deletes at the next start.
//! Each file has a random name, because SQLite gives the ids of deleted rows out again.

use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use diesel::prelude::*;

use crate::error::DbError;
use crate::schema::draft_attachments;

const FOLDER: &str = "attachments";

#[derive(Debug, Clone)]
pub(crate) enum DraftFiles {
    Folder(PathBuf),
    /// For in-memory databases.
    Memory(Arc<Mutex<HashMap<String, Vec<u8>>>>),
}

impl DraftFiles {
    pub(crate) fn beside(db_file: &Path) -> Self {
        Self::Folder(db_file.with_file_name(FOLDER))
    }

    pub(crate) fn in_memory() -> Self {
        Self::Memory(Arc::default())
    }

    /// Stores the content and returns the name to find it by.
    pub(crate) fn write(&self, content: &[u8]) -> Result<String, DbError> {
        let name = format!("{:032x}", fastrand::u128(..));
        match self {
            Self::Folder(folder) => {
                fs::create_dir_all(folder).map_err(DbError::AttachmentFile)?;
                let path = folder.join(&name);
                if let Err(error) = write_new(&path, content) {
                    // Half a file is of no use, and may be what filled the disk.
                    let _ = fs::remove_file(&path);
                    return Err(DbError::AttachmentFile(error));
                }
            }
            Self::Memory(files) => {
                lock(files).insert(name.clone(), content.to_vec());
            }
        }
        Ok(name)
    }

    pub(crate) fn read(&self, name: &str) -> Result<Vec<u8>, DbError> {
        let content = match self {
            Self::Folder(folder) => fs::read(folder.join(name)),
            Self::Memory(files) => lock(files)
                .get(name)
                .cloned()
                .ok_or_else(|| io::ErrorKind::NotFound.into()),
        };
        content.map_err(|error| match error.kind() {
            io::ErrorKind::NotFound => DbError::AttachmentMissing,
            _ => DbError::AttachmentFile(error),
        })
    }

    /// Deletes files whose rows are gone. One that cannot be deleted is left for the next
    /// [`Self::sweep`].
    pub(crate) fn remove(&self, names: &[String]) {
        for name in names {
            match self {
                Self::Folder(folder) => {
                    if let Err(error) = fs::remove_file(folder.join(name))
                        && error.kind() != io::ErrorKind::NotFound
                    {
                        tracing::warn!(%error, "could not delete the file of an attachment");
                    }
                }
                Self::Memory(files) => {
                    lock(files).remove(name);
                }
            }
        }
    }

    /// Deletes every file that no row names.
    pub(crate) fn sweep(&self, conn: &mut SqliteConnection) -> Result<(), DbError> {
        // Listed before the rows are read, so a file added in between is left alone.
        let stored = self.names().map_err(DbError::AttachmentFile)?;
        if stored.is_empty() {
            return Ok(());
        }
        let known: HashSet<String> = draft_attachments::table
            .select(draft_attachments::file)
            .load(conn)?
            .into_iter()
            .collect();
        let stray: Vec<_> = stored.into_iter().filter(|n| !known.contains(n)).collect();
        if !stray.is_empty() {
            tracing::info!(count = stray.len(), "deleting attachments without a draft");
            self.remove(&stray);
        }
        Ok(())
    }

    fn names(&self) -> io::Result<Vec<String>> {
        let folder = match self {
            Self::Folder(folder) => folder,
            Self::Memory(files) => return Ok(lock(files).keys().cloned().collect()),
        };
        let entries = match fs::read_dir(folder) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            entries => entries?,
        };
        let mut names = Vec::new();
        for entry in entries {
            let entry = entry?;
            if entry.file_type()?.is_file()
                && let Ok(name) = entry.file_name().into_string()
            {
                names.push(name);
            }
        }
        Ok(names)
    }
}

fn write_new(path: &Path, content: &[u8]) -> io::Result<()> {
    let mut file = File::create_new(path)?;
    file.write_all(content)?;
    // On the disk before its row is, so a power cut cannot leave a row with half a file.
    file.sync_all()
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use paperplane_core::{Attachment, CoreError, Draft};

    use super::*;
    use crate::Database;
    use crate::test_util::{add_account, temp_db_path};

    fn count(folder: &Path) -> usize {
        fs::read_dir(folder).unwrap().count()
    }

    fn text_file() -> Attachment {
        Attachment {
            name: "../notes.txt".to_owned(),
            mime_type: "text/plain".to_owned(),
            size: 5,
        }
    }

    #[test]
    fn files_live_beside_the_database_until_their_draft_or_account_goes() {
        let (_dir, path) = temp_db_path();
        let folder = path.with_file_name(FOLDER);
        let db = Database::open(&path).unwrap();
        let compose = db.compose();
        let account = add_account(&db, "sam@example.com");
        let drafts = [(); 3].map(|()| compose.save_draft(None, &Draft::new(account)).unwrap());
        let files = drafts.map(|draft| {
            compose
                .add_draft_attachment(draft, &text_file(), b"hello")
                .unwrap()
        });
        assert_eq!(count(&folder), 3);

        drop((compose, db));
        let db = Database::open(&path).unwrap();
        let compose = db.compose();
        let read = compose.draft_attachment_contents(drafts[0]).unwrap();
        assert_eq!(read, [(files[0].clone(), b"hello".to_vec())]);

        compose.remove_draft_attachment(files[0].id).unwrap();
        assert_eq!(count(&folder), 2);
        compose.delete_draft(drafts[1]).unwrap();
        assert_eq!(count(&folder), 1);
        db.accounts().delete(account).unwrap();
        assert_eq!(count(&folder), 0);
    }

    #[test]
    fn a_file_for_a_deleted_draft_is_not_kept() {
        let (_dir, path) = temp_db_path();
        let db = Database::open(&path).unwrap();
        let compose = db.compose();
        let account = add_account(&db, "sam@example.com");
        let draft = compose.save_draft(None, &Draft::new(account)).unwrap();
        compose.delete_draft(draft).unwrap();
        let added = compose.add_draft_attachment(draft, &text_file(), b"hello");
        assert_eq!(added, Err(CoreError::NotFound("draft")));
        assert_eq!(count(&path.with_file_name(FOLDER)), 0);
    }

    #[test]
    fn opening_deletes_only_the_files_without_a_row() {
        let (_dir, path) = temp_db_path();
        let folder = path.with_file_name(FOLDER);
        let db = Database::open(&path).unwrap();
        let account = add_account(&db, "sam@example.com");
        let draft = db.compose().save_draft(None, &Draft::new(account)).unwrap();
        db.compose()
            .add_draft_attachment(draft, &text_file(), b"hello")
            .unwrap();
        drop(db);
        fs::write(folder.join("stray"), "left by a crash").unwrap();

        let db = Database::open(&path).unwrap();
        assert_eq!(count(&folder), 1);
        let read = db.compose().draft_attachment_contents(draft).unwrap();
        assert_eq!(read[0].1, b"hello");
    }

    #[test]
    fn a_missing_file_is_an_error_and_not_a_shorter_list() {
        let (_dir, path) = temp_db_path();
        let db = Database::open(&path).unwrap();
        let compose = db.compose();
        let account = add_account(&db, "sam@example.com");
        let draft = compose.save_draft(None, &Draft::new(account)).unwrap();
        compose
            .add_draft_attachment(draft, &text_file(), b"hello")
            .unwrap();
        fs::remove_dir_all(path.with_file_name(FOLDER)).unwrap();

        let read = compose.draft_attachment_contents(draft);
        assert_eq!(read, Err(CoreError::AttachmentMissing));
        // Listing drafts needs no content, so it names the file all the same.
        let listed = compose.list_drafts(account).unwrap();
        assert_eq!(listed[0].draft.attachments[0].file, text_file());
        // The draft still opens, and the file can be taken off it.
        let saved = compose.get_draft(draft).unwrap().unwrap().draft;
        compose
            .remove_draft_attachment(saved.attachments[0].id)
            .unwrap();
        assert_eq!(compose.draft_attachment_contents(draft), Ok(vec![]));
    }
}
