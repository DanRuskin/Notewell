//! The app state the UI reads and drives: open documents (tabs), the active tab, the folder
//! sidebar, and the view toggles. No widgets live here, so every operation is unit-testable.
//!
//! [`Workspace::version`] goes up on every structural change (a tab opened, closed, switched,
//! moved or renamed; a view toggle; a save that changes a tab's dirty mark), so the UI can key
//! an agg-gui `Rebuilder` on it and rebuild only when the structure changed. Text typed into
//! the editor does not bump it: the editor owns its buffer, and the UI polls
//! [`Workspace::pin_edited_previews`] and the dirty marks once per frame.
//!
//! Tabs come in two kinds, as in VS Code: pinned tabs, and at most one *preview* tab (opened by
//! a single click in the sidebar) that the next preview open replaces. Editing a preview or
//! pinning it makes it an ordinary tab.
//!
//! The theme is a [`ThemePreference`]: System (the default) follows the OS, Light and Dark
//! pin one. The workspace keeps the OS theme last read beside it ([`Workspace::system_theme`],
//! which `AppState` refreshes; the workspace never asks the OS itself), so
//! [`Workspace::is_dark`] answers the resolved theme without touching the OS and tests can
//! set it.
//!
//! The workspace also keeps the recently opened files and the recently closed tabs
//! (`recent.rs`), and the editor zoom: one percentage for every tab, like Notepad's, which
//! scales the document text but not the app's chrome.
//!
//! The session save/restore half of the workspace lives in `session.rs`; following the files
//! on disk (a change or deletion under an open tab) lives in `disk_watch.rs`.

use std::path::{Path, PathBuf};

use agg_gui::ThemePreference;

use crate::document::{Document, MarkdownView, SaveError};
use crate::encoding::LineEnding;
use crate::platform::{same_file_path, Platform};

/// The product name, used in the window title.
pub const APP_NAME: &str = "Notewell";

/// The zoom at which the editor shows its text at the normal size, in percent.
pub const ZOOM_DEFAULT: u32 = 100;
/// The smallest zoom, in percent.
pub const ZOOM_MIN: u32 = 50;
/// The largest zoom, in percent.
pub const ZOOM_MAX: u32 = 300;
/// One zoom step (a key press or a wheel notch), in percent.
pub const ZOOM_STEP: u32 = 10;

/// What [`Workspace::close`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseOutcome {
    /// The tab is gone.
    Closed,
    /// The tab has unsaved changes and is still open: ask the user, then save and close, or
    /// [`Workspace::force_close`].
    NeedsConfirm,
    /// There is no tab at that index.
    NoSuchTab,
}

/// What a save that may need a file name did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveOutcome {
    /// Written.
    Saved,
    /// The user cancelled the save dialog (or there was nothing to save).
    Cancelled,
}

/// A path that could not be opened, and why.
#[derive(Debug)]
pub struct OpenFailure {
    pub path: PathBuf,
    pub error: std::io::Error,
}

/// The open documents and the view state around them.
pub struct Workspace {
    pub(crate) documents: Vec<Document>,
    pub(crate) active: usize,
    pub(crate) sidebar_root: Option<PathBuf>,
    pub(crate) sidebar_visible: bool,
    pub(crate) word_wrap: bool,
    pub(crate) theme: ThemePreference,
    /// The OS theme last read (Dark or Light), what `System` resolves to.
    pub(crate) system_theme: ThemePreference,
    pub(crate) version: u64,
    pub(crate) untitled_counter: u32,
    pub(crate) default_line_ending: LineEnding,
    /// Things the user should hear about that happened outside an action (a session restore
    /// that recovered text into a separate tab, say); the UI shows them in the status bar.
    pub(crate) notices: Vec<String>,
    /// Recently opened files, most recent first (`recent.rs`).
    pub(crate) recent: Vec<PathBuf>,
    /// Files of recently closed tabs, most recently closed last (`recent.rs`).
    pub(crate) closed: Vec<PathBuf>,
    /// The editor zoom in percent, [`ZOOM_MIN`]..=[`ZOOM_MAX`].
    pub(crate) zoom: u32,
    /// The files saved since the UI last asked ([`Workspace::take_saved_paths`]): saving one in
    /// the snippets folder reloads the snippets (`ui/snippet_state.rs`).
    pub(crate) saved_paths: Vec<PathBuf>,
}

impl Default for Workspace {
    fn default() -> Workspace {
        Workspace::new()
    }
}

impl Workspace {
    /// No tabs, sidebar shown (once it has a root), word wrap off, the theme following the OS
    /// (read as Dark until `AppState` asks the OS).
    pub fn new() -> Workspace {
        Workspace {
            documents: Vec::new(),
            active: 0,
            sidebar_root: None,
            sidebar_visible: true,
            word_wrap: false,
            theme: ThemePreference::System,
            system_theme: ThemePreference::Dark,
            version: 0,
            untitled_counter: 0,
            default_line_ending: LineEnding::platform_default(),
            notices: Vec::new(),
            recent: Vec::new(),
            closed: Vec::new(),
            zoom: ZOOM_DEFAULT,
            saved_paths: Vec::new(),
        }
    }

    // ---- reading ----------------------------------------------------------------------

    /// Bumped on every structural change; key UI rebuilds on it.
    pub fn version(&self) -> u64 {
        self.version
    }

    pub fn documents(&self) -> &[Document] {
        &self.documents
    }

    pub fn document(&self, index: usize) -> Option<&Document> {
        self.documents.get(index)
    }

    pub fn document_mut(&mut self, index: usize) -> Option<&mut Document> {
        self.documents.get_mut(index)
    }

    pub fn len(&self) -> usize {
        self.documents.len()
    }

    pub fn is_empty(&self) -> bool {
        self.documents.is_empty()
    }

    /// The active tab's index, `None` when no tab is open.
    pub fn active_index(&self) -> Option<usize> {
        (!self.documents.is_empty()).then_some(self.active)
    }

    pub fn active_document(&self) -> Option<&Document> {
        self.documents.get(self.active)
    }

    pub fn active_document_mut(&mut self) -> Option<&mut Document> {
        self.documents.get_mut(self.active)
    }

    /// The index of the tab showing `path`, if open. Paths are compared in the platform's
    /// canonical form ([`Platform::canonical_path`], [`same_file_path`]), so `a/./b.txt`,
    /// `a/x/../b.txt` and, on Windows, `A/B.TXT` all find the tab of `a/b.txt`.
    pub fn find(&self, platform: &dyn Platform, path: &Path) -> Option<usize> {
        let wanted = platform.canonical_path(path);
        self.documents.iter().position(|d| {
            d.path()
                .is_some_and(|p| same_file_path(&platform.canonical_path(p), &wanted))
        })
    }

    /// Take the notices gathered since the last call: things the user should hear about that
    /// happened outside an action, such as a session restore that put unsaved edits in a
    /// separate tab. The UI shows them in the status bar.
    pub fn take_notices(&mut self) -> Vec<String> {
        std::mem::take(&mut self.notices)
    }

    pub fn sidebar_root(&self) -> Option<&Path> {
        self.sidebar_root.as_deref()
    }

    pub fn sidebar_visible(&self) -> bool {
        self.sidebar_visible
    }

    pub fn word_wrap(&self) -> bool {
        self.word_wrap
    }

    /// The theme the user chose: System (follow the OS), Light or Dark.
    pub fn theme(&self) -> ThemePreference {
        self.theme
    }

    /// The OS theme last read (Dark or Light).
    pub fn system_theme(&self) -> ThemePreference {
        self.system_theme
    }

    /// The theme in effect: the chosen one, or the OS theme while following it. Never
    /// `System`.
    pub fn resolved_theme(&self) -> ThemePreference {
        match self.theme {
            ThemePreference::System => self.system_theme,
            pinned => pinned,
        }
    }

    /// Whether the resolved theme is dark; the palettes and the rebuild keys read this.
    pub fn is_dark(&self) -> bool {
        self.resolved_theme() == ThemePreference::Dark
    }

    /// The line ending new and break-less files get (the platform's by default).
    pub fn default_line_ending(&self) -> LineEnding {
        self.default_line_ending
    }

    /// The editor zoom in percent (100 is the normal size).
    pub fn zoom(&self) -> u32 {
        self.zoom
    }

    // ---- view state -------------------------------------------------------------------

    fn bump(&mut self) {
        self.version = self.version.wrapping_add(1);
    }

    /// Set the line ending new documents and break-less files get (tests pin it).
    pub fn set_default_line_ending(&mut self, ending: LineEnding) {
        self.default_line_ending = ending;
    }

    /// Show `root` in the sidebar (and show the sidebar).
    pub fn set_sidebar_root(&mut self, root: Option<PathBuf>) {
        self.sidebar_root = root;
        self.sidebar_visible = true;
        self.bump();
    }

    pub fn toggle_sidebar(&mut self) {
        self.sidebar_visible = !self.sidebar_visible;
        self.bump();
    }

    pub fn set_word_wrap(&mut self, on: bool) {
        if self.word_wrap != on {
            self.word_wrap = on;
            self.bump();
        }
    }

    /// Choose System, Light or Dark.
    pub fn set_theme(&mut self, theme: ThemePreference) {
        if self.theme != theme {
            self.theme = theme;
            self.bump();
        }
    }

    /// Record the OS theme just read. `System` (no answer) reads as Dark, agg-gui's default
    /// palette. Bumps the version only when that changes the resolved theme.
    pub fn set_system_theme(&mut self, os: ThemePreference) {
        let os = match os {
            ThemePreference::Light => ThemePreference::Light,
            ThemePreference::Dark | ThemePreference::System => ThemePreference::Dark,
        };
        if self.system_theme != os {
            let was_dark = self.is_dark();
            self.system_theme = os;
            if self.is_dark() != was_dark {
                self.bump();
            }
        }
    }

    /// Set the editor zoom (percent), clamped to [`ZOOM_MIN`]..=[`ZOOM_MAX`]. Returns whether
    /// it changed.
    pub fn set_zoom(&mut self, percent: u32) -> bool {
        let percent = percent.clamp(ZOOM_MIN, ZOOM_MAX);
        if percent == self.zoom {
            return false;
        }
        self.zoom = percent;
        self.bump();
        true
    }

    /// Zoom by `steps` [`ZOOM_STEP`]s (negative zooms out), landing on a multiple of the step
    /// and clamped to the range. Returns whether it changed.
    pub fn zoom_by(&mut self, steps: i32) -> bool {
        let step = ZOOM_STEP as i64;
        let current = i64::from(self.zoom);
        let snapped = if steps > 0 {
            (current / step) * step
        } else {
            current.div_euclid(step) * step + if current % step == 0 { 0 } else { step }
        };
        let target =
            (snapped + i64::from(steps) * step).clamp(i64::from(ZOOM_MIN), i64::from(ZOOM_MAX));
        self.set_zoom(target as u32)
    }

    /// Change how the active (Markdown) document is shown.
    pub fn set_markdown_view(&mut self, view: MarkdownView) {
        if let Some(doc) = self.documents.get_mut(self.active) {
            if doc.markdown_view != view {
                doc.markdown_view = view;
                self.bump();
            }
        }
    }

    // ---- opening ----------------------------------------------------------------------

    /// Open a new `Untitled-n` tab and activate it; returns its index.
    pub fn new_tab(&mut self) -> usize {
        self.untitled_counter = self.untitled_counter.saturating_add(1);
        let doc =
            Document::new_untitled_with_ending(self.untitled_counter, self.default_line_ending);
        self.documents.push(doc);
        self.active = self.documents.len() - 1;
        self.bump();
        self.active
    }

    /// Open files and folders (command line, the Open dialog, a drop). A folder becomes the
    /// sidebar root; a file opens as a pinned tab, or activates its tab when already open (and
    /// pins it if it was the preview). The first file's folder becomes the sidebar root when
    /// there is none. The last file opened is activated. Returns the paths that failed.
    pub fn open_paths(&mut self, platform: &dyn Platform, paths: &[PathBuf]) -> Vec<OpenFailure> {
        let mut failures = Vec::new();
        for path in paths {
            if platform.list_dir(path).is_ok() {
                self.sidebar_root = Some(path.clone());
                self.sidebar_visible = true;
                self.bump();
                continue;
            }
            match self.open_pinned(platform, path) {
                Ok(_) => {
                    if self.sidebar_root.is_none() {
                        self.sidebar_root = path.parent().map(Path::to_path_buf);
                    }
                }
                Err(error) => failures.push(OpenFailure {
                    path: path.clone(),
                    error,
                }),
            }
        }
        failures
    }

    /// Open the file `path` as a pinned tab, or activate (and pin) its tab when already open,
    /// and note it as a recent file. Unlike [`Self::open_paths`] it leaves the sidebar root
    /// alone: a file outside the user's work (a snippet file in the config folder) does not
    /// become the workspace.
    pub fn open_pinned(&mut self, platform: &dyn Platform, path: &Path) -> std::io::Result<usize> {
        let index = self.open_file(platform, path, false)?;
        self.note_recent(platform, path);
        Ok(index)
    }

    /// Open `path` as the preview tab (a single click in the sidebar): an already-open file is
    /// just activated; otherwise the current preview tab is replaced in place, or a new preview
    /// tab is added after the active one.
    pub fn open_preview(&mut self, platform: &dyn Platform, path: &Path) -> std::io::Result<usize> {
        self.open_file(platform, path, true)
    }

    fn open_file(
        &mut self,
        platform: &dyn Platform,
        path: &Path,
        preview: bool,
    ) -> std::io::Result<usize> {
        if let Some(index) = self.find(platform, path) {
            if !preview {
                self.documents[index].preview = false;
            }
            self.active = index;
            self.bump();
            return Ok(index);
        }
        let mut doc = Document::open_with_default_ending(platform, path, self.default_line_ending)?;
        doc.preview = preview;
        let index = if preview {
            self.pin_edited_previews();
            match self.documents.iter().position(|d| d.preview) {
                Some(old) => {
                    self.documents[old] = doc;
                    old
                }
                None => {
                    let at = if self.documents.is_empty() {
                        0
                    } else {
                        self.active + 1
                    };
                    self.documents.insert(at, doc);
                    at
                }
            }
        } else {
            self.documents.push(doc);
            self.documents.len() - 1
        };
        self.active = index;
        self.bump();
        Ok(index)
    }

    // ---- tabs -------------------------------------------------------------------------

    /// Make a preview tab an ordinary one.
    pub fn pin(&mut self, index: usize) {
        if let Some(doc) = self.documents.get_mut(index) {
            if doc.preview {
                doc.preview = false;
                self.bump();
            }
        }
    }

    /// Pin every preview tab that has been edited; returns whether any was. Call once per frame
    /// (or after edits) so typing into a preview keeps it.
    pub fn pin_edited_previews(&mut self) -> bool {
        let mut changed = false;
        for doc in &mut self.documents {
            if doc.preview && doc.is_dirty() {
                doc.preview = false;
                changed = true;
            }
        }
        if changed {
            self.bump();
        }
        changed
    }

    /// Switch to tab `index` (ignored when out of range).
    pub fn activate(&mut self, index: usize) {
        if index < self.documents.len() && index != self.active {
            self.active = index;
            self.bump();
        }
    }

    /// Activate the next tab, wrapping to the first.
    pub fn next_tab(&mut self) {
        if !self.documents.is_empty() {
            self.activate((self.active + 1) % self.documents.len());
        }
    }

    /// Activate the previous tab, wrapping to the last.
    pub fn prev_tab(&mut self) {
        let n = self.documents.len();
        if n > 0 {
            self.activate((self.active + n - 1) % n);
        }
    }

    /// Move tab `from` to position `to` (both clamped); the active tab stays active.
    pub fn move_tab(&mut self, from: usize, to: usize) {
        let n = self.documents.len();
        if from >= n {
            return;
        }
        let to = to.min(n - 1);
        if from == to {
            return;
        }
        let doc = self.documents.remove(from);
        self.documents.insert(to, doc);
        self.active = if self.active == from {
            to
        } else if from < self.active && to >= self.active {
            self.active - 1
        } else if from > self.active && to <= self.active {
            self.active + 1
        } else {
            self.active
        };
        self.bump();
    }

    /// Close tab `index` unless it has unsaved changes.
    pub fn close(&mut self, index: usize) -> CloseOutcome {
        match self.documents.get(index) {
            None => CloseOutcome::NoSuchTab,
            Some(doc) if doc.is_dirty() => CloseOutcome::NeedsConfirm,
            Some(_) => {
                self.force_close(index);
                CloseOutcome::Closed
            }
        }
    }

    /// Close tab `index`, discarding unsaved changes. The tab to its right (or left, for the
    /// last) becomes active when it was the active one.
    pub fn force_close(&mut self, index: usize) {
        if index >= self.documents.len() {
            return;
        }
        let doc = self.documents.remove(index);
        self.note_closed(&doc);
        if index < self.active || (index == self.active && self.active >= self.documents.len()) {
            self.active = self.active.saturating_sub(1);
        }
        self.bump();
    }

    /// Close every clean tab except `keep`. Returns the (new) indices of the dirty tabs left
    /// open, which need confirmation; `keep` becomes active.
    pub fn close_others(&mut self, keep: usize) -> Vec<usize> {
        if keep >= self.documents.len() {
            return Vec::new();
        }
        self.active = keep;
        self.close_where(|i| i != keep)
    }

    /// Close every clean tab right of `index`. Returns the (new) indices of the dirty tabs left
    /// open; `index` becomes active when the active tab was closed.
    pub fn close_to_right(&mut self, index: usize) -> Vec<usize> {
        if index >= self.documents.len() {
            return Vec::new();
        }
        if self.active > index && !self.documents[self.active].is_dirty() {
            self.active = index;
        }
        self.close_where(|i| i > index)
    }

    /// Close the clean tabs whose index satisfies `doomed`; keeps the active tab's identity.
    fn close_where(&mut self, doomed: impl Fn(usize) -> bool) -> Vec<usize> {
        let active = self.active;
        let mut kept = Vec::new();
        let mut new_active = 0;
        let mut dirty_left = Vec::new();
        for (i, doc) in std::mem::take(&mut self.documents).into_iter().enumerate() {
            if doomed(i) && !doc.is_dirty() && i != active {
                self.note_closed(&doc);
                continue;
            }
            if i == active {
                new_active = kept.len();
            }
            if doomed(i) && doc.is_dirty() {
                dirty_left.push(kept.len());
            }
            kept.push(doc);
        }
        self.documents = kept;
        self.active = new_active;
        self.bump();
        dirty_left
    }

    // ---- saving -----------------------------------------------------------------------

    /// Save the active tab; an untitled one asks for a path first.
    pub fn save_active(&mut self, platform: &dyn Platform) -> Result<SaveOutcome, SaveError> {
        match self.active_index() {
            Some(index) => self.save_at(platform, index, false),
            None => Ok(SaveOutcome::Cancelled),
        }
    }

    /// Save the active tab under a new name (always asks).
    pub fn save_active_as(&mut self, platform: &dyn Platform) -> Result<SaveOutcome, SaveError> {
        match self.active_index() {
            Some(index) => self.save_at(platform, index, true),
            None => Ok(SaveOutcome::Cancelled),
        }
    }

    /// Save every dirty tab (untitled ones ask for a path). Returns the failures by index;
    /// cancelled dialogs are not failures.
    pub fn save_all(&mut self, platform: &dyn Platform) -> Vec<(usize, SaveError)> {
        let mut failures = Vec::new();
        for index in 0..self.documents.len() {
            if self.documents[index].is_dirty() {
                if let Err(err) = self.save_at(platform, index, false) {
                    failures.push((index, err));
                }
            }
        }
        failures
    }

    /// Save tab `index`; `ask` forces the save dialog (save-as).
    ///
    /// A read-only tab refuses a plain save but may be saved as another file, except a
    /// picture's tab, which refuses both before any dialog: Notewell never writes a picture
    /// (`document/image.rs`), and a copy of one is the file manager's job. Save-as onto a
    /// file another tab has open closes that tab when it is clean (after the write succeeds),
    /// and is refused with [`SaveError::OpenInAnotherTab`] when it has unsaved changes.
    pub fn save_at(
        &mut self,
        platform: &dyn Platform,
        index: usize,
        ask: bool,
    ) -> Result<SaveOutcome, SaveError> {
        let start_dir = self.save_start_dir(index);
        let Some(doc) = self.documents.get(index) else {
            return Ok(SaveOutcome::Cancelled);
        };
        if doc.is_image() {
            let reason = doc.read_only_reason().unwrap_or("read-only").to_owned();
            return Err(SaveError::ReadOnly(reason));
        }
        if !(ask || doc.is_untitled()) {
            if doc.is_read_only() {
                let reason = doc.read_only_reason().unwrap_or("read-only").to_owned();
                return Err(SaveError::ReadOnly(reason));
            }
            self.documents[index].save(platform)?;
            return Ok(self.saved(index));
        }
        let suggested = if doc.is_untitled() {
            format!("{}.txt", doc.name())
        } else {
            doc.name().to_owned()
        };
        let Some(path) = platform.pick_save_path(&suggested, start_dir.as_deref()) else {
            return Ok(SaveOutcome::Cancelled);
        };
        let other = self.find(platform, &path).filter(|&other| other != index);
        if let Some(other) = other {
            if self.documents[other].is_dirty() {
                return Err(SaveError::OpenInAnotherTab(path));
            }
        }
        self.documents[index].save_as(platform, &path)?;
        self.note_recent(platform, &path);
        let mut index = index;
        if let Some(other) = other {
            self.force_close(other);
            if other < index {
                index -= 1;
            }
        }
        Ok(self.saved(index))
    }

    /// After a save of tab `index`: it is no longer a preview, its file joins the saved paths,
    /// and the structure changed. Every successful save ends here.
    fn saved(&mut self, index: usize) -> SaveOutcome {
        if let Some(doc) = self.documents.get_mut(index) {
            doc.preview = false;
            if let Some(path) = doc.path() {
                self.saved_paths.push(path.to_path_buf());
            }
        }
        self.bump();
        SaveOutcome::Saved
    }

    /// The files saved since the last call, oldest first; the list starts again empty.
    pub fn take_saved_paths(&mut self) -> Vec<PathBuf> {
        std::mem::take(&mut self.saved_paths)
    }

    /// Where the save dialog starts for tab `index`: its folder, else the sidebar root.
    fn save_start_dir(&self, index: usize) -> Option<PathBuf> {
        self.documents
            .get(index)
            .and_then(|d| d.path())
            .and_then(Path::parent)
            .map(Path::to_path_buf)
            .or_else(|| self.sidebar_root.clone())
    }

    // ---- titles -----------------------------------------------------------------------

    /// One title per tab: the file name, with the parent folder added when two open files share
    /// a name (`mod.rs — widgets`).
    pub fn tab_titles(&self) -> Vec<String> {
        self.documents
            .iter()
            .map(|doc| {
                let duplicate = doc.path().is_some()
                    && self
                        .documents
                        .iter()
                        .filter(|other| other.path().is_some() && other.name() == doc.name())
                        .count()
                        > 1;
                let folder = doc
                    .path()
                    .and_then(Path::parent)
                    .and_then(Path::file_name)
                    .map(|f| f.to_string_lossy().into_owned());
                match folder {
                    Some(folder) if duplicate => format!("{} — {}", doc.name(), folder),
                    _ => doc.name().to_owned(),
                }
            })
            .collect()
    }

    /// The window title: `● name — Notewell` when the active tab is dirty.
    pub fn window_title(&self) -> String {
        match self.active_document() {
            None => APP_NAME.to_owned(),
            Some(doc) => {
                let mark = if doc.is_dirty() { "● " } else { "" };
                format!("{mark}{} — {APP_NAME}", doc.name())
            }
        }
    }
}
