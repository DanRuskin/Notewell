//! One open document: its file, its text buffer, and how to write it back without damage.
//!
//! The text lives in an `Rc<RefCell<TextEditState>>`, the buffer `agg_gui::TextArea` edits
//! (step B binds it with `TextArea::with_edit_state`), so the document and the editor share it
//! without copying, and beside it a `TextAreaHistory` (`with_history`) with the editor's undo
//! steps and scroll position, so both survive a tab switch. A write to the buffer from outside
//! the editor (Replace, the rendered Markdown view) becomes an undo step of its own; a reload
//! and restored session text are where undo stops (`set_text_as_baseline`, the history cleared).
//! The history keeps agg-gui's default memory budget (8 MiB of text snapshots, but never fewer
//! than 10 steps): a few hundred steps of an ordinary source file, ten of a 5 MB log. Alongside them the document keeps what saving needs (CLAUDE.md, "Never lose
//! or rewrite a user's file"):
//!
//! - the encoding and line ending detected by `encoding::decode`, so an unedited save writes
//!   the same bytes;
//! - for a file with mixed line endings, the original bytes, written back unchanged while the
//!   text still equals what was loaded (an edited save normalises to the majority ending);
//! - a read-only flag and reason for bytes that did not decode (or a file that could not be
//!   read), which refuses every save to the original file; save-as to a *different* file is
//!   allowed and writes UTF-8 without a BOM, after which the document is an ordinary one;
//! - the [`Fingerprint`] of the bytes last loaded or saved, which the session stores beside
//!   unsaved text so a restore can tell whether the file changed underneath it.
//!
//! - the [`FileStamp`] of the file as of that load or save, and where the document stands
//!   with the file on disk ([`DiskState`]), which the disk watcher (`disk_watch.rs`) keeps up
//!   to date. A plain save over a change the user has not resolved is refused with
//!   [`SaveError::ChangedOnDisk`], so the UI can ask before overwriting; so is a save over a
//!   change the watcher has not seen yet, since every save looks at the file first.
//!
//! A file whose bytes are a raster picture opens as an image viewer tab, with no text and
//! read-only, and a text that is an SVG gets a rendering beside its text (`document/image.rs`).
//!
//! Dirtiness needs no copy of the saved text: the document keeps its keyed digest and the
//! history revisions known to hold it (`document/saved.rs`), so the per-frame check is cheap and
//! undoing back to the save shows the document clean.
//!
//! Opening and saving a large file make no copies of its text beyond the editor's own buffer:
//! the file is read into a buffer as large as the editor's will be and its text made there
//! (`encoding::load`), and a save hands the encoded text to the platform in chunks
//! (`encoding::write_encoded`, `Platform::write_file_with`), fingerprinting the bytes and
//! digesting the text in the same pass.

use std::cell::{Cell, RefCell};
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use agg_gui::{TextAreaHistory, TextEditState};

use crate::encoding::{self, LineEnding, TextEncoding, Written};
use crate::fingerprint::Fingerprint;
use crate::image_format;
use crate::language::Language;
use crate::picture::{RasterImage, SvgPicture};
use crate::platform::{same_file_path, FileStamp, Platform};
use crate::text_digest::TextDigest;

mod disk;
mod image;
mod saved;

pub use image::PICTURE_READ_ONLY_REASON;

use saved::SavedText;

/// How a Markdown document is shown.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum MarkdownView {
    /// The rendered (WYSIWYG) view.
    #[default]
    Rendered,
    /// The highlighted source.
    Source,
    /// Source and rendered side by side.
    Split,
}

/// Where an open document stands with its file on disk (see `disk_watch.rs`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum DiskState {
    /// The file is the one the text was loaded from or saved to, or the user chose to keep
    /// their version over a change ("Keep mine").
    #[default]
    InSync,
    /// The file changed on disk while the document had unsaved edits, and the user has not
    /// chosen yet: the banner asks Reload or Keep mine, and a plain save asks first.
    Changed,
    /// The file was deleted on disk, and the user has not chosen yet: the banner asks Keep
    /// open or Close.
    Deleted,
    /// The file is gone and the user kept the tab open: no banner, the tab shows the file is
    /// missing, and saving recreates it.
    DeletedKept,
}

impl DiskState {
    /// The file is not on disk (whether or not the user has answered).
    pub fn is_missing(self) -> bool {
        matches!(self, DiskState::Deleted | DiskState::DeletedKept)
    }

    /// The banner shows: something happened on disk the user has not answered yet.
    pub fn needs_answer(self) -> bool {
        matches!(self, DiskState::Changed | DiskState::Deleted)
    }
}

/// Why a save did not happen.
#[derive(Debug)]
pub enum SaveError {
    /// The document is read-only (its bytes did not decode); the reason is attached.
    ReadOnly(String),
    /// The document has never been saved, so there is no path; use save-as.
    NoPath,
    /// Save-as chose a file that another tab has open with unsaved changes (its path).
    OpenInAnotherTab(PathBuf),
    /// The file changed on disk since the document was loaded or saved, and the user has not
    /// said whether to keep their version: ask before overwriting.
    ChangedOnDisk,
    /// The platform failed to write.
    Io(io::Error),
}

impl fmt::Display for SaveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SaveError::ReadOnly(reason) => write!(f, "cannot save: {reason}"),
            SaveError::NoPath => write!(f, "the document has no file name yet"),
            SaveError::OpenInAnotherTab(path) => write!(
                f,
                "{} is open in another tab with unsaved changes; save or close that tab first",
                path.display()
            ),
            SaveError::ChangedOnDisk => {
                write!(f, "the file changed on disk since you opened it")
            }
            SaveError::Io(err) => write!(f, "could not write the file: {err}"),
        }
    }
}

impl std::error::Error for SaveError {}

impl From<io::Error> for SaveError {
    fn from(err: io::Error) -> SaveError {
        SaveError::Io(err)
    }
}

/// The next [`Document::id`]: ids count up for the life of the process and are never reused.
static NEXT_DOCUMENT_ID: AtomicU64 = AtomicU64::new(1);

/// One open document (a tab).
pub struct Document {
    /// Identity while open (see [`id`](Self::id)).
    id: u64,
    path: Option<PathBuf>,
    name: String,
    edit: Rc<RefCell<TextEditState>>,
    /// The editor's undo steps and scroll position, bound to `edit`.
    history: TextAreaHistory,
    /// The text last loaded or saved, as a digest and the revisions that hold it.
    saved: SavedText,
    encoding: TextEncoding,
    line_ending: LineEnding,
    mixed_endings: bool,
    /// The bytes as loaded, kept only for mixed-ending files (see the module header).
    original_bytes: Option<Vec<u8>>,
    read_only: bool,
    read_only_reason: Option<String>,
    /// The fingerprint of the bytes last read from or written to `path`.
    base: Option<Fingerprint>,
    /// The file's stamp as of the last load, save or confirmed look (`None`: no file there).
    disk_stamp: Option<FileStamp>,
    /// Where the document stands with the file on disk.
    disk: DiskState,
    /// The stamp of a change on disk already asked about (`Changed`) or dismissed without
    /// taking it (the banner's Dismiss): the watcher does not ask about it again, while
    /// `disk_stamp` and the base stay those of the text shown, so a later save still sees the
    /// file differs and asks before overwriting.
    seen_stamp: Option<FileStamp>,
    /// Bumped by every reload from disk.
    reloads: u64,
    /// Bumped by every write to the text that does not come from the rendered Markdown view
    /// (a reload, Replace, Replace All, [`set_text`](Self::set_text)), so that view, which
    /// holds its own copy of the text, rebuilds instead of showing (and writing back) stale
    /// text.
    outside_edits: u64,
    language: Language,
    /// Set when something other than the text needs saving: a changed line ending or
    /// encoding, or unsaved text restored for a file that no longer exists.
    format_changed: bool,
    /// `((epoch, revision), text is saved)` of the last check (`document/saved.rs`).
    dirty_cache: Cell<Option<(saved::CheckKey, bool)>>,
    /// How a Markdown document is shown.
    pub markdown_view: MarkdownView,
    /// A preview tab: replaced by the next preview open; editing or pinning clears it.
    pub preview: bool,
    /// The picture of a raster picture's tab (`document/image.rs`).
    image: Option<Box<RasterImage>>,
    /// The rendering of an SVG document (`document/image.rs`).
    svg: Option<Box<SvgPicture>>,
}

impl Document {
    /// Open the file at `path`, detecting encoding and line endings. A file with no line breaks
    /// takes the platform's default ending for new lines.
    pub fn open(platform: &dyn Platform, path: &Path) -> io::Result<Document> {
        Document::open_with_default_ending(platform, path, LineEnding::platform_default())
    }

    /// [`open`](Self::open) with an explicit default ending (deterministic tests).
    pub fn open_with_default_ending(
        platform: &dyn Platform,
        path: &Path,
        default_ending: LineEnding,
    ) -> io::Result<Document> {
        // The stamp first: a write between the look and the read shows up as a changed stamp
        // at the next check, which then reads the file again.
        let stamp = platform.file_stamp(path);
        // Read into a buffer as large as the editor's, so the text is made in it.
        let bytes = platform.read_file_with_capacity(path, &agg_gui::text_buffer_capacity)?;
        let mut doc = Document::from_bytes(path.to_path_buf(), bytes, default_ending);
        doc.disk_stamp = stamp;
        Ok(doc)
    }

    /// A document for `path` with the file's `bytes` already read. Its text is made in the
    /// bytes' buffer (`encoding::load`): read with room for edits
    /// ([`Platform::read_file_with_capacity`]), it is the editor's buffer without a copy.
    /// Bytes that are a raster picture make a picture's tab instead (`document/image.rs`).
    pub fn from_bytes(path: PathBuf, bytes: Vec<u8>, default_ending: LineEnding) -> Document {
        if let Some(format) = image_format::sniff(&bytes) {
            return Document::raster(path, format, bytes);
        }
        let loaded = encoding::load(bytes, default_ending);
        let language = Language::from_path(&path);
        let name = file_name_of(&path);
        let decoded = loaded.decoded;
        let mut doc = Document::blank(Some(path), name, decoded.text, loaded.text_digest, language);
        doc.base = Some(loaded.fingerprint);
        doc.encoding = decoded.encoding;
        doc.line_ending = decoded.line_ending;
        doc.mixed_endings = decoded.mixed_endings;
        doc.original_bytes = loaded.original;
        doc.read_only = decoded.read_only;
        doc.read_only_reason = decoded.read_only_reason;
        doc.detect_svg();
        doc
    }

    /// A new empty document called `Untitled-{n}`.
    pub fn new_untitled(n: u32) -> Document {
        Document::new_untitled_with_ending(n, LineEnding::platform_default())
    }

    /// [`new_untitled`](Self::new_untitled) whose new lines are saved with `ending`.
    pub fn new_untitled_with_ending(n: u32, ending: LineEnding) -> Document {
        let mut doc = Document::blank(
            None,
            format!("Untitled-{n}"),
            String::new(),
            TextDigest::of(b""),
            Language::Plain,
        );
        doc.line_ending = ending;
        doc
    }

    /// A document whose file is missing but whose unsaved text survives (session restore):
    /// it keeps its path (or untitled name) and is dirty until saved.
    pub fn with_unsaved_text(
        path: Option<PathBuf>,
        untitled_name: &str,
        text: String,
        encoding: TextEncoding,
        line_ending: LineEnding,
    ) -> Document {
        let name = path
            .as_deref()
            .map_or_else(|| untitled_name.to_owned(), file_name_of);
        let language = path.as_deref().map_or(Language::Plain, Language::from_path);
        let missing_file = path.is_some();
        let mut doc = Document::blank(path, name, String::new(), TextDigest::of(b""), language);
        doc.encoding = encoding;
        doc.line_ending = line_ending;
        doc.format_changed = missing_file;
        doc.set_text_as_baseline(text);
        doc
    }

    /// A document for a file that exists but could not be read (`error` says why, for the
    /// status bar). It keeps its path so the session remembers it, and is read-only so no
    /// save can overwrite a file Notewell has not seen. `unsaved` is text edited in an earlier
    /// run (the document is then dirty, and save-as to another file keeps it); `None` gives
    /// an empty, clean document.
    pub fn unreadable(
        path: PathBuf,
        error: &io::Error,
        unsaved: Option<String>,
        encoding: TextEncoding,
        line_ending: LineEnding,
    ) -> Document {
        let reason = format!("Could not read the file ({error}); opened read-only");
        let mut doc = match unsaved {
            Some(text) => Document::with_unsaved_text(Some(path), "", text, encoding, line_ending),
            None => {
                let name = file_name_of(&path);
                let language = Language::from_path(&path);
                let empty = TextDigest::of(b"");
                let mut doc = Document::blank(Some(path), name, String::new(), empty, language);
                doc.encoding = encoding;
                doc.line_ending = line_ending;
                doc
            }
        };
        doc.read_only = true;
        doc.read_only_reason = Some(reason);
        doc
    }

    /// A document of `text`, whose digest is `text_digest`, as loaded or saved.
    fn blank(
        path: Option<PathBuf>,
        name: String,
        mut text: String,
        text_digest: TextDigest,
        language: Language,
    ) -> Document {
        // The buffer gets the room the editor keeps for edits, so the first keystroke into a
        // large file does not double it (none is added to text loaded with it already).
        agg_gui::reserve_text_headroom(&mut text);
        let edit = TextEditState {
            text,
            cursor: 0,
            anchor: 0,
            epoch: 0,
        };
        let edit = Rc::new(RefCell::new(edit));
        let history = TextAreaHistory::new(Rc::clone(&edit));
        let saved = SavedText::new(text_digest, history.revision());
        Document {
            id: NEXT_DOCUMENT_ID.fetch_add(1, Ordering::Relaxed),
            path,
            name,
            history,
            edit,
            saved,
            encoding: TextEncoding::Utf8,
            line_ending: LineEnding::platform_default(),
            mixed_endings: false,
            original_bytes: None,
            read_only: false,
            read_only_reason: None,
            base: None,
            disk_stamp: None,
            disk: DiskState::InSync,
            seen_stamp: None,
            reloads: 0,
            outside_edits: 0,
            language,
            format_changed: false,
            dirty_cache: Cell::new(None),
            markdown_view: MarkdownView::default(),
            preview: false,
            image: None,
            svg: None,
        }
    }

    /// This document's identity: unique among every document made in this process, so it
    /// survives the tab moving and is never handed to another document after this one closes.
    pub fn id(&self) -> u64 {
        self.id
    }

    /// The file this document saves to (`None` until an untitled document is saved).
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// The file name, or `Untitled-n`.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The shared editing buffer (for `TextArea::with_edit_state`).
    pub fn edit_state(&self) -> Rc<RefCell<TextEditState>> {
        Rc::clone(&self.edit)
    }

    /// The editor's undo history and scroll position (for `TextArea::with_history`).
    pub fn history(&self) -> TextAreaHistory {
        self.history.clone()
    }

    /// A copy of the current text.
    pub fn text(&self) -> String {
        self.edit.borrow().text.clone()
    }

    /// Replace the whole text (caret to the start), bumping the buffer's epoch. Counts as an
    /// outside edit ([`outside_edit_count`](Self::outside_edit_count)), and is one undo step in
    /// the editor (Replace All), recorded at once.
    pub fn set_text(&mut self, text: String) {
        self.replace_text(text);
        self.note_outside_edit();
        self.note_whole_text_written();
    }

    /// [`set_text`](Self::set_text) as where undo stops: for text the document starts from
    /// (unsaved text a session restores), which undo must not take back.
    pub(crate) fn set_text_as_baseline(&mut self, text: String) {
        self.replace_text(text);
        self.note_outside_edit();
        self.history.clear();
        self.note_whole_text_written();
    }

    /// [`set_text`](Self::set_text) for the rendered Markdown view writing back an edit made
    /// in it: the view already shows this text, so it does not count as an outside edit.
    /// Refused while the document is read-only (that view never edits one, `editor.rs`).
    pub fn set_text_from_rendered_view(&mut self, text: String) {
        if self.read_only {
            return;
        }
        self.replace_text(text);
    }

    fn replace_text(&mut self, mut text: String) {
        // The room the editor keeps for edits (none added to text built with it, as Replace
        // All builds its text).
        agg_gui::reserve_text_headroom(&mut text);
        let mut st = self.edit.borrow_mut();
        st.text = text;
        st.cursor = 0;
        st.anchor = 0;
        st.note_text_change();
    }

    /// How many times the text was written from outside the rendered Markdown view (see
    /// the field); part of that view's rebuild key.
    pub fn outside_edit_count(&self) -> u64 {
        self.outside_edits
    }

    /// Record a write to the shared buffer made directly (not through
    /// [`set_text`](Self::set_text)) by something other than the rendered Markdown view. The
    /// write becomes an undo step of its own now (`TextAreaHistory::record_outside_change`), so
    /// several Replace clicks in a row undo one at a time; after a reload, which clears the
    /// history first, there is nothing left to record.
    pub fn note_outside_edit(&mut self) {
        self.outside_edits = self.outside_edits.wrapping_add(1);
        self.history.record_outside_change();
    }

    /// Move the caret (and collapse the selection) to byte `offset`, clamped to the text and
    /// to a char boundary.
    pub fn set_cursor(&mut self, offset: usize) {
        let mut st = self.edit.borrow_mut();
        let mut at = offset.min(st.text.len());
        while !st.text.is_char_boundary(at) {
            at -= 1;
        }
        st.cursor = at;
        st.anchor = at;
    }

    /// The caret's byte offset.
    pub fn cursor(&self) -> usize {
        self.edit.borrow().cursor
    }

    pub fn encoding(&self) -> TextEncoding {
        self.encoding
    }

    pub fn line_ending(&self) -> LineEnding {
        self.line_ending
    }

    /// True when the file was loaded with mixed line endings (and not normalised since).
    pub fn has_mixed_endings(&self) -> bool {
        self.mixed_endings
    }

    pub fn is_read_only(&self) -> bool {
        self.read_only
    }

    /// Why the document is read-only, for the status bar.
    pub fn read_only_reason(&self) -> Option<&str> {
        self.read_only_reason.as_deref()
    }

    /// The fingerprint of the bytes last read from or written to the document's file (`None`
    /// for untitled documents and for text restored without one).
    pub fn base_fingerprint(&self) -> Option<Fingerprint> {
        self.base
    }

    /// Record which file bytes the document's text is based on (session restore).
    pub(crate) fn set_base_fingerprint(&mut self, base: Option<Fingerprint>) {
        self.base = base;
    }

    pub fn language(&self) -> Language {
        self.language
    }

    /// Override the detected language (status-bar language menu).
    pub fn set_language(&mut self, language: Language) {
        self.language = language;
    }

    /// True for a document never saved to a file.
    pub fn is_untitled(&self) -> bool {
        self.path.is_none()
    }

    /// Change the line ending used on save. Marks the document dirty and drops the
    /// mixed-ending original bytes: the user asked for a uniform file.
    pub fn set_line_ending(&mut self, ending: LineEnding) {
        if ending != self.line_ending || self.mixed_endings {
            self.line_ending = ending;
            self.mixed_endings = false;
            self.original_bytes = None;
            self.format_changed = true;
        }
    }

    /// Change the encoding used on save (marks the document dirty).
    pub fn set_encoding(&mut self, encoding: TextEncoding) {
        if encoding != self.encoding {
            self.encoding = encoding;
            self.original_bytes = None;
            self.mixed_endings = false;
            self.format_changed = true;
        }
    }

    /// The bytes a save would write now.
    pub fn bytes_to_save(&self) -> Vec<u8> {
        let mut bytes = Vec::new();
        let unedited = self.writes_original_bytes();
        // Writing into memory cannot fail.
        let _ = self.write_bytes(&mut bytes, unedited);
        bytes
    }

    /// Hand `out` the bytes a save writes now: the original bytes of a mixed-ending file whose
    /// text is exactly what they decode to (`unedited`), otherwise the text encoded
    /// (`encoding::write_encoded`), in chunks.
    fn write_bytes(&self, out: &mut dyn io::Write, unedited: bool) -> io::Result<Written> {
        match &self.original_bytes {
            Some(original) if unedited => {
                out.write_all(original)?;
                Ok(Written {
                    fingerprint: Fingerprint::of(original),
                    text_digest: self.saved_text_digest(),
                })
            }
            _ => {
                let st = self.edit.borrow();
                encoding::write_encoded(&st.text, self.encoding, self.line_ending, out)
            }
        }
    }

    /// Stream the text as `encoding` with the document's line ending to `path` (see
    /// [`write_bytes`](Self::write_bytes) for a save in the document's own format).
    fn write_encoded_to(
        &self,
        platform: &dyn Platform,
        path: &Path,
        encoding: TextEncoding,
    ) -> io::Result<Written> {
        let mut written = None;
        platform.write_file_with(path, &mut |out| {
            let st = self.edit.borrow();
            written = Some(encoding::write_encoded(
                &st.text,
                encoding,
                self.line_ending,
                out,
            )?);
            Ok(())
        })?;
        written.ok_or_else(nothing_written)
    }

    /// Save to the document's own file.
    ///
    /// Refused with [`SaveError::ChangedOnDisk`] while a change on disk is unanswered
    /// ([`DiskState::Changed`]), and when the file changed since the last look even though
    /// the disk watcher has not polled yet ([`check_own_file`](Self::check_own_file)); a
    /// deleted file is simply recreated.
    pub fn save(&mut self, platform: &dyn Platform) -> Result<(), SaveError> {
        let path = self.path.clone().ok_or(SaveError::NoPath)?;
        self.check_own_file(platform, &path)?;
        self.write_to(platform, &path)
    }

    /// Before writing over the document's own file: refuse while a change on disk is
    /// unanswered, and look at the file now rather than trusting the last poll, so another
    /// program's write in the seconds since is never overwritten unasked. A different stamp is
    /// only a hint, confirmed by comparing the bytes' fingerprint with the base (a touch is not
    /// a change). A real change marks the document [`DiskState::Changed`] and refuses; a file
    /// that is gone is recreated, as a save over a deleted file always is; a file that cannot be
    /// read now is left to the write, which reports the failure if it is locked.
    fn check_own_file(&mut self, platform: &dyn Platform, path: &Path) -> Result<(), SaveError> {
        if self.disk == DiskState::Changed {
            return Err(SaveError::ChangedOnDisk);
        }
        if self.read_only {
            // Refused by the write anyway; no need to read the file.
            return Ok(());
        }
        let stamp = platform.file_stamp(path);
        if stamp == self.disk_stamp {
            return Ok(());
        }
        match platform.read_file(path) {
            Ok(bytes) if self.base == Some(Fingerprint::of(&bytes)) => {
                self.disk_stamp = stamp;
                Ok(())
            }
            Ok(_) => {
                self.note_change(stamp);
                Err(SaveError::ChangedOnDisk)
            }
            Err(_) => Ok(()),
        }
    }

    /// Save to `path` and make it the document's file (the name and language follow it).
    ///
    /// A read-only document may be saved to a file other than its own: the (lossy) text is
    /// written as UTF-8 without a BOM with the document's line ending, and the document then
    /// becomes an ordinary UTF-8 document of the new file. Its own file stays refused.
    /// A picture's tab is refused: Notewell never writes a picture (`document/image.rs`).
    pub fn save_as(&mut self, platform: &dyn Platform, path: &Path) -> Result<(), SaveError> {
        if self.image.is_some() {
            return Err(self.read_only_error());
        }
        let own_file = self.path.as_deref().is_some_and(|own| {
            same_file_path(
                &platform.canonical_path(own),
                &platform.canonical_path(path),
            )
        });
        if own_file {
            if let Some(own) = self.path.clone() {
                self.check_own_file(platform, &own)?;
            }
        }
        if self.read_only {
            if own_file {
                return Err(self.read_only_error());
            }
            let written = self.write_encoded_to(platform, path, TextEncoding::Utf8)?;
            self.read_only = false;
            self.read_only_reason = None;
            self.encoding = TextEncoding::Utf8;
            self.original_bytes = None;
            self.mixed_endings = false;
            self.mark_text_saved(written.text_digest);
            self.format_changed = false;
            self.base = Some(written.fingerprint);
            self.disk_stamp = platform.file_stamp(path);
            self.seen_stamp = None;
            self.disk = DiskState::InSync;
        } else {
            self.write_to(platform, path)?;
        }
        self.path = Some(path.to_path_buf());
        self.name = file_name_of(path);
        self.language = Language::from_path(path);
        Ok(())
    }

    fn write_to(&mut self, platform: &dyn Platform, path: &Path) -> Result<(), SaveError> {
        if self.read_only {
            return Err(self.read_only_error());
        }
        // Whether the original bytes of a mixed-ending file are written back, asked once: only
        // when the text is exactly what they decode to (`document/saved.rs`).
        let unedited = self.writes_original_bytes();
        let mut written = None;
        platform.write_file_with(path, &mut |out| {
            written = Some(self.write_bytes(out, unedited)?);
            Ok(())
        })?;
        let written = written.ok_or_else(nothing_written)?;
        self.base = Some(written.fingerprint);
        // Our own write: remember the file as it is now, so the watcher does not take it for
        // someone else's change.
        self.disk_stamp = platform.file_stamp(path);
        self.seen_stamp = None;
        self.disk = DiskState::InSync;
        if !unedited {
            // The file now holds the encoded text: uniform endings, no original to keep.
            self.original_bytes = None;
            self.mixed_endings = false;
        }
        self.mark_text_saved(written.text_digest);
        self.format_changed = false;
        Ok(())
    }

    fn read_only_error(&self) -> SaveError {
        let reason = self
            .read_only_reason
            .clone()
            .unwrap_or_else(|| "the document is read-only".to_owned());
        SaveError::ReadOnly(reason)
    }

    /// The caret's 1-based line and column; the column counts chars, not bytes. Read from the
    /// editor's line index through the history handle (`TextAreaHistory::caret_line_col`) and
    /// kept until the caret or the text moves, so the status bar can ask every frame of a
    /// 100 MB file.
    pub fn cursor_line_col(&self) -> (usize, usize) {
        let (line, col) = self.history.caret_line_col();
        (line + 1, col + 1)
    }

    /// How many lines the text has (one more than its newlines), as cheaply as
    /// [`cursor_line_col`](Self::cursor_line_col) (`TextAreaHistory::line_count`).
    pub fn line_count(&self) -> usize {
        self.history.line_count()
    }
}

/// The error for a platform that reported a write done without asking for the bytes (never
/// expected: every `write_file_with` hands its writer to the callback).
fn nothing_written() -> io::Error {
    io::Error::other("the platform wrote the file without asking for its bytes")
}

/// The last component of `path`, or the whole path when it has none.
fn file_name_of(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::MemoryPlatform;

    #[test]
    fn cursor_line_col_counts_chars() {
        let mut doc = Document::new_untitled(1);
        doc.set_text("ab\nçé🙂x".to_owned());
        doc.set_cursor("ab\nçé🙂".len());
        assert_eq!(doc.cursor_line_col(), (2, 4));
        doc.set_cursor(0);
        assert_eq!(doc.cursor_line_col(), (1, 1));
    }

    #[test]
    fn line_count_follows_the_text() {
        let mut doc = Document::new_untitled(2);
        assert_eq!(doc.line_count(), 1);
        doc.set_text("a\n\nb\n".to_owned());
        assert_eq!(doc.line_count(), 4);
        doc.set_cursor(3);
        assert_eq!(doc.cursor_line_col(), (3, 1));
    }

    #[test]
    fn dirty_follows_text_and_line_ending() {
        let p = MemoryPlatform::new().with_file("/d/a.txt", "one\n");
        let mut doc = Document::open_with_default_ending(&p, Path::new("/d/a.txt"), LineEnding::Lf)
            .expect("open");
        assert!(!doc.is_dirty());
        doc.set_text("two\n".to_owned());
        assert!(doc.is_dirty());
        doc.set_text("one\n".to_owned());
        assert!(!doc.is_dirty());
        doc.set_line_ending(LineEnding::CrLf);
        assert!(doc.is_dirty());
        doc.save(&p).expect("save");
        assert!(!doc.is_dirty());
        assert_eq!(p.file("/d/a.txt").expect("file"), b"one\r\n");
    }

    #[test]
    fn untitled_needs_a_path() {
        let p = MemoryPlatform::new();
        let mut doc = Document::new_untitled(3);
        assert_eq!(doc.name(), "Untitled-3");
        assert!(matches!(doc.save(&p), Err(SaveError::NoPath)));
    }
}
