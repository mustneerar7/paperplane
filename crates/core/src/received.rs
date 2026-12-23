//! Writes the files of received messages to disk.
//!
//! - [`OpenedFiles`] is a folder of copies for other apps to open. It is a cache: everything in
//!   it can be downloaded again, so it is emptied at each start.
//! - [`save_new`] and [`save_over`] put a file where the user wants it.
//!
//! Every file is written under another name first and then renamed, so one that fails halfway
//! is never left under its real name.

use std::fs::{self, File};
use std::io::{self, Write as _};
use std::path::{Component, Path, PathBuf};

use crate::error::{CoreError, CoreResult};
use crate::model::{AccountId, MessageAttachment};

#[derive(Debug, Clone)]
pub(crate) struct OpenedFiles {
    folder: PathBuf,
}

impl OpenedFiles {
    pub(crate) fn new(folder: PathBuf) -> Self {
        Self { folder }
    }

    pub(crate) fn clear(&self) {
        remove_folder(&self.folder);
    }

    /// Deletes what was opened from this account's mail.
    pub(crate) fn forget(&self, account: AccountId) {
        remove_folder(&self.folder_of(account));
    }

    /// The copy of the file, if there is a whole one.
    pub(crate) fn find(
        &self,
        account: AccountId,
        message: &str,
        file: &MessageAttachment,
    ) -> CoreResult<Option<PathBuf>> {
        let path = self.path(account, message, file)?;
        let is_whole = path
            .symlink_metadata()
            .is_ok_and(|m| m.is_file() && i64::try_from(m.len()) == Ok(file.file.size));
        Ok(is_whole.then_some(path))
    }

    pub(crate) fn add(
        &self,
        account: AccountId,
        message: &str,
        file: &MessageAttachment,
        content: &[u8],
    ) -> CoreResult<PathBuf> {
        let path = self.path(account, message, file)?;
        let folder = path.parent().unwrap_or(&self.folder);
        fs::create_dir_all(folder).map_err(not_saved)?;
        let unfinished = Unfinished::write(folder, content)?;
        // The copy will be deleted, so an app must not save the user's changes into it.
        let mut permissions = unfinished.0.metadata().map_err(not_saved)?.permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&unfinished.0, permissions).map_err(not_saved)?;
        unfinished.rename(&path)?;
        Ok(path)
    }

    /// Two accounts can have messages with the same id, so each has its own folder.
    fn folder_of(&self, account: AccountId) -> PathBuf {
        self.folder.join(account.get().to_string())
    }

    fn path(
        &self,
        account: AccountId,
        message: &str,
        file: &MessageAttachment,
    ) -> CoreResult<PathBuf> {
        let folder = child(&self.folder_of(account), message)?.join(file.position.to_string());
        child(&folder, &name_on_disk(&file.file.name))
    }
}

/// Saves a file into the folder under this name, or with a number added if that is taken.
pub(crate) fn save_new(folder: &Path, name: &str, content: &[u8]) -> CoreResult<PathBuf> {
    let name = &*name_on_disk(name);
    child(folder, name)?;
    let unfinished = Unfinished::write(folder, content)?;
    let path = claim(folder, name)?;
    if let Err(error) = unfinished.rename(&path) {
        let _ = fs::remove_file(&path);
        return Err(error);
    }
    Ok(path)
}

/// Saves a file at exactly this path, in place of any file there.
pub(crate) fn save_over(path: &Path, content: &[u8]) -> CoreResult<()> {
    let folder = path
        .parent()
        .filter(|_| path.file_name().is_some())
        .ok_or_else(|| not_saved(io::ErrorKind::InvalidInput.into()))?;
    Unfinished::write(folder, content)?.rename(path)
}

/// Creates an empty file under the first free name, so nothing else can take it.
fn claim(folder: &Path, name: &str) -> CoreResult<PathBuf> {
    let (stem, extension) = match name.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() => (stem, format!(".{extension}")),
        _ => (name, String::new()),
    };
    let numbered = (2..10_000).map(|n| format!("{stem} {n}{extension}"));
    for name in std::iter::once(name.to_owned()).chain(numbered) {
        let path = folder.join(name);
        match File::create_new(&path) {
            Ok(_) => return Ok(path),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(not_saved(error)),
        }
    }
    Err(not_saved(io::ErrorKind::AlreadyExists.into()))
}

/// `name` inside `folder`. Names are cleaned when a message is read, so this only refuses one
/// that got past that.
fn child(folder: &Path, name: &str) -> CoreResult<PathBuf> {
    let mut parts = Path::new(name).components();
    match (parts.next(), parts.next()) {
        (Some(Component::Normal(only)), None) if only == name => Ok(folder.join(name)),
        _ => Err(not_saved(io::Error::other("the name is not a file name"))),
    }
}

/// The name to save a received file under. On Windows it can differ from the one it was sent with.
pub fn name_on_disk(name: &str) -> String {
    if cfg!(windows) {
        windows_name(name)
    } else {
        name.to_owned()
    }
}

/// Replaces what Windows refuses in a name, or takes for something else: after a `:` comes a
/// hidden part of a file, and `CON` or `nul.txt` is a device.
fn windows_name(name: &str) -> String {
    // A slash stays, so that `child` still refuses a path.
    let refused = |c: char| c.is_control() || "<>:\"|?*".contains(c);
    let name = name.replace(refused, "_");
    let name = name.trim_end_matches(['.', ' ']);
    let stem = name.split('.').next().unwrap_or_default().trim_end();
    let stem = stem.to_ascii_uppercase();
    let is_port = |port: &str| {
        let number = stem.strip_prefix(port).unwrap_or_default();
        number.chars().count() == 1 && number.contains(|c| "0123456789¹²³".contains(c))
    };
    let is_device = ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"].contains(&&*stem);
    if is_device || is_port("COM") || is_port("LPT") {
        format!("_{name}")
    } else {
        name.to_owned()
    }
}

/// A file under a temporary name, deleted unless it gets its real one.
struct Unfinished(PathBuf);

impl Unfinished {
    fn write(folder: &Path, content: &[u8]) -> CoreResult<Self> {
        let path = folder.join(format!(".paperplane-{:016x}", fastrand::u64(..)));
        let mut file = File::create_new(&path).map_err(not_saved)?;
        let unfinished = Self(path);
        file.write_all(content)
            .and_then(|()| file.sync_all())
            .map_err(not_saved)?;
        Ok(unfinished)
    }

    fn rename(self, path: &Path) -> CoreResult<()> {
        fs::rename(&self.0, path).map_err(not_saved)
    }
}

impl Drop for Unfinished {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn not_saved(error: io::Error) -> CoreError {
    tracing::warn!(%error, "could not save a received file");
    CoreError::FileNotSaved(error.to_string())
}

fn remove_folder(folder: &Path) {
    if let Err(error) = fs::remove_dir_all(folder)
        && error.kind() != io::ErrorKind::NotFound
    {
        tracing::warn!(%error, "could not delete opened files");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(folder: &Path) -> Vec<String> {
        let entries = fs::read_dir(folder).unwrap();
        let mut names: Vec<_> = entries
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn a_taken_name_gets_a_number_and_its_file_stays() {
        let dir = tempfile::tempdir().unwrap();
        for content in ["one", "two", "three"] {
            save_new(dir.path(), "a.pdf", content.as_bytes()).unwrap();
        }
        save_new(dir.path(), "notes", b"").unwrap();
        save_new(dir.path(), "notes", b"").unwrap();
        let all = ["a 2.pdf", "a 3.pdf", "a.pdf", "notes", "notes 2"];
        assert_eq!(names(dir.path()), all);
        let read = |name| fs::read_to_string(dir.path().join(name)).unwrap();
        assert_eq!(read("a.pdf"), "one");
        assert_eq!(read("a 3.pdf"), "three");
    }

    #[test]
    fn a_name_that_would_leave_the_folder_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("inside");
        fs::create_dir(&folder).unwrap();
        for name in ["", ".", "..", "../a", "/tmp/a", "a/b", "a/", "./a"] {
            let saved = save_new(&folder, name, b"x");
            assert!(matches!(saved, Err(CoreError::FileNotSaved(_))), "{name:?}");
        }
        assert_eq!(names(dir.path()), ["inside"]);
        assert!(names(&folder).is_empty());
    }

    #[test]
    fn names_that_windows_refuses_are_changed() {
        for (name, saved) in [
            ("Résumé 日本.pdf", "Résumé 日本.pdf"),
            ("a \"b\" <c>|d?*.pdf", "a _b_ _c__d__.pdf"),
            ("C:_evil.exe", "C__evil.exe"),
            ("a.pdf. .", "a.pdf"),
            ("con", "_con"),
            ("Nul.tar.gz", "_Nul.tar.gz"),
            ("aux .txt", "_aux .txt"),
            ("COM1.txt", "_COM1.txt"),
            ("lpt².txt", "_lpt².txt"),
            ("COM10.txt", "COM10.txt"),
            ("contract.pdf", "contract.pdf"),
            // Still not file names, so they are refused.
            ("..", ""),
            ("../a", "../a"),
        ] {
            assert_eq!(windows_name(name), saved, "{name:?}");
        }
        let dir = tempfile::tempdir().unwrap();
        let path = save_new(dir.path(), "a \"b\".pdf", b"x").unwrap();
        assert_eq!(names(dir.path()), [name_on_disk("a \"b\".pdf")]);
        assert_eq!(fs::read(path).unwrap(), b"x");
    }

    #[test]
    fn a_file_that_cannot_be_saved_leaves_nothing_behind() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("missing");
        assert!(save_new(&missing, "a.pdf", b"x").is_err());
        // A folder cannot be replaced by a file.
        let folder = dir.path().join("folder");
        fs::create_dir(&folder).unwrap();
        assert!(save_over(&folder, b"x").is_err());
        assert!(save_over(Path::new("/"), b"x").is_err());
        assert_eq!(names(dir.path()), ["folder"]);

        let path = dir.path().join("a.pdf");
        save_over(&path, b"old").unwrap();
        save_over(&path, b"new").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"new");
        assert!(!path.metadata().unwrap().permissions().readonly());
    }
}
