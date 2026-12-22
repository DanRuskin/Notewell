//! # notewell-core
//!
//! The target-agnostic heart of Notewell, a tabbed notepad for code and Markdown built on
//! agg-gui. The shells (`notewell-native`, `notewell-web`) implement [`Platform`] and drive a
//! [`Workspace`]; the tests do the same with [`MemoryPlatform`].
//!
//! Modules, bottom up:
//! - [`encoding`] — file bytes to text and back, byte for byte (BOMs, UTF-16, line endings).
//! - [`fingerprint`] — a stable length-and-hash identity of a file's bytes.
//! - [`text_digest`] — a keyed digest of a document's text, for its unsaved-changes mark.
//! - [`language`] — the language of a file from its name.
//! - [`image_format`] — which files are pictures (raster or SVG), by their content.
//! - [`viewer`] — where a picture sits in an image viewer tab: fit, zoom, pan.
//! - [`picture`] — a picture tab's pixels (decoded once, when first shown) and viewer state.
//! - [`highlight`] — the syntax highlighter (line by line, carrying state between lines) and
//!   its light/dark palette, ready for `agg_gui::TextArea::with_stateful_highlighter`.
//! - [`platform`] — the seam to the shells, and the in-memory implementation.
//! - [`document`] — one open document: its buffer, dirtiness, and safe saving.
//! - [`workspace`] — the tabs, the active tab, the sidebar root and the view toggles.
//! - [`recent`] — the recently opened files and recently closed tabs.
//! - [`disk_watch`] — noticing a file changed or deleted under an open tab.
//! - [`session`] — the workspace to JSON and back between runs.
//! - [`search`] — find and replace over a text (case, whole word, regex), no widgets.
//! - [`folder_search`] — finding in every file beneath a folder, on a thread or a piece per
//!   frame, by git's ignore rules; no widgets.
//! - [`snippets`] — VS Code-style user snippets: their files, matching a typed prefix, and
//!   expanding a body (variables, tab stops) with the local date and time; no widgets.
//! - [`samples`] — the web demo's sample folder (Notewell's own sources).
//! - [`fonts`] — the UI and code faces, Font Awesome code points.
//! - [`ui`] — the widget tree: toolbar, tabs, sidebar, editor, status bar, and `AppState`,
//!   the actions they trigger. The shells call [`install_theme_and_fonts`], make an
//!   [`AppState`] and hand [`build_app`]'s `App` to their window.
//! - [`web_keys`] — the shortcuts the web build takes from the browser.
//!
//! Rules that hold across the crate: no widgets in the model modules (the UI reads
//! them); no file system or browser access except through [`Platform`]; a file saved without
//! edits is written back exactly as it was read; files stay under 800 lines
//! (`tests/file_line_count.rs`).
#![forbid(unsafe_code)]

pub mod disk_watch;
pub mod document;
pub mod encoding;
pub mod fingerprint;
pub mod folder_search;
pub mod fonts;
pub mod highlight;
pub mod image_format;
pub mod language;
pub mod picture;
pub mod platform;
pub mod recent;
pub mod samples;
pub mod search;
pub mod session;
pub mod snippets;
pub mod text_digest;
pub mod ui;
pub mod viewer;
pub mod web_keys;
pub mod workspace;

pub use disk_watch::DiskReport;
pub use document::{DiskState, Document, MarkdownView, SaveError};
pub use encoding::{LineEnding, TextEncoding};
pub use fonts::{install_theme_and_fonts, Fonts};
pub use language::Language;
pub use platform::{DirEntry, FileStamp, MemoryPlatform, Platform};
pub use search::{SearchError, SearchOptions};
pub use ui::{build_app, build_app_with, AppState};
pub use workspace::{CloseOutcome, SaveOutcome, Workspace};
