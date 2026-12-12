//! One [`Spec`] per language for the table-driven code tokenizer in `clike.rs`: which comment
//! prefixes, quotes, string forms and keywords each language has. [`super::spec_for`] picks
//! one by [`crate::language::Language`]. Each ends with `Spec::with_triggers`, which works out
//! from it the bytes that stop the state-only fast path (`skip.rs`).

use super::super::keywords::*;
use super::{Spec, Triggers};

pub(super) const BASE: Spec = Spec {
    line_comments: &["//"],
    block_comment: Some(("/*", "*/")),
    nested_comments: false,
    quotes: b"\"'",
    raw_quotes: b"",
    multiline_quotes: b"",
    string_escape: b'\\',
    code_escape: None,
    triple_quotes: &[],
    string_prefixes: &[],
    string_sigils: b"",
    cpp_raw: false,
    csharp_raw: false,
    regex: false,
    keywords: &[],
    types: &[],
    case_insensitive: false,
    capitalized_types: true,
    doc_continuation: true,
    preprocessor: false,
    variables: false,
    decorators: false,
    dash_words: false,
    comment_at_word_start: false,
    posix_shell: false,
    here_strings: false,
    rust: false,
    triggers: Triggers::ALL,
}
.with_triggers();

pub(super) const RUST: Spec = Spec {
    quotes: b"\"",
    nested_comments: true,
    multiline_quotes: b"\"",
    keywords: RUST_KEYWORDS,
    types: RUST_TYPES,
    rust: true,
    ..BASE
}
.with_triggers();

pub(super) const C: Spec = Spec {
    keywords: C_KEYWORDS,
    types: C_TYPES,
    preprocessor: true,
    ..BASE
}
.with_triggers();

pub(super) const CPP: Spec = Spec {
    keywords: CPP_KEYWORDS,
    types: CPP_TYPES,
    preprocessor: true,
    cpp_raw: true,
    ..BASE
}
.with_triggers();

pub(super) const CSHARP: Spec = Spec {
    keywords: CSHARP_KEYWORDS,
    types: CSHARP_TYPES,
    preprocessor: true,
    string_sigils: b"@$",
    csharp_raw: true,
    ..BASE
}
.with_triggers();

/// Java and Kotlin: `"""` text blocks.
pub(super) const JAVA: Spec = Spec {
    keywords: JAVA_KEYWORDS,
    types: JAVA_TYPES,
    decorators: true,
    triple_quotes: &["\"\"\""],
    ..BASE
}
.with_triggers();

pub(super) const JAVASCRIPT: Spec = Spec {
    quotes: b"\"'`",
    multiline_quotes: b"`",
    keywords: JS_KEYWORDS,
    decorators: true,
    regex: true,
    ..BASE
}
.with_triggers();

pub(super) const TYPESCRIPT: Spec = Spec {
    quotes: b"\"'`",
    multiline_quotes: b"`",
    keywords: TS_KEYWORDS,
    types: TS_TYPES,
    decorators: true,
    regex: true,
    ..BASE
}
.with_triggers();

pub(super) const PYTHON: Spec = Spec {
    line_comments: &["#"],
    block_comment: None,
    triple_quotes: &["\"\"\"", "'''"],
    string_prefixes: &[
        "r", "u", "b", "f", "br", "rb", "fr", "rf", "R", "U", "B", "F", "Br", "bR", "BR", "Rb",
        "rB", "RB", "Fr", "fR", "FR", "Rf", "rF", "RF",
    ],
    keywords: PYTHON_KEYWORDS,
    types: PYTHON_TYPES,
    doc_continuation: false,
    decorators: true,
    ..BASE
}
.with_triggers();

pub(super) const GO: Spec = Spec {
    raw_quotes: b"`",
    multiline_quotes: b"`",
    keywords: GO_KEYWORDS,
    types: GO_TYPES,
    capitalized_types: false,
    ..BASE
}
.with_triggers();

/// sh, bash and zsh, and the Makefiles and Dockerfiles detected as Shell: a backslash escapes
/// the next char outside quotes too, and heredocs run to their terminator line.
pub(super) const SHELL: Spec = Spec {
    line_comments: &["#"],
    block_comment: None,
    quotes: b"\"`",
    raw_quotes: b"'",
    multiline_quotes: b"\"'`",
    code_escape: Some(b'\\'),
    keywords: SHELL_KEYWORDS,
    capitalized_types: false,
    doc_continuation: false,
    variables: true,
    comment_at_word_start: true,
    posix_shell: true,
    ..BASE
}
.with_triggers();

/// PowerShell: the backtick is the escape (in `"…"` strings and outside them); `'…'` strings
/// have none; `@"`/`@'` here-strings close at a line starting `"@`/`'@`.
pub(super) const POWERSHELL: Spec = Spec {
    line_comments: &["#"],
    block_comment: Some(("<#", "#>")),
    quotes: b"\"",
    raw_quotes: b"'",
    multiline_quotes: b"\"'",
    string_escape: b'`',
    code_escape: Some(b'`'),
    keywords: POWERSHELL_KEYWORDS,
    case_insensitive: true,
    capitalized_types: false,
    doc_continuation: false,
    variables: true,
    dash_words: true,
    comment_at_word_start: true,
    here_strings: true,
    ..BASE
}
.with_triggers();

pub(super) const SQL: Spec = Spec {
    line_comments: &["--"],
    quotes: b"",
    raw_quotes: b"'\"`",
    multiline_quotes: b"'",
    keywords: SQL_KEYWORDS,
    types: SQL_TYPES,
    case_insensitive: true,
    capitalized_types: false,
    doc_continuation: false,
    ..BASE
}
.with_triggers();
