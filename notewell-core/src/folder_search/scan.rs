//! The matches of one file's text, a bounded piece at a time, each with its line, its columns
//! and a preview: the inner half of the search across a folder (`folder_search.rs`).
//!
//! Matches come in text order, so the line of each is counted from the match before it, and
//! the whole file is counted through once however many matches it has. A preview reads at most
//! [`PREVIEW_CHARS`] characters either side of its match's start, never the whole line.

use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;

use super::FileMatches;
use crate::search::{Attempt, Search};

/// The most characters of a line a [`MatchPreview`] holds.
pub const PREVIEW_CHARS: usize = 200;

/// The characters before a match a preview keeps when the line is too long to show whole.
const PREVIEW_BEFORE: usize = 50;

/// Tries for a match per piece.
const PIECE_ATTEMPTS: usize = 2_000;

/// Bytes walked past per piece (it stops at the first match past them).
const PIECE_BYTES: usize = 1 << 20;

/// One match in a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderMatch {
    /// The line the match starts on, from 0.
    pub line: usize,
    /// The match's bytes in the text the editor holds for the file.
    pub range: Range<usize>,
    /// The match's bytes within its line; a match over several lines ends at its first line's
    /// end.
    pub columns: Range<usize>,
    /// The line, to show the match in.
    pub preview: MatchPreview,
}

/// A line of text around a match, without its leading whitespace and trimmed to
/// [`PREVIEW_CHARS`] characters.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MatchPreview {
    pub text: String,
    /// The match's bytes within [`text`](Self::text): the part of it that is on its first
    /// line and in the window.
    pub range: Range<usize>,
    /// The line has text before the window.
    pub cut_start: bool,
    /// The line goes on after the window.
    pub cut_end: bool,
}

/// The search of one file's text.
pub(super) struct FileScan {
    path: PathBuf,
    relative: PathBuf,
    text: Arc<String>,
    /// Where the walk of the matches goes on from.
    pos: usize,
    /// The line at byte `counted`, and where it starts.
    line: usize,
    line_start: usize,
    counted: usize,
    matches: Vec<FolderMatch>,
}

impl FileScan {
    pub(super) fn new(path: PathBuf, relative: PathBuf, text: Arc<String>) -> FileScan {
        FileScan {
            path,
            relative,
            text,
            pos: 0,
            line: 0,
            line_start: 0,
            counted: 0,
            matches: Vec::new(),
        }
    }

    /// The matches found so far.
    pub(super) fn found(&self) -> usize {
        self.matches.len()
    }

    /// Find the next piece's matches, at most `room` of them; whether the file is finished.
    pub(super) fn advance(&mut self, search: &Search, room: usize) -> bool {
        let text = Arc::clone(&self.text);
        let most = self.matches.len() + room;
        let mut walk = search.matches_from(&text, self.pos);
        let mut finished = false;
        for _ in 0..PIECE_ATTEMPTS {
            if self.matches.len() >= most || walk.pos() - self.pos >= PIECE_BYTES {
                break;
            }
            match walk.attempt() {
                Attempt::Match(range) => self.push(&text, range),
                Attempt::TurnedDown => {}
                Attempt::End => {
                    finished = true;
                    break;
                }
            }
        }
        self.pos = walk.pos();
        finished
    }

    /// What was found, if anything was.
    pub(super) fn into_matches(self) -> Option<FileMatches> {
        (!self.matches.is_empty()).then_some(FileMatches {
            path: self.path,
            relative: self.relative,
            matches: self.matches,
        })
    }

    fn push(&mut self, text: &str, range: Range<usize>) {
        let since = &text.as_bytes()[self.counted..range.start];
        if let Some(last) = since.iter().rposition(|&b| b == b'\n') {
            self.line += since.iter().filter(|&&b| b == b'\n').count();
            self.line_start = self.counted + last + 1;
        }
        self.counted = range.start;
        let on_line = range.start
            ..text[range.clone()]
                .find('\n')
                .map_or(range.end, |at| range.start + at);
        self.matches.push(FolderMatch {
            line: self.line,
            columns: on_line.start - self.line_start..on_line.end - self.line_start,
            preview: preview(text, self.line_start, on_line),
            range,
        });
    }
}

/// The preview of the match at `found`, which lies within the line starting at `line_start`.
fn preview(text: &str, line_start: usize, found: Range<usize>) -> MatchPreview {
    // Byte offsets of up to a window of characters before the match, nearest first, and the
    // offsets the characters from the match on end at.
    let before: Vec<usize> = text[line_start..found.start]
        .char_indices()
        .rev()
        .take(PREVIEW_CHARS)
        .map(|(at, _)| line_start + at)
        .collect();
    let after: Vec<usize> = text[found.start..]
        .char_indices()
        .take(PREVIEW_CHARS)
        .take_while(|&(_, c)| c != '\n')
        .map(|(at, c)| found.start + at + c.len_utf8())
        .collect();
    let keep_before = before
        .len()
        .min(PREVIEW_BEFORE.max(PREVIEW_CHARS - after.len()));
    let keep_after = after.len().min(PREVIEW_CHARS - keep_before);
    let start = match keep_before {
        0 => found.start,
        n => before[n - 1],
    };
    let end = match keep_after {
        0 => found.start,
        n => after[n - 1],
    };
    let lead = &text[start..found.start];
    let shown = start + (lead.len() - lead.trim_start().len());
    MatchPreview {
        text: text[shown..end].to_owned(),
        range: found.start - shown..found.end.min(end) - shown,
        cut_start: start > line_start,
        cut_end: text[end..].chars().next().is_some_and(|c| c != '\n'),
    }
}
