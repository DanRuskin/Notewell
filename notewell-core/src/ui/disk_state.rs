//! The disk half of `AppState`: polling the files under open tabs, the banner's answers, and
//! the question sheet (`disk_sheet.rs`) that confirms a Reload over unsaved edits or a save
//! over a change on disk.
//!
//! [`AppState::poll_disk`] runs from the per-frame sync (`AppState::sync_frame`) and the
//! shells' idle hooks, like the theme poll (`theme_state.rs`), and asks the workspace to look
//! at the files at most every [`DISK_POLL`] of agg-gui's UI clock (`agg_gui::clock`, which
//! tests advance). The looking and deciding is `Workspace::check_disk` (`disk_watch.rs`).
//!
//! The banner (`disk_banner.rs`) and the sheet name their document by [`DocId`], so an answer
//! lands on the right tab even if the tabs moved meanwhile.
//!
//! The same poll looks again at the Markdown views' pictures that were missing or failed
//! ([`AppState::watch_pictures`], `doc_images.rs`): when one of those files has changed, the
//! picture epoch moves, which is in the editor area's rebuild key, so a picture created after
//! its document opened shows. Only failed pictures are looked at, at the poll interval.
//!
//! An Overwrite question can be one step of something larger, which the answer resumes
//! ([`AfterAnswer`]): Save All asks about each of its documents whose file changed, one after
//! another, whatever the answer to each; the close sheet's Save, refused over a change, asks
//! and then (after Overwrite) closes the tab and goes on with the close queue, or (after
//! Cancel) stops closing as the close sheet's own Cancel does.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::{Rc, Weak};
use std::time::Duration;

use agg_gui::clock;
use web_time::Instant;

use super::doc_images::{DocImages, WeakDocImages};
use super::state::{changed, doc_id, index_of, AppState, DocId};
use crate::document::{DiskState, SaveError};
use crate::workspace::SaveOutcome;

/// How often the files under open tabs are looked at.
pub const DISK_POLL: Duration = Duration::from_secs(2);

/// A question the disk sheet asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiskQuestion {
    /// Drop the unsaved edits of this document and reload it from disk?
    Reload(DocId),
    /// Save this document over a change on disk?
    Overwrite(DocId),
}

/// What answering the sheet's question resumes (see the module header).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum AfterAnswer {
    /// Nothing: the question stands alone.
    #[default]
    Nothing,
    /// Save All: ask about the next document in the Save All queue.
    SaveAll,
    /// The close sheet's Save: go on closing after Overwrite, stop after Cancel.
    CloseQueue,
}

/// The poll clock and the sheet's state.
pub(super) struct DiskCells {
    last_poll: Cell<Option<Instant>>,
    /// Only the mounted sidebar needs polling.
    pub(super) listings: RefCell<Weak<super::folder_tree::Listings>>,
    question: RefCell<Option<DiskQuestion>>,
    sheet_visible: Rc<Cell<bool>>,
    sheet_version: Cell<u64>,
    after: Cell<AfterAnswer>,
    /// Save All's documents whose files changed, still to be asked about.
    save_all_queue: RefCell<VecDeque<DocId>>,
    /// The pictures of the Markdown views on screen (dropped views fall away).
    pictures: RefCell<Vec<WeakDocImages>>,
    /// Moves when a failed picture changed on disk (in the editor area's rebuild key).
    pictures_epoch: Cell<u64>,
}

impl Default for DiskCells {
    fn default() -> DiskCells {
        DiskCells {
            last_poll: Cell::new(None),
            listings: RefCell::default(),
            question: RefCell::new(None),
            sheet_visible: Rc::new(Cell::new(false)),
            sheet_version: Cell::new(0),
            after: Cell::new(AfterAnswer::Nothing),
            save_all_queue: RefCell::new(VecDeque::new()),
            pictures: RefCell::new(Vec::new()),
            pictures_epoch: Cell::new(0),
        }
    }
}

/// What the banner shows for the active document.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct DiskBannerInfo {
    pub doc: DocId,
    pub name: String,
    pub state: DiskState,
    /// The document has unsaved edits (Keep mine), or not (Dismiss).
    pub dirty: bool,
}

impl AppState {
    /// Wake the idle shell for the sidebar even when there is no blinking caret.
    pub(super) fn next_disk_poll(&self) -> Option<Instant> {
        self.disk_cells()
            .last_poll
            .get()
            .map(|last| last + DISK_POLL)
    }

    /// Check open files and sidebar listings if [`DISK_POLL`] has passed since the last time
    /// (see the module header). Returns whether anything changed.
    pub fn poll_disk(&self) -> bool {
        let cells = self.disk_cells();
        if let Some(last) = cells.last_poll.get() {
            if clock::since(last) < DISK_POLL {
                return false;
            }
        }
        self.check_disk_now()
    }

    /// Check open files and sidebar listings now. Returns whether anything changed.
    pub fn check_disk_now(&self) -> bool {
        self.disk_cells().last_poll.set(Some(clock::now()));
        let report = self.workspace().borrow_mut().check_disk(&**self.platform());
        let pictures = self.check_pictures();
        let sidebar = self.refresh_sidebar();
        if report.any || pictures {
            changed();
        }
        report.any || pictures || sidebar
    }

    /// Look at the failed pictures of the views on screen (see the module header); moves the
    /// picture epoch and returns true when one changed.
    fn check_pictures(&self) -> bool {
        let cells = self.disk_cells();
        let live: Vec<DocImages> = {
            let mut pictures = cells.pictures.borrow_mut();
            pictures.retain(|weak| weak.upgrade().is_some());
            pictures.iter().filter_map(WeakDocImages::upgrade).collect()
        };
        let any = live.iter().any(DocImages::failed_picture_changed);
        if any {
            cells.pictures_epoch.set(cells.pictures_epoch.get() + 1);
        }
        any
    }

    /// Have the disk poll look after `images`' failed pictures while its views live.
    pub fn watch_pictures(&self, images: &DocImages) {
        self.disk_cells()
            .pictures
            .borrow_mut()
            .push(images.downgrade());
    }

    /// The picture epoch (see the module header).
    pub fn pictures_epoch(&self) -> u64 {
        self.disk_cells().pictures_epoch.get()
    }

    /// The banner's subject: the active document while a change on disk awaits an answer.
    pub fn disk_banner(&self) -> Option<DiskBannerInfo> {
        let ws = self.workspace().borrow();
        let doc = ws.active_document()?;
        doc.disk_state().needs_answer().then(|| DiskBannerInfo {
            doc: doc_id(doc),
            name: doc.name().to_owned(),
            state: doc.disk_state(),
            dirty: doc.is_dirty(),
        })
    }

    /// The banner's Reload: reload at once when the document has no unsaved edits, else ask
    /// first (the edits would be lost).
    pub fn disk_reload(&self, doc: DocId) {
        let dirty = {
            let ws = self.workspace().borrow();
            index_of(&ws, doc).and_then(|i| ws.document(i).map(|d| d.is_dirty()))
        };
        match dirty {
            Some(true) => self.ask_disk(DiskQuestion::Reload(doc)),
            Some(false) => self.reload_now(doc),
            None => {}
        }
    }

    /// The banner's Keep mine: the change counts as answered until the file changes again.
    pub fn disk_keep_mine(&self, doc: DocId) {
        let mut ws = self.workspace().borrow_mut();
        if let Some(index) = index_of(&ws, doc) {
            ws.keep_mine(&**self.platform(), index);
        }
        drop(ws);
        changed();
    }

    /// The banner's Dismiss on a clean document: no reload, and this change is not asked
    /// about again.
    pub fn disk_dismiss(&self, doc: DocId) {
        let mut ws = self.workspace().borrow_mut();
        if let Some(index) = index_of(&ws, doc) {
            ws.dismiss_change(&**self.platform(), index);
        }
        drop(ws);
        changed();
    }

    /// The deleted banner's Keep open.
    pub fn disk_keep_open(&self, doc: DocId) {
        let mut ws = self.workspace().borrow_mut();
        if let Some(index) = index_of(&ws, doc) {
            ws.keep_open(index);
        }
        drop(ws);
        changed();
    }

    /// The deleted banner's Close (asks first if the tab has unsaved edits).
    pub fn disk_close(&self, doc: DocId) {
        let index = index_of(&self.workspace().borrow(), doc);
        if let Some(index) = index {
            self.close_tab(index);
        }
    }

    // ---- the question sheet -----------------------------------------------------------

    /// The sheet's visibility cell.
    pub fn disk_sheet_visible(&self) -> Rc<Cell<bool>> {
        Rc::clone(&self.disk_cells().sheet_visible)
    }

    /// Bumped whenever the sheet's question changes.
    pub fn disk_sheet_version(&self) -> u64 {
        self.disk_cells().sheet_version.get()
    }

    /// The question the sheet asks, while it shows.
    pub fn disk_question(&self) -> Option<DiskQuestion> {
        if !self.disk_cells().sheet_visible.get() {
            return None;
        }
        *self.disk_cells().question.borrow()
    }

    /// Show the sheet asking `question`.
    pub fn ask_disk(&self, question: DiskQuestion) {
        self.ask_disk_then(question, AfterAnswer::Nothing);
    }

    fn ask_disk_then(&self, question: DiskQuestion, after: AfterAnswer) {
        let cells = self.disk_cells();
        cells.after.set(after);
        *cells.question.borrow_mut() = Some(question);
        cells.sheet_visible.set(true);
        cells
            .sheet_version
            .set(cells.sheet_version.get().wrapping_add(1));
        changed();
    }

    /// The sheet's confirming button: Reload or Overwrite (then whatever the question was a
    /// step of goes on).
    pub fn disk_confirm(&self) {
        let question = self.disk_question();
        let after = self.hide_disk_sheet();
        match question {
            Some(DiskQuestion::Reload(doc)) => self.reload_now(doc),
            Some(DiskQuestion::Overwrite(doc)) => {
                let saved = self.overwrite_now(doc);
                self.resume_after(after, saved);
            }
            None => {}
        }
    }

    /// The sheet's Cancel (or Escape): nothing is written; Save All goes on to its next
    /// document, a close stops.
    pub fn disk_cancel(&self) {
        let after = self.hide_disk_sheet();
        self.resume_after(after, false);
    }

    /// Hide the sheet; returns what its answer resumes.
    fn hide_disk_sheet(&self) -> AfterAnswer {
        let cells = self.disk_cells();
        cells.sheet_visible.set(false);
        *cells.question.borrow_mut() = None;
        changed();
        cells.after.replace(AfterAnswer::Nothing)
    }

    fn resume_after(&self, after: AfterAnswer, saved: bool) {
        match after {
            AfterAnswer::Nothing => {}
            AfterAnswer::SaveAll => self.ask_next_save_all_overwrite(),
            AfterAnswer::CloseQueue if saved => self.run_close_queue(),
            AfterAnswer::CloseQueue => self.confirm_cancel(),
        }
    }

    /// Whether the sheet is asking on behalf of the close queue (which must then wait).
    pub(super) fn disk_sheet_holds_close_queue(&self) -> bool {
        let cells = self.disk_cells();
        cells.sheet_visible.get() && cells.after.get() == AfterAnswer::CloseQueue
    }

    /// Save All left `docs` unsaved because their files changed on disk: ask about each in
    /// turn.
    pub(super) fn ask_save_all_overwrites(&self, docs: VecDeque<DocId>) {
        *self.disk_cells().save_all_queue.borrow_mut() = docs;
        self.ask_next_save_all_overwrite();
    }

    fn ask_next_save_all_overwrite(&self) {
        loop {
            let next = self.disk_cells().save_all_queue.borrow_mut().pop_front();
            let Some(doc) = next else {
                return;
            };
            if index_of(&self.workspace().borrow(), doc).is_some() {
                return self.ask_disk_then(DiskQuestion::Overwrite(doc), AfterAnswer::SaveAll);
            }
        }
    }

    /// The close sheet's Save was refused over a change on disk: ask whether to overwrite,
    /// keeping the close queue for the answer.
    pub(super) fn ask_overwrite_for_close(&self, index: usize) {
        let id = self.workspace().borrow().document(index).map(doc_id);
        if let Some(id) = id {
            self.ask_disk_then(DiskQuestion::Overwrite(id), AfterAnswer::CloseQueue);
        }
    }

    /// The name of the document a question is about.
    pub fn disk_question_name(&self, doc: DocId) -> String {
        let ws = self.workspace().borrow();
        index_of(&ws, doc)
            .and_then(|i| ws.document(i).map(|d| d.name().to_owned()))
            .unwrap_or_default()
    }

    /// A save refused because the file changed on disk: ask whether to overwrite.
    pub(super) fn ask_overwrite_at(&self, index: usize) {
        let id = self.workspace().borrow().document(index).map(doc_id);
        if let Some(id) = id {
            self.ask_disk(DiskQuestion::Overwrite(id));
        }
    }

    fn reload_now(&self, doc: DocId) {
        let result = {
            let mut ws = self.workspace().borrow_mut();
            match index_of(&ws, doc) {
                Some(index) => ws.reload_from_disk(&**self.platform(), index),
                None => return,
            }
        };
        match result {
            Ok(()) => self.set_message(format!("Reloaded {}", self.disk_question_name(doc))),
            Err(err) => self.set_message(format!(
                "Could not reload {}: {err}",
                self.disk_question_name(doc)
            )),
        }
    }

    /// Overwrite: keep the document's text over the change and save it. Returns whether it
    /// was saved.
    fn overwrite_now(&self, doc: DocId) -> bool {
        let result = {
            let mut ws = self.workspace().borrow_mut();
            let Some(index) = index_of(&ws, doc) else {
                return false;
            };
            ws.keep_mine(&**self.platform(), index);
            ws.save_at(&**self.platform(), index, false)
        };
        let name = self.disk_question_name(doc);
        match result {
            Ok(SaveOutcome::Saved) => {
                self.set_message(format!("Saved {name}"));
                true
            }
            Ok(SaveOutcome::Cancelled) => {
                changed();
                false
            }
            Err(err) => {
                self.set_message(format!("{name}: {err}"));
                false
            }
        }
    }
}

/// Whether `err` is the refusal [`AppState::ask_overwrite_at`] answers.
pub(super) fn is_changed_on_disk(err: &SaveError) -> bool {
    matches!(err, SaveError::ChangedOnDisk)
}
