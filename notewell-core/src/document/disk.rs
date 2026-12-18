//! The half of [`Document`] that deals with the file on disk changing underneath it: where
//! the document stands with its file ([`DiskState`], the stamps of the file last loaded, saved
//! or asked about), and the answers to a change (reload, keep mine, keep open, dismiss). The
//! disk watcher (`disk_watch.rs`) and the disk banner and sheet (`ui/disk_state.rs`) drive it.
//! Split out of `document.rs` (800-line cap); the fields it reads live there.

use super::{DiskState, Document};
use crate::encoding::{self, LineEnding};
use crate::fingerprint::Fingerprint;
use crate::platform::FileStamp;

impl Document {
    /// Where the document stands with its file on disk.
    pub fn disk_state(&self) -> DiskState {
        self.disk
    }

    pub(crate) fn set_disk_state(&mut self, state: DiskState) {
        self.disk = state;
    }

    /// The file's stamp as of the last load, save or check (`None`: no file there).
    pub fn disk_stamp(&self) -> Option<FileStamp> {
        self.disk_stamp
    }

    pub(crate) fn set_disk_stamp(&mut self, stamp: Option<FileStamp>) {
        self.disk_stamp = stamp;
        self.seen_stamp = None;
    }

    /// The stamp of a change on disk already asked about or dismissed (see the field).
    pub fn seen_stamp(&self) -> Option<FileStamp> {
        self.seen_stamp
    }

    /// The file changed on disk (now as of `stamp`) and the user is to be asked: the document
    /// is [`DiskState::Changed`], its own stamp and base untouched.
    pub(crate) fn note_change(&mut self, stamp: Option<FileStamp>) {
        self.seen_stamp = stamp;
        self.disk = DiskState::Changed;
    }

    /// "Dismiss" over a change on disk: the document keeps its text, stays as clean or dirty
    /// as it is, and the change (the file as of `stamp`) counts as seen, so only a further
    /// change asks again. Its base and stamp are left alone, so a save still notices the file
    /// differs ([`check_own_file`](Self::check_own_file)).
    pub(crate) fn dismiss_change(&mut self, stamp: Option<FileStamp>) {
        self.seen_stamp = stamp;
        self.disk = DiskState::InSync;
    }

    /// How many times the document was reloaded from disk.
    pub fn reload_count(&self) -> u64 {
        self.reloads
    }

    /// Replace the document with the file's new `bytes` (a reload from disk), the way opening
    /// reads them: encoding, line endings and read-only state are detected afresh, unsaved
    /// edits and their undo steps are dropped, and the document is clean and in sync. The edit
    /// buffer stays the same one (so the editor showing it keeps its scroll position), with the
    /// caret and selection clamped into the new text. The language, Markdown view and preview
    /// mark are kept.
    ///
    /// Bytes that are a raster picture make it a picture's tab, and a picture's tab whose file
    /// is now text becomes a text document again (`document/image.rs`).
    pub fn reload_from_bytes(
        &mut self,
        bytes: Vec<u8>,
        stamp: Option<FileStamp>,
        default_ending: LineEnding,
    ) {
        let Some(path) = &self.path else { return };
        let bytes = match super::Preview::open(path, bytes) {
            Ok((preview, base)) => return self.reload_preview(preview, base, stamp),
            Err(bytes) => bytes,
        };
        if self.media.take().is_some() {
            self.language = crate::language::Language::from_path(path);
        }
        // The text is made in the bytes' buffer, which becomes the editor's (no copy).
        let loaded = encoding::load(bytes, default_ending);
        let decoded = loaded.decoded;
        {
            let mut st = self.edit.borrow_mut();
            let (cursor, anchor) = (st.cursor, st.anchor);
            st.text = decoded.text;
            st.cursor = clamp_to_char(&st.text, cursor);
            st.anchor = clamp_to_char(&st.text, anchor);
            st.note_text_change();
        }
        // Undo must not lead back into the text the reload replaced.
        self.history.clear();
        self.mark_text_saved(loaded.text_digest);
        self.encoding = decoded.encoding;
        self.line_ending = decoded.line_ending;
        self.mixed_endings = decoded.mixed_endings;
        self.original_bytes = loaded.original;
        self.read_only = decoded.read_only;
        self.read_only_reason = decoded.read_only_reason;
        self.base = Some(loaded.fingerprint);
        self.disk_stamp = stamp;
        self.seen_stamp = None;
        self.disk = DiskState::InSync;
        self.format_changed = false;
        self.reloads = self.reloads.wrapping_add(1);
        self.detect_svg();
        self.note_outside_edit();
    }

    /// "Keep mine" over a change on disk: the document's text is now what the file should
    /// hold, so it is based on the file as it is (`disk`, its fingerprint and stamp) and needs
    /// saving even if its text matches what was loaded.
    pub(crate) fn keep_mine(&mut self, disk: Option<Fingerprint>, stamp: Option<FileStamp>) {
        if disk.is_some() {
            self.base = disk;
        }
        self.disk_stamp = stamp;
        self.seen_stamp = None;
        self.disk = DiskState::InSync;
        self.format_changed = true;
    }

    /// "Keep open" for a file deleted on disk: the tab stays, needing a save (which recreates
    /// the file), and shows the file is missing.
    /// A picture's tab has nothing to save, so it stays clean.
    pub(crate) fn keep_open(&mut self) {
        self.disk = DiskState::DeletedKept;
        self.format_changed = !self.is_viewer_only();
    }
}

/// `offset` clamped to `text` and moved back to a char boundary.
fn clamp_to_char(text: &str, offset: usize) -> usize {
    let mut at = offset.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}
