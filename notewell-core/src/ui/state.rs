//! `AppState`: the workspace, the platform and the fonts the widget tree reads, plus the few
//! cells only the UI needs (the status message, the queue of tabs waiting for "Save changes?",
//! the divider positions, the last window title). Every user action the toolbar, the tabs,
//! the sidebar, the status bar and the shortcuts trigger is a method here, so the widgets stay
//! thin and the actions are testable without pixels.
//!
//! Closing goes through a queue: a clean tab closes at once; a dirty one is activated and the
//! confirm sheet (`confirm.rs`) asks Save / Don't Save / Cancel. "Close Others" and "Close to
//! the Right" close the clean tabs straight away and queue the dirty ones. Tabs are queued by
//! [`DocId`], not index, because indices shift as tabs close.
//!
//! Find / Replace and Go to line keep their state in [`FindCells`] (one per app, so it
//! survives tab switches); their actions are in `find_state.rs`, and those of the search in the
//! sidebar's files in `folder_search_state.rs`. The theme (System / Light /
//! Dark, and following the OS) is in `theme_state.rs`; following the files on disk and the
//! questions it asks in `disk_state.rs`; the recent files in `recent_menu.rs`; the zoom in
//! `zoom.rs`; the user snippets in `snippet_state.rs`.
//!
//! Borrow rule: a method borrows the workspace only for its own statements and never across a
//! call into another `AppState` method, so a widget painting the next frame always can.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use agg_gui::focus::FocusId;
use agg_gui::SplitterRatio;

use super::disk_state::{is_changed_on_disk, DiskCells};
use super::find_state::FindCells;
use super::folder_search_state::FolderSearchCells;
use super::snippet_state::{append_message, snippet_problems, SnippetCells};
use super::theme_state::{os_theme_detector, ThemeCells, ThemeDetector};
use crate::document::{Document, MarkdownView};
use crate::encoding::LineEnding;
use crate::fonts::Fonts;
use crate::platform::Platform;
use crate::workspace::{CloseOutcome, SaveOutcome, Workspace};

/// A document's identity while it is open: [`Document::id`], which survives the tab moving and
/// is never reused for a later document (an address could be, once the first one is freed).
pub type DocId = u64;

/// The identity of `doc` (see [`DocId`]).
pub fn doc_id(doc: &Document) -> DocId {
    doc.id()
}

/// The cells only the UI needs.
struct UiCells {
    message: RefCell<String>,
    pending_close: RefCell<VecDeque<DocId>>,
    confirm_visible: Rc<Cell<bool>>,
    confirm_version: Cell<u64>,
    sidebar_ratio: SplitterRatio,
    split_ratio: SplitterRatio,
    window_title: RefCell<Option<String>>,
    /// A focus request to make after the whole tree has laid out (see [`AppState::focus_later`]).
    pending_focus: Cell<Option<FocusId>>,
}

/// Everything the widget tree reads and drives. Cheap to clone (shared handles).
#[derive(Clone)]
pub struct AppState {
    workspace: Rc<RefCell<Workspace>>,
    platform: Rc<dyn Platform>,
    fonts: Fonts,
    ui: Rc<UiCells>,
    find: Rc<FindCells>,
    folder_search: Rc<FolderSearchCells>,
    theme: Rc<ThemeCells>,
    disk: Rc<DiskCells>,
    snippets: Rc<SnippetCells>,
}

impl AppState {
    /// State over `workspace` (restored or fresh) and `platform`. Reads the OS theme, installs
    /// the workspace's resolved theme into agg-gui's visuals, and shows the workspace's notices
    /// (what a session restore had to tell the user) as the first status message.
    pub fn new(workspace: Workspace, platform: Rc<dyn Platform>, fonts: Fonts) -> AppState {
        AppState::with_theme_detector(workspace, platform, fonts, os_theme_detector())
    }

    /// [`AppState::new`] with `detect` asked for the OS theme instead of the OS (tests pin
    /// the answer so they do not depend on the host's theme).
    pub fn with_theme_detector(
        mut workspace: Workspace,
        platform: Rc<dyn Platform>,
        fonts: Fonts,
        detect: ThemeDetector,
    ) -> AppState {
        let mut notices = workspace.take_notices().join("; ");
        let snippets = SnippetCells::load(&*platform);
        if let Some(problems) = snippets.try_set().as_deref().and_then(snippet_problems) {
            notices = append_message(&notices, &problems);
        }
        let state = AppState {
            workspace: Rc::new(RefCell::new(workspace)),
            platform,
            fonts,
            ui: Rc::new(UiCells {
                message: RefCell::new(notices),
                pending_close: RefCell::new(VecDeque::new()),
                confirm_visible: Rc::new(Cell::new(false)),
                confirm_version: Cell::new(0),
                sidebar_ratio: SplitterRatio::new(0.2),
                split_ratio: SplitterRatio::new(0.5),
                window_title: RefCell::new(None),
                pending_focus: Cell::new(None),
            }),
            find: Rc::new(FindCells::default()),
            folder_search: Rc::new(FolderSearchCells::default()),
            theme: Rc::new(ThemeCells::new(detect)),
            disk: Rc::new(DiskCells::default()),
            snippets: Rc::new(snippets),
        };
        state.read_system_theme();
        state.install_theme();
        state
    }

    // ---- reading ----------------------------------------------------------------------

    /// The shared workspace.
    pub fn workspace(&self) -> &Rc<RefCell<Workspace>> {
        &self.workspace
    }

    pub fn platform(&self) -> &Rc<dyn Platform> {
        &self.platform
    }

    pub fn fonts(&self) -> &Fonts {
        &self.fonts
    }

    /// The status bar's message (the last error or confirmation); empty when none.
    pub fn message(&self) -> String {
        self.ui.message.borrow().clone()
    }

    /// Show `text` in the status bar.
    pub fn set_message(&self, text: impl Into<String>) {
        *self.ui.message.borrow_mut() = text.into();
        changed();
    }

    /// The sidebar | editor divider, kept across rebuilds.
    pub fn sidebar_ratio(&self) -> SplitterRatio {
        self.ui.sidebar_ratio.clone()
    }

    /// The source | preview divider of the Markdown split view, kept across rebuilds.
    pub fn split_ratio(&self) -> SplitterRatio {
        self.ui.split_ratio.clone()
    }

    /// The confirm sheet's visibility cell.
    pub fn confirm_visible(&self) -> Rc<Cell<bool>> {
        Rc::clone(&self.ui.confirm_visible)
    }

    /// Bumped whenever the confirm sheet's question changes.
    pub fn confirm_version(&self) -> u64 {
        self.ui.confirm_version.get()
    }

    /// The name of the tab the confirm sheet asks about, while it shows.
    pub fn pending_close_name(&self) -> Option<String> {
        if !self.ui.confirm_visible.get() {
            return None;
        }
        let id = *self.ui.pending_close.borrow().front()?;
        let ws = self.workspace.borrow();
        let index = index_of(&ws, id)?;
        ws.document(index).map(|d| d.name().to_owned())
    }

    /// The theme detector and its poll clock.
    pub(super) fn theme_cells(&self) -> &ThemeCells {
        &self.theme
    }

    /// The disk poll clock and the disk question sheet.
    pub(super) fn disk_cells(&self) -> &DiskCells {
        &self.disk
    }

    /// The find bar's and the Go to line sheet's state.
    pub(super) fn find_cells(&self) -> &FindCells {
        &self.find
    }

    /// The sidebar search's state (`folder_search_state.rs`).
    pub(super) fn folder_search_cells(&self) -> &FolderSearchCells {
        &self.folder_search
    }

    /// The loaded user snippets (`snippet_state.rs`).
    pub(super) fn snippet_cells(&self) -> &SnippetCells {
        &self.snippets
    }

    /// Give the widget with `id` the keyboard once the whole tree has laid out this frame, so
    /// the request wins over one a rebuilt editor makes while it builds (the root's last
    /// child, `ui::LateFocus`, makes it).
    pub fn focus_later(&self, id: FocusId) {
        self.ui.pending_focus.set(Some(id));
        changed();
    }

    /// Take the request [`focus_later`](Self::focus_later) left.
    pub fn take_pending_focus(&self) -> Option<FocusId> {
        self.ui.pending_focus.take()
    }

    /// The session as JSON.
    pub fn session_json(&self) -> String {
        self.workspace.borrow().to_session_json()
    }

    /// Persist the session through the platform.
    pub fn save_session(&self) {
        let json = self.session_json();
        self.platform.save_session(&json);
    }

    // ---- per frame --------------------------------------------------------------------

    /// Once per frame (the tree calls it from layout; the native shell also from `on_frame`):
    /// keep an edited preview tab, push a changed window title to the platform, drop a close
    /// queue whose sheet was dismissed some other way, follow the OS theme while on System
    /// ([`AppState::poll_system_theme`]) and look at the files under the open tabs and the
    /// sidebar's folders ([`AppState::poll_disk`]), each at most every couple of seconds, after a
    /// save list the sidebar's folders again (`folder_tree.rs`) and read the snippets again when
    /// the file is in their folder (`snippet_state.rs`), and move the search in the sidebar's
    /// files along (`folder_search_state.rs`).
    pub fn sync_frame(&self) {
        self.poll_system_theme();
        self.poll_disk();
        let saved = self.workspace.borrow_mut().take_saved_paths();
        if !saved.is_empty() {
            self.refresh_sidebar();
            self.reload_snippets_after_saves(&saved);
        }
        self.poll_folder_search();
        let title = {
            let mut ws = self.workspace.borrow_mut();
            ws.pin_edited_previews();
            ws.window_title()
        };
        let mut last = self.ui.window_title.borrow_mut();
        if last.as_deref() != Some(title.as_str()) {
            self.platform.set_window_title(&title);
            *last = Some(title);
        }
        drop(last);
        if !self.ui.confirm_visible.get()
            && !self.disk_sheet_holds_close_queue()
            && !self.ui.pending_close.borrow().is_empty()
        {
            self.ui.pending_close.borrow_mut().clear();
        }
    }

    // ---- opening ----------------------------------------------------------------------

    /// A new untitled tab.
    pub fn new_tab(&self) {
        self.workspace.borrow_mut().new_tab();
        changed();
    }

    /// Ask for files and open them.
    pub fn open_files_dialog(&self) {
        let paths = self.platform.pick_open_files();
        if !paths.is_empty() {
            self.open_paths(&paths);
        }
    }

    /// Ask for a folder and show it in the sidebar.
    pub fn open_folder_dialog(&self) {
        if let Some(folder) = self.platform.pick_folder() {
            self.workspace.borrow_mut().set_sidebar_root(Some(folder));
            changed();
        }
    }

    /// Open files and folders as pinned tabs / the sidebar root; failures go to the status bar.
    /// Returns whether all opened.
    pub fn open_paths(&self, paths: &[PathBuf]) -> bool {
        let failures = self
            .workspace
            .borrow_mut()
            .open_paths(&*self.platform, paths);
        match failures.first() {
            Some(f) => {
                self.set_message(format!("Could not open {}: {}", f.path.display(), f.error))
            }
            None => {
                self.note_picture_name_mismatch();
                changed();
            }
        }
        failures.is_empty()
    }

    /// Open `path` as the preview tab (a single click in the sidebar). Returns whether it opened;
    /// a failure goes to the status bar.
    pub fn open_preview(&self, path: &Path) -> bool {
        let result = self
            .workspace
            .borrow_mut()
            .open_preview(&*self.platform, path);
        match &result {
            Ok(_) => {
                self.note_picture_name_mismatch();
                changed();
            }
            Err(err) => self.set_message(format!("Could not open {}: {err}", path.display())),
        }
        result.is_ok()
    }

    /// Open `path` as an ordinary tab (a double click in the sidebar). Returns whether it opened.
    pub fn open_pinned(&self, path: &Path) -> bool {
        self.open_paths(&[path.to_path_buf()])
    }

    // ---- saving -----------------------------------------------------------------------

    /// Save the active tab (untitled ones ask for a name). Over a change on disk the user has
    /// not answered, ask whether to overwrite first.
    pub fn save_active(&self) {
        let result = self.workspace.borrow_mut().save_active(&*self.platform);
        self.report_save(result);
    }

    /// Save the active tab under a new name.
    pub fn save_active_as(&self) {
        let result = self.workspace.borrow_mut().save_active_as(&*self.platform);
        self.report_save(result);
    }

    /// Save every dirty tab; each one whose file changed on disk is then asked about in turn
    /// (`disk_state.rs`), so none is left unsaved without the user's answer.
    pub fn save_all(&self) {
        let failures = self.workspace.borrow_mut().save_all(&*self.platform);
        let changed_on_disk: VecDeque<DocId> = {
            let ws = self.workspace.borrow();
            failures
                .iter()
                .filter(|(_, e)| is_changed_on_disk(e))
                .filter_map(|(index, _)| ws.document(*index).map(doc_id))
                .collect()
        };
        match failures.iter().find(|(_, e)| !is_changed_on_disk(e)) {
            Some((index, err)) => {
                let name = self.name_at(*index);
                self.set_message(format!("{name}: {err}"));
            }
            None if changed_on_disk.is_empty() => self.set_message("Saved all"),
            None => {}
        }
        self.ask_save_all_overwrites(changed_on_disk);
    }

    fn report_save(&self, result: Result<SaveOutcome, crate::document::SaveError>) {
        match result {
            Ok(SaveOutcome::Saved) => {
                let name = self
                    .workspace
                    .borrow()
                    .active_document()
                    .map(|d| d.name().to_owned())
                    .unwrap_or_default();
                self.set_message(format!("Saved {name}"));
            }
            Ok(SaveOutcome::Cancelled) => changed(),
            Err(err) if is_changed_on_disk(&err) => {
                let active = self.workspace.borrow().active_index();
                if let Some(index) = active {
                    self.ask_overwrite_at(index);
                }
            }
            Err(err) => self.set_message(err.to_string()),
        }
    }

    fn name_at(&self, index: usize) -> String {
        self.workspace
            .borrow()
            .document(index)
            .map(|d| d.name().to_owned())
            .unwrap_or_default()
    }

    // ---- tabs -------------------------------------------------------------------------

    pub fn activate(&self, index: usize) {
        self.workspace.borrow_mut().activate(index);
        changed();
    }

    pub fn next_tab(&self) {
        self.workspace.borrow_mut().next_tab();
        changed();
    }

    pub fn prev_tab(&self) {
        self.workspace.borrow_mut().prev_tab();
        changed();
    }

    /// Keep a preview tab open (make it an ordinary tab).
    pub fn pin(&self, index: usize) {
        self.workspace.borrow_mut().pin(index);
        changed();
    }

    /// Move tab `from` to position `to`.
    pub fn move_tab(&self, from: usize, to: usize) {
        self.workspace.borrow_mut().move_tab(from, to);
        changed();
    }

    /// Close tab `index`, asking first when it has unsaved changes.
    pub fn close_tab(&self, index: usize) {
        let id = self.workspace.borrow().document(index).map(doc_id);
        if let Some(id) = id {
            self.queue_close(vec![id]);
        }
    }

    /// Close the active tab (Ctrl+W).
    pub fn close_active(&self) {
        let active = self.workspace.borrow().active_index();
        if let Some(index) = active {
            self.close_tab(index);
        }
    }

    /// Close every other tab; the dirty ones ask first.
    pub fn close_others(&self, keep: usize) {
        let ids = {
            let mut ws = self.workspace.borrow_mut();
            let dirty = ws.close_others(keep);
            ids_at(&ws, &dirty)
        };
        self.queue_close(ids);
    }

    /// Close the tabs right of `index`; the dirty ones ask first.
    pub fn close_to_right(&self, index: usize) {
        let ids = {
            let mut ws = self.workspace.borrow_mut();
            let dirty = ws.close_to_right(index);
            ids_at(&ws, &dirty)
        };
        self.queue_close(ids);
    }

    /// Put tab `index`'s full path on the clipboard.
    pub fn copy_path(&self, index: usize) {
        let path = self
            .workspace
            .borrow()
            .document(index)
            .and_then(|d| d.path().map(native_path));
        if let Some(path) = path {
            self.copy_text(&path);
        }
    }

    /// Put `text` (a path or a name) on the clipboard and say so in the status bar.
    pub fn copy_text(&self, text: &str) {
        agg_gui::clipboard::set_text(text);
        self.set_message(format!("Copied {text}"));
    }

    /// Show tab `index`'s folder in the sidebar.
    pub fn reveal_in_sidebar(&self, index: usize) {
        let folder = self
            .workspace
            .borrow()
            .document(index)
            .and_then(|d| d.path().and_then(Path::parent).map(Path::to_path_buf));
        if let Some(folder) = folder {
            self.workspace.borrow_mut().set_sidebar_root(Some(folder));
            changed();
        }
    }

    // ---- the close queue and its confirm sheet ----------------------------------------

    fn queue_close(&self, ids: Vec<DocId>) {
        self.ui.pending_close.borrow_mut().extend(ids);
        self.run_close_queue();
    }

    /// Close queued tabs until one needs asking (then show the sheet) or the queue is empty.
    pub(super) fn run_close_queue(&self) {
        loop {
            let front = self.ui.pending_close.borrow().front().copied();
            let Some(id) = front else {
                self.ui.confirm_visible.set(false);
                break;
            };
            let mut ws = self.workspace.borrow_mut();
            let Some(index) = index_of(&ws, id) else {
                drop(ws);
                self.ui.pending_close.borrow_mut().pop_front();
                continue;
            };
            match ws.close(index) {
                CloseOutcome::Closed | CloseOutcome::NoSuchTab => {
                    drop(ws);
                    self.ui.pending_close.borrow_mut().pop_front();
                }
                CloseOutcome::NeedsConfirm => {
                    ws.activate(index);
                    drop(ws);
                    self.ui.confirm_visible.set(true);
                    self.ui
                        .confirm_version
                        .set(self.ui.confirm_version.get().wrapping_add(1));
                    break;
                }
            }
        }
        self.release_imported_files();
        changed();
    }

    /// Let the platform go of dropped files no tab shows any more (in the browser they live in
    /// memory, `Platform::release_imported_files`), and forget them as recent files, since
    /// they can no longer open. Every close ends in [`Self::run_close_queue`], which calls this.
    fn release_imported_files(&self) {
        let released = {
            let ws = self.workspace.borrow();
            let in_use = |path: &Path| ws.documents().iter().any(|d| d.path() == Some(path));
            self.platform.release_imported_files(&in_use)
        };
        let mut ws = self.workspace.borrow_mut();
        for path in released {
            ws.forget_recent(&*self.platform, &path);
        }
    }

    /// The sheet's Save: save the tab (asking for a name if untitled), close it, go on.
    pub fn confirm_save(&self) {
        let front = self.ui.pending_close.borrow().front().copied();
        let Some(id) = front else {
            return self.confirm_cancel();
        };
        let index = index_of(&self.workspace.borrow(), id);
        let Some(index) = index else {
            self.ui.pending_close.borrow_mut().pop_front();
            return self.run_close_queue();
        };
        let result = self
            .workspace
            .borrow_mut()
            .save_at(&*self.platform, index, false);
        match result {
            Ok(SaveOutcome::Saved) => self.run_close_queue(),
            Ok(SaveOutcome::Cancelled) => self.confirm_cancel(),
            Err(err) if is_changed_on_disk(&err) => {
                // The disk sheet asks instead; its answer goes on with the queue or stops it.
                self.ui.confirm_visible.set(false);
                self.ask_overwrite_for_close(index);
            }
            Err(err) => {
                self.confirm_cancel();
                self.set_message(err.to_string());
            }
        }
    }

    /// The sheet's Don't Save: close the tab, dropping its changes, go on.
    pub fn confirm_discard(&self) {
        let front = self.ui.pending_close.borrow_mut().pop_front();
        if let Some(id) = front {
            let mut ws = self.workspace.borrow_mut();
            if let Some(index) = index_of(&ws, id) {
                ws.force_close(index);
            }
        }
        self.run_close_queue();
    }

    /// The sheet's Cancel (or Escape): keep the tab and stop closing.
    pub fn confirm_cancel(&self) {
        self.ui.pending_close.borrow_mut().clear();
        self.ui.confirm_visible.set(false);
        changed();
    }

    // ---- view toggles -----------------------------------------------------------------

    pub fn toggle_sidebar(&self) {
        self.workspace.borrow_mut().toggle_sidebar();
        changed();
    }

    pub fn toggle_word_wrap(&self) {
        let mut ws = self.workspace.borrow_mut();
        let on = !ws.word_wrap();
        ws.set_word_wrap(on);
        drop(ws);
        changed();
    }

    pub fn set_markdown_view(&self, view: MarkdownView) {
        self.workspace.borrow_mut().set_markdown_view(view);
        changed();
    }

    /// Switch the active document between LF and CRLF (the status bar's line-ending item); a
    /// classic-Mac CR document goes to LF.
    pub fn toggle_line_ending(&self) {
        let mut ws = self.workspace.borrow_mut();
        if let Some(doc) = ws.active_document_mut() {
            let next = match doc.line_ending() {
                LineEnding::Lf => LineEnding::CrLf,
                LineEnding::CrLf | LineEnding::Cr => LineEnding::Lf,
            };
            doc.set_line_ending(next);
        }
        drop(ws);
        changed();
    }
}

/// Ask for a new frame after a change made outside a widget's own event handling.
pub(super) fn changed() {
    agg_gui::animation::request_draw();
}

/// `path` as text the way this system writes it: one kind of separator (backslashes on
/// Windows, where a path may have been given with either), for the clipboard and messages.
pub(super) fn native_path(path: &Path) -> String {
    let native: PathBuf = path.components().collect();
    native.display().to_string()
}

/// The index of the open document with identity `id`.
pub(super) fn index_of(ws: &Workspace, id: DocId) -> Option<usize> {
    ws.documents().iter().position(|d| doc_id(d) == id)
}

fn ids_at(ws: &Workspace, indices: &[usize]) -> Vec<DocId> {
    indices
        .iter()
        .filter_map(|&i| ws.document(i).map(doc_id))
        .collect()
}
