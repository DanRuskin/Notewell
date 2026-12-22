//! Searching the files of the folder sidebar as `AppState` actions: the state the sidebar's
//! search panel (`folder_search_panel.rs`) and its list of results (`folder_search_results.rs`)
//! show, and what their keys and buttons do. The search itself is `crate::folder_search`.
//!
//! The state is one [`FolderSearchCells`] per app, so the query, the options, the results,
//! which of them are collapsed and how far they are scrolled survive the sidebar being hidden,
//! shown and rebuilt. None of it is saved in the session, and the options are not the find
//! bar's.
//!
//! **When it searches.** [`SEARCH_DELAY`] after the last keystroke, and at once on Enter, a
//! changed option, a changed limit or a new sidebar root. Editing or saving a file does not
//! search again; Enter does. The clock is agg-gui's (`agg_gui::clock`, which tests advance).
//! [`AppState::poll_folder_search`] runs from the per-frame sync (`AppState::sync_frame`),
//! starts a search that is due and takes in what a running one found. `ui::FrameSync` asks for
//! the frames: one when the delay is over, one after another while a search runs, none while
//! idle.
//!
//! **Which results show.** A new query drops the running search at once, but the results of the
//! last one stay until the new one finds its first match or ends, so typing does not flicker;
//! they are then replaced as a whole and never mixed. An invalid regex clears them.
//!
//! **What it searches.** The sidebar's root, or one folder in it ("Find in Folder...", the
//! *limit*), with the unsaved text of the open tabs in place of their files as they were when
//! the search started.
//!
//! **Going to a match** opens its file and selects the match as the find bar does
//! (`find_state.rs`): anchor at its start, caret at its end, a Markdown tab in the Rendered view
//! switched to one that shows the source. The text may have changed since, so the match is
//! looked for again (`folder_search::locate`). An editor scrolls to a caret moved after its
//! first layout, not to where the caret is when it is built, so the match waits for the opened
//! file's editor ([`AppState::select_pending_match`], from the root's last child,
//! `ui::LateFocus`), as `AppState::focus_later`'s request does.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use agg_gui::clock;
use agg_gui::focus::FocusId;
use agg_gui::Rect;
use web_time::Instant;

use super::editor::EDITOR_FOCUS_ID;
use super::folder_tree::{folder_name, ROW_HEIGHT};
use super::state::{changed, doc_id, index_of, native_path, AppState, DocId};
use crate::folder_search::{
    locate, FileMatches, FolderMatch, FolderSearch, Running, Summary, MAX_MATCHES,
};
use crate::search::{Search, SearchOptions};

/// The focus id of the sidebar's search field.
pub const FOLDER_SEARCH_FOCUS_ID: FocusId = 0x4e57_0005;
/// The focus id of the list of results.
pub const RESULTS_FOCUS_ID: FocusId = 0x4e57_0006;

/// How long after the last keystroke the search starts.
pub const SEARCH_DELAY: Duration = Duration::from_millis(200);

/// A file with matches, as the list shows it.
pub struct ResultFile {
    pub found: FileMatches,
    /// The file's name.
    pub name: String,
    /// Its folder from the sidebar's root, as this system writes it; empty in the root itself.
    pub folder: String,
    /// Its matches are not listed.
    pub collapsed: bool,
}

/// One row of the list: a file, or one of its matches, by index.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResultRow {
    File(usize),
    Match(usize, usize),
}

/// What one search found so far, as the list shows it.
#[derive(Default)]
pub struct Results {
    files: Vec<ResultFile>,
    rows: Vec<ResultRow>,
    matches: usize,
    /// What was searched for; `None` before the first search.
    search: Option<Search>,
    /// The sidebar's root then.
    root: PathBuf,
}

impl Results {
    pub fn files(&self) -> &[ResultFile] {
        &self.files
    }

    /// The rows the list shows, top to bottom.
    pub fn rows(&self) -> &[ResultRow] {
        &self.rows
    }

    fn extend(&mut self, found: Vec<FileMatches>) {
        for found in found {
            let relative = found.path.strip_prefix(&self.root).unwrap_or(&found.path);
            let folder = relative.parent().map(native_path).unwrap_or_default();
            self.matches += found.matches.len();
            self.files.push(ResultFile {
                name: folder_name(&found.path),
                folder,
                collapsed: false,
                found,
            });
            self.push_rows(self.files.len() - 1);
        }
    }

    fn push_rows(&mut self, file: usize) {
        self.rows.push(ResultRow::File(file));
        if !self.files[file].collapsed {
            let matches = self.files[file].found.matches.len();
            self.rows
                .extend((0..matches).map(|m| ResultRow::Match(file, m)));
        }
    }

    fn set_collapsed(&mut self, file: usize, collapsed: bool) {
        self.files[file].collapsed = collapsed;
        self.rows.clear();
        for file in 0..self.files.len() {
            self.push_rows(file);
        }
    }
}

/// A search under way.
struct Run {
    running: Running,
    search: Search,
    root: PathBuf,
    /// Its results are the ones that show; until then the last search's do.
    shown: bool,
}

/// A match to select in the document `doc`.
struct PendingMatch {
    doc: DocId,
    found: FolderMatch,
    search: Search,
}

/// The sidebar search's state (see the module header).
#[derive(Default)]
pub struct FolderSearchCells {
    query: Rc<RefCell<String>>,
    options: Cell<SearchOptions>,
    include_ignored: Cell<bool>,
    /// The folder the search is limited to; `None` for the whole sidebar.
    limit: RefCell<Option<PathBuf>>,
    /// The sidebar's root as last seen.
    root: RefCell<Option<PathBuf>>,
    /// When the search a keystroke asked for starts.
    due: Cell<Option<Instant>>,
    run: RefCell<Option<Run>>,
    results: RefCell<Results>,
    /// How the last search ended, and whether it failed; `None` while one is due or runs.
    outcome: Cell<Option<(Summary, bool)>>,
    /// Why the query cannot be searched for.
    error: RefCell<Option<String>>,
    selected: Cell<Option<ResultRow>>,
    /// The match to select once its document's editor has laid out.
    pending_match: RefCell<Option<PendingMatch>>,
    /// The list's scroll offset and its rows in view, shared with its `ScrollView`.
    offset: Rc<Cell<f64>>,
    viewport: Rc<Cell<Rect>>,
    /// Which of the two the sidebar shows, shared with their `Conditional`s.
    tree_shown: Rc<Cell<bool>>,
    results_shown: Rc<Cell<bool>>,
    /// Select all of the field's text at its next layout.
    select_query: Cell<bool>,
}

impl AppState {
    // ---- reading ----------------------------------------------------------------------

    /// The query, shared with the search field.
    pub fn folder_search_query_cell(&self) -> Rc<RefCell<String>> {
        Rc::clone(&self.folder_search_cells().query)
    }

    /// Whether there is a query, so the results show instead of the tree.
    pub fn folder_search_active(&self) -> bool {
        !self.folder_search_cells().query.borrow().is_empty()
    }

    pub fn folder_search_options(&self) -> SearchOptions {
        self.folder_search_cells().options.get()
    }

    /// Whether files git ignores are searched too.
    pub fn folder_search_includes_ignored(&self) -> bool {
        self.folder_search_cells().include_ignored.get()
    }

    /// The folder the search is limited to, from the sidebar's root; `None` without a limit.
    pub fn folder_search_limit(&self) -> Option<String> {
        let cells = self.folder_search_cells();
        let limit = cells.limit.borrow();
        let root = cells.root.borrow();
        limit.as_deref().map(|folder| {
            let below = root.as_deref().and_then(|r| folder.strip_prefix(r).ok());
            native_path(below.unwrap_or(folder))
        })
    }

    /// Whether a search is due or runs.
    pub fn folder_search_busy(&self) -> bool {
        let cells = self.folder_search_cells();
        cells.due.get().is_some() || cells.run.borrow().is_some()
    }

    /// The line under the search field, and whether it is an error.
    pub fn folder_search_status(&self) -> (String, bool) {
        if !self.folder_search_active() {
            return (String::new(), false);
        }
        let cells = self.folder_search_cells();
        if let Some(error) = &*cells.error.borrow() {
            return (error.clone(), true);
        }
        let results = cells.results.borrow();
        let found = format!(
            "{} in {}",
            counted(results.matches, "match", "matches"),
            counted(results.files.len(), "file", "files")
        );
        if self.folder_search_busy() {
            let shown = cells.run.borrow().as_ref().is_some_and(|run| run.shown);
            let text = if shown && results.matches > 0 {
                format!("Searching... {found}")
            } else {
                "Searching...".to_owned()
            };
            return (text, false);
        }
        let Some((summary, failed)) = cells.outcome.get() else {
            return (String::new(), false);
        };
        let mut parts = vec![if results.matches == 0 {
            "No results".to_owned()
        } else {
            found
        }];
        if failed {
            parts.push("the search stopped before it finished".to_owned());
        }
        if summary.truncated {
            parts.push(format!("first {MAX_MATCHES} matches shown"));
        }
        let skipped = summary.skipped_too_large + summary.unreadable;
        if skipped > 0 {
            let files = counted(skipped, "file", "files");
            parts.push(format!("{files} too large or unreadable skipped"));
        }
        (parts.join(", "), failed)
    }

    /// Run `f` on the results that show.
    pub fn with_search_results<R>(&self, f: impl FnOnce(&Results) -> R) -> R {
        f(&self.folder_search_cells().results.borrow())
    }

    /// The selected row of the results.
    pub fn selected_result(&self) -> Option<ResultRow> {
        self.folder_search_cells().selected.get()
    }

    /// The results' scroll offset, kept across rebuilds.
    pub(super) fn results_offset(&self) -> Rc<Cell<f64>> {
        Rc::clone(&self.folder_search_cells().offset)
    }

    /// The part of the results in view (from their top, y down).
    pub(super) fn results_viewport(&self) -> Rc<Cell<Rect>> {
        Rc::clone(&self.folder_search_cells().viewport)
    }

    /// The visibility cells of the tree and of the results.
    pub(super) fn sidebar_shown_cells(&self) -> (Rc<Cell<bool>>, Rc<Cell<bool>>) {
        self.sync_sidebar_shown();
        let cells = self.folder_search_cells();
        (
            Rc::clone(&cells.tree_shown),
            Rc::clone(&cells.results_shown),
        )
    }

    /// Whether the field must select all its text now; reading it answers the request.
    pub(super) fn take_select_query(&self) -> bool {
        self.folder_search_cells().select_query.take()
    }

    // ---- per frame --------------------------------------------------------------------

    /// Whether the search needs another frame now (see the module header).
    pub(super) fn folder_search_wants_frame(&self) -> bool {
        let cells = self.folder_search_cells();
        cells.run.borrow().is_some() || cells.due.get().is_some_and(|due| clock::now() >= due)
    }

    /// When the search a keystroke asked for starts.
    pub(super) fn folder_search_due(&self) -> Option<Instant> {
        self.folder_search_cells().due.get()
    }

    /// Follow the sidebar's root, start a search that is due and take in what the running one
    /// found (see the module header).
    pub(super) fn poll_folder_search(&self) {
        let cells = self.folder_search_cells();
        let root = self.sidebar_root();
        if *cells.root.borrow() != root {
            // A limit outside the new root, or all of it, limits nothing that shows.
            let keeps = |limit: &PathBuf| {
                root.as_ref()
                    .is_some_and(|r| limit != r && limit.starts_with(r))
            };
            let limit = cells.limit.take().filter(keeps);
            *cells.limit.borrow_mut() = limit;
            *cells.root.borrow_mut() = root;
            self.run_folder_search();
        } else if cells.due.get().is_some_and(|due| clock::now() >= due) {
            self.run_folder_search();
        }
        self.take_in_results();
        self.sync_sidebar_shown();
    }

    fn take_in_results(&self) {
        let cells = self.folder_search_cells();
        let mut slot = cells.run.borrow_mut();
        let Some(run) = slot.as_mut() else {
            return;
        };
        let found = run.running.poll();
        let summary = run.running.summary();
        if found.is_empty() && !summary.done {
            return;
        }
        if !run.shown {
            run.shown = true;
            self.show_results(Results {
                search: Some(run.search.clone()),
                root: run.root.clone(),
                ..Results::default()
            });
        }
        cells.results.borrow_mut().extend(found);
        if summary.done {
            cells.outcome.set(Some((summary, run.running.failed())));
            *slot = None;
        }
        changed();
    }

    fn show_results(&self, results: Results) {
        let cells = self.folder_search_cells();
        *cells.results.borrow_mut() = results;
        cells.selected.set(None);
        cells.offset.set(0.0);
    }

    fn sync_sidebar_shown(&self) {
        let cells = self.folder_search_cells();
        let active = self.folder_search_active();
        cells.tree_shown.set(!active);
        cells.results_shown.set(active);
    }

    // ---- the query and what limits it -------------------------------------------------

    /// Ctrl+Shift+F: show the sidebar and give its search field the keyboard with the query
    /// selected, taken from the editor's selection when that is one non-empty line. With no
    /// folder in the sidebar the status bar says to open one.
    pub fn open_folder_search(&self) {
        if self.sidebar_root().is_none() {
            return self.set_message("Open a folder to search in its files");
        }
        if let Some(selected) = self.one_line_selection() {
            let query = self.folder_search_query_cell();
            if *query.borrow() != selected {
                *query.borrow_mut() = selected;
                self.run_folder_search();
            }
        }
        self.focus_folder_search();
    }

    /// "Find in Folder...": limit the search to `folder` (no limit when it is the sidebar's
    /// root) and give the field the keyboard.
    pub fn find_in_folder(&self, folder: &Path) {
        let root = self.sidebar_root();
        let Some(root) = root.filter(|root| folder.starts_with(root)) else {
            let folder = native_path(folder);
            return self.set_message(format!("{folder} is no longer in the sidebar"));
        };
        let limit = (folder != root).then(|| folder.to_path_buf());
        self.set_folder_search_limit(limit);
        self.focus_folder_search();
    }

    /// The x beside the limit: search the whole sidebar again.
    pub fn clear_folder_search_limit(&self) {
        self.set_folder_search_limit(None);
    }

    fn set_folder_search_limit(&self, limit: Option<PathBuf>) {
        let cells = self.folder_search_cells();
        if *cells.limit.borrow() != limit {
            *cells.limit.borrow_mut() = limit;
            self.run_folder_search();
        }
    }

    fn focus_folder_search(&self) {
        if !self.workspace().borrow().sidebar_visible() {
            self.toggle_sidebar();
        }
        self.folder_search_cells().select_query.set(true);
        self.focus_later(FOLDER_SEARCH_FOCUS_ID);
    }

    /// The query was edited: search once the typing pauses (at once for no query, which only
    /// brings the tree back).
    pub fn folder_search_query_changed(&self) {
        if !self.folder_search_active() {
            return self.run_folder_search();
        }
        self.drop_folder_search();
        let due = clock::now() + SEARCH_DELAY;
        self.folder_search_cells().due.set(Some(due));
        self.sync_sidebar_shown();
        changed();
    }

    /// Empty the query, which brings the tree back.
    pub fn clear_folder_search(&self) {
        self.folder_search_cells().query.borrow_mut().clear();
        self.run_folder_search();
    }

    /// Esc in the field: empty the query, or hand the keyboard to the editor when it is empty.
    pub fn escape_folder_search(&self) {
        if self.folder_search_active() {
            self.clear_folder_search();
        } else {
            self.focus_later(EDITOR_FOCUS_ID);
        }
    }

    pub fn toggle_folder_search_match_case(&self) {
        self.update_folder_search_options(|o| o.match_case = !o.match_case);
    }

    pub fn toggle_folder_search_whole_word(&self) {
        self.update_folder_search_options(|o| o.whole_word = !o.whole_word);
    }

    pub fn toggle_folder_search_regex(&self) {
        self.update_folder_search_options(|o| o.regex = !o.regex);
    }

    pub fn toggle_folder_search_ignored(&self) {
        let include = &self.folder_search_cells().include_ignored;
        include.set(!include.get());
        self.run_folder_search();
    }

    fn update_folder_search_options(&self, change: impl FnOnce(&mut SearchOptions)) {
        let cell = &self.folder_search_cells().options;
        let mut options = cell.get();
        change(&mut options);
        cell.set(options);
        self.run_folder_search();
    }

    /// Stop the running search and forget the due one; the results stay.
    fn drop_folder_search(&self) {
        let cells = self.folder_search_cells();
        cells.due.set(None);
        cells.outcome.set(None);
        *cells.error.borrow_mut() = None;
        *cells.run.borrow_mut() = None;
    }

    /// Search for the query now, in place of a search that is due or runs. Without a query or
    /// a folder there is nothing to search and no results show.
    pub fn run_folder_search(&self) {
        self.drop_folder_search();
        let cells = self.folder_search_cells();
        let compiled = Search::new(&cells.query.borrow(), cells.options.get());
        match (compiled, self.sidebar_root()) {
            (Ok(Some(search)), Some(root)) => {
                let folder = cells.limit.borrow().clone().unwrap_or_else(|| root.clone());
                let running = Running::start(
                    self.platform(),
                    FolderSearch::new(
                        folder,
                        search.clone(),
                        cells.include_ignored.get(),
                        self.unsaved_texts(),
                    ),
                );
                *cells.run.borrow_mut() = Some(Run {
                    running,
                    search,
                    root,
                    shown: false,
                });
            }
            (Err(err), _) => {
                self.show_results(Results::default());
                *cells.error.borrow_mut() = Some(err.to_string());
            }
            _ => self.show_results(Results::default()),
        }
        self.sync_sidebar_shown();
        changed();
    }

    /// The text of every open tab with unsaved changes to a file.
    fn unsaved_texts(&self) -> HashMap<PathBuf, String> {
        let ws = self.workspace().borrow();
        ws.documents()
            .iter()
            .filter(|d| d.is_dirty())
            .filter_map(|d| Some((d.path()?.to_path_buf(), d.text())))
            .collect()
    }

    fn sidebar_root(&self) -> Option<PathBuf> {
        let ws = self.workspace().borrow();
        ws.sidebar_root().map(Path::to_path_buf)
    }

    // ---- the results ------------------------------------------------------------------

    /// Down in the field: give the results the keyboard, at the row selected before or at the
    /// first match. Nothing happens without results.
    pub fn enter_search_results(&self) {
        let first = self.with_search_results(|results| {
            let is_match = |row: &&ResultRow| matches!(row, ResultRow::Match(..));
            let first_match = results.rows.iter().find(is_match);
            first_match.or(results.rows.first()).copied()
        });
        let Some(first) = first else {
            return;
        };
        if self.selected_result().is_none() {
            self.go_to_result(first);
        }
        self.focus_later(RESULTS_FOCUS_ID);
    }

    /// Up (`back`) / Down in the results: select the row before / after, and show a match's
    /// file as the preview tab, the keyboard staying in the results.
    pub fn step_search_result(&self, back: bool) {
        let next = self.with_search_results(|results| {
            let at = self.selected_index(results);
            let next = match at {
                Some(at) if back => at.checked_sub(1)?,
                Some(at) => at + 1,
                None => 0,
            };
            results.rows.get(next).copied()
        });
        if let Some(row) = next {
            self.go_to_result(row);
        }
    }

    /// Left (`collapse`) / Right in the results, as in any tree: collapse or expand a file; Left
    /// on a match selects its file, Right on an expanded file its first match.
    pub fn collapse_search_result(&self, collapse: bool) {
        match self.selected_result() {
            Some(ResultRow::File(file)) => {
                let collapsed = self.with_search_results(|r| r.files[file].collapsed);
                if collapsed != collapse {
                    self.toggle_result_file(file);
                } else if !collapse {
                    self.go_to_result(ResultRow::Match(file, 0));
                }
            }
            Some(ResultRow::Match(file, _)) if collapse => {
                self.go_to_result(ResultRow::File(file));
            }
            _ => {}
        }
    }

    /// Enter in the results: go to the selected match, keyboard included; a file row collapses
    /// or expands.
    pub fn activate_search_result(&self) {
        match self.selected_result() {
            Some(ResultRow::File(file)) => self.toggle_result_file(file),
            Some(ResultRow::Match(file, index)) => {
                self.open_search_match(file, index, false, EDITOR_FOCUS_ID);
            }
            None => {}
        }
    }

    /// A press on `row`: a file row collapses or expands, keeping the keyboard in the results;
    /// a match opens, as a pinned tab when `pin`, and the editor takes the keyboard.
    pub fn press_search_result(&self, row: ResultRow, pin: bool) {
        match row {
            ResultRow::File(file) => {
                self.folder_search_cells().selected.set(Some(row));
                self.toggle_result_file(file);
                self.focus_later(RESULTS_FOCUS_ID);
            }
            ResultRow::Match(file, index) => {
                self.open_search_match(file, index, pin, EDITOR_FOCUS_ID);
            }
        }
    }

    fn toggle_result_file(&self, file: usize) {
        let cells = self.folder_search_cells();
        {
            let mut results = cells.results.borrow_mut();
            let collapsed = !results.files[file].collapsed;
            results.set_collapsed(file, collapsed);
        }
        if matches!(cells.selected.get(), Some(ResultRow::Match(f, _)) if f == file) {
            cells.selected.set(Some(ResultRow::File(file)));
        }
        agg_gui::animation::request_layout();
    }

    /// Select `row` from the keyboard, scrolled into view, showing a match's file.
    fn go_to_result(&self, row: ResultRow) {
        self.folder_search_cells().selected.set(Some(row));
        if let ResultRow::Match(file, index) = row {
            self.open_search_match(file, index, false, RESULTS_FOCUS_ID);
        }
        self.scroll_to_selected_result();
        changed();
    }

    fn selected_index(&self, results: &Results) -> Option<usize> {
        let selected = self.selected_result()?;
        results.rows.iter().position(|row| *row == selected)
    }

    fn scroll_to_selected_result(&self) {
        let Some(index) = self.with_search_results(|results| self.selected_index(results)) else {
            return;
        };
        let cells = self.folder_search_cells();
        let top = index as f64 * ROW_HEIGHT;
        let lowest = (top + ROW_HEIGHT - cells.viewport.get().height).max(0.0);
        let offset = cells.offset.get();
        cells.offset.set(offset.min(top).max(lowest.min(top)));
    }

    /// Open the file of match `index` of results file `file` (as the preview tab unless `pin`),
    /// select the match in it (see the module header) and give `focus` the keyboard. When the
    /// file does not open the status bar says why and the keyboard stays in the results.
    fn open_search_match(&self, file: usize, index: usize, pin: bool, focus: FocusId) {
        let cells = self.folder_search_cells();
        cells.selected.set(Some(ResultRow::Match(file, index)));
        let (path, found, search) = {
            let results = cells.results.borrow();
            let Some(search) = results.search.clone() else {
                return;
            };
            let of = &results.files[file].found;
            (of.path.clone(), of.matches[index].clone(), search)
        };
        let opened = if pin {
            self.open_pinned(&path)
        } else {
            self.open_preview(&path)
        };
        if !opened {
            return self.focus_later(RESULTS_FOCUS_ID);
        }
        self.show_source_of_rendered_markdown();
        let doc = {
            let ws = self.workspace().borrow();
            let doc = ws.active_document().filter(|d| !d.is_viewer_only());
            doc.map(doc_id)
        };
        *cells.pending_match.borrow_mut() = doc.map(|doc| PendingMatch { doc, found, search });
        self.focus_later(focus);
    }

    /// Select the match [`open_search_match`](Self::open_search_match) left, now that its
    /// document's editor has laid out; the next layout scrolls to it (see the module header).
    pub(super) fn select_pending_match(&self) {
        let pending = self.folder_search_cells().pending_match.take();
        let Some(PendingMatch { doc, found, search }) = pending else {
            return;
        };
        let edit = {
            let ws = self.workspace().borrow();
            let doc = index_of(&ws, doc).and_then(|index| ws.document(index));
            doc.map(|d| d.edit_state())
        };
        if let Some(edit) = edit {
            let mut st = edit.borrow_mut();
            let range = locate(&st.text, &found, &search);
            st.anchor = range.start;
            st.cursor = range.end;
            agg_gui::animation::request_layout();
        }
    }
}

/// `n` of something: "1 file", "3 files".
fn counted(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}
