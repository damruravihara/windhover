//! Writing files from received mail to disk. Names and contents are untrusted.

use crate::error::{AppError, AppResult};
use std::io::Write;
use std::path::{Path, PathBuf};

/// Kinds of file opened directly. Anything else can carry or start a program,
/// so it can only be saved.
const OPENABLE: &[&str] = &[
    "pdf", "txt", "log", "md", "csv", "tsv", "json", "xml", "yaml", "yml", "ics", "vcf", "eml",
    "doc", "docx", "xls", "xlsx", "ppt", "pptx", "rtf", "odt", "ods", "odp", "pages", "numbers",
    "key", "epub", "png", "jpg", "jpeg", "gif", "webp", "bmp", "tif", "tiff", "heic", "avif",
    "mp3", "m4a", "wav", "ogg", "flac", "mp4", "m4v", "mov", "webm", "mkv", "avi", "zip", "7z",
    "rar", "gz", "tar",
];

/// Turn a name from a message into one that stays inside the target folder.
pub fn safe_name(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|ch| {
            // Direction overrides can make "exe" look like another extension.
            !ch.is_control()
                && !matches!(*ch, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{FEFF}')
        })
        .map(|ch| match ch {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            other => other,
        })
        .collect();
    let trimmed = cleaned
        .trim()
        .trim_end_matches(['.', ' '])
        .trim_start_matches('.');
    let (stem, extension) = match trimmed.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() && extension.chars().count() <= 12 => {
            (stem, format!(".{extension}"))
        }
        _ => (trimmed, String::new()),
    };
    let stem: String = stem.chars().take(120).collect();
    let stem = stem.trim_end();
    if stem.is_empty() {
        return format!("attachment{extension}");
    }
    // Windows treats these as devices, whatever the extension.
    let device = stem
        .split('.')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_uppercase();
    let reserved = matches!(device.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (device.chars().count() == 4
            && (device.starts_with("COM") || device.starts_with("LPT"))
            && !device.ends_with(|ch: char| ch.is_ascii_alphabetic()));
    let prefix = if reserved { "_" } else { "" };
    format!("{prefix}{stem}{extension}")
}

pub fn can_open(name: &str) -> bool {
    Path::new(&safe_name(name))
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| OPENABLE.contains(&extension.to_ascii_lowercase().as_str()))
}

/// Write a new file, numbering it rather than replacing one that exists.
pub fn write_new(folder: &Path, name: &str, bytes: &[u8]) -> AppResult<PathBuf> {
    let failed = |error: std::io::Error| {
        AppError::Validation(format!("The file could not be saved: {error}"))
    };
    std::fs::create_dir_all(folder).map_err(failed)?;
    let name = safe_name(name);
    let (stem, extension) = match name.rsplit_once('.') {
        Some((stem, extension)) => (stem.to_string(), format!(".{extension}")),
        None => (name.clone(), String::new()),
    };
    for number in 0..1000 {
        let path = folder.join(match number {
            0 => name.clone(),
            _ => format!("{stem} ({number}){extension}"),
        });
        match std::fs::File::options()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(mut file) => {
                if let Err(error) = file.write_all(bytes) {
                    drop(file);
                    let _ = std::fs::remove_file(&path);
                    return Err(failed(error));
                }
                drop(file);
                mark_as_downloaded(&path);
                return Ok(path);
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(failed(error)),
        }
    }
    Err(AppError::Validation(
        "Too many files with that name are already in Downloads.".into(),
    ))
}

/// Tell Windows the file came from the internet, so SmartScreen and Office's
/// Protected View apply. Drives without this feature simply lack the mark.
fn mark_as_downloaded(path: &Path) {
    if cfg!(windows) {
        let mut stream = path.as_os_str().to_owned();
        stream.push(":Zone.Identifier");
        let _ = std::fs::write(PathBuf::from(stream), "[ZoneTransfer]\r\nZoneId=3\r\n");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_from_mail_cannot_leave_the_folder_or_hide_their_type() {
        assert_eq!(safe_name("report.pdf"), "report.pdf");
        assert_eq!(safe_name("..\\..\\Startup\\run.bat"), "_.._Startup_run.bat");
        assert_eq!(safe_name("/etc/passwd"), "_etc_passwd");
        assert_eq!(safe_name("a.txt:hidden.exe"), "a.txt_hidden.exe");
        assert_eq!(safe_name("CON.txt"), "_CON.txt");
        assert_eq!(safe_name("com1"), "_com1");
        assert_eq!(safe_name("comet.txt"), "comet.txt");
        assert_eq!(safe_name("evil.exe. . "), "evil.exe");
        assert_eq!(safe_name("photo\u{202E}gpj.exe"), "photogpj.exe");
        assert_eq!(safe_name("  \r\n"), "attachment");
        assert_eq!(safe_name("Entwürfe 2026.docx"), "Entwürfe 2026.docx");
        assert!(safe_name(&format!("{}.pdf", "x".repeat(400))).len() < 130);
    }

    #[test]
    fn only_documents_and_media_open_directly() {
        for name in ["a.pdf", "A.JPG", "notes.txt", "b.docx"] {
            assert!(can_open(name), "{name}");
        }
        for name in [
            "a.exe",
            "a.pdf.lnk",
            "a.docm",
            "a.html",
            "a.js",
            "plain",
            "a.pdf:x.exe",
            "a.exe. ",
        ] {
            assert!(!can_open(name), "{name}");
        }
    }

    #[test]
    fn an_existing_file_is_never_replaced() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join(format!("files-{}", uuid::Uuid::new_v4()));
        let first = write_new(&folder, "a.txt", b"one").unwrap();
        let second = write_new(&folder, "a.txt", b"two").unwrap();
        assert_eq!(second.file_name().unwrap(), "a (1).txt");
        assert_eq!(std::fs::read(first).unwrap(), b"one");
        assert_eq!(std::fs::read(second).unwrap(), b"two");
        std::fs::remove_dir_all(folder).unwrap();
    }
}
