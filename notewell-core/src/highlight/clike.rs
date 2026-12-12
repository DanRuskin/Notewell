//! The table-driven code tokenizer: one [`Spec`] per language says which comment prefixes,
//! quotes and keywords it has, and [`tokenize`] walks a line with it.
//!
//! Covers Rust, C, C++, C#, Java (and Kotlin), JavaScript, TypeScript, Python, Go, Shell
//! (with Makefiles and Dockerfiles), PowerShell and SQL. Language quirks are flags on the
//! spec rather than separate tokenizers: Rust raw strings, byte strings, lifetimes vs char
//! literals and `#[attributes]`; Python string prefixes and triple quotes; Java text blocks;
//! C++ raw strings; C#'s `@"…"`/`$"…"` and `"""` raw strings; JS/TS regex literals;
//! `$variables`, escapes outside quotes and heredocs in shells; PowerShell's backtick escape
//! and here-strings; `@decorators`; C preprocessor lines.
//!
//! [`tokenize`] takes the [`LineState`] the line above left and returns the one this line
//! leaves: block comments (nested in Rust), Rust strings, raw strings and attribute strings,
//! Python triple quotes, Java text blocks, C++ and C# raw strings, template literals and Go
//! raw strings, C# verbatim strings, shell quotes and heredocs, and PowerShell here-strings
//! carry on to the next line. Without that context (`guess`, the stateless `highlight_line`),
//! a line whose trimmed start is `*` or `*/` is taken for a block-comment continuation
//! instead.
//!
//! The state-only scan (`Spans::state_only`) first tries `clike/skip.rs`, which settles a line
//! that starts in code and opens nothing (most lines of most code, a trailing `// note`
//! included) with one pass over its bytes; the rest go through the tokenizer.
//!
//! Layout: this file holds [`Spec`] and the tokenizer loop; `clike/specs.rs` the table of
//! every language; `clike/literals.rs` the literals with more than a quote and a close (Rust,
//! Python, C++, C#, regex); `clike/shell.rs` the shell and PowerShell pieces; `clike/skip.rs`
//! the state-only fast path.

mod literals;
mod shell;
mod skip;
mod specs;

use skip::Triggers;

use super::state::{open_comment, open_string, quote_str, resume, LineState};
use super::{
    at_word_start, char_at, char_end, ident_end, indent_end, is_ident_start, number_end, Spans,
    TokenKind,
};
use crate::language::Language;

/// What the tokenizer needs to know about one language.
pub(super) struct Spec {
    /// Prefixes that comment out the rest of the line (`//`, `#`, `--`).
    line_comments: &'static [&'static str],
    /// Block comment delimiters (`/*`, `*/`).
    block_comment: Option<(&'static str, &'static str)>,
    /// Block comments nest (Rust).
    nested_comments: bool,
    /// Quote bytes whose strings honour escapes (`string_escape`).
    quotes: &'static [u8],
    /// Quote bytes whose strings are raw (Go backticks, shell and SQL single quotes).
    raw_quotes: &'static [u8],
    /// Quote bytes whose strings may run on past the line end (Rust `"`, JS template
    /// literals, Go raw strings, shell quotes).
    multiline_quotes: &'static [u8],
    /// The escape byte inside `quotes` strings: `\` (PowerShell: `` ` ``).
    string_escape: u8,
    /// The escape byte outside strings, which makes the next char plain (shell `\'`,
    /// PowerShell `` `" ``), so an escaped quote opens no string.
    code_escape: Option<u8>,
    /// Triple-quoted strings that may span lines: `"""` and `'''` (Python), `"""` (Java).
    triple_quotes: &'static [&'static str],
    /// Identifiers that prefix a string when a quote follows directly (Python `f`, `rb`, …).
    string_prefixes: &'static [&'static str],
    /// Sigils that prefix a string when a quote follows directly (C# `@` and `$`).
    string_sigils: &'static [u8],
    /// C++ raw strings `R"delim( … )delim"` (and `u8R`, `LR`, `uR`, `UR`).
    cpp_raw: bool,
    /// C# raw strings: three or more `"`, closed by as many.
    csharp_raw: bool,
    /// A `/` where an operand is expected starts a regex literal (JS/TS).
    regex: bool,
    keywords: &'static [&'static str],
    types: &'static [&'static str],
    /// Keywords and types match regardless of case (SQL, PowerShell).
    case_insensitive: bool,
    /// Identifiers starting upper case with a lower-case letter later are types.
    capitalized_types: bool,
    /// Without line state, lines whose trimmed start is `*` or `*/` are taken for
    /// block-comment continuations.
    doc_continuation: bool,
    /// A line starting with `#` is a preprocessor directive (`#include <x>`).
    preprocessor: bool,
    /// `$name`, `${…}` and `$1` are variables.
    variables: bool,
    /// `@name` is a decorator or annotation.
    decorators: bool,
    /// `-eq`, `-and`, `-Path` after whitespace are operators/parameters (PowerShell).
    dash_words: bool,
    /// A line comment must start a word (shell `#`, so `$#` and `a#b` are not comments, but
    /// `foo;# x` is).
    comment_at_word_start: bool,
    /// POSIX shell: heredocs (`<<EOF`) and `$'…'` strings.
    posix_shell: bool,
    /// PowerShell here-strings (`@"` … `"@`).
    here_strings: bool,
    /// Rust: raw and byte strings, lifetimes, `#[attributes]`.
    rust: bool,
    /// The bytes that stop the state-only fast path (`clike/skip.rs`), worked out from the
    /// fields above by [`Spec::with_triggers`]; [`Triggers::ALL`] (no fast path) until then.
    triggers: Triggers,
}

impl Spec {
    /// The spec with its [`triggers`](Spec::triggers) worked out from its other fields. Every
    /// spec in `clike/specs.rs` ends with it, as a spec built with `..BASE` would otherwise
    /// keep the table of the spec it copies.
    const fn with_triggers(self) -> Spec {
        let triggers = Triggers::of(&self);
        Spec { triggers, ..self }
    }
}

/// The spec for a code language, or `None` for languages with their own tokenizer.
pub(super) fn spec_for(lang: Language) -> Option<&'static Spec> {
    Some(match lang {
        Language::Rust => &specs::RUST,
        Language::C => &specs::C,
        Language::Cpp => &specs::CPP,
        Language::CSharp => &specs::CSHARP,
        Language::Java => &specs::JAVA,
        Language::JavaScript => &specs::JAVASCRIPT,
        Language::TypeScript => &specs::TYPESCRIPT,
        Language::Python => &specs::PYTHON,
        Language::Go => &specs::GO,
        Language::Shell => &specs::SHELL,
        Language::PowerShell => &specs::POWERSHELL,
        Language::Sql => &specs::SQL,
        _ => return None,
    })
}

/// Tokenize one line of code with `spec`, starting in `state`; returns the state the line
/// ends in. `guess` (no line state known) turns on the doc-comment continuation guess.
pub(super) fn tokenize(
    spec: &Spec,
    line: &str,
    state: LineState,
    guess: bool,
    out: &mut Spans,
) -> LineState {
    let (i, state) = resume(line, state, out);
    if state != LineState::Code {
        return state;
    }
    // The state alone, for a line that opens nothing: no need to tokenize it.
    if !out.records() && !guess && skip::ends_in_code(spec, line, i) {
        return LineState::Code;
    }
    // A heredoc opened on this line starts on the next one, once this line is done.
    let mut heredoc = None;
    match scan(spec, line, i, guess, &mut heredoc, out) {
        LineState::Code => heredoc.unwrap_or(LineState::Code),
        after => after,
    }
}

/// Tokenize `line` from `i` in code; returns the state the line ends in, and sets `heredoc`
/// to the state of the first heredoc the line opens.
fn scan(
    spec: &Spec,
    line: &str,
    mut i: usize,
    guess: bool,
    heredoc: &mut Option<LineState>,
    out: &mut Spans,
) -> LineState {
    let bytes = line.as_bytes();

    // Doc-comment continuation: ` * text` or ` */` is inside a block comment.
    if guess && spec.doc_continuation {
        let start = indent_end(line);
        let rest = &line[start..];
        if rest == "*" || rest.starts_with("* ") || rest.starts_with("*/") {
            match rest.find("*/") {
                Some(close) => {
                    i = start + close + 2;
                    out.push(start, i, TokenKind::Comment);
                }
                None => {
                    out.push(start, line.len(), TokenKind::Comment);
                    return LineState::Code;
                }
            }
        }
    }

    // Preprocessor directive: `#include <stdio.h>` → keyword, then the rest as code.
    if spec.preprocessor && i == 0 {
        let start = indent_end(line);
        if bytes.get(start) == Some(&b'#') {
            let mut end = start + 1;
            while bytes.get(end).is_some_and(|b| *b == b' ' || *b == b'\t') {
                end += 1;
            }
            end = ident_end(line, end);
            out.push(start, end, TokenKind::Keyword);
            i = end;
            let after = indent_end(&line[i..]) + i;
            if bytes.get(after) == Some(&b'<') {
                if let Some(close) = line[after..].find('>') {
                    out.push(after, after + close + 1, TokenKind::String);
                    i = after + close + 1;
                }
            }
        }
    }

    // A construct that may run on: `Code` once it closed on this line (keep going), anything
    // else ends the line in that state.
    macro_rules! carry {
        ($found:expr) => {{
            let (end, after) = $found;
            if after != LineState::Code {
                return after;
            }
            i = end;
            continue;
        }};
    }

    while i < bytes.len() {
        let b = bytes[i];
        let rest = &line[i..];

        // Line comments.
        if spec.line_comments.iter().any(|p| rest.starts_with(p))
            && (!spec.comment_at_word_start || shell::comment_may_start(line, i))
        {
            out.push(i, line.len(), TokenKind::Comment);
            return LineState::Code;
        }

        // Block comments, closing on this line or a later one.
        if let Some((open, close)) = spec.block_comment {
            if rest.starts_with(open) {
                carry!(open_comment(
                    line,
                    i,
                    open,
                    close,
                    spec.nested_comments,
                    out
                ));
            }
        }

        // An escape outside quotes: the next char is plain (`it\'s`, `` `" ``).
        if spec.code_escape == Some(b) {
            i = char_end(line, (i + 1).min(line.len()));
            continue;
        }

        // Shell heredocs: the body starts on the next line. `<<<` is a here-string.
        if spec.posix_shell && rest.starts_with("<<") {
            if rest.starts_with("<<<") {
                i += 3;
                continue;
            }
            if let Some((end, state)) = shell::heredoc(line, i) {
                out.push(i, end, TokenKind::String);
                heredoc.get_or_insert(state);
                i = end;
                continue;
            }
        }

        // Bash `$'…'` strings take backslash escapes.
        if spec.posix_shell && rest.starts_with("$'") {
            carry!(shell::ansi_c_string(line, i, out));
        }

        // PowerShell here-strings: `@"` or `@'` ending the line.
        if spec.here_strings && b == b'@' {
            if let Some(state) = shell::here_string(line, i, out) {
                return state;
            }
        }

        // Rust attributes: `#[derive(Debug)]`, `#![allow(...)]`.
        if spec.rust && b == b'#' && (rest.starts_with("#[") || rest.starts_with("#![")) {
            carry!(literals::rust_attribute(line, i, out));
        }

        // JS/TS regex literals, on one line.
        if spec.regex && b == b'/' && literals::regex_allowed(line, i) {
            if let Some(end) = literals::regex_end(line, i) {
                out.push(i, end, TokenKind::String);
                i = end;
                continue;
            }
        }

        // Triple-quoted strings (Python, Java text blocks).
        if let Some(close) = spec.triple_quotes.iter().find(|t| rest.starts_with(**t)) {
            carry!(open_string(
                line,
                i,
                i + close.len(),
                close,
                Some(b'\\'),
                true,
                out
            ));
        }

        // C# raw strings: `"""` … `"""`.
        if spec.csharp_raw && rest.starts_with("\"\"\"") {
            if let Some(found) = literals::csharp_raw(line, i, i, out) {
                carry!(found);
            }
        }

        // C# `@"…"` (verbatim: `""` escapes, may span lines) / `$"…"` / `$"""…"""`.
        if spec.string_sigils.contains(&b) {
            if let Some(found) = literals::sigil_string(spec, line, i, out) {
                carry!(found);
            }
        }

        // Rust lifetimes and char literals.
        if spec.rust && b == b'\'' {
            i = literals::rust_quote(line, i, out);
            continue;
        }

        if spec.quotes.contains(&b) || spec.raw_quotes.contains(&b) {
            let escape = (!spec.raw_quotes.contains(&b)).then_some(spec.string_escape);
            let multiline = spec.multiline_quotes.contains(&b);
            carry!(open_string(
                line,
                i,
                i + 1,
                quote_str(b),
                escape,
                multiline,
                out
            ));
        }

        // Variables: `$name`, `${…}`, `$1`, `$(…)` (the `$` and the name only).
        if spec.variables && b == b'$' {
            let end = shell::variable_end(line, i);
            out.push(i, end, TokenKind::Variable);
            i = end.max(i + 1);
            continue;
        }

        // Decorators and annotations.
        if spec.decorators && b == b'@' && char_at(line, i + 1).is_some_and(is_ident_start) {
            let mut end = ident_end(line, i + 1);
            while bytes.get(end) == Some(&b'.')
                && char_at(line, end + 1).is_some_and(is_ident_start)
            {
                end = ident_end(line, end + 1);
            }
            out.push(i, end, TokenKind::Attribute);
            i = end;
            continue;
        }

        // PowerShell `-eq`, `-and`, `-Path`.
        if spec.dash_words
            && b == b'-'
            && (i == 0 || bytes[i - 1].is_ascii_whitespace())
            && char_at(line, i + 1).is_some_and(|c| c.is_ascii_alphabetic())
        {
            let end = ident_end(line, i + 1);
            out.push(i, end, TokenKind::Keyword);
            i = end;
            continue;
        }

        // Numbers (not the digits inside an identifier, which the identifier branch eats).
        if b.is_ascii_digit()
            || (b == b'.'
                && bytes.get(i + 1).is_some_and(u8::is_ascii_digit)
                && at_word_start(line, i))
        {
            let end = number_end(line, i);
            out.push(i, end, TokenKind::Number);
            i = end;
            continue;
        }

        let c = char_at(line, i).unwrap_or(' ');
        if is_ident_start(c) {
            let end = ident_end(line, i);
            let word = &line[i..end];
            if let Some(found) = literals::prefixed_string(spec, line, word, i, end, out) {
                carry!(found);
            }
            // Keyword or type only colours the word; a state-only scan skips the lookup.
            if out.records() {
                if let Some(kind) = classify_word(spec, word) {
                    out.push(i, end, kind);
                }
            }
            i = end;
            continue;
        }

        i = char_end(line, i);
    }
    LineState::Code
}

/// Keyword, type or plain for an identifier.
fn classify_word(spec: &Spec, word: &str) -> Option<TokenKind> {
    let matches = |list: &[&str]| {
        if spec.case_insensitive {
            list.iter().any(|k| k.eq_ignore_ascii_case(word))
        } else {
            list.contains(&word)
        }
    };
    let capitalized = spec.capitalized_types
        && word.starts_with(|c: char| c.is_uppercase())
        && word.chars().any(|c| c.is_lowercase());
    if matches(spec.keywords) {
        Some(TokenKind::Keyword)
    } else if matches(spec.types) || capitalized {
        Some(TokenKind::Type)
    } else {
        None
    }
}
