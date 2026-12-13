//! Saving and restoring the workspace between runs, as JSON the shell stores (a file in the
//! user's config folder natively, localStorage on the web).
//!
//! A tab is stored by path (or untitled name) with its encoding, line ending, Markdown view and
//! caret. Its text is stored only when it has unsaved changes, or for an untitled tab, so the
//! session stays small and the file on disk stays the truth for clean tabs. Beside unsaved
//! text the tab stores the [`Fingerprint`] of the file bytes the edits were made against. On
//! restore:
//!
//! - a file that still exists is re-read; stored unsaved text is put back over it (dirty) when
//!   the file is unchanged since (same fingerprint, or a session too old to have one);
//! - when the file changed on disk since the edits, the file opens as it is now and the edits
//!   come back beside it as an untitled `name (conflict)` tab, so nothing is overwritten
//!   without the user choosing a file in Save As;
//! - when the file now opens read-only (its bytes no longer decode), the edits likewise come
//!   back as an untitled `name (recovered)` tab;
//! - a file that no longer exists but had unsaved text comes back as a dirty tab that keeps its
//!   path, so saving recreates it;
//! - a file that no longer exists with nothing unsaved is skipped;
//! - a file that exists but cannot be read (permissions, a lock, an unplugged drive) keeps its
//!   tab, read-only ([`Document::unreadable`]): empty when it had nothing unsaved, holding the
//!   edits when it had. The tab stays in the next session, so the file is retried next run,
//!   and no save can overwrite a file Notewell has not seen (Save As to another file can);
//! - a path that appears twice (however spelt, see [`Workspace::find`]) gets one tab;
//! - corrupt or unknown JSON gives an empty workspace (never a panic).
//!
//! Every restored document remembers its file's stamp as of the restore (taken before the
//! read), so the disk watcher (`disk_watch.rs`) notices later changes. An unreadable file's tab
//! remembers none, so the watcher retries the read at every check and reloads a clean tab once
//! the file reads (a lock released, a drive plugged back in); a file missing at
//! restore that comes back with unsaved text is marked as deleted and kept open
//! (`DiskState::DeletedKept`), so its tab shows the file is missing without asking again.
//!
//! A picture's tab (`document/image.rs`) and an SVG document keep their viewer's zoom and pan
//! ([`ImageView`]) when they are not simply fitted, and get them back on restore; the picture
//! itself is read again but decoded only when its tab is shown (`picture.rs`), so restoring
//! several photos costs their reads, not their decodes.
//!
//! The session also keeps the recent files (`recent.rs`) and the editor zoom.
//!
//! What the user should hear about (a conflict, recovered text, an unreadable file) goes to
//! [`Workspace::take_notices`] for the status bar.

use std::io;
use std::path::{Path, PathBuf};

use agg_gui::ThemePreference;
use serde::{Deserialize, Serialize};

use crate::document::{DiskState, Document, MarkdownView};
use crate::encoding::{LineEnding, TextEncoding};
use crate::fingerprint::Fingerprint;
use crate::language::Language;
use crate::platform::Platform;
use crate::viewer::ImageView;
use crate::workspace::{Workspace, ZOOM_DEFAULT};

/// The session format version, bumped on incompatible changes (older versions are ignored).
const SESSION_VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
struct SessionFile {
    version: u32,
    #[serde(default)]
    tabs: Vec<SessionTab>,
    #[serde(default)]
    active: usize,
    #[serde(default)]
    sidebar_root: Option<PathBuf>,
    #[serde(default = "yes")]
    sidebar_visible: bool,
    #[serde(default)]
    word_wrap: bool,
    /// `"system"`, `"light"` or `"dark"` (`ThemePreference::key`); unknown loads as System,
    /// missing falls back to `dark_theme`.
    #[serde(default)]
    theme: Option<String>,
    /// Older sessions' sun/moon toggle, read only when `theme` is missing. Dark was the
    /// default, so `false` was a real choice and loads as Light; `true` (or nothing) loads as
    /// System. Never written.
    #[serde(default, skip_serializing)]
    dark_theme: Option<bool>,
    #[serde(default)]
    untitled_counter: u32,
    /// The recent files, most recent first.
    #[serde(default)]
    recent: Vec<PathBuf>,
    /// The editor zoom in percent (missing: 100).
    #[serde(default = "zoom_default")]
    zoom: u32,
}

fn zoom_default() -> u32 {
    ZOOM_DEFAULT
}

#[derive(Serialize, Deserialize)]
struct SessionTab {
    /// The file, for a saved document.
    #[serde(default)]
    path: Option<PathBuf>,
    /// `Untitled-n`, for a never-saved one.
    #[serde(default)]
    untitled_name: Option<String>,
    /// The text, when it differs from the file (or the tab is untitled).
    #[serde(default)]
    unsaved_text: Option<String>,
    /// The fingerprint of the file bytes `unsaved_text` was edited against (absent in
    /// sessions written before it existed, and for untitled tabs).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    base: Option<Fingerprint>,
    #[serde(default)]
    encoding: TextEncoding,
    #[serde(default = "LineEnding::platform_default")]
    line_ending: LineEnding,
    #[serde(default)]
    markdown_view: MarkdownView,
    /// The caret's byte offset.
    #[serde(default)]
    cursor: usize,
    #[serde(default)]
    preview: bool,
    /// The image viewer's zoom and pan, for a picture or an SVG that is not fitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    image_view: Option<ImageView>,
}

fn yes() -> bool {
    true
}

impl Workspace {
    /// The session as JSON, for [`Platform::save_session`].
    pub fn to_session_json(&self) -> String {
        let tabs = self
            .documents
            .iter()
            .map(|doc| SessionTab {
                path: doc.path().map(PathBuf::from),
                untitled_name: doc.is_untitled().then(|| doc.name().to_owned()),
                unsaved_text: (doc.is_dirty() || doc.is_untitled()).then(|| doc.text()),
                base: doc
                    .base_fingerprint()
                    .filter(|_| doc.is_dirty() && !doc.is_untitled()),
                encoding: doc.encoding(),
                line_ending: doc.line_ending(),
                markdown_view: doc.markdown_view,
                cursor: doc.cursor(),
                preview: doc.preview,
                image_view: doc.viewer().map(|v| v.view).filter(|v| !v.is_fit()),
            })
            .collect();
        let file = SessionFile {
            version: SESSION_VERSION,
            tabs,
            active: self.active,
            sidebar_root: self.sidebar_root.clone(),
            sidebar_visible: self.sidebar_visible,
            word_wrap: self.word_wrap,
            theme: Some(self.theme.key().to_owned()),
            dark_theme: None,
            untitled_counter: self.untitled_counter,
            recent: self.recent.clone(),
            zoom: self.zoom,
        };
        // Serialising plain structs of strings, numbers and enums cannot fail.
        serde_json::to_string_pretty(&file).unwrap_or_default()
    }

    /// Save the session through the platform.
    pub fn save_session(&self, platform: &dyn Platform) {
        platform.save_session(&self.to_session_json());
    }

    /// Restore the session the platform has stored (an empty workspace when there is none).
    pub fn load_session(platform: &dyn Platform) -> Workspace {
        match platform.load_session() {
            Some(json) => Workspace::restore(platform, &json),
            None => Workspace::new(),
        }
    }

    /// Rebuild a workspace from session JSON, re-reading files through `platform` (see the
    /// module header for missing files). Corrupt JSON gives an empty workspace.
    pub fn restore(platform: &dyn Platform, json: &str) -> Workspace {
        let mut ws = Workspace::new();
        let Ok(file) = serde_json::from_str::<SessionFile>(json) else {
            return ws;
        };
        if file.version != SESSION_VERSION {
            return ws;
        }
        ws.sidebar_root = file.sidebar_root;
        ws.sidebar_visible = file.sidebar_visible;
        ws.word_wrap = file.word_wrap;
        ws.theme = match (file.theme.as_deref(), file.dark_theme) {
            (Some(key), _) => ThemePreference::from_key(key).unwrap_or(ThemePreference::System),
            (None, Some(false)) => ThemePreference::Light,
            (None, _) => ThemePreference::System,
        };
        ws.untitled_counter = file.untitled_counter;
        ws.set_recent(platform, file.recent);
        ws.set_zoom(file.zoom);
        let mut active = 0;
        for (i, tab) in file.tabs.into_iter().enumerate() {
            let repeat = tab.path.as_deref().and_then(|p| ws.find(platform, p));
            if let Some(existing) = repeat {
                if i == file.active {
                    active = existing;
                }
                continue;
            }
            if i == file.active {
                active = ws.documents.len();
            }
            let restored = restore_tab(platform, tab, ws.default_line_ending);
            for doc in restored.documents {
                if let Some(n) = untitled_number(doc.name()).filter(|_| doc.is_untitled()) {
                    ws.untitled_counter = ws.untitled_counter.max(n);
                }
                ws.documents.push(doc);
            }
            ws.notices.extend(restored.notice);
        }
        ws.active = active.min(ws.documents.len().saturating_sub(1));
        ws.version = 1;
        ws
    }
}

/// What one session tab restores to: usually one document, none for a vanished clean file,
/// two when unsaved edits come back beside the file (a conflict or recovered text).
struct Restored {
    documents: Vec<Document>,
    notice: Option<String>,
}

/// One tab back from the session (see the module header for every case).
fn restore_tab(platform: &dyn Platform, tab: SessionTab, default: LineEnding) -> Restored {
    let mut restored = Restored {
        documents: Vec::new(),
        notice: None,
    };
    match tab.path.clone() {
        Some(path) => match (platform.file_stamp(&path), platform.read_file(&path)) {
            (stamp, Ok(bytes)) => {
                let disk = Fingerprint::of(&bytes);
                let mut doc = Document::from_bytes(path.clone(), bytes, default);
                doc.set_disk_stamp(stamp);
                let name = doc.name().to_owned();
                match tab.unsaved_text.clone() {
                    None => restored.documents.push(doc),
                    Some(text) if doc.is_read_only() => {
                        let reason = doc.read_only_reason().unwrap_or("read-only").to_owned();
                        restored.documents.push(doc);
                        restored
                            .documents
                            .push(beside(&path, &name, "recovered", text, &tab));
                        restored.notice = Some(format!(
                            "{name} now opens read-only ({reason}); your unsaved edits are in \
                             the tab \"{name} (recovered)\""
                        ));
                    }
                    Some(text) if tab.base.is_some_and(|base| base != disk) => {
                        restored.documents.push(doc);
                        restored
                            .documents
                            .push(beside(&path, &name, "conflict", text, &tab));
                        restored.notice = Some(format!(
                            "{name} changed on disk since your unsaved edits; saved as a \
                             separate tab \"{name} (conflict)\""
                        ));
                    }
                    Some(text) => {
                        doc.set_text_as_baseline(text);
                        doc.set_encoding(tab.encoding);
                        doc.set_line_ending(tab.line_ending);
                        restored.documents.push(doc);
                    }
                }
            }
            (_, Err(err)) if err.kind() == io::ErrorKind::NotFound => {
                if let Some(text) = tab.unsaved_text.clone() {
                    let mut doc = Document::with_unsaved_text(
                        Some(path),
                        "",
                        text,
                        tab.encoding,
                        tab.line_ending,
                    );
                    doc.set_base_fingerprint(tab.base);
                    doc.set_disk_state(DiskState::DeletedKept);
                    restored.documents.push(doc);
                }
            }
            (_, Err(err)) => {
                let mut doc = Document::unreadable(
                    path.clone(),
                    &err,
                    tab.unsaved_text.clone(),
                    tab.encoding,
                    tab.line_ending,
                );
                doc.set_base_fingerprint(tab.base);
                // No stamp: the file was never read, so every disk check tries again, and a
                // clean tab reloads (and stops being read-only) once the file reads.
                restored.notice = Some(format!(
                    "Could not read {}: {err}; its tab is read-only",
                    path.display()
                ));
                restored.documents.push(doc);
            }
        },
        None => {
            let name = tab
                .untitled_name
                .clone()
                .unwrap_or_else(|| "Untitled-1".to_owned());
            restored.documents.push(Document::with_unsaved_text(
                None,
                &name,
                tab.unsaved_text.clone().unwrap_or_default(),
                tab.encoding,
                tab.line_ending,
            ));
        }
    }
    for doc in &mut restored.documents {
        doc.markdown_view = tab.markdown_view;
        doc.preview = tab.preview && !doc.is_dirty();
        doc.set_cursor(tab.cursor);
        if let (Some(view), Some(viewer)) = (tab.image_view, doc.viewer_mut()) {
            viewer.view = view.sanitized();
        }
    }
    restored
}

/// Unsaved edits of `path` as an untitled tab `name (label)` beside the file's own tab, with
/// the file's language, so saving them goes through Save As.
fn beside(path: &Path, name: &str, label: &str, text: String, tab: &SessionTab) -> Document {
    let mut doc = Document::with_unsaved_text(
        None,
        &format!("{name} ({label})"),
        text,
        tab.encoding,
        tab.line_ending,
    );
    doc.set_language(Language::from_path(path));
    doc
}

/// `n` from `Untitled-n`.
fn untitled_number(name: &str) -> Option<u32> {
    name.strip_prefix("Untitled-")?.parse().ok()
}
