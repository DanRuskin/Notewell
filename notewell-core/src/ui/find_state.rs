//! Find / Replace and Go to line as `AppState` actions: the state the find bar
//! (`find_bar.rs`) and the Go to line sheet (`goto_line.rs`) show, and what their keys and
//! buttons do. The matching itself is `crate::search`; this module applies it to the active
//! document's shared edit buffer.
//!
//! The state is one [`FindCells`] per app, so the query, the replacement, the options and
//! whether the bar is open survive switching tabs.
//!
//! No action keeps a list of the matches or copies the text, so a 100 MB file stays quick to
//! search: the query compiles once per query and options (`search::Search`); typing it, Find
//! next and Find previous select the match nearest the selection, scanning only as far as that
//! match; Replace All builds the new text in one pass. The bar's "2 of 5" comes from a count
//! (`find_state/count.rs`) that walks the matches a piece at a time, a piece per read of the status
//! (each frame the bar paints), asking for another frame until it is done; meanwhile the bar
//! shows the matches counted so far with a `+` ("? of 3120+"). The count starts over when the
//! query, the options, the active document or its content epoch changes.
//!
//! Find next, Find previous and Replace start their walks of the matches from a place the
//! count's walk has passed (`Count::sync_at_or_before`), so what they select or replace is
//! always one of the matches the count numbers, never a range a walk from the caret would find
//! inside a run of overlapping matches (`search/anchor.rs`). Replace checks the selection that
//! way, writes the replacement over it in the buffer, and records that as one undo step,
//! without building the text again.
//!
//! Selecting a match sets the buffer's anchor to its start and its caret to its end; the
//! `TextArea` showing the buffer scrolls an externally moved caret into view at its next
//! layout. A replacement writes the buffer and bumps its epoch, so the document turns dirty and
//! the editor reflows; the document records it as an undo step of its own
//! (`Document::note_outside_edit`, `TextAreaHistory::record_outside_change`), so the editor's
//! undo takes back each Replace on its own, and a Replace All (`Document::set_text`) as one
//! step.
//!
//! The search runs over the source, so every action that selects or replaces (opening the
//! bar, Find next and previous, typing a query, changing an option, Replace, Replace All, Go
//! to line) first moves a Markdown tab shown Rendered to Split: the user may have switched
//! back to Rendered with the bar open, and there the selection would be invisible. A
//! replacement also counts as an outside edit of the document
//! (`Document::note_outside_edit`), so a rendered view showing it is rebuilt.

use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::rc::Rc;

use agg_gui::TextEditState;

use super::editor::EDITOR_FOCUS_ID;
use super::state::{changed, doc_id, AppState, DocId};
use crate::document::MarkdownView;
use crate::search::{Search, SearchOptions};
use count::{Compiled, Count, CountKey};

mod count;

/// The focus id of the find bar's query field.
pub const FIND_FOCUS_ID: agg_gui::focus::FocusId = 0x4e57_0002;
/// The focus id of the find bar's replacement field.
pub const REPLACE_FOCUS_ID: agg_gui::focus::FocusId = 0x4e57_0003;
/// The focus id of the Go to line field.
pub const GOTO_FOCUS_ID: agg_gui::focus::FocusId = 0x4e57_0004;

/// The find bar's and the Go to line sheet's state (see the module header).
#[derive(Default)]
pub struct FindCells {
    open: Cell<bool>,
    replace_mode: Cell<bool>,
    /// Bumped by every open, so the bar is rebuilt and its field takes the keyboard afresh.
    generation: Cell<u64>,
    query: Rc<RefCell<String>>,
    replacement: Rc<RefCell<String>>,
    options: Cell<SearchOptions>,
    /// The query compiled, for the query and options it was compiled from.
    compiled: RefCell<Option<Rc<Compiled>>>,
    /// The matches counted so far (see the module header).
    count: RefCell<Option<Count>>,
    goto_visible: Rc<Cell<bool>>,
    goto_generation: Cell<u64>,
    goto_input: Rc<RefCell<String>>,
    goto_error: RefCell<String>,
}

/// The active document's identity, buffer and read-only state.
struct Active {
    id: DocId,
    edit: Rc<RefCell<TextEditState>>,
    read_only: bool,
}

impl AppState {
    // ---- reading ----------------------------------------------------------------------

    /// Whether the find bar shows.
    pub fn find_open(&self) -> bool {
        self.find_cells().open.get()
    }

    /// Whether the find bar shows its replace row.
    pub fn find_replace_mode(&self) -> bool {
        self.find_cells().replace_mode.get()
    }

    /// Changes whenever the find bar must be rebuilt (opened, closed, replace row toggled).
    pub fn find_generation(&self) -> u64 {
        self.find_cells().generation.get()
    }

    /// The query, shared with the bar's field.
    pub fn find_query_cell(&self) -> Rc<RefCell<String>> {
        Rc::clone(&self.find_cells().query)
    }

    /// The replacement, shared with the bar's field.
    pub fn find_replacement_cell(&self) -> Rc<RefCell<String>> {
        Rc::clone(&self.find_cells().replacement)
    }

    pub fn find_options(&self) -> SearchOptions {
        self.find_cells().options.get()
    }

    /// Whether the active document refuses edits (the replace controls are disabled).
    pub fn active_read_only(&self) -> bool {
        self.active().is_some_and(|a| a.read_only)
    }

    /// The query compiled with the options (kept until either changes).
    fn compiled(&self) -> Rc<Compiled> {
        let cells = self.find_cells();
        let query = cells.query.borrow();
        let options = cells.options.get();
        if let Some(compiled) = &*cells.compiled.borrow() {
            if compiled.is_for(&query, options) {
                return Rc::clone(compiled);
            }
        }
        let compiled = Rc::new(Compiled::new(&query, options));
        *cells.compiled.borrow_mut() = Some(Rc::clone(&compiled));
        compiled
    }

    /// What the bar says about the matches: "" for an empty query, "No results", "2 of 5"
    /// (the selection is the second match), "? of 5" (it is none of them), or the error; while
    /// the matches are still being counted, the count so far with a `+` ("2 of 3120+", "? of
    /// 3120+" until the count reaches the selection). The flag is true for an error.
    ///
    /// Each read counts the next piece of the matches and, while some are left, asks for
    /// another frame (see the module header).
    pub fn find_status(&self) -> (String, bool) {
        let compiled = self.compiled();
        let search = match compiled.result() {
            Ok(Some(search)) => search,
            Ok(None) => return (String::new(), false),
            Err(err) => return (err.to_string(), true),
        };
        let Some(active) = self.active() else {
            return (String::new(), false);
        };
        let st = active.edit.borrow();
        let key = CountKey {
            compiled: Rc::clone(&compiled),
            doc: active.id,
            epoch: st.epoch,
        };
        let cells = self.find_cells();
        let mut count = cells.count.borrow_mut();
        let count = match &mut *count {
            Some(count) if count.is_for(&key) => count,
            slot => slot.insert(Count::new(key)),
        };
        if !count.is_done() {
            count.step(search, &st.text);
            if !count.is_done() {
                changed();
            }
        }
        let (counted, done) = (count.counted(), count.is_done());
        if done && counted == 0 {
            return ("No results".to_owned(), false);
        }
        let selection = st.cursor.min(st.anchor)..st.cursor.max(st.anchor);
        let index = count.index_of(search, &st.text, selection);
        let more = if done { "" } else { "+" };
        let text = match index {
            Some(i) => format!("{} of {counted}{more}", i + 1),
            None => format!("? of {counted}{more}"),
        };
        (text, false)
    }

    // ---- opening and closing ----------------------------------------------------------

    /// Ctrl+F (`replace` false) / Ctrl+H, Cmd+Option+F on macOS (true): show the bar, its query taken from the
    /// editor's selection when that is one non-empty line, and give the query the keyboard
    /// with its text selected. A Markdown tab in the Rendered view switches to Split, since
    /// the search runs over the source, and an SVG in its Rendered view to its Source. A
    /// picture's tab has no text: the status bar says so and nothing opens.
    pub fn open_find(&self, replace: bool) {
        if self.refuse_on_preview("Find") {
            return;
        }
        if self.active().is_none() {
            return;
        }
        let selected = self.one_line_selection();
        let cells = self.find_cells();
        if let Some(text) = selected {
            *cells.query.borrow_mut() = text;
        }
        cells.open.set(true);
        cells.replace_mode.set(replace);
        bump(&cells.generation);
        self.show_source_of_rendered_markdown();
        self.focus_later(FIND_FOCUS_ID);
    }

    /// Esc: hide the bar and give the editor the keyboard back.
    pub fn close_find(&self) {
        let cells = self.find_cells();
        cells.open.set(false);
        bump(&cells.generation);
        self.focus_later(EDITOR_FOCUS_ID);
    }

    /// The chevron: show or hide the replace row.
    pub fn toggle_replace_mode(&self) {
        let cells = self.find_cells();
        cells.replace_mode.set(!cells.replace_mode.get());
        bump(&cells.generation);
        self.focus_later(FIND_FOCUS_ID);
    }

    // ---- options and navigation -------------------------------------------------------

    pub fn toggle_match_case(&self) {
        self.update_options(|o| o.match_case = !o.match_case);
    }

    pub fn toggle_whole_word(&self) {
        self.update_options(|o| o.whole_word = !o.whole_word);
    }

    pub fn toggle_regex(&self) {
        self.update_options(|o| o.regex = !o.regex);
    }

    fn update_options(&self, change: impl FnOnce(&mut SearchOptions)) {
        let cells = self.find_cells();
        let mut options = cells.options.get();
        change(&mut options);
        cells.options.set(options);
        self.select_from_selection_start();
    }

    /// The query was edited: select the first match from where the selection starts, so
    /// typing narrows onto the match under the caret (incremental search).
    pub fn find_query_changed(&self) {
        self.select_from_selection_start();
    }

    /// Enter / F3: select the next match after the selection, wrapping.
    pub fn find_next(&self) {
        let from = self.selection_bounds().map_or(0, |(_, hi)| hi);
        self.select_with(|search, text, anchor| {
            search
                .find_from_anchored(text, from, anchor)
                .or_else(|| search.find_from(text, 0))
        });
    }

    /// F3 (`back` false) / Shift+F3 (true) outside the find bar's fields, bar open or not:
    /// step to the next / previous match of the kept query; with no query yet, open the bar
    /// (find, not replace) so one can be typed.
    pub fn find_again(&self, back: bool) {
        if self.refuse_on_preview("Find") {
            return;
        }
        if self.find_cells().query.borrow().is_empty() {
            self.open_find(false);
        } else if back {
            self.find_prev();
        } else {
            self.find_next();
        }
    }

    /// Shift+Enter / Shift+F3: select the match before the selection, wrapping.
    pub fn find_prev(&self) {
        let from = self.selection_bounds().map_or(0, |(lo, _)| lo);
        self.select_with(|search, text, anchor| {
            search
                .find_before_anchored(text, from, anchor)
                .or_else(|| search.find_before_anchored(text, text.len(), anchor))
        });
    }

    fn select_from_selection_start(&self) {
        let from = self.selection_bounds().map_or(0, |(lo, _)| lo);
        self.select_with(|search, text, anchor| {
            search
                .find_from_anchored(text, from, anchor)
                .or_else(|| search.find_from(text, 0))
        });
    }

    /// Select the match `pick` finds in the active buffer's text, given the count's sync
    /// places (see [`with_text_and_anchor`](Self::with_text_and_anchor)).
    fn select_with(
        &self,
        pick: impl FnOnce(&Search, &str, &dyn Fn(usize) -> usize) -> Option<Range<usize>>,
    ) {
        self.show_source_of_rendered_markdown();
        let compiled = self.compiled();
        let (Some(search), Some(active)) = (compiled.search(), self.active()) else {
            return changed();
        };
        let range = self.with_text_and_anchor(&compiled, &active, |text, anchor| {
            pick(search, text, anchor)
        });
        if let Some(range) = range {
            let mut st = active.edit.borrow_mut();
            st.anchor = range.start;
            st.cursor = range.end;
        }
        changed();
    }

    // ---- replacing ----------------------------------------------------------------------

    /// Replace: when the selection is a match, replace it; then select the next match.
    pub fn replace_current(&self) {
        let Some(active) = self.active().filter(|a| !a.read_only) else {
            return;
        };
        self.show_source_of_rendered_markdown();
        if let Some(sel) = self.selection() {
            let compiled = self.compiled();
            let search = match compiled.result() {
                Ok(search) => search,
                Err(err) => return self.set_message(err.to_string()),
            };
            let replacement = self.find_cells().replacement.borrow().clone();
            let inserted = search.and_then(|search| {
                self.with_text_and_anchor(&compiled, &active, |text, anchor| {
                    search.replacement_at(text, &sel, &replacement, anchor)
                })
            });
            if let Some(inserted) = inserted {
                // The match is written over in place, so the buffer is not built again.
                {
                    let mut st = active.edit.borrow_mut();
                    let end = sel.start + inserted.len();
                    st.text.replace_range(sel, &inserted);
                    st.anchor = end;
                    st.cursor = end;
                    st.note_text_change();
                }
                if let Some(doc) = self.workspace().borrow_mut().active_document_mut() {
                    doc.note_outside_edit();
                }
            }
        }
        self.find_next();
    }

    /// Replace All: replace every match in the active document and say how many.
    pub fn replace_all(&self) {
        let Some(active) = self.active().filter(|a| !a.read_only) else {
            return;
        };
        self.show_source_of_rendered_markdown();
        let compiled = self.compiled();
        let search = match compiled.result() {
            Ok(Some(search)) => search,
            Ok(None) => return self.set_message("No results to replace"),
            Err(err) => return self.set_message(err.to_string()),
        };
        let replacement = self.find_cells().replacement.borrow().clone();
        // The new text is built from the buffer in place, without a copy of it.
        let (replaced, caret) = {
            let st = active.edit.borrow();
            (search.replace_all(&st.text, &replacement), st.cursor)
        };
        match replaced {
            None => self.set_message("No results to replace"),
            Some((new_text, count)) => {
                {
                    let mut ws = self.workspace().borrow_mut();
                    if let Some(doc) = ws.active_document_mut() {
                        doc.set_text(new_text);
                        doc.set_cursor(caret);
                    }
                }
                let s = if count == 1 { "" } else { "s" };
                self.set_message(format!("Replaced {count} occurrence{s}"));
            }
        }
    }

    // ---- Go to line -------------------------------------------------------------------

    /// The Go to line sheet's visibility cell.
    pub fn goto_visible(&self) -> Rc<Cell<bool>> {
        Rc::clone(&self.find_cells().goto_visible)
    }

    /// Changes whenever the Go to line sheet opens (its content is rebuilt).
    pub fn goto_generation(&self) -> u64 {
        self.find_cells().goto_generation.get()
    }

    /// The Go to line input, shared with the sheet's field.
    pub fn goto_input_cell(&self) -> Rc<RefCell<String>> {
        Rc::clone(&self.find_cells().goto_input)
    }

    /// Why the last Go attempt failed; empty when it did not.
    pub fn goto_error(&self) -> String {
        self.find_cells().goto_error.borrow().clone()
    }

    /// Ctrl+G / a click on "Ln x, Col y": ask for a line. A Markdown tab in the Rendered view
    /// switches to Split so the caret it moves can be seen (an SVG to its Source). Refused on
    /// a picture's tab, which has no lines.
    pub fn open_goto(&self) {
        if self.refuse_on_preview("Go to line") || self.active().is_none() {
            return;
        }
        let cells = self.find_cells();
        cells.goto_input.borrow_mut().clear();
        cells.goto_error.borrow_mut().clear();
        bump(&cells.goto_generation);
        cells.goto_visible.set(true);
        self.show_source_of_rendered_markdown();
        self.focus_later(GOTO_FOCUS_ID);
    }

    /// Enter in the sheet: go to the line (clamped to the document) or say what is wrong.
    pub fn goto_commit(&self) {
        self.show_source_of_rendered_markdown();
        let input = self.find_cells().goto_input.borrow().clone();
        match parse_line_col(&input) {
            Ok((line, col)) => {
                {
                    let mut ws = self.workspace().borrow_mut();
                    if let Some(doc) = ws.active_document_mut() {
                        // Read the buffer in place: a copy of a large file per Go is not needed.
                        let offset = offset_of_line_col(&doc.edit_state().borrow().text, line, col);
                        doc.set_cursor(offset);
                    }
                }
                self.goto_cancel();
            }
            Err(message) => {
                *self.find_cells().goto_error.borrow_mut() = message;
                changed();
            }
        }
    }

    /// Esc or Cancel in the sheet: close it and give the editor the keyboard back.
    pub fn goto_cancel(&self) {
        self.find_cells().goto_visible.set(false);
        self.focus_later(EDITOR_FOCUS_ID);
    }

    // ---- helpers ------------------------------------------------------------------------

    /// Run `f` on the active buffer's text with an anchor for `search/anchor.rs`: the count's
    /// sync places when the count is of `compiled` in this text (`Count::sync_at_or_before`),
    /// otherwise 0, the start of the text.
    fn with_text_and_anchor<R>(
        &self,
        compiled: &Rc<Compiled>,
        active: &Active,
        f: impl FnOnce(&str, &dyn Fn(usize) -> usize) -> R,
    ) -> R {
        let st = active.edit.borrow();
        let key = CountKey {
            compiled: Rc::clone(compiled),
            doc: active.id,
            epoch: st.epoch,
        };
        let count = self.find_cells().count.borrow();
        let count = count.as_ref().filter(|c| c.is_for(&key));
        let anchor = |at: usize| count.map_or(0, |c| c.sync_at_or_before(at));
        f(&st.text, &anchor)
    }

    /// The active text document; `None` for a picture's tab, which has no text to search.
    fn active(&self) -> Option<Active> {
        let ws = self.workspace().borrow();
        ws.active_document()
            .filter(|d| !d.is_viewer_only())
            .map(|doc| Active {
                id: doc_id(doc),
                edit: doc.edit_state(),
                read_only: doc.is_read_only(),
            })
    }

    /// The active buffer's selection as `(start, end)`, empty or not.
    fn selection_bounds(&self) -> Option<(usize, usize)> {
        let active = self.active()?;
        let st = active.edit.borrow();
        Some((st.cursor.min(st.anchor), st.cursor.max(st.anchor)))
    }

    /// The active buffer's non-empty selection as a range.
    fn selection(&self) -> Option<Range<usize>> {
        let (lo, hi) = self.selection_bounds()?;
        (hi > lo).then_some(lo..hi)
    }

    /// The active buffer's selected text when it is one non-empty line (a query to start from).
    pub(super) fn one_line_selection(&self) -> Option<String> {
        let active = self.active()?;
        let st = active.edit.borrow();
        let (lo, hi) = st.selection_range()?;
        let selected = &st.text[lo..hi];
        (!selected.contains('\n')).then(|| selected.to_owned())
    }

    /// Switch a Markdown tab in the Rendered view to Split, and an SVG's picture to its Source,
    /// so a selection in the source can be seen.
    pub(super) fn show_source_of_rendered_markdown(&self) {
        let (rendered, svg_picture) = {
            let ws = self.workspace().borrow();
            let doc = ws.active_document();
            (
                doc.is_some_and(|d| {
                    d.language().is_markdown() && d.markdown_view == MarkdownView::Rendered
                }),
                doc.is_some_and(|d| d.is_svg() && d.shows_picture()),
            )
        };
        if rendered {
            self.set_markdown_view(MarkdownView::Split);
        } else if svg_picture {
            self.set_markdown_view(MarkdownView::Source);
        }
    }

    /// On a picture or model tab, explain why this command requires text.
    fn refuse_on_preview(&self, what: &str) -> bool {
        let name = {
            let ws = self.workspace().borrow();
            ws.active_document()
                .filter(|d| d.is_viewer_only())
                .map(|d| {
                    (
                        d.name().to_owned(),
                        if d.is_image() { "picture" } else { "3D model" },
                    )
                })
        };
        match name {
            Some((name, kind)) => {
                self.set_message(format!("{what} works on text; {name} is a {kind}"));
                true
            }
            None => false,
        }
    }
}

/// The Find and replace shortcut as the tooltips name it: "Ctrl+H", or "Cmd+Option+F" on
/// macOS (see `ui::is_replace_shortcut`).
pub fn replace_shortcut_label() -> &'static str {
    match agg_gui::current_platform() {
        agg_gui::Platform::MacOS => "Cmd+Option+F",
        _ => "Ctrl+H",
    }
}

fn bump(cell: &Cell<u64>) {
    cell.set(cell.get().wrapping_add(1));
    changed();
}

/// Parse Go to line input: `line` or `line:col`, both 1-based, spaces around them allowed.
pub fn parse_line_col(input: &str) -> Result<(usize, usize), String> {
    let input = input.trim();
    if input.is_empty() {
        return Err("Type a line number".to_owned());
    }
    let (line, col) = match input.split_once(':') {
        Some((line, col)) => (line.trim(), Some(col.trim())),
        None => (input, None),
    };
    let number = |s: &str, what: &str| -> Result<usize, String> {
        match s.parse::<usize>() {
            Ok(n) if n >= 1 => Ok(n),
            _ => Err(format!("{what} must be a whole number from 1")),
        }
    };
    let line = number(line, "The line")?;
    let col = match col {
        Some(col) => number(col, "The column")?,
        None => 1,
    };
    Ok((line, col))
}

/// The byte offset of 1-based `line` and `col` (in chars) in `text`, each clamped: past the
/// last line is the last line, past the end of a line is its end.
pub fn offset_of_line_col(text: &str, line: usize, col: usize) -> usize {
    let mut start = 0;
    for _ in 1..line {
        match text[start..].find('\n') {
            Some(i) => start += i + 1,
            None => break,
        }
    }
    let line_text = &text[start..];
    let line_text = &line_text[..line_text.find('\n').unwrap_or(line_text.len())];
    start
        + line_text
            .char_indices()
            .nth(col.saturating_sub(1))
            .map_or(line_text.len(), |(i, _)| i)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_col_input_parses_or_explains() {
        assert_eq!(parse_line_col("12"), Ok((12, 1)));
        assert_eq!(parse_line_col(" 3 : 7 "), Ok((3, 7)));
        assert!(parse_line_col("").is_err());
        assert!(parse_line_col("0").is_err());
        assert!(parse_line_col("abc").is_err());
        assert!(parse_line_col("4:").is_err());
        assert!(parse_line_col("-1").is_err());
    }

    #[test]
    fn line_col_offsets_clamp_to_the_text() {
        let text = "one\ntwö\nthree";
        assert_eq!(offset_of_line_col(text, 1, 1), 0);
        assert_eq!(offset_of_line_col(text, 2, 3), 6);
        assert_eq!(offset_of_line_col(text, 2, 4), 8, "after the 2-byte ö");
        assert_eq!(offset_of_line_col(text, 2, 99), 8, "the end of line 2");
        assert_eq!(offset_of_line_col(text, 99, 1), 9, "the last line");
        assert_eq!(offset_of_line_col(text, 3, 99), text.len());
        assert_eq!(offset_of_line_col("", 5, 5), 0);
    }
}
