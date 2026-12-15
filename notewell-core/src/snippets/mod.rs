//! User snippets, VS Code style: the user types a prefix (`curdate`), the matching snippets are
//! listed, and the chosen one's body is inserted with its variables filled in (today's date).
//!
//! The files are VS Code's own format, so a user's existing snippet files work when copied in
//! unchanged. The platform lists them (`Platform::snippet_files`: the native shell reads its
//! snippets folder, the web demo has built-in ones); [`SnippetSet::from_files`] reads them all:
//!
//! - `<language id>.json` (`markdown.json`, `plaintext.json`, `rust.json`) applies to that
//!   VS Code language id; an entry's `scope` means nothing there;
//! - `*.code-snippets` is global: an entry applies to every language, or to the
//!   comma-separated language ids of its `scope`;
//! - anything else is not a snippet file and is passed over with a warning.
//!
//! A file that cannot be read is an error naming it and a bad entry is a warning; the other
//! snippets still load ([`parse`]). [`SnippetSet::matches`] finds the snippets for a document's
//! language ([`vscode_language_id`]) whose prefix starts with the typed word, and [`expand`]
//! turns the chosen body into text and a caret position, its date variables reading the
//! [`LocalDateTime`] the platform reports (`Platform::local_date_time`).
//!
//! A new snippet file starts from [`new_snippet_file_text`] (`template.rs`): comments and one
//! commented-out example, opened for editing from the toolbar's Snippets menu.
//!
//! No widgets here: the editor shows the matches and inserts the expansion.

mod clock;
mod expand;
mod language_id;
mod parse;
mod syntax;
mod template;
mod variables;

pub use clock::{LocalDateTime, MAX_UTC_OFFSET_MINUTES, MAX_YEAR, MIN_YEAR};
pub use expand::{expand, Expansion, SnippetContext};
pub use language_id::vscode_language_id;
pub use parse::{parse_snippet_file, strip_json_comments, ParsedFile, Snippet, SnippetFileError};
pub use syntax::MAX_NESTING;
pub use template::{
    is_snippet_file_name, language_snippet_file, new_snippet_file_text, GLOBAL_SNIPPET_FILE,
};
pub use variables::random_seed;

/// The fewest characters typed before snippets are suggested. One letter would open the list
/// on nearly every word typed and close it on the next key, a flashing popup; two narrow it to
/// words that really start like a prefix.
pub const MIN_TYPED_CHARS: usize = 2;

/// The extension of VS Code's global snippet files.
const GLOBAL_EXTENSION: &str = ".code-snippets";
/// The extension of VS Code's per-language snippet files.
const LANGUAGE_EXTENSION: &str = ".json";

/// One suggestion: a snippet by one of its prefixes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Match {
    /// The prefix that matched (a snippet with several prefixes matches once per prefix).
    pub prefix: String,
    /// The snippet's name.
    pub name: String,
    /// The snippet's description (may be empty).
    pub description: String,
    /// The body template, for [`expand`].
    pub body: String,
}

/// A loaded snippet and the language ids it applies to (`None`: every language).
#[derive(Clone, Debug)]
struct Entry {
    snippet: Snippet,
    languages: Option<Vec<String>>,
}

/// Every snippet from the user's files, with what went wrong reading them.
#[derive(Clone, Debug, Default)]
pub struct SnippetSet {
    entries: Vec<Entry>,
    errors: Vec<SnippetFileError>,
    warnings: Vec<String>,
}

impl SnippetSet {
    /// The snippets of `files`, each a file name and its contents (see the module header for
    /// what a file's name means).
    pub fn from_files(files: &[(String, String)]) -> SnippetSet {
        let mut set = SnippetSet::default();
        for (name, contents) in files {
            let Some(kind) = file_kind(name) else {
                set.warnings.push(format!(
                    "{name}: not a snippet file (expected <language>{LANGUAGE_EXTENSION} or \
                     *{GLOBAL_EXTENSION})"
                ));
                continue;
            };
            match parse_snippet_file(name, contents) {
                Ok(parsed) => {
                    set.warnings.extend(parsed.warnings);
                    for snippet in parsed.snippets {
                        let languages = match &kind {
                            FileKind::Language(id) => Some(vec![id.clone()]),
                            FileKind::Global => snippet.scope.clone(),
                        };
                        set.entries.push(Entry { snippet, languages });
                    }
                }
                Err(err) => set.errors.push(err),
            }
        }
        set
    }

    /// Every loaded snippet, in file order.
    pub fn snippets(&self) -> Vec<&Snippet> {
        self.entries.iter().map(|e| &e.snippet).collect()
    }

    /// The files that could not be read.
    pub fn errors(&self) -> &[SnippetFileError] {
        &self.errors
    }

    /// The entries (and files) passed over, one line each.
    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }

    /// The snippets for `language_id` (a VS Code id, see [`vscode_language_id`]) whose prefix
    /// starts with `typed_word`, ignoring case; none until the word has [`MIN_TYPED_CHARS`]
    /// characters. Shortest prefix first, so an exact match leads, then by prefix and name.
    pub fn matches(&self, language_id: &str, typed_word: &str) -> Vec<Match> {
        if typed_word.chars().count() < MIN_TYPED_CHARS {
            return Vec::new();
        }
        let typed = typed_word.to_lowercase();
        let mut found: Vec<Match> = Vec::new();
        for entry in &self.entries {
            let applies = entry
                .languages
                .as_ref()
                .is_none_or(|ids| ids.iter().any(|id| id.eq_ignore_ascii_case(language_id)));
            if !applies {
                continue;
            }
            for prefix in &entry.snippet.prefixes {
                if prefix.to_lowercase().starts_with(&typed) {
                    found.push(Match {
                        prefix: prefix.clone(),
                        name: entry.snippet.name.clone(),
                        description: entry.snippet.description.clone(),
                        body: entry.snippet.body.clone(),
                    });
                }
            }
        }
        found.sort_by(|a, b| {
            a.prefix
                .chars()
                .count()
                .cmp(&b.prefix.chars().count())
                .then_with(|| a.prefix.to_lowercase().cmp(&b.prefix.to_lowercase()))
                .then_with(|| a.prefix.cmp(&b.prefix))
                .then_with(|| a.name.cmp(&b.name))
        });
        found
    }
}

/// What a snippet file's name says it holds.
enum FileKind {
    /// `<id>.json`: snippets for the language id (lower-cased).
    Language(String),
    /// `*.code-snippets`: snippets for every language, or their `scope`.
    Global,
}

fn file_kind(name: &str) -> Option<FileKind> {
    let lower = name.to_ascii_lowercase();
    if lower.ends_with(GLOBAL_EXTENSION) {
        return Some(FileKind::Global);
    }
    let id = lower.strip_suffix(LANGUAGE_EXTENSION)?;
    (!id.is_empty()).then(|| FileKind::Language(id.to_owned()))
}
