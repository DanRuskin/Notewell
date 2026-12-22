//! Where a match a search found (`folder_search.rs`) is in the text as it is now: the file may
//! have been edited, or changed on disk, between the search and the click on its result.
//!
//! A result remembers its line and byte range but not all it matched, only the part its
//! preview shows (one line of it, [`super::PREVIEW_CHARS`] at most). A match with more to it
//! than that counts as unmoved only when the search finds that very range again.

use std::ops::Range;

use super::FolderMatch;
use crate::search::Search;

/// The range to select in `text` for `found`, a match of `search` in an earlier version of it;
/// always on char boundaries inside `text`. In order: the recorded range while what it holds is
/// what was matched; the match on the same line nearest the old column; the match nearest that
/// place on any line; and, with no match left, the empty range at the start of the line (the
/// last line when there are fewer now).
pub fn locate(text: &str, found: &FolderMatch, search: &Search) -> Range<usize> {
    if is_unmoved(text, found, search) {
        return found.range.clone();
    }
    let (line, exists) = line_range(text, found.line);
    let near = if exists {
        floor_boundary(text, (line.start + found.columns.start).min(line.end))
    } else {
        text.len()
    };
    let after = search.find_from(text, near);
    let before = search.find_before(text, near);
    let on_line = |m: &Range<usize>| exists && m.start >= line.start && m.start <= line.end;
    let distance = |m: &Range<usize>| (!on_line(m), m.start.abs_diff(near));
    after
        .into_iter()
        .chain(before)
        .min_by_key(distance)
        .unwrap_or(line.start..line.start)
}

/// Whether the recorded range still holds what was matched (see the module header).
fn is_unmoved(text: &str, found: &FolderMatch, search: &Search) -> bool {
    let shown = &found.preview.text[found.preview.range.clone()];
    match text.get(found.range.clone()) {
        Some(now) if now == shown => true,
        Some(now) if now.len() > shown.len() && now.starts_with(shown) => {
            search.find_from(text, found.range.start).as_ref() == Some(&found.range)
        }
        _ => false,
    }
}

/// The bytes of line `line` (from 0) without its line break, and whether `text` has that many
/// lines; the last line's when it does not.
fn line_range(text: &str, line: usize) -> (Range<usize>, bool) {
    let mut start = 0;
    let mut exists = true;
    for _ in 0..line {
        match text[start..].find('\n') {
            Some(at) => start += at + 1,
            None => {
                exists = false;
                break;
            }
        }
    }
    let end = text[start..].find('\n').map_or(text.len(), |at| start + at);
    (start..end, exists)
}

fn floor_boundary(text: &str, mut at: usize) -> usize {
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::folder_search::MatchPreview;
    use crate::search::SearchOptions;

    fn search(query: &str, regex: bool) -> Search {
        let options = SearchOptions {
            regex,
            ..SearchOptions::default()
        };
        Search::new(query, options)
            .expect("compiles")
            .expect("not empty")
    }

    /// The match of `search` at `range` of `text`, as the engine records it (its whole line as
    /// the preview).
    fn recorded(text: &str, range: Range<usize>) -> FolderMatch {
        let line = text[..range.start].matches('\n').count();
        let (bytes, _) = line_range(text, line);
        let columns = range.start - bytes.start..range.end.min(bytes.end) - bytes.start;
        FolderMatch {
            line,
            columns: columns.clone(),
            preview: MatchPreview {
                text: text[bytes].to_owned(),
                range: columns,
                cut_start: false,
                cut_end: false,
            },
            range,
        }
    }

    #[test]
    fn an_unchanged_text_gives_the_recorded_range() {
        let text = "one two\ntwo one\n";
        let found = recorded(text, 12..15);
        assert_eq!(locate(text, &found, &search("one", false)), 12..15);
    }

    #[test]
    fn a_moved_match_is_found_on_its_line_then_nearest_then_the_line_start() {
        let s = search("two", false);
        let found = recorded("a\nb two\nc\nd\n", 4..7);
        assert_eq!(locate("a\nbbb two two\nc", &found, &s), 6..9, "its line");
        assert_eq!(
            locate("two\nx\ny\nz\nb two\n", &found, &s),
            0..3,
            "the nearest on another line"
        );
        assert_eq!(locate("a\nb\nc\n", &found, &s), 2..2, "the line's start");
        assert_eq!(locate("a", &found, &s), 0..0, "fewer lines");
        assert_eq!(locate("", &found, &s), 0..0);
    }

    #[test]
    fn a_range_inside_a_character_or_past_the_end_does_not_panic() {
        let s = search("two", false);
        let found = recorded("a\nb two\n", 4..7);
        assert_eq!(locate("a\néééé\n", &found, &s), 2..2);
        assert_eq!(locate("a\né\u{1F600}two", &found, &s), 8..11);
        assert_eq!(locate("ééé", &found, &s), 0..0);
    }

    #[test]
    fn a_match_over_several_lines_must_be_found_again_whole() {
        let s = search("a\\nb+", true);
        let found = recorded("x\na\nbb\n", 2..6);
        assert_eq!(locate("x\na\nbb\n", &found, &s), 2..6);
        assert_eq!(locate("x\na\nbc\n", &found, &s), 2..5, "it is shorter now");
        assert_eq!(locate("x\na\ncc\n", &found, &s), 2..2);
    }
}
