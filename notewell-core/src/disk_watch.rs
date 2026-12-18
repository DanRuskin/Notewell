//! Following the files under open tabs as other programs change them, as part of the
//! [`Workspace`].
//!
//! [`Workspace::check_disk`] runs every couple of seconds (`AppState::poll_disk`). For each
//! document with a file it takes the file's [`FileStamp`] (length and modified time) and
//! compares it with the one remembered at the last load, save or check. A different stamp is
//! only a hint: the file is read and its [`Fingerprint`] compared with the bytes the document
//! is based on, so a file touched without changing (a checkout, a backup tool) does nothing.
//! A file whose bytes really changed:
//!
//! - under a clean document, is reloaded in place: the same edit buffer, the caret and
//!   selection clamped into the new text, encoding and line endings detected as when opening
//!   (`Document::reload_from_bytes`), so the editor keeps its scroll position;
//! - under a dirty document, marks it [`DiskState::Changed`]: the editor shows a banner
//!   offering Reload (dropping the edits, after a confirm) or Keep mine, and a plain save asks
//!   before overwriting ([`SaveError::ChangedOnDisk`](crate::document::SaveError)). Keep mine
//!   answers until the file changes again.
//!
//! A file that is gone (confirmed by a read failing with `NotFound`, not just a missing
//! stamp) marks the document [`DiskState::Deleted`]: a banner offers Keep open (the tab then
//! needs saving, and saving recreates the file) or Close. Notewell's own saves update the
//! stamp after writing (`Document::write_to`), so they never look like someone else's change.
//!
//! A file larger than [`SILENT_RELOAD_LIMIT`] is not read by the poll: its new stamp marks the
//! document [`DiskState::Changed`] straight away, clean or not, and the banner asks. Reading,
//! fingerprinting and decoding a file runs on the UI thread and costs about 4 ms per MB
//! (measured in release: about 41 ms for 10 MB, about 205 ms for 50 MB), so a large file that
//! keeps changing (a log) would stall the window at every poll; asked once, it costs only a
//! stamp per poll until the user reloads. The price is that touching a large file without
//! changing it also asks.
//!
//! A picture's tab (`document/image.rs`) is never dirty and decodes its pixels only when shown,
//! so its file is read and reloaded whatever its size: fingerprinting costs about 0.8 ms per MB
//! (45 ms for a 56 MB PNG in a release build, `tests/image_timing.rs`), and the decode waits
//! for the user to look at the tab.
//!
//! A change the banner asks about is remembered by its stamp (`Document::note_change`), not
//! taken as the document's own stamp: the stamp and fingerprint of a document always describe
//! the file its text came from, so a save made later still sees the file differs and asks.
//!
//! The banner over a clean document offers Reload or Dismiss ([`Workspace::dismiss_change`]):
//! Dismiss keeps the text shown, clean, and remembers the change as seen, so only a further
//! change asks again.
//!
//! What the watcher does is reported in a [`DiskReport`], for redrawing and the status bar.

use std::io;
use std::path::PathBuf;

use crate::document::DiskState;
use crate::fingerprint::Fingerprint;
use crate::platform::Platform;
use crate::workspace::Workspace;

/// The largest file (in bytes) the poll reads to confirm a change and reload it silently; a
/// larger one is asked about instead (see the module header). At about 4 ms per MB, 2 MiB
/// keeps one poll's reload under 10 ms.
pub const SILENT_RELOAD_LIMIT: u64 = 2 * 1024 * 1024;

/// What one [`Workspace::check_disk`] did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DiskReport {
    /// Clean documents reloaded from their changed files (their names).
    pub reloaded: Vec<String>,
    /// Dirty documents whose files changed underneath them (their names).
    pub changed: Vec<String>,
    /// Documents whose files were deleted (their names).
    pub deleted: Vec<String>,
    /// Whether any document's disk state or text changed (the UI redraws).
    pub any: bool,
}

impl Workspace {
    /// Look at the file under every open document and act on real changes (see the module
    /// header).
    pub fn check_disk(&mut self, platform: &dyn Platform) -> DiskReport {
        let mut report = DiskReport::default();
        let default_ending = self.default_line_ending;
        for doc in &mut self.documents {
            let Some(path) = doc.path().map(PathBuf::from) else {
                continue;
            };
            let stamp = platform.file_stamp(&path);
            if stamp == doc.disk_stamp() || (stamp.is_some() && stamp == doc.seen_stamp()) {
                // Unchanged, or a change already asked about or dismissed.
                continue;
            }
            if stamp.is_some_and(|s| s.len > SILENT_RELOAD_LIMIT) && !doc.is_viewer_only() {
                // Too large to read every poll: ask, unless the question is already open.
                if doc.disk_state() != DiskState::Changed {
                    report.changed.push(doc.name().to_owned());
                    report.any = true;
                }
                doc.note_change(stamp);
                continue;
            }
            // Pictures and models need no room for text edits.
            let read = if doc.is_viewer_only() {
                platform.read_file(&path)
            } else {
                platform.read_file_with_capacity(&path, &agg_gui::text_buffer_capacity)
            };
            let bytes = match read {
                Ok(bytes) => bytes,
                Err(err) if err.kind() == io::ErrorKind::NotFound => {
                    doc.set_disk_stamp(None);
                    if !doc.disk_state().is_missing() {
                        doc.set_disk_state(DiskState::Deleted);
                        report.deleted.push(doc.name().to_owned());
                        report.any = true;
                    }
                    continue;
                }
                // Locked or unreadable for now: look again at the next check.
                Err(_) => continue,
            };
            let state = doc.disk_state();
            if doc.base_fingerprint() == Some(Fingerprint::of(&bytes)) {
                // Touched but identical, back after a deletion, or changed back.
                doc.set_disk_stamp(stamp);
                if state != DiskState::InSync {
                    doc.set_disk_state(DiskState::InSync);
                    report.any = true;
                }
                continue;
            }
            if doc.is_dirty() {
                if state != DiskState::Changed {
                    report.changed.push(doc.name().to_owned());
                    report.any = true;
                }
                doc.note_change(stamp);
            } else {
                doc.reload_from_bytes(bytes, stamp, default_ending);
                report.reloaded.push(doc.name().to_owned());
                report.any = true;
            }
        }
        if report.any {
            self.version = self.version.wrapping_add(1);
        }
        report
    }

    /// Reload tab `index` from its file, dropping any unsaved edits (the banner's Reload,
    /// after its confirm). A missing file is an error and leaves the tab alone.
    pub fn reload_from_disk(&mut self, platform: &dyn Platform, index: usize) -> io::Result<()> {
        let default_ending = self.default_line_ending;
        let Some(doc) = self.documents.get_mut(index) else {
            return Ok(());
        };
        let Some(path) = doc.path().map(PathBuf::from) else {
            return Ok(());
        };
        let stamp = platform.file_stamp(&path);
        let bytes = platform.read_file_with_capacity(&path, &agg_gui::text_buffer_capacity)?;
        doc.reload_from_bytes(bytes, stamp, default_ending);
        self.version = self.version.wrapping_add(1);
        Ok(())
    }

    /// Keep tab `index`'s text over the change on disk (the banner's Keep mine, or Overwrite
    /// when a save asked): the change counts as answered until the file changes again, and
    /// the next save overwrites it. A file deleted since the question was asked counts as
    /// deleted and kept open ([`DiskState::DeletedKept`]), so the tab shows it is missing.
    pub fn keep_mine(&mut self, platform: &dyn Platform, index: usize) {
        let Some(doc) = self.documents.get_mut(index) else {
            return;
        };
        let Some(path) = doc.path().map(PathBuf::from) else {
            return;
        };
        let stamp = platform.file_stamp(&path);
        match platform.read_file(&path) {
            Ok(bytes) => doc.keep_mine(Some(Fingerprint::of(&bytes)), stamp),
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                doc.set_disk_stamp(None);
                doc.keep_open();
            }
            Err(_) => doc.keep_mine(None, stamp),
        }
        self.version = self.version.wrapping_add(1);
    }

    /// The banner's Dismiss on a clean tab: keep showing its text without reloading, and do
    /// not ask about this change again (`Document::dismiss_change`).
    pub fn dismiss_change(&mut self, platform: &dyn Platform, index: usize) {
        let Some(doc) = self.documents.get_mut(index) else {
            return;
        };
        let Some(path) = doc.path().map(PathBuf::from) else {
            return;
        };
        doc.dismiss_change(platform.file_stamp(&path));
        self.version = self.version.wrapping_add(1);
    }

    /// Keep tab `index` open over its deleted file (the banner's Keep open).
    pub fn keep_open(&mut self, index: usize) {
        if let Some(doc) = self.documents.get_mut(index) {
            if doc.disk_state() == DiskState::Deleted {
                doc.keep_open();
                self.version = self.version.wrapping_add(1);
            }
        }
    }
}
