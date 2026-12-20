//! Files that travel with a message: on a draft being written, or in a received message.

/// The most that all files on one message may have together, in bytes before encoding. It is
/// Gmail's limit for personal accounts. Encoded for mail it is about 34 MB, which still fits in
/// the 36.7 MB Gmail's API takes.
pub const MAX_ATTACHMENTS_SIZE: u64 = 25_000_000;

/// The type of a file nobody knows more about.
pub(crate) const UNKNOWN_TYPE: &str = "application/octet-stream";

/// The longest name a received file keeps, in bytes. macOS allows 255, and this leaves room for
/// a number after a name that is taken.
const MAX_NAME: usize = 200;

/// Leaves out `html` and `svg`, which run scripts, Office files with macros, and everything
/// macOS or another app would execute or install.
const MAY_OPEN: &[&str] = &[
    // Documents.
    "pdf", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "odt", "ods", "odp", "pages", "numbers",
    "key", "rtf", "epub", //
    // Plain text.
    "txt", "md", "csv", "tsv", "log", //
    // Images.
    "png", "jpg", "jpeg", "gif", "webp", "heic", "heif", "avif", "tif", "tiff", "bmp", //
    // Audio and video.
    "mp3", "m4a", "aac", "wav", "aif", "aiff", "flac", "ogg", "mp4", "m4v", "mov", "avi", "mkv",
    "webm", //
    // Archives, which are unpacked and not run.
    "zip", "gz", "tgz", "tar", "bz2", "xz", "7z", "rar",
];

/// What is known about a file without its content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attachment {
    pub name: String,
    /// Such as `application/pdf`.
    pub mime_type: String,
    /// In bytes, before the encoding that mail needs.
    pub size: i64,
}

impl Attachment {
    /// A file in someone else's message. The sender chose the name and the type, so they are
    /// cleaned: the name is safe to show and to save under, but neither says what the file
    /// really is.
    pub fn received(name: Option<&str>, mime_type: &str, size: usize) -> Self {
        let mime_type = if is_mime_type(mime_type) {
            mime_type.to_ascii_lowercase()
        } else {
            UNKNOWN_TYPE.to_owned()
        };
        Self {
            name: received_name(name.unwrap_or_default())
                .unwrap_or_else(|| default_name(&mime_type).to_owned()),
            mime_type,
            size: i64::try_from(size).unwrap_or(i64::MAX),
        }
    }

    /// Whether a received file may be handed to its usual app. Any other file is only shown in
    /// its folder, as opening it could run a program or a page the sender wrote.
    pub fn may_open(&self) -> bool {
        // The name decides which app opens it, so the type the sender gave does not count.
        self.name.rsplit_once('.').is_some_and(|(_, extension)| {
            let extension = extension.to_ascii_lowercase();
            MAY_OPEN.contains(&extension.as_str())
        })
    }
}

/// Whether the text is a type and a subtype that can go into a header as they are.
pub(crate) fn is_mime_type(text: &str) -> bool {
    let is_token = |text: &str| {
        !text.is_empty()
            && text
                .chars()
                .all(|c| c.is_ascii_graphic() && !"()<>@,;:\\\"/[]?=".contains(c))
    };
    text.split_once('/')
        .is_some_and(|(kind, subtype)| is_token(kind) && is_token(subtype))
}

/// The name without anything that could be taken for a path or a new header.
pub(crate) fn plain_name(name: &str) -> String {
    name.chars()
        .filter(|c| !c.is_control())
        .map(|c| if "/\\".contains(c) { '_' } else { c })
        .collect()
}

fn received_name(name: &str) -> Option<String> {
    let name: String = plain_name(name)
        .chars()
        .filter(|c| !turns_text(*c))
        // Finder shows a colon as a slash.
        .map(|c| if c == ':' { '_' } else { c })
        .collect();
    // A leading dot would hide the file.
    let name = name.trim_matches(|c: char| c == '.' || c.is_whitespace());
    if name.is_empty() {
        return None;
    }
    if name.len() <= MAX_NAME {
        return Some(name.to_owned());
    }
    let (stem, extension) = match name.rsplit_once('.') {
        Some((stem, extension)) if extension.len() <= 20 => (stem, format!(".{extension}")),
        _ => (name, String::new()),
    };
    let end = stem.floor_char_boundary(MAX_NAME - extension.len());
    Some(format!("{}{extension}", stem[..end].trim_end()))
}

/// Whether the character changes the direction of the text around it. With one, `exe.pdf` can
/// be how `fdp.exe` looks.
fn turns_text(c: char) -> bool {
    matches!(c, '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

fn default_name(mime_type: &str) -> &'static str {
    match mime_type {
        "message/rfc822" | "message/global" => "Forwarded message.eml",
        "application/pdf" => "attachment.pdf",
        "application/zip" => "attachment.zip",
        "image/gif" => "attachment.gif",
        "image/heic" => "attachment.heic",
        "image/jpeg" => "attachment.jpg",
        "image/png" => "attachment.png",
        "image/webp" => "attachment.webp",
        "text/calendar" => "attachment.ics",
        "text/csv" => "attachment.csv",
        "text/html" => "attachment.html",
        "text/plain" => "attachment.txt",
        _ => "attachment",
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DraftAttachmentId(i64);

impl DraftAttachmentId {
    pub fn new(id: i64) -> Self {
        Self(id)
    }

    pub fn get(self) -> i64 {
        self.0
    }
}

/// A file on a draft. Its content is a copy, so the original can be moved or deleted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraftAttachment {
    pub id: DraftAttachmentId,
    pub file: Attachment,
}

/// A file in a received message. Its content stays at the provider.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageAttachment {
    /// Which of the message's files this is, from 0, in the order the message has them. Messages
    /// never change, so it names the file for good.
    pub position: u32,
    pub file: Attachment,
    /// The message's HTML shows it in the text, as it does a picture.
    pub inline: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(sent: &str) -> String {
        Attachment::received(Some(sent), "", 0).name
    }

    #[test]
    fn a_received_name_is_safe_to_show_and_to_save_under() {
        for (sent, safe) in [
            ("report.pdf", "report.pdf"),
            (" caf\u{e9} menu.pdf ", "caf\u{e9} menu.pdf"),
            ("../../.ssh/config", "_.._.ssh_config"),
            ("C:\\temp\\a.txt", "C__temp_a.txt"),
            (".hidden", "hidden"),
            ("a\r\nb\0.txt", "ab.txt"),
            ("fdp\u{202e}gnp.exe", "fdpgnp.exe"),
            ("run.exe. ", "run.exe"),
            ("..", "attachment"),
            ("\u{202e}", "attachment"),
        ] {
            assert_eq!(name(sent), safe, "{sent:?}");
        }
    }

    #[test]
    fn only_files_that_run_nothing_may_open() {
        let may_open =
            |name: &str| Attachment::received(Some(name), "application/pdf", 0).may_open();
        for name in [
            "a.pdf",
            "A.PNG",
            "archive.tar.gz",
            "a.html.txt",
            "notes.docx",
        ] {
            assert!(may_open(name), "{name}");
        }
        for name in [
            "a.html",
            "a.svg",
            "a.command",
            "a.app",
            "a.pdf.terminal",
            "a.sh",
            "a.pkg",
            "a.dmg",
            "a.webloc",
            "a.docm",
            "a.jar",
            "pdf",
            "a. pdf",
            "a",
        ] {
            assert!(!may_open(name), "{name}");
        }
    }

    #[test]
    fn a_long_name_keeps_its_extension() {
        let long = name(&format!("{}.pdf", "\u{e9}".repeat(300)));
        assert!(long.ends_with("\u{e9}.pdf") && long.len() <= MAX_NAME);
        assert!(long.len() > MAX_NAME - 4);
        assert_eq!(name(&"a".repeat(300)).len(), MAX_NAME);
        assert_eq!(name(&format!("a.{}", "b".repeat(300))).len(), MAX_NAME);
    }

    #[test]
    fn a_file_without_a_name_or_a_real_type_gets_one() {
        let file = |mime_type| Attachment::received(None, mime_type, 3);
        assert_eq!(file("Image/JPEG").name, "attachment.jpg");
        assert_eq!(file("Image/JPEG").mime_type, "image/jpeg");
        assert_eq!(file("message/rfc822").name, "Forwarded message.eml");
        for nonsense in ["", "pdf", "a/b/c", "text/plain\r\nX: y"] {
            assert_eq!(file(nonsense).mime_type, UNKNOWN_TYPE);
            assert_eq!(file(nonsense).name, "attachment");
        }
    }
}
