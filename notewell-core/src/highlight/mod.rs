//! Syntax highlighting: one line of text and the state the line above left in, coloured byte
//! ranges and the state for the next line out.
//!
//! The editor installs a [`SyntaxHighlighter`] through agg-gui's
//! `TextArea::with_stateful_highlighter`, which calls [`highlight_line_from`] once per source
//! line from the top, handing each line the [`LineState`] the line above left, and caches the
//! result per line (an edit re-highlights only the lines whose state it changes). So
//! constructs that span lines colour every line they cover: block comments (C-family, Rust
//! nested, PowerShell `<# #>`, HTML/XML `<!-- -->`, JSONC and CSS),
//! Rust strings, raw strings and attribute strings, Python triple quotes, Java text blocks,
//! C++ and C# raw strings, JS/TS template literals, Go raw strings, C# verbatim strings, shell
//! and SQL quotes, shell heredocs, PowerShell here-strings, TOML multi-line strings, CDATA,
//! HTML `<script>`/`<style>` raw text, and Markdown fenced code.
//!
//! [`next_state_from`] is the same walk for the state alone: the editor calls it (through
//! [`StatefulHighlighter::next_state`]) for every line it passes without painting, such as the
//! lines above the view on a jump to the end of a large file. It runs the same tokenizers into a
//! sink that keeps no spans (`Spans::state_only`), and they skip the work that only colours
//! (keyword lookups, Markdown's inline markup, YAML, which carries no state), so the state it
//! finds is the one [`highlight_line_from`] finds (`tests/highlighting_ends_in_code.rs` checks
//! that for every language). For code it first tries a byte scan that settles a line opening
//! nothing without the tokenizer (`clike/skip.rs`): most lines of a source file, so a jump
//! to the end of 100 MB of code walks its million lines in tens of milliseconds.
//!
//! [`highlight_line`] tokenizes a line with no context. Where a line could be the middle of a
//! comment, it guesses from its look instead (a C-like line starting `*` or `*/`, an HTML line
//! closing `-->`). [`highlighter_for`] is the stateless per-row closure built on it.
//!
//! Layout of the module:
//! - this file: [`TokenKind`], [`Span`], [`highlight_line`], [`highlight_line_from`] and
//!   [`next_state_from`] (dispatch by [`Language`]), [`SyntaxPalette`], [`SyntaxHighlighter`] and
//!   [`highlighter_for`] (the `TextArea` adapters), and the small byte scanners the tokenizers
//!   share;
//! - `state.rs`: [`LineState`] and the scanners that carry a comment or string across lines;
//! - `clike.rs`: the table-driven tokenizer for code (comment prefixes, quotes, keywords), with
//!   one table per language in `clike/specs.rs`, the involved literals (raw strings, regexes)
//!   in `clike/literals.rs` and the shell pieces (heredocs, here-strings) in `clike/shell.rs`;
//! - `keywords.rs`: the keyword and type-name lists those tables point at;
//! - `markup.rs`: Markdown source, HTML and XML;
//! - `data.rs`: JSON, YAML, TOML and CSS.
//!
//! Every [`Span`] is a byte range on char boundaries; spans are sorted and never overlap.

mod clike;
mod data;
#[rustfmt::skip]
mod keywords;
mod markup;
mod state;

use agg_gui::{Color, HighlightSpan, StatefulHighlighter};

pub use state::LineState;

use crate::language::Language;

/// What a highlighted run of text is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TokenKind {
    /// Language keywords (`fn`, `if`, `SELECT`), JSON `true`/`null`, C preprocessor directives.
    Keyword,
    /// Type names: built-in types, capitalised identifiers in C-like languages, Rust lifetimes,
    /// TOML table headers.
    Type,
    /// String and character literals.
    String,
    /// Comments.
    Comment,
    /// Numeric literals (and CSS colours like `#fff`).
    Number,
    /// Keys in JSON, YAML and TOML.
    Key,
    /// Shell and PowerShell `$variables`, YAML anchors and aliases, HTML entities.
    Variable,
    /// Attributes: HTML/XML attribute names, Rust `#[attr]`, Python/Java/TS decorators, CSS
    /// property names.
    Attribute,
    /// HTML/XML tag names and brackets, CSS selectors by class or id.
    Tag,
    /// Markdown headings.
    Heading,
    /// Markdown `*emphasis*`.
    Emphasis,
    /// Markdown `**strong**`.
    Strong,
    /// Markdown inline code and code-fence lines.
    Code,
    /// Markdown links and images.
    Link,
    /// Structural markers: Markdown list bullets, blockquote `>`, rules; YAML `---`.
    Marker,
}

impl TokenKind {
    /// Every kind, for palette tests and legends.
    pub const ALL: [TokenKind; 15] = [
        TokenKind::Keyword,
        TokenKind::Type,
        TokenKind::String,
        TokenKind::Comment,
        TokenKind::Number,
        TokenKind::Key,
        TokenKind::Variable,
        TokenKind::Attribute,
        TokenKind::Tag,
        TokenKind::Heading,
        TokenKind::Emphasis,
        TokenKind::Strong,
        TokenKind::Code,
        TokenKind::Link,
        TokenKind::Marker,
    ];
}

/// One highlighted byte range `[start, end)` of a line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
    pub kind: TokenKind,
}

/// Tokenize one line (no line break in it) of `lang` source with no context: a line that
/// looks like the inside of a comment is guessed to be one. Bytes not covered by a span are
/// plain text.
pub fn highlight_line(lang: Language, line: &str) -> Vec<Span> {
    tokenize_line(lang, line, LineState::Code, true).0
}

/// Tokenize one line of `lang` source that starts in `state` (what the line above left;
/// [`LineState::Code`] for the first line). Returns its spans and the state the next line
/// starts in.
pub fn highlight_line_from(lang: Language, line: &str, state: LineState) -> (Vec<Span>, LineState) {
    tokenize_line(lang, line, state, false)
}

/// The state the next line starts in after one line of `lang` source that starts in `state`:
/// exactly the state [`highlight_line_from`] returns, found without making its spans (see the
/// module header).
pub fn next_state_from(lang: Language, line: &str, state: LineState) -> LineState {
    tokenize_into(lang, line, state, false, &mut Spans::state_only())
}

fn tokenize_line(
    lang: Language,
    line: &str,
    state: LineState,
    guess: bool,
) -> (Vec<Span>, LineState) {
    let mut out = Spans::default();
    let after = tokenize_into(lang, line, state, guess, &mut out);
    (out.spans, after)
}

/// Tokenize one line into `out`; returns the state the next line starts in.
fn tokenize_into(
    lang: Language,
    line: &str,
    state: LineState,
    guess: bool,
    out: &mut Spans,
) -> LineState {
    match lang {
        Language::Plain => LineState::Code,
        Language::Markdown => markup::markdown(line, state, out),
        Language::Html => markup::html(line, state, guess, true, out),
        Language::Xml => markup::html(line, state, guess, false, out),
        Language::Json => data::json(line, state, out),
        Language::Yaml => {
            // YAML carries nothing to the next line: only its colours need the scan.
            if out.records() {
                data::yaml(line, out);
            }
            LineState::Code
        }
        Language::Toml => data::toml(line, state, out),
        Language::Css => data::css(line, state, guess, out),
        code => match clike::spec_for(code) {
            Some(spec) => clike::tokenize(spec, line, state, guess, out),
            None => LineState::Code,
        },
    }
}

/// The colour of each [`TokenKind`] for one theme.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SyntaxPalette {
    pub keyword: Color,
    pub type_name: Color,
    pub string: Color,
    pub comment: Color,
    pub number: Color,
    pub key: Color,
    pub variable: Color,
    pub attribute: Color,
    pub tag: Color,
    pub heading: Color,
    pub emphasis: Color,
    pub strong: Color,
    pub code: Color,
    pub link: Color,
    pub marker: Color,
}

impl SyntaxPalette {
    /// The palette for a dark or light theme. Keyword, string, comment and number match the
    /// tuned colours of agg-gui's Code Editor demo; the rest extend it in the same spirit
    /// (one hue per kind, lighter and softer on dark, deeper on light).
    pub fn for_visuals(dark: bool) -> SyntaxPalette {
        if dark {
            SyntaxPalette {
                keyword: Color::rgb(0.55, 0.63, 0.96),
                type_name: Color::rgb(0.40, 0.80, 0.78),
                string: Color::rgb(0.68, 0.84, 0.5),
                comment: Color::rgb(0.48, 0.53, 0.6),
                number: Color::rgb(0.92, 0.66, 0.42),
                key: Color::rgb(0.60, 0.78, 0.98),
                variable: Color::rgb(0.94, 0.56, 0.62),
                attribute: Color::rgb(0.86, 0.74, 0.45),
                tag: Color::rgb(0.88, 0.52, 0.48),
                heading: Color::rgb(0.62, 0.72, 1.0),
                emphasis: Color::rgb(0.80, 0.66, 0.92),
                strong: Color::rgb(0.95, 0.78, 0.55),
                code: Color::rgb(0.68, 0.84, 0.5),
                link: Color::rgb(0.45, 0.75, 0.98),
                marker: Color::rgb(0.92, 0.66, 0.42),
            }
        } else {
            SyntaxPalette {
                keyword: Color::rgb(0.13, 0.28, 0.70),
                type_name: Color::rgb(0.05, 0.47, 0.50),
                string: Color::rgb(0.20, 0.52, 0.24),
                comment: Color::rgb(0.45, 0.50, 0.58),
                number: Color::rgb(0.68, 0.38, 0.10),
                key: Color::rgb(0.10, 0.36, 0.62),
                variable: Color::rgb(0.66, 0.16, 0.30),
                attribute: Color::rgb(0.55, 0.40, 0.05),
                tag: Color::rgb(0.62, 0.18, 0.14),
                heading: Color::rgb(0.10, 0.25, 0.65),
                emphasis: Color::rgb(0.45, 0.20, 0.60),
                strong: Color::rgb(0.60, 0.30, 0.05),
                code: Color::rgb(0.20, 0.52, 0.24),
                link: Color::rgb(0.05, 0.40, 0.75),
                marker: Color::rgb(0.68, 0.38, 0.10),
            }
        }
    }

    /// The colour for `kind`.
    pub fn color(&self, kind: TokenKind) -> Color {
        match kind {
            TokenKind::Keyword => self.keyword,
            TokenKind::Type => self.type_name,
            TokenKind::String => self.string,
            TokenKind::Comment => self.comment,
            TokenKind::Number => self.number,
            TokenKind::Key => self.key,
            TokenKind::Variable => self.variable,
            TokenKind::Attribute => self.attribute,
            TokenKind::Tag => self.tag,
            TokenKind::Heading => self.heading,
            TokenKind::Emphasis => self.emphasis,
            TokenKind::Strong => self.strong,
            TokenKind::Code => self.code,
            TokenKind::Link => self.link,
            TokenKind::Marker => self.marker,
        }
    }
}

/// The editor's highlighter, for `TextArea::with_stateful_highlighter`: [`highlight_line_from`]
/// for one language, coloured with the palette of the current theme. The `TextArea` drops its
/// cached colours when the visuals change, so a dark/light flip recolours every line.
#[derive(Clone, Copy, Debug)]
pub struct SyntaxHighlighter {
    lang: Language,
}

impl SyntaxHighlighter {
    pub fn new(lang: Language) -> Self {
        Self { lang }
    }
}

impl StatefulHighlighter for SyntaxHighlighter {
    type State = LineState;

    fn highlight_line(&self, line: &str, state_in: &LineState) -> (Vec<HighlightSpan>, LineState) {
        let palette = SyntaxPalette::for_visuals(agg_gui::current_visuals().is_dark());
        let (spans, state) = highlight_line_from(self.lang, line, *state_in);
        let runs = spans
            .into_iter()
            .map(|s| (s.start, s.end, palette.color(s.kind)))
            .collect();
        (runs, state)
    }

    fn next_state(&self, line: &str, state_in: &LineState) -> LineState {
        next_state_from(self.lang, line, *state_in)
    }
}

/// A stateless per-row highlighter for `TextArea::with_highlighter` (no line context; see
/// [`highlight_line`]). It resolves the palette from
/// `agg_gui::current_visuals()` on every call, so a dark/light flip repaints in the new
/// colours (the TextArea re-rasters on a visuals-epoch change).
pub fn highlighter_for(lang: Language) -> impl Fn(&str) -> Vec<(usize, usize, Color)> + 'static {
    move |line: &str| {
        let palette = SyntaxPalette::for_visuals(agg_gui::current_visuals().is_dark());
        highlight_line(lang, line)
            .into_iter()
            .map(|s| (s.start, s.end, palette.color(s.kind)))
            .collect()
    }
}

// ---------------------------------------------------------------------------
// Shared scanning helpers (byte offsets; every return value is a char boundary)
// ---------------------------------------------------------------------------

/// The span list a tokenizer appends to, in order. Empty ranges are dropped. A
/// [`state_only`](Spans::state_only) list keeps nothing, for [`next_state_from`].
pub(crate) struct Spans {
    spans: Vec<Span>,
    record: bool,
}

impl Default for Spans {
    fn default() -> Self {
        Spans {
            spans: Vec::new(),
            record: true,
        }
    }
}

impl Spans {
    /// A list that keeps no spans: the tokenizer is run for the state it ends in.
    pub(crate) fn state_only() -> Spans {
        Spans {
            spans: Vec::new(),
            record: false,
        }
    }

    /// Whether spans are kept. A tokenizer skips work that only decides a colour (a keyword
    /// lookup) when they are not; work that moves through the line or opens a construct that
    /// may run on is never skipped, so the state comes out the same.
    pub(crate) fn records(&self) -> bool {
        self.record
    }

    pub(crate) fn push(&mut self, start: usize, end: usize, kind: TokenKind) {
        if self.record && end > start {
            self.spans.push(Span { start, end, kind });
        }
    }
}

/// The offset just past the char starting at `i` (or `line.len()` at the end).
pub(crate) fn char_end(line: &str, i: usize) -> usize {
    line[i..]
        .chars()
        .next()
        .map_or(line.len(), |c| i + c.len_utf8())
}

/// The char starting at `i`, if any.
pub(crate) fn char_at(line: &str, i: usize) -> Option<char> {
    line.get(i..).and_then(|s| s.chars().next())
}

pub(crate) fn is_ident_start(c: char) -> bool {
    c.is_alphabetic() || c == '_'
}

pub(crate) fn is_ident_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The end of the identifier starting at `i` (letters, digits, `_`, any script).
pub(crate) fn ident_end(line: &str, i: usize) -> usize {
    let mut end = i;
    for (off, c) in line[i..].char_indices() {
        if !is_ident_char(c) {
            return i + off;
        }
        end = i + off + c.len_utf8();
    }
    end
}

/// The end of a string that opens with `quote` at `i`: just past the closing quote, or the
/// line end when it does not close on this line. `escapes` makes a backslash skip the next char.
pub(crate) fn string_end(line: &str, i: usize, quote: u8, escapes: bool) -> usize {
    let bytes = line.as_bytes();
    let mut j = i + 1;
    while j < bytes.len() {
        let b = bytes[j];
        if escapes && b == b'\\' {
            // The backslash is ASCII, so `j + 1` is a char boundary (or the line end).
            j = char_end(line, j + 1);
            continue;
        }
        if b == quote {
            return j + 1;
        }
        j = char_end(line, j);
    }
    line.len()
}

/// The end of the number starting at `i`: digits, letters (hex digits, exponents, suffixes like
/// `u32` or `px`), `_`, and a `.` only when a digit follows (so `1..2` stays a range).
pub(crate) fn number_end(line: &str, i: usize) -> usize {
    let bytes = line.as_bytes();
    let mut j = i;
    while j < bytes.len() {
        let b = bytes[j];
        let digit_next = bytes.get(j + 1).is_some_and(u8::is_ascii_digit);
        let word = b.is_ascii_alphanumeric() || b == b'_';
        let fraction = b == b'.' && digit_next;
        let exponent_sign = (b == b'+' || b == b'-')
            && j > i
            && matches!(bytes[j - 1], b'e' | b'E')
            && !line[i..j].starts_with("0x")
            && digit_next;
        if word || fraction || exponent_sign {
            j += 1;
        } else {
            break;
        }
    }
    j
}

/// The index of the first non-whitespace byte (spaces and tabs).
pub(crate) fn indent_end(line: &str) -> usize {
    line.len() - line.trim_start_matches([' ', '\t']).len()
}

/// True when the char before `i` is not part of a word (or `i` is the line start).
pub(crate) fn at_word_start(line: &str, i: usize) -> bool {
    line[..i]
        .chars()
        .next_back()
        .is_none_or(|c| !is_ident_char(c))
}
