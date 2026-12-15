//! The desktop's snippet services for `NativePlatform` (`platform.rs`): the user's snippet
//! folder, the files in it, and the local date and time.
//!
//! The folder is `<config dir>/Notewell/snippets` (beside the saved session), and holds VS
//! Code snippet files the user copies in unchanged: every `*.json` and `*.code-snippets`
//! directly in it is read (names compared without regard to case). A missing folder is no
//! snippets; a file that cannot be read as text is passed over so the others still load.
//! `notewell_core::snippets` makes sense of them.
//!
//! The local time is `chrono`'s: the Unix time and the local zone's offset from UTC at that
//! instant (from the OS time zone database: the Windows API, `/etc/localtime` and `TZ` on
//! Unix), handed to `LocalDateTime::from_unix_seconds` so the calendar fields are worked out
//! the same way as in the browser.

use std::path::{Path, PathBuf};

use notewell_core::snippets::LocalDateTime;

/// Where the user's snippet files are kept: `<config dir>/Notewell/snippets`.
pub fn snippets_folder() -> Option<PathBuf> {
    dirs::config_dir().map(|dir| dir.join("Notewell").join("snippets"))
}

/// True for a file name the snippet folder reads.
fn is_snippet_file_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".json") || lower.ends_with(".code-snippets")
}

/// Every snippet file directly in `folder`, name and text, sorted by name; empty when the
/// folder is missing or cannot be listed. Files that cannot be read as UTF-8 text, and
/// folders with a snippet-like name, are passed over.
pub fn read_snippet_folder(folder: &Path) -> Vec<(String, String)> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut files: Vec<(String, String)> = entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            if !is_snippet_file_name(&name) {
                return None;
            }
            // `metadata` follows links, so a link to a snippet file is read.
            if !std::fs::metadata(entry.path()).ok()?.is_file() {
                return None;
            }
            let text = std::fs::read_to_string(entry.path()).ok()?;
            Some((name, text))
        })
        .collect();
    files.sort();
    files
}

/// The local date and time now (see the module header); UTC if the offset chrono reports is
/// out of range.
pub fn local_date_time() -> LocalDateTime {
    let now = chrono::Local::now();
    let unix_seconds = now.timestamp();
    let offset_minutes = now.offset().local_minus_utc() / 60;
    LocalDateTime::from_unix_seconds(unix_seconds, offset_minutes)
        .unwrap_or_else(LocalDateTime::utc_now)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_folder_lists_snippet_files_only() {
        let dir =
            std::env::temp_dir().join(format!("notewell-native-snippets-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("nested.json")).expect("make folder");
        std::fs::write(dir.join("markdown.json"), "{ // md\n}").expect("write");
        std::fs::write(dir.join("Mine.CODE-SNIPPETS"), "{}").expect("write");
        std::fs::write(dir.join("notes.txt"), "not a snippet file").expect("write");
        std::fs::write(dir.join("binary.json"), [0xff, 0xfe, 0x00]).expect("write");
        std::fs::create_dir_all(dir.join("sub")).expect("make folder");
        std::fs::write(dir.join("sub").join("rust.json"), "{}").expect("write");
        assert_eq!(
            read_snippet_folder(&dir),
            vec![
                ("Mine.CODE-SNIPPETS".to_owned(), "{}".to_owned()),
                ("markdown.json".to_owned(), "{ // md\n}".to_owned()),
            ]
        );
        assert!(read_snippet_folder(&dir.join("missing")).is_empty());
        std::fs::remove_dir_all(&dir).expect("clean up");
    }

    #[test]
    fn the_folder_sits_beside_the_session() {
        if let (Some(folder), Some(session)) = (snippets_folder(), crate::platform::session_path())
        {
            assert_eq!(folder.parent(), session.parent());
            assert_eq!(
                folder.file_name().and_then(|n| n.to_str()),
                Some("snippets")
            );
        }
    }

    #[test]
    fn the_local_time_is_now() {
        let now = local_date_time();
        let utc = LocalDateTime::utc_now();
        assert!((now.unix_seconds() - utc.unix_seconds()).abs() < 60);
        assert!(now.utc_offset_minutes().abs() <= 14 * 60);
    }
}
