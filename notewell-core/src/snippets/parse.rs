//! Reading one VS Code snippet file: JSON with comments and trailing commas, an object of
//! snippet name to `{ prefix, body, description?, scope? }`.
//!
//! VS Code reads snippet files with its lenient JSON parser, so users' files carry `//` and
//! `/* */` comments (its own template is mostly comments) and trailing commas.
//! [`strip_json_comments`] blanks those out (never inside strings: a body holding `http://x`
//! keeps it) while keeping every line break, so the line and column `serde_json` reports for a
//! mistake still point into the user's file. A file that is not such an object is a
//! [`SnippetFileError`] naming the file; an entry that is not a usable snippet is left out with
//! a warning and the others still load, as one typo should not cost the user every snippet.

use std::fmt;

use serde_json::Value;

/// One snippet as written in its file. Which languages it applies to is settled by
/// `SnippetSet` from the kind of file it came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snippet {
    /// The name it is listed under (the key in the file).
    pub name: String,
    /// The words that insert it (VS Code's `prefix`, a string or an array).
    pub prefixes: Vec<String>,
    /// The template inserted (`body`, an array's lines joined with `\n`), in VS Code's snippet
    /// syntax (see `expand.rs`).
    pub body: String,
    /// What it inserts, for the suggestion list (empty when the file gives none).
    pub description: String,
    /// The language ids of its `scope` (comma-separated in the file), `None` when it has none.
    /// Only global (`.code-snippets`) files give it meaning.
    pub scope: Option<Vec<String>>,
}

/// What a snippet file holds once read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ParsedFile {
    /// The usable snippets.
    pub snippets: Vec<Snippet>,
    /// One line per entry left out, naming the file and the entry.
    pub warnings: Vec<String>,
}

/// A snippet file that cannot be read as snippets at all.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SnippetFileError {
    /// The file's name, as the platform listed it.
    pub file_name: String,
    /// What is wrong, readable by the user (with `serde_json`'s line and column when the JSON
    /// itself is broken).
    pub message: String,
}

impl fmt::Display for SnippetFileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.file_name, self.message)
    }
}

impl std::error::Error for SnippetFileError {}

/// `text` with its comments and trailing commas replaced by spaces (line breaks kept), leaving
/// strings alone, and without a leading byte order mark: VS Code's lenient JSON made strict
/// for `serde_json`. An unterminated block comment runs to the end; anything else that is not
/// JSON is left for `serde_json` to report.
pub fn strip_json_comments(text: &str) -> String {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    let mut in_string = false;
    let mut escaped = false;
    // Where in `out` the last comma outside a string sits while only blanks and comments have
    // followed it: a `}` or `]` next makes it trailing.
    let mut pending_comma: Option<usize> = None;
    while let Some(c) = chars.next() {
        if in_string {
            out.push(c);
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_string = false;
            }
            continue;
        }
        match c {
            '/' if chars.peek() == Some(&'/') => {
                for skipped in chars.by_ref() {
                    if skipped == '\n' {
                        out.push('\n');
                        break;
                    }
                }
            }
            '/' if chars.peek() == Some(&'*') => {
                chars.next();
                out.push_str("  ");
                let mut previous = ' ';
                for skipped in chars.by_ref() {
                    out.push(if skipped == '\n' { '\n' } else { ' ' });
                    if previous == '*' && skipped == '/' {
                        break;
                    }
                    previous = skipped;
                }
            }
            ',' => {
                pending_comma = Some(out.len());
                out.push(',');
            }
            '}' | ']' => {
                if let Some(at) = pending_comma.take() {
                    out.replace_range(at..at + 1, " ");
                }
                out.push(c);
            }
            c if c.is_whitespace() => out.push(c),
            c => {
                pending_comma = None;
                if c == '"' {
                    in_string = true;
                }
                out.push(c);
            }
        }
    }
    out
}

/// The snippets in the file `file_name` holding `contents`. A file that is empty or only
/// comments holds none.
pub fn parse_snippet_file(file_name: &str, contents: &str) -> Result<ParsedFile, SnippetFileError> {
    let error = |message: String| SnippetFileError {
        file_name: file_name.to_owned(),
        message,
    };
    let stripped = strip_json_comments(contents);
    if stripped.trim().is_empty() {
        return Ok(ParsedFile::default());
    }
    let value: Value = serde_json::from_str(&stripped)
        .map_err(|err| error(format!("not valid snippet JSON: {err}")))?;
    let Value::Object(entries) = value else {
        return Err(error(
            "the file is not a JSON object of snippets (name: { prefix, body })".to_owned(),
        ));
    };
    let mut parsed = ParsedFile::default();
    for (name, entry) in entries {
        match snippet_from_entry(&name, &entry) {
            Ok(Some(snippet)) => parsed.snippets.push(snippet),
            // No prefix: VS Code inserts it from a menu; Notewell inserts by prefix only.
            Ok(None) => {}
            Err(reason) => parsed.warnings.push(format!(
                "{file_name}: the snippet \"{name}\" is left out: {reason}"
            )),
        }
    }
    Ok(parsed)
}

/// One entry as a snippet; `Ok(None)` for a valid entry with no prefix, `Err` with the reason
/// for one that is not a snippet.
fn snippet_from_entry(name: &str, entry: &Value) -> Result<Option<Snippet>, String> {
    let Value::Object(fields) = entry else {
        return Err("it is not an object with a prefix and a body".to_owned());
    };
    let body = match fields.get("body") {
        Some(body) => string_or_lines(body).ok_or("its body is not text or a list of lines")?,
        None => return Err("it has no body".to_owned()),
    };
    let prefixes = match fields.get("prefix") {
        None | Some(Value::Null) => Vec::new(),
        Some(prefix) => string_or_list(prefix).ok_or("its prefix is not text or a list of text")?,
    };
    let prefixes: Vec<String> = prefixes.into_iter().filter(|p| !p.is_empty()).collect();
    if prefixes.is_empty() {
        return Ok(None);
    }
    let description = fields
        .get("description")
        .and_then(string_or_lines)
        .unwrap_or_default();
    let scope = match fields.get("scope") {
        Some(Value::String(scope)) => {
            let ids: Vec<String> = scope
                .split(',')
                .map(str::trim)
                .filter(|id| !id.is_empty())
                .map(str::to_owned)
                .collect();
            (!ids.is_empty()).then_some(ids)
        }
        _ => None,
    };
    Ok(Some(Snippet {
        name: name.to_owned(),
        prefixes,
        body,
        description,
        scope,
    }))
}

/// A string, or an array of strings, as a list.
fn string_or_list(value: &Value) -> Option<Vec<String>> {
    match value {
        Value::String(text) => Some(vec![text.clone()]),
        Value::Array(items) => items
            .iter()
            .map(|item| item.as_str().map(str::to_owned))
            .collect(),
        _ => None,
    }
}

/// A string, or an array of strings joined with line breaks (VS Code's multi-line bodies).
fn string_or_lines(value: &Value) -> Option<String> {
    string_or_list(value).map(|lines| lines.join("\n"))
}
