//! The matches of one file's text, for as long as the step's [`Pace`] allows at a time, each with
//! its line, its columns and a preview: the inner half of the search across a folder
//! (`folder_search.rs`).
//!
//! Matches come in text order, so the line of each is counted from the match before it, and
//! the whole file is counted through once however many matches it has. A preview reads at most
//! [`PREVIEW_CHARS`] characters either side of its match's start, never the whole line.
//!
//! **Giving a file up.** After a match the options turn down, the walk goes on one character
//! after that match's start (`search.rs`), so it reads the rest of the match again. With a short
//! match that is nothing; with whole word on, `.*color` over a 1 MB line ending in `colors` reads
//! the whole line again from every place in it, for an hour. Two limits ([`Limits`]) stop that:
//!
//! - The bytes read again. A count, so the same file ends at the same place in every run. The
//!   limit is 64 times [`MAX_FILE_BYTES`](super::MAX_FILE_BYTES), about 4 seconds of reading
//!   (measured): turned-down words read less again than the file holds, and `.*color` in lines
//!   of 80 characters that all end in `colors` stays under it up to the largest file.
//! - The time spent in the file, a backstop for what the count cannot see: the regex engine does
//!   not say how far it looked past the end of the match it gave (`x.*y|x` reads on for a `y` and
//!   gives the `x`). Where such a query is cut off can vary from run to run. The slowest
//!   ordinary search of one file, turning down every byte of the largest, takes a fraction of a
//!   second.

use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;

use web_time::{Duration, Instant};

use super::pace::Pace;
use super::FileMatches;
use crate::search::{Attempt, Search};

/// The most characters of a line a [`MatchPreview`] holds.
pub const PREVIEW_CHARS: usize = 200;

/// The characters before a match a preview keeps when the line is too long to show whole.
const PREVIEW_BEFORE: usize = 50;

/// What a file may cost before it is given up (see the module header).
#[derive(Clone, Copy)]
struct Limits {
    /// Bytes of turned-down matches read again.
    reread: usize,
    /// Time spent looking for matches in the file.
    time: Duration,
}

const LIMITS: Limits = Limits {
    reread: 1 << 30,
    time: Duration::from_secs(10),
};

/// How an [`FileScan::advance`] ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Progress {
    /// There is more to search: the time was over, or there was room for no more matches.
    Paused,
    /// The text was searched to its end.
    Finished,
    /// The query costs too much in this file; what was found so far stands.
    GivenUp,
}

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
    limits: Limits,
    /// What the file has cost so far.
    reread: usize,
    spent: Duration,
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
            limits: LIMITS,
            reread: 0,
            spent: Duration::ZERO,
        }
    }

    /// The matches found so far.
    pub(super) fn found(&self) -> usize {
        self.matches.len()
    }

    /// Search on until `pace` is over, making at least one try, for at most `room` matches.
    pub(super) fn advance(&mut self, search: &Search, room: usize, pace: &mut Pace) -> Progress {
        let text = Arc::clone(&self.text);
        let most = self.matches.len() + room;
        let mut walk = search.matches_from(&text, self.pos);
        let (begun, before) = (Instant::now(), self.spent);
        let progress = loop {
            if self.matches.len() >= most {
                break Progress::Paused;
            }
            match walk.attempt() {
                Attempt::Match(range) => self.push(&text, range),
                Attempt::TurnedDown(range) => {
                    self.reread += range.end.saturating_sub(walk.pos());
                    if self.reread >= self.limits.reread {
                        break Progress::GivenUp;
                    }
                }
                Attempt::End => break Progress::Finished,
            }
            if let Some(now) = pace.look() {
                self.spent = before + now.duration_since(begun);
                if self.spent >= self.limits.time {
                    break Progress::GivenUp;
                }
                if pace.is_over(now) {
                    break Progress::Paused;
                }
            }
        };
        self.pos = walk.pos();
        progress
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::SearchOptions;

    /// Search `text` for the whole-word regex `query` under `limits`, in steps of `step`; what
    /// it came to, the matches found, and how long it took.
    fn scan(
        text: &str,
        query: &str,
        limits: Limits,
        step: Duration,
    ) -> (Progress, usize, Duration) {
        let options = SearchOptions {
            regex: true,
            whole_word: true,
            match_case: true,
        };
        let search = Search::new(query, options)
            .expect("compiles")
            .expect("not empty");
        let text = Arc::new(text.to_owned());
        let mut scan = FileScan::new(PathBuf::new(), PathBuf::new(), text);
        scan.limits = limits;
        let start = Instant::now();
        loop {
            let progress = scan.advance(&search, 5_000, &mut Pace::new(step));
            if progress != Progress::Paused {
                return (progress, scan.found(), start.elapsed());
            }
        }
    }

    #[test]
    fn bytes_read_again_are_counted_across_pauses() {
        // From each of the ten places of "aaaaaaaaab" the rest is read: 9 + 8 + ... + 1 again.
        let text = "ab aaaaaaaaabs";
        let of = |reread| Limits { reread, ..LIMITS };
        for step in [Duration::ZERO, Duration::MAX] {
            assert_eq!(scan(text, "a+b", of(46), step).0, Progress::Finished);
            let (progress, found, _) = scan(text, "a+b", of(30), step);
            assert_eq!((progress, found), (Progress::GivenUp, 1));
        }
    }

    /// The engine reads the rest of the line for a `y` each time and gives one byte, so the
    /// bytes read again stay at nothing.
    #[test]
    fn a_cost_that_does_not_show_in_the_matches_is_stopped_by_time() {
        let text = format!("x {}", "x".repeat(1 << 20));
        let limits = Limits {
            time: Duration::from_millis(100),
            ..LIMITS
        };
        for step in [Duration::from_millis(5), Duration::MAX] {
            let (progress, found, took) = scan(&text, "x.*y|x", limits, step);
            assert_eq!((progress, found), (Progress::GivenUp, 1));
            assert!(took < Duration::from_secs(5), "{took:?}");
        }
    }
}
