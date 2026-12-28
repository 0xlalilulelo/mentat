//! Small shared helpers for time formatting. Timestamps are stored as RFC-3339
//! UTC strings; day-bucketing (today, streaks, heatmap) is done in SQL with the
//! `'localtime'` modifier so "today" matches the user's wall clock.

use chrono::{DateTime, SecondsFormat, Utc};

pub fn now_utc() -> DateTime<Utc> {
    Utc::now()
}

pub fn now_iso() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true)
}

pub fn to_iso(dt: DateTime<Utc>) -> String {
    dt.to_rfc3339_opts(SecondsFormat::Secs, true)
}

/// Parse an RFC-3339 timestamp back to UTC, tolerant of offsets.
pub fn parse_dt(s: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(s)
        .ok()
        .map(|d| d.with_timezone(&Utc))
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Standard base64 (RFC 4648) with `=` padding. Hand-rolled to avoid a new
/// dependency — used to inline occlusion images as `data:` URLs across the IPC
/// boundary (PRD §6.3 [P2] image-occlusion). Pure and unit-tested.
pub fn base64_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as usize;
        let b1 = chunk.get(1).copied().unwrap_or(0) as usize;
        let b2 = chunk.get(2).copied().unwrap_or(0) as usize;
        out.push(B64[b0 >> 2] as char);
        out.push(B64[((b0 & 0x03) << 4) | (b1 >> 4)] as char);
        out.push(if chunk.len() > 1 {
            B64[((b1 & 0x0f) << 2) | (b2 >> 6)] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            B64[b2 & 0x3f] as char
        } else {
            '='
        });
    }
    out
}

/// The `image/*` MIME type for a file extension, for building data URLs. Falls
/// back to `application/octet-stream` for anything unrecognized.
pub fn image_mime(ext: &str) -> &'static str {
    match ext.to_ascii_lowercase().as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "svg" => "image/svg+xml",
        _ => "application/octet-stream",
    }
}

/// Read a text file, treating "does not exist yet" as empty. Every other
/// failure (undecodable bytes, permissions, a cloud placeholder that can't be
/// fetched) is an error: showing such a file as blank would invite a Save that
/// overwrites the real content.
pub fn read_text_or_empty_if_missing(path: &std::path::Path) -> crate::error::Result<String> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(crate::error::Error::Vault(format!(
            "could not read {}: {e}",
            path.display()
        ))),
    }
}

/// Replace a file's content atomically: write a sibling temp file, flush it to
/// disk, then rename over the target. A crash mid-write leaves the old content
/// intact instead of a truncated file.
pub fn write_atomic(path: &std::path::Path, bytes: &[u8]) -> crate::error::Result<()> {
    use std::io::Write;
    let name = path
        .file_name()
        .ok_or_else(|| crate::error::Error::Invalid(format!("not a file path: {}", path.display())))?
        .to_string_lossy();
    let tmp = path.with_file_name(format!(".{name}.tmp"));
    let written = (|| -> std::io::Result<()> {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp, path)
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    Ok(written?)
}

/// File types Mentat treats as a book or document (lower case). A path saved
/// on a resource is later handed to the operating system to open, so it must
/// be one of these and never a program, script or shortcut. Mirrors
/// `DOCUMENT_EXTENSIONS` in src/lib/documents.ts and the open-path patterns in
/// capabilities/default.json (checked by documents.test.ts).
pub const DOCUMENT_EXTS: &[&str] = &["pdf", "epub", "mobi", "azw3", "djvu", "txt", "md"];

/// True when `path` names an existing file of a document type.
pub fn is_document_file(path: &std::path::Path) -> bool {
    let is_document = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| DOCUMENT_EXTS.contains(&e.to_ascii_lowercase().as_str()))
        .unwrap_or(false);
    is_document && path.is_file()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_matches_known_vectors() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert_eq!(base64_encode(b"foob"), "Zm9vYg==");
        assert_eq!(base64_encode(b"fooba"), "Zm9vYmE=");
        assert_eq!(base64_encode(b"foobar"), "Zm9vYmFy");
        // Binary bytes (the realistic image case).
        assert_eq!(base64_encode(&[0u8, 255, 128]), "AP+A");
    }

    #[test]
    fn mime_maps_common_image_extensions() {
        assert_eq!(image_mime("PNG"), "image/png");
        assert_eq!(image_mime("jpeg"), "image/jpeg");
        assert_eq!(image_mime("xyz"), "application/octet-stream");
    }

    fn temp_dir(tag: &str) -> std::path::PathBuf {
        let mut root = std::env::temp_dir();
        root.push(format!("mentat-utiltest-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    #[test]
    fn reading_a_note_that_was_never_written_gives_empty_text() {
        let dir = temp_dir("readmissing");
        assert_eq!(read_text_or_empty_if_missing(&dir.join("nope.md")).unwrap(), "");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An unreadable file must be an error, never a blank body: a blank editor
    /// invites a Save that overwrites the real file.
    #[test]
    fn reading_an_undecodable_note_is_an_error_not_blank() {
        let dir = temp_dir("readbad");
        let f = dir.join("bad.md");
        std::fs::write(&f, [0xff, 0xfe, 0x00, 0xc3]).unwrap();
        assert!(read_text_or_empty_if_missing(&f).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn atomic_write_replaces_content_and_leaves_no_temp_file() {
        let dir = temp_dir("atomic");
        let f = dir.join("note.md");
        write_atomic(&f, b"first").unwrap();
        write_atomic(&f, b"second").unwrap();
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "second");
        let names: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec!["note.md".to_string()], "no temp files left behind");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
