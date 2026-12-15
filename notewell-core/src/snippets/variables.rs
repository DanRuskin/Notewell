//! The values of VS Code's snippet variables (`CURRENT_YEAR`, `TM_FILENAME`, `UUID`, …) for an
//! expansion (`expand.rs`), and the small random generator behind `RANDOM`, `RANDOM_HEX` and
//! `UUID`.
//!
//! VS Code tells three cases apart, and so does [`resolve`]: a known variable with a value
//! inserts it; a known variable without one (no selection, no clipboard text, a tab with no
//! file) inserts its default, else nothing; a name VS Code does not know inserts its default,
//! else its own name, and becomes a placeholder. The random generator is SplitMix64 seeded from
//! [`SnippetContext::random_seed`](super::SnippetContext::random_seed), so a test that fixes
//! the seed fixes the text, while [`random_seed`] gives the editor a fresh one per expansion.

use std::collections::hash_map::RandomState;
use std::hash::BuildHasher;
use std::path::Path;

use super::SnippetContext;

/// What a variable name stands for in a context.
pub(super) enum Resolved {
    /// A known variable's value.
    Value(String),
    /// A known variable with no value here.
    Unavailable,
    /// A name VS Code does not define.
    Unknown,
}

/// SplitMix64: tiny, fast and well mixed; plenty for `RANDOM` and `UUID`, which are not
/// secrets.
pub(super) struct Random(u64);

impl Random {
    pub(super) fn new(seed: u64) -> Random {
        Random(seed)
    }

    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
}

/// A seed for [`SnippetContext::random_seed`](super::SnippetContext::random_seed) that differs
/// from call to call: the standard library's per-process random hash keys mixed with the time.
pub fn random_seed() -> u64 {
    let now = web_time::SystemTime::now()
        .duration_since(web_time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    RandomState::new().hash_one(now)
}

/// The value of the variable `name` in `context`.
pub(super) fn resolve(name: &str, context: &SnippetContext, random: &mut Random) -> Resolved {
    let now = &context.now;
    let two = |n: u8| format!("{n:02}");
    let value = match name {
        "CURRENT_YEAR" => now.year().to_string(),
        "CURRENT_YEAR_SHORT" => {
            // VS Code: the last two characters of the year as written.
            let year = now.year().to_string();
            year[year.len().saturating_sub(2)..].to_owned()
        }
        "CURRENT_MONTH" => two(now.month()),
        "CURRENT_MONTH_NAME" => now.month_name().to_owned(),
        "CURRENT_MONTH_NAME_SHORT" => now.month_name_short().to_owned(),
        "CURRENT_DATE" => two(now.day()),
        "CURRENT_DAY_NAME" => now.day_name().to_owned(),
        "CURRENT_DAY_NAME_SHORT" => now.day_name_short().to_owned(),
        "CURRENT_HOUR" => two(now.hour()),
        "CURRENT_MINUTE" => two(now.minute()),
        "CURRENT_SECOND" => two(now.second()),
        "CURRENT_SECONDS_UNIX" => now.unix_seconds().to_string(),
        "CURRENT_TIMEZONE_OFFSET" => {
            let offset = now.utc_offset_minutes();
            let sign = if offset < 0 { '-' } else { '+' };
            let offset = offset.unsigned_abs();
            format!("{sign}{:02}:{:02}", offset / 60, offset % 60)
        }
        "TM_FILENAME" => return file_part(context, |p| p.file_name().map(Path::new)),
        "TM_FILENAME_BASE" => return file_part(context, |p| p.file_stem().map(Path::new)),
        "TM_DIRECTORY" => return file_part(context, Path::parent),
        "TM_FILEPATH" => return file_part(context, whole_path),
        "TM_SELECTED_TEXT" | "SELECTION" => return Resolved::Unavailable,
        "TM_CURRENT_LINE" => context.current_line.clone(),
        "TM_CURRENT_WORD" if context.current_word.is_empty() => return Resolved::Unavailable,
        "TM_CURRENT_WORD" => context.current_word.clone(),
        "TM_LINE_INDEX" => context.line_index.to_string(),
        "TM_LINE_NUMBER" => context.line_index.saturating_add(1).to_string(),
        "CURSOR_INDEX" => "0".to_owned(),
        "CURSOR_NUMBER" => "1".to_owned(),
        "CLIPBOARD" => match context.clipboard.as_deref() {
            Some(text) if !text.is_empty() => text.to_owned(),
            _ => return Resolved::Unavailable,
        },
        "UUID" => uuid(random),
        "RANDOM" => format!("{:06}", random.next() % 1_000_000),
        "RANDOM_HEX" => format!("{:06x}", random.next() & 0xff_ffff),
        // Known to VS Code, but about things Notewell does not have (a workspace, a
        // language's comment tokens): a default, else nothing, rather than the name.
        "RELATIVE_FILEPATH"
        | "WORKSPACE_NAME"
        | "WORKSPACE_FOLDER"
        | "BLOCK_COMMENT_START"
        | "BLOCK_COMMENT_END"
        | "LINE_COMMENT" => return Resolved::Unavailable,
        _ => return Resolved::Unknown,
    };
    Resolved::Value(value)
}

/// A part of the document's path, shown as the platform writes paths; unavailable for a tab
/// with no file (or a path without that part).
fn file_part(context: &SnippetContext, part: impl Fn(&Path) -> Option<&Path>) -> Resolved {
    match context.file_path.as_deref().and_then(part) {
        Some(found) if !found.as_os_str().is_empty() => {
            Resolved::Value(found.display().to_string())
        }
        _ => Resolved::Unavailable,
    }
}

/// The whole path, as a part for [`file_part`].
fn whole_path(path: &Path) -> Option<&Path> {
    Some(path)
}

/// A version 4 (random) UUID in its usual lower-case hyphenated form.
fn uuid(random: &mut Random) -> String {
    let high = random.next();
    let low = random.next();
    let high = (high & !0xf000) | 0x4000; // version 4
    let low = (low & !(0b11 << 62)) | (0b10 << 62); // RFC 4122 variant
    format!(
        "{:08x}-{:04x}-{:04x}-{:04x}-{:012x}",
        high >> 32,
        (high >> 16) & 0xffff,
        high & 0xffff,
        low >> 48,
        low & 0xffff_ffff_ffff
    )
}
