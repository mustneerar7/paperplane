//! Reads a file the user picked, to put on a draft.

use std::fs::File;
use std::io::{self, Read as _};
use std::path::Path;

use crate::error::{CoreError, CoreResult};
use crate::model::Attachment;

const UNKNOWN_TYPE: &str = "application/octet-stream";

/// The file at `path` and its content. Fails with `CoreError::TooLarge` if that is more than
/// `room` bytes, without reading more than those.
pub(crate) fn read(path: &Path, room: u64) -> CoreResult<(Attachment, Vec<u8>)> {
    let unreadable = |error: io::Error| {
        tracing::warn!(path = %path.display(), %error, "could not read a file to attach");
        CoreError::FileUnreadable(error.to_string())
    };
    let metadata = path.metadata().map_err(unreadable)?;
    // Also leaves out packages such as `.app`, which are folders, and pipes, which could
    // block the read for good.
    if !metadata.is_file() {
        return Err(unreadable(io::Error::other("not a regular file")));
    }
    if metadata.len() > room {
        return Err(CoreError::TooLarge);
    }

    let mut content = Vec::new();
    // One byte more than fits, to notice a file that grew since.
    File::open(path)
        .and_then(|file| file.take(room + 1).read_to_end(&mut content))
        .map_err(unreadable)?;
    if size_of(&content) > room {
        return Err(CoreError::TooLarge);
    }

    let name = path.file_name().unwrap_or_default();
    let file = Attachment {
        name: name.to_string_lossy().into_owned(),
        mime_type: mime_guess::from_path(path)
            .first_raw()
            .unwrap_or(UNKNOWN_TYPE)
            .to_owned(),
        size: i64::try_from(content.len()).unwrap_or(i64::MAX),
    };
    Ok((file, content))
}

pub(crate) fn size_of(content: &[u8]) -> u64 {
    u64::try_from(content.len()).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn a_file_is_read_with_its_name_type_and_size() {
        let dir = tempfile::tempdir().unwrap();
        for (name, mime_type) in [
            ("Résumé 2026.PDF", "application/pdf"),
            ("photo.jpeg", "image/jpeg"),
            ("archive.tar.zzz", UNKNOWN_TYPE),
            ("README", UNKNOWN_TYPE),
        ] {
            let path = dir.path().join(name);
            fs::write(&path, b"\0\xff").unwrap();
            let file = Attachment {
                name: name.to_owned(),
                mime_type: mime_type.to_owned(),
                size: 2,
            };
            assert_eq!(read(&path, 2), Ok((file, b"\0\xff".to_vec())));
            assert_eq!(read(&path, 1), Err(CoreError::TooLarge));
        }
        let empty = dir.path().join("empty.txt");
        fs::write(&empty, "").unwrap();
        assert_eq!(read(&empty, 0).unwrap().1, b"");
    }

    #[test]
    fn folders_and_missing_files_are_refused_without_naming_the_path() {
        let dir = tempfile::tempdir().unwrap();
        let package = dir.path().join("Secret.app");
        fs::create_dir(&package).unwrap();
        for path in [package, dir.path().join("Secret.txt")] {
            let error = read(&path, 10).unwrap_err();
            assert!(matches!(error, CoreError::FileUnreadable(_)), "{error}");
            assert!(!error.to_string().contains("Secret"), "{error}");
        }
    }
}
