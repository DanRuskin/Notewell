//! Find and replace over a document's text, with no widgets: the find bar (`ui/find_bar.rs`)
//! and `AppState`'s find actions (`ui/find_state.rs`) call these.
//!
//! Every search compiles to a `regex::Regex`, plain text included (escaped), so the three
//! options combine one way:
//!
//! - **Match case** off adds `(?i)`, which folds case the Unicode way on the original text, so
//!   byte offsets always index the text as it is (lowercasing a copy would shift them for
//!   characters whose lower case has a different UTF-8 length).
//! - **Regex** on uses the query as written, with `(?m)` so `^` and `$` match at every line;
//!   off escapes it. Replacements expand `$1` / `${name}` in regex mode and are literal text
//!   otherwise.
//! - **Whole word** keeps a match only when the characters either side of it are not word
//!   characters (Unicode alphanumeric or `_`), in both modes. A rejected match restarts the
//!   search one character later, so an acceptable match overlapping it is still found.
//!
//! Matches are byte ranges on char boundaries, non-overlapping, in text order. Empty matches
//! (`^`, `a*` between the `a`s) are skipped: selecting one shows nothing and replacing at one
//! would never move past it.
//!
//! The find bar works on a large file without a list of every match: a query compiles once to
//! a [`Search`], which finds the match after or before a place ([`Search::find_from`],
//! [`Search::find_before`], walking from a place near it that the walk from the start passes,
//! so the match is always one of [`find_all`]'s; `search/anchor.rs`) and walks the matches
//! from a place in text order ([`Search::matches_from`], [`MatchIter`]), so they can be
//! counted a piece at a time (`ui/find_state.rs`). [`Search::replace_all`] builds the new text
//! in one pass over the matches, in a buffer with the editor's room for edits.

use std::fmt;
use std::ops::Range;

use regex::Regex;

mod anchor;

/// How a query matches.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct SearchOptions {
    /// Upper and lower case differ.
    pub match_case: bool,
    /// Only whole words match (see the module header).
    pub whole_word: bool,
    /// The query is a regular expression.
    pub regex: bool,
}

/// Why a search could not run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SearchError {
    /// The query is not a valid regular expression; the parser's message is attached.
    InvalidRegex(String),
}

impl fmt::Display for SearchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SearchError::InvalidRegex(message) => {
                // The regex crate's messages span several lines (the pattern, a caret, the
                // error); the find bar shows one, so take the last non-empty line.
                let line = message
                    .lines()
                    .rev()
                    .find(|l| !l.trim().is_empty())
                    .unwrap_or(message)
                    .trim();
                let line = line.strip_prefix("error: ").unwrap_or(line);
                write!(f, "Invalid regex: {line}")
            }
        }
    }
}

impl std::error::Error for SearchError {}

/// Every match of `query` in `text` (see the module header). An empty query matches nothing.
pub fn find_all(
    text: &str,
    query: &str,
    opts: SearchOptions,
) -> Result<Vec<Range<usize>>, SearchError> {
    let Some(re) = compile(query, opts)? else {
        return Ok(Vec::new());
    };
    Ok(matches_of(&re, text, opts))
}

/// A compiled query (see the module header). Cloning it is cheap (the regex is shared).
#[derive(Clone, Debug)]
pub struct Search {
    re: Regex,
    opts: SearchOptions,
    /// For a plain (not regex) query, the most bytes a match can span: a literal matches one
    /// character per character of the query, of up to 4 bytes when case is folded
    /// (`search/anchor.rs`). `None` for a regex, whose matches have no such bound.
    literal_max_len: Option<usize>,
}

impl Search {
    /// Compile `query`; `None` for an empty query, which matches nothing.
    pub fn new(query: &str, opts: SearchOptions) -> Result<Option<Search>, SearchError> {
        let literal_max_len = match (opts.regex, opts.match_case) {
            (true, _) => None,
            (false, true) => Some(query.len()),
            (false, false) => Some(query.chars().count() * 4),
        };
        Ok(compile(query, opts)?.map(|re| Search {
            re,
            opts,
            literal_max_len,
        }))
    }

    /// The matches of `text` in order, from the search's place `from`: a match end (or 0)
    /// walks on in the same matches [`find_all`] gives.
    pub fn matches_from<'t>(&self, text: &'t str, from: usize) -> MatchIter<'_, 't> {
        MatchIter {
            re: &self.re,
            opts: self.opts,
            text,
            pos: from,
        }
    }
}

/// The matches of a [`Search`] in order from a place (see [`Search::matches_from`]).
pub struct MatchIter<'s, 't> {
    re: &'s Regex,
    opts: SearchOptions,
    text: &'t str,
    pos: usize,
}

impl MatchIter<'_, '_> {
    /// Where the walk goes on from: past the last match it gave (or the last one it turned
    /// down); past the end of the text once it is done.
    pub fn pos(&self) -> usize {
        self.pos
    }

    /// One try for the next match. A query that keeps turning ranges down (a whole word in a
    /// run of letters, an empty match at every place) can make very many of them before the
    /// next match, so a walk that must stop in time (`folder_search/scan.rs`) goes a try at a
    /// time.
    pub fn attempt(&mut self) -> Attempt {
        let text = self.text;
        if self.pos > text.len() {
            return Attempt::End;
        }
        let Some(m) = self.re.find_at(text, self.pos) else {
            self.pos = text.len() + 1;
            return Attempt::End;
        };
        let range = m.range();
        if !range.is_empty() && (!self.opts.whole_word || is_whole_word(text, &range)) {
            self.pos = range.end;
            return Attempt::Match(range);
        }
        self.pos = next_char_boundary(text, range.start);
        Attempt::TurnedDown(range)
    }
}

/// What one [`MatchIter::attempt`] came to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Attempt {
    /// The next match.
    Match(Range<usize>),
    /// The regex matched here, but the options (or its being empty) rule the match out. The
    /// walk goes on one character after its start, so it reads the rest of the range again.
    TurnedDown(Range<usize>),
    /// There are no more matches.
    End,
}

impl Iterator for MatchIter<'_, '_> {
    type Item = Range<usize>;

    fn next(&mut self) -> Option<Range<usize>> {
        loop {
            match self.attempt() {
                Attempt::Match(range) => return Some(range),
                Attempt::TurnedDown(_) => {}
                Attempt::End => return None,
            }
        }
    }
}

/// The index of the first match starting at or after byte `from`, wrapping to the first
/// match; `None` when there are none.
pub fn next_match(matches: &[Range<usize>], from: usize) -> Option<usize> {
    if matches.is_empty() {
        return None;
    }
    Some(matches.iter().position(|m| m.start >= from).unwrap_or(0))
}

/// The index of the last match starting before byte `from`, wrapping to the last match;
/// `None` when there are none.
pub fn prev_match(matches: &[Range<usize>], from: usize) -> Option<usize> {
    if matches.is_empty() {
        return None;
    }
    Some(
        matches
            .iter()
            .rposition(|m| m.start < from)
            .unwrap_or(matches.len() - 1),
    )
}

/// Replace the match at `at` (which must be one of [`find_all`]'s ranges). Returns the new
/// text and the byte range the replacement occupies in it, or `None` when `at` is not a match.
/// The find bar's Replace edits its buffer in place instead ([`Search::replacement_at`]).
pub fn replace_one(
    text: &str,
    at: Range<usize>,
    query: &str,
    replacement: &str,
    opts: SearchOptions,
) -> Result<Option<(String, Range<usize>)>, SearchError> {
    let Some(search) = Search::new(query, opts)? else {
        return Ok(None);
    };
    let Some(inserted) = search.replacement_at(text, &at, replacement, &|_| 0) else {
        return Ok(None);
    };
    let mut out = String::with_capacity(text.len() + inserted.len());
    out.push_str(&text[..at.start]);
    out.push_str(&inserted);
    out.push_str(&text[at.end..]);
    let range = at.start..at.start + inserted.len();
    Ok(Some((out, range)))
}

/// Replace every match; returns the new text and how many were replaced.
pub fn replace_all(
    text: &str,
    query: &str,
    replacement: &str,
    opts: SearchOptions,
) -> Result<(String, usize), SearchError> {
    let replaced = Search::new(query, opts)?.and_then(|s| s.replace_all(text, replacement));
    Ok(replaced.unwrap_or_else(|| (text.to_owned(), 0)))
}

impl Search {
    /// What replaces the match at `at` (`$` groups expanded in regex mode), or `None` when `at`
    /// is not one of [`find_all`]'s matches. Whether it is one is asked of the walk from a sync
    /// place before it (`anchor` as for [`Search::find_from_anchored`]), not of a list of every
    /// match, so a Replace in a large file costs a short walk and the replacement's bytes.
    pub fn replacement_at(
        &self,
        text: &str,
        at: &Range<usize>,
        replacement: &str,
        anchor: &dyn Fn(usize) -> usize,
    ) -> Option<String> {
        if at.is_empty() || self.find_from_anchored(text, at.start, anchor).as_ref() != Some(at) {
            return None;
        }
        Some(expansion(&self.re, text, at, replacement, self.opts))
    }

    /// Replace every match of `text`: the new text and how many were replaced, or `None` when
    /// there is no match (and no copy of the text is made). The text is built in one walk over
    /// the matches, in a buffer with the room the editor keeps for edits
    /// (`agg_gui::text_buffer_capacity`), so it becomes the editor's buffer as it is.
    pub fn replace_all(&self, text: &str, replacement: &str) -> Option<(String, usize)> {
        let mut matches = self.matches_from(text, 0).peekable();
        matches.peek()?;
        let mut out = String::with_capacity(agg_gui::text_buffer_capacity(text.len()));
        let (mut last, mut count) = (0, 0);
        for m in matches {
            out.push_str(&text[last..m.start]);
            out.push_str(&expansion(&self.re, text, &m, replacement, self.opts));
            last = m.end;
            count += 1;
        }
        out.push_str(&text[last..]);
        Some((out, count))
    }
}

/// Whether `c` is a word character for the whole-word option.
pub fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The regex a query compiles to; `None` for an empty query.
fn compile(query: &str, opts: SearchOptions) -> Result<Option<Regex>, SearchError> {
    if query.is_empty() {
        return Ok(None);
    }
    let mut pattern = String::new();
    if !opts.match_case {
        pattern.push_str("(?i)");
    }
    if opts.regex {
        // A group, so flags the query sets inside cannot be confused with ours and an
        // alternation at the top level stays whole.
        pattern.push_str("(?m)(?:");
        pattern.push_str(query);
        pattern.push(')');
    } else {
        pattern.push_str(&regex::escape(query));
    }
    Regex::new(&pattern)
        .map(Some)
        .map_err(|e| SearchError::InvalidRegex(e.to_string()))
}

/// The accepted, non-empty matches of `re` in `text`, in order.
fn matches_of(re: &Regex, text: &str, opts: SearchOptions) -> Vec<Range<usize>> {
    MatchIter {
        re,
        opts,
        text,
        pos: 0,
    }
    .collect()
}

/// Whether neither neighbour of `range` is a word character.
fn is_whole_word(text: &str, range: &Range<usize>) -> bool {
    let before = text[..range.start].chars().next_back();
    let after = text[range.end..].chars().next();
    !before.is_some_and(is_word_char) && !after.is_some_and(is_word_char)
}

/// The byte offset one character after `at` (past the end when `at` is the end).
fn next_char_boundary(text: &str, at: usize) -> usize {
    match text[at..].chars().next() {
        Some(c) => at + c.len_utf8(),
        None => text.len() + 1,
    }
}

/// What replaces the match at `at`: the replacement with `$` groups expanded in regex mode,
/// the replacement as written otherwise.
fn expansion(
    re: &Regex,
    text: &str,
    at: &Range<usize>,
    replacement: &str,
    opts: SearchOptions,
) -> String {
    if !opts.regex {
        return replacement.to_owned();
    }
    // The match at `at` is the leftmost one from its start, so searching from there finds
    // it again, this time with its groups.
    match re.captures_at(text, at.start) {
        Some(caps) if caps.get(0).map(|m| m.range()) == Some(at.clone()) => {
            let mut out = String::new();
            caps.expand(replacement, &mut out);
            out
        }
        _ => replacement.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAIN: SearchOptions = SearchOptions {
        match_case: false,
        whole_word: false,
        regex: false,
    };
    const CASE: SearchOptions = SearchOptions {
        match_case: true,
        ..PLAIN
    };
    const WORD: SearchOptions = SearchOptions {
        whole_word: true,
        ..PLAIN
    };
    const REGEX: SearchOptions = SearchOptions {
        regex: true,
        match_case: true,
        ..PLAIN
    };

    fn found<'a>(text: &'a str, query: &str, opts: SearchOptions) -> Vec<&'a str> {
        find_all(text, query, opts)
            .expect("valid")
            .into_iter()
            .map(|r| &text[r])
            .collect()
    }

    #[test]
    fn plain_search_ignores_case_unless_asked() {
        assert_eq!(found("Foo foo FOO", "foo", PLAIN), ["Foo", "foo", "FOO"]);
        assert_eq!(found("Foo foo FOO", "foo", CASE), ["foo"]);
        assert_eq!(
            find_all("Foo foo FOO", "foo", CASE).expect("valid"),
            vec![4..7]
        );
    }

    #[test]
    fn plain_search_treats_regex_characters_literally() {
        assert_eq!(found("a.b axb a.b", "a.b", PLAIN), ["a.b", "a.b"]);
        assert_eq!(found("f(x) + [y]*", "[y]*", PLAIN), ["[y]*"]);
        assert_eq!(found("cost $5", "$5", PLAIN), ["$5"]);
    }

    #[test]
    fn an_empty_query_finds_nothing() {
        assert!(find_all("abc", "", PLAIN).expect("valid").is_empty());
        assert!(find_all("abc", "", REGEX).expect("valid").is_empty());
    }

    #[test]
    fn case_folding_is_unicode_aware_and_offsets_index_the_original() {
        let text = "Straße STRASSE ÄRGER ärger Ωmega ωmega";
        let ranges = find_all(text, "ärger", PLAIN).expect("valid");
        assert_eq!(ranges.len(), 2);
        for r in &ranges {
            assert!(text.is_char_boundary(r.start) && text.is_char_boundary(r.end));
        }
        assert_eq!(&text[ranges[0].clone()], "ÄRGER");
        assert_eq!(&text[ranges[1].clone()], "ärger");
        assert_eq!(found(text, "ωMEGA", PLAIN), ["Ωmega", "ωmega"]);
    }

    #[test]
    fn multi_byte_text_gives_char_boundary_ranges() {
        let text = "日本語のテキスト、日本語。🙂 emoji 🙂";
        let ranges = find_all(text, "日本語", PLAIN).expect("valid");
        assert_eq!(ranges, [0..9, 27..36]);
        assert_eq!(found(text, "🙂", PLAIN), ["🙂", "🙂"]);
    }

    #[test]
    fn whole_word_needs_non_word_neighbours() {
        let text = "cat concat cat_x cats (cat) über_cat écat cat";
        assert_eq!(
            find_all(text, "cat", WORD).expect("valid"),
            [0..3, 23..26, text.len() - 3..text.len()]
        );
        // Unicode letters count as word characters.
        assert!(found("écat", "cat", WORD).is_empty());
        assert_eq!(found("é cat", "cat", WORD), ["cat"]);
    }

    #[test]
    fn whole_word_applies_in_regex_mode_and_retries_after_a_rejection() {
        let opts = SearchOptions {
            whole_word: true,
            ..REGEX
        };
        assert_eq!(found("ab abc abd", "ab\\w?", opts), ["ab", "abc", "abd"]);
        assert_eq!(found("xab ab", "ab", opts), ["ab"]);
        // Each rejected "a" (inside "aab" and "bab") restarts the search one character on,
        // so the lone "a" at the end is still found.
        assert_eq!(found("aab bab a", "a|ab", opts), ["a"]);
        // A rejected match ("ab" inside "xab") must not hide one that starts inside it.
        assert_eq!(found("xab b", "ab|b", opts), ["b"]);
    }

    #[test]
    fn regex_mode_matches_lines_with_anchors() {
        let text = "fn one\nlet x\nfn two\n";
        assert_eq!(found(text, "^fn \\w+$", REGEX), ["fn one", "fn two"]);
        assert_eq!(found(text, "x$", REGEX), ["x"]);
    }

    #[test]
    fn zero_width_matches_are_skipped_and_never_loop() {
        assert!(find_all("a\nb\n", "^", REGEX).expect("valid").is_empty());
        assert!(find_all("abc", "$", REGEX).expect("valid").is_empty());
        assert!(find_all("abc", "\\b", REGEX).expect("valid").is_empty());
        assert_eq!(found("baaab a", "a*", REGEX), ["aaa", "a"]);
        assert_eq!(found("日本", "x*", REGEX), Vec::<&str>::new());
    }

    #[test]
    fn invalid_regex_is_an_error_not_a_panic() {
        let err = find_all("abc", "(unclosed", REGEX).expect_err("invalid");
        let SearchError::InvalidRegex(_) = &err;
        let shown = err.to_string();
        assert!(shown.starts_with("Invalid regex"), "{shown}");
        assert!(!shown.contains('\n'), "{shown}");
        // The same text is fine as plain text.
        assert_eq!(found("a (unclosed b", "(unclosed", PLAIN), ["(unclosed"]);
    }

    #[test]
    fn next_and_prev_wrap_around() {
        let matches = [2..4, 10..12, 20..22];
        assert_eq!(next_match(&matches, 0), Some(0));
        assert_eq!(next_match(&matches, 2), Some(0));
        assert_eq!(next_match(&matches, 4), Some(1));
        assert_eq!(next_match(&matches, 21), Some(0), "wraps to the first");
        assert_eq!(prev_match(&matches, 20), Some(1));
        assert_eq!(prev_match(&matches, 2), Some(2), "wraps to the last");
        assert_eq!(prev_match(&matches, 100), Some(2));
        assert_eq!(next_match(&[], 0), None);
        assert_eq!(prev_match(&[], 0), None);
    }

    #[test]
    fn replace_all_counts_and_keeps_the_rest() {
        let (out, n) = replace_all("one two one three one", "one", "1", PLAIN).expect("valid");
        assert_eq!((out.as_str(), n), ("1 two 1 three 1", 3));
        let (out, n) = replace_all("abc", "x", "y", PLAIN).expect("valid");
        assert_eq!((out.as_str(), n), ("abc", 0));
        let (out, n) = replace_all("Ärger ärger", "ÄRGER", "joy", PLAIN).expect("valid");
        assert_eq!((out.as_str(), n), ("joy joy", 2));
    }

    #[test]
    fn plain_replacements_are_literal() {
        let (out, n) = replace_all("a b a", "a", "$1 ${x} $$", PLAIN).expect("valid");
        assert_eq!((out.as_str(), n), ("$1 ${x} $$ b $1 ${x} $$", 2));
    }

    #[test]
    fn regex_replacements_expand_groups() {
        let (out, n) = replace_all(
            "let x = 1;\nlet yy = 22;\n",
            "let (\\w+) = (?P<v>\\d+)",
            "const ${1}: i32 = ${v}",
            REGEX,
        )
        .expect("valid");
        assert_eq!(n, 2);
        assert_eq!(out, "const x: i32 = 1;\nconst yy: i32 = 22;\n");
    }

    #[test]
    fn replace_all_skips_empty_matches() {
        let (out, n) = replace_all("baaab", "a*", "-", REGEX).expect("valid");
        assert_eq!((out.as_str(), n), ("b-b", 1));
        let (out, n) = replace_all("a\nb", "^", "> ", REGEX).expect("valid");
        assert_eq!((out.as_str(), n), ("a\nb", 0));
    }

    #[test]
    fn replace_one_replaces_only_a_real_match() {
        let text = "one two one";
        let (out, range) = replace_one(text, 8..11, "one", "three", PLAIN)
            .expect("valid")
            .expect("a match");
        assert_eq!(out, "one two three");
        assert_eq!(range, 8..13);
        assert!(replace_one(text, 4..7, "one", "x", PLAIN)
            .expect("valid")
            .is_none());
        // `$1n` would name a group "1n"; braces end the group name.
        let (out, range) = replace_one("v12 v3", 4..6, "v(\\d+)", "n${1}n", REGEX)
            .expect("valid")
            .expect("a match");
        assert_eq!(out, "v12 n3n");
        assert_eq!(range, 4..7);
    }

    #[test]
    fn replacement_at_takes_only_a_match_of_the_walk_from_the_start() {
        let search = Search::new("aa", CASE).expect("valid").expect("not empty");
        let run = "aaaaa";
        assert_eq!(
            search.replacement_at(run, &(2..4), "b", &|_| 0),
            Some("b".to_owned())
        );
        assert_eq!(
            search.replacement_at(run, &(1..3), "b", &|_| 0),
            None,
            "inside a match"
        );
        assert_eq!(
            search.replacement_at(run, &(4..4), "b", &|_| 0),
            None,
            "empty"
        );
        assert_eq!(
            search.replacement_at(run, &(4..9), "b", &|_| 0),
            None,
            "past the end"
        );
        let search = Search::new("v(\\d+)", REGEX)
            .expect("valid")
            .expect("not empty");
        assert_eq!(
            search.replacement_at("v12 v3", &(4..6), "n${1}n", &|_| 0),
            Some("n3n".to_owned())
        );
    }

    #[test]
    fn whole_word_replace_all_leaves_partial_words() {
        let (out, n) = replace_all("cat concat cat.", "cat", "dog", WORD).expect("valid");
        assert_eq!((out.as_str(), n), ("dog concat dog.", 2));
    }
}
