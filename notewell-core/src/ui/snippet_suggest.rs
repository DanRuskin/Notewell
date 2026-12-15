//! The snippet suggestions of both editors: the `TextSuggestionController` an editable code
//! editor (`editor.rs`) and the Rendered Markdown view's rich editor (`rendered.rs`) carry,
//! whose provider lists the user snippets (`snippet_state.rs`) whose prefix starts with the
//! word before the caret. The two share the matching and expansion (`suggest`); they differ
//! only in the text agg-gui hands over and so in what the current line is:
//!
//! - The code editor hands over the whole text. The current line (`TM_CURRENT_LINE`) is the
//!   caret's line of it and the line index (`TM_LINE_INDEX`) comes from the editor's history,
//!   which keeps one.
//! - The rich editor hands over only the plain text of the caret's block (a paragraph, heading,
//!   list item or table cell as the user sees it, without Markdown punctuation; in a code
//!   block the caret's line), never the whole document. The current line is that block text.
//!   The line index is the caret's line within it (hard line breaks separate its lines), so 0
//!   in most blocks: where the block sits in the file is not known without writing the
//!   document out as Markdown, which the provider must not do per keystroke. The language is
//!   the document's, so a `.md` file's view offers the `markdown` snippets.
//!
//! The word is the run of letters, digits and `_` ending at the caret, found with agg-gui's
//! word helpers. The document's language and path are read from the workspace when the
//! provider is asked, not when the editor is built: the language picks the snippet file
//! (`snippets::vscode_language_id`), and a tab can be saved under a new name. Each row is its
//! snippet expanded at that moment (today's date, the line it goes into, the clipboard), so
//! accepting it inserts exactly what the row was made from, with the caret where the snippet
//! puts it (agg-gui's `TextSuggestion::with_caret_offset`).
//!
//! agg-gui asks after every typed character, so the provider only looks outwards from the
//! caret: back to the start of the word, and to either end of the caret's line. Only when
//! some snippet matches does it read the current line and the clock, and only when a matched
//! body names them does it read the clipboard (`CLIPBOARD`: the system clipboard may be huge,
//! or rendered on demand by the app that owns it) and the line index (`TM_LINE_INDEX`,
//! `TM_LINE_NUMBER`: counting lines may scan the text up to the caret) ([`snippet_context`]).
//!
//! Enter never accepts (`with_accept_on_enter(false)`): in an editor it starts a new line.
//! Tab accepts, Escape closes.

use std::path::PathBuf;

use agg_gui::widgets::text_field_core::{paragraph_range_at, prev_char_boundary, word_range_at};
use agg_gui::widgets::{TextSuggestion, TextSuggestionController, TextSuggestionList};
use agg_gui::TextAreaHistory;

use super::state::{doc_id, AppState, DocId};
use crate::language::Language;
use crate::snippets::{expand, random_seed, vscode_language_id, Match, SnippetContext};

/// The suggestion controller for the code editor of document `doc`, whose undo steps and line
/// index are `history`.
pub(super) fn snippet_suggestions(
    state: &AppState,
    doc: DocId,
    history: TextAreaHistory,
) -> TextSuggestionController {
    let state = state.clone();
    TextSuggestionController::new(move |text: &str, caret: usize| {
        let line = Line {
            current: |text: &str, caret: usize| {
                let (start, end) = paragraph_range_at(text, caret);
                text[start..end].to_owned()
            },
            index: |_: &str, _: usize| history.caret_line_col().0,
        };
        suggest(&state, doc, text, caret, line)
    })
    .with_accept_on_enter(false)
}

/// The suggestion controller for the Rendered view's rich editor over document `doc`, which
/// asks about the caret's block text (see the module header).
pub(super) fn rendered_snippet_suggestions(
    state: &AppState,
    doc: DocId,
) -> TextSuggestionController {
    let state = state.clone();
    TextSuggestionController::new(move |text: &str, caret: usize| {
        let line = Line {
            current: |text: &str, _: usize| text.to_owned(),
            index: |text: &str, caret: usize| text[..caret].matches('\n').count(),
        };
        suggest(&state, doc, text, caret, line)
    })
    .with_accept_on_enter(false)
}

/// How an editor's provider finds the caret's line in the text it is handed: its whole text
/// (`TM_CURRENT_LINE`) and its zero-based index (`TM_LINE_INDEX`), each from the text and the
/// caret.
struct Line<C, I> {
    current: C,
    index: I,
}

/// The snippets for the word before byte `caret` of `text`, in document `doc`. `line` is
/// asked only when some snippet matches, its index only when a matched body uses it.
fn suggest<C, I>(
    state: &AppState,
    doc: DocId,
    text: &str,
    caret: usize,
    line: Line<C, I>,
) -> TextSuggestionList
where
    C: FnOnce(&str, usize) -> String,
    I: FnOnce(&str, usize) -> usize,
{
    let Some(start) = word_start(text, caret) else {
        return TextSuggestionList::empty();
    };
    let word = &text[start..caret];
    let Some((language, path)) = language_and_path(state, doc) else {
        return TextSuggestionList::empty();
    };
    let language_id = vscode_language_id(language, path.as_deref());
    let matches = match state.snippet_cells().try_set() {
        Some(set) => set.matches(language_id, word),
        None => return TextSuggestionList::empty(),
    };
    if matches.is_empty() {
        return TextSuggestionList::empty();
    }
    let context = snippet_context(
        &matches,
        SnippetContext {
            now: state.platform().local_date_time(),
            file_path: path,
            current_line: (line.current)(text, caret),
            current_word: word.to_owned(),
            line_index: 0,
            clipboard: None,
            random_seed: random_seed(),
        },
        || (line.index)(text, caret),
        agg_gui::clipboard::get_text,
    );
    let rows = matches
        .into_iter()
        .map(|m| {
            let expansion = expand(&m.body, &context);
            let row = TextSuggestion::new(expansion.text)
                .with_label(m.prefix)
                .with_detail(m.name)
                .with_caret_offset(expansion.caret);
            if m.description.is_empty() {
                row
            } else {
                row.with_description(m.description)
            }
        })
        .collect();
    TextSuggestionList::new(start, caret - start, rows)
}

/// `base` with the line index and the clipboard filled in, each read only when some body of
/// `matches` names a variable that shows it: `TM_LINE_INDEX` or `TM_LINE_NUMBER` asks
/// `line_index`, `CLIPBOARD` asks `clipboard`. The test is a plain substring test of the body,
/// so a body that only mentions the name in its text costs one needless read, never a wrong
/// expansion. A value not read stays as `base` has it.
fn snippet_context(
    matches: &[Match],
    base: SnippetContext,
    line_index: impl FnOnce() -> usize,
    clipboard: impl FnOnce() -> Option<String>,
) -> SnippetContext {
    let uses = |names: &[&str]| {
        matches
            .iter()
            .any(|m| names.iter().any(|name| m.body.contains(name)))
    };
    let mut context = base;
    if uses(&["TM_LINE_INDEX", "TM_LINE_NUMBER"]) {
        context.line_index = line_index();
    }
    if uses(&["CLIPBOARD"]) {
        context.clipboard = clipboard();
    }
    context
}

/// Where the word ending at byte `caret` of `text` starts: the run of letters, digits and `_`
/// before the caret. `None` when the character before the caret is not one of those.
fn word_start(text: &str, caret: usize) -> Option<usize> {
    if caret == 0 || caret > text.len() || !text.is_char_boundary(caret) {
        return None;
    }
    let before = prev_char_boundary(text, caret);
    let c = text[before..caret].chars().next()?;
    if !(c.is_alphanumeric() || c == '_') {
        return None;
    }
    // The run around the character before the caret; its end may lie past the caret.
    Some(word_range_at(text, before).0)
}

/// Document `doc`'s language and path now, `None` once it is closed (or while the workspace
/// is being changed).
fn language_and_path(state: &AppState, doc: DocId) -> Option<(Language, Option<PathBuf>)> {
    let ws = state.workspace().try_borrow().ok()?;
    let document = ws.documents().iter().find(|d| doc_id(d) == doc)?;
    Some((document.language(), document.path().map(PathBuf::from)))
}

#[cfg(test)]
mod tests {
    use super::{snippet_context, word_start, Match, SnippetContext};
    use crate::snippets::LocalDateTime;

    fn matched(body: &str) -> Match {
        Match {
            prefix: "p".to_owned(),
            name: "n".to_owned(),
            description: String::new(),
            body: body.to_owned(),
        }
    }

    fn base() -> SnippetContext {
        SnippetContext {
            now: LocalDateTime::new(2026, 12, 14, 9, 30, 0, 60).expect("valid"),
            file_path: None,
            current_line: String::new(),
            current_word: "p".to_owned(),
            line_index: 0,
            clipboard: None,
            random_seed: 1,
        }
    }

    #[test]
    fn bodies_without_those_variables_read_neither_the_clipboard_nor_the_line_index() {
        let matches = [matched("${CURRENT_YEAR} $1"), matched("plain")];
        let context = snippet_context(
            &matches,
            base(),
            || panic!("the line index was counted"),
            || panic!("the clipboard was read"),
        );
        assert_eq!(context, base());
    }

    #[test]
    fn a_body_naming_a_variable_reads_its_value() {
        let matches = [matched("plain"), matched("pasted: $CLIPBOARD")];
        let context = snippet_context(
            &matches,
            base(),
            || panic!("the line index was counted"),
            || Some("clip".to_owned()),
        );
        assert_eq!(context.clipboard.as_deref(), Some("clip"));

        for body in ["line ${TM_LINE_INDEX}", "line $TM_LINE_NUMBER"] {
            let context = snippet_context(
                &[matched(body)],
                base(),
                || 7,
                || panic!("the clipboard was read"),
            );
            assert_eq!(context.line_index, 7, "{body}");
        }
    }

    #[test]
    fn the_word_is_the_run_of_word_characters_before_the_caret() {
        assert_eq!(word_start("say cu", 6), Some(4));
        assert_eq!(word_start("a_b9", 4), Some(0));
        assert_eq!(word_start("x.été", "x.été".len()), Some(2));
        assert_eq!(
            word_start("cu rdate", 2),
            Some(0),
            "the caret ends the word"
        );
        assert_eq!(
            word_start("curdate", 2),
            Some(0),
            "even inside a longer word"
        );
        assert_eq!(word_start("cu ", 3), None, "after a space");
        assert_eq!(word_start("", 0), None);
        assert_eq!(word_start("é", 1), None, "inside a character");
        assert_eq!(word_start("ab", 9), None, "past the end");
    }
}
