//! Searching the contents of every file beneath a folder, with no widgets.
//!
//! A [`FolderSearch`] walks the folder a bounded piece at a time ([`FolderSearch::step`]), so
//! the same engine runs in a loop on a thread (natively) or for a few milliseconds a frame (the
//! browser, which has no threads here). [`Running`] (`folder_search/running.rs`) picks between
//! the two and gives both one `poll`. The engine reaches files only through [`SearchFiles`]:
//! the native shell supplies one a thread can use (`Platform::search_files`), and
//! [`PlatformFiles`] adapts any other [`Platform`].
//!
//! - **Order.** Files come in the order the sidebar's fully expanded tree shows them: depth
//!   first, [`entry_order`] in each folder (folders before files). The `.git` entry the tree
//!   hides is skipped.
//! - **Ignored files** are skipped unless asked for, by git's rules (`folder_search/ignored.rs`).
//! - **Text.** What is searched is the text the editor would hold: [`encoding::decode`]'s, with
//!   every line break a `'\n'`, or the unsaved text of an open tab (`overrides`). Match ranges
//!   are therefore byte ranges of the opened document's buffer.
//! - **Skipped files.** One larger than [`MAX_FILE_BYTES`]; a binary one ([`looks_binary`]); and
//!   one that opens in a viewer tab (a raster picture, or a mesh, even one stored as text like
//!   `.obj`), as such a tab has no text to show a match in. A file or folder that cannot be read
//!   is counted, and the search goes on. So is a link to a folder, which is not followed
//!   (following it could go round in a circle), unless it is the root itself; and what the
//!   ignore rules leave out, an ignored folder counting once, as it is not walked.
//! - **Limits.** The search stops at [`MAX_MATCHES`] matches. Lines are counted from one match
//!   to the next and a preview looks only a window's length either side of its match
//!   (`folder_search/scan.rs`), so many matches in one huge line cost no rescans. A file whose
//!   text a query makes the search read over and over is given up, with the matches found so far
//!   ([`Summary::partly_searched`]; the limits and why are in `folder_search/scan.rs`).
//! - **Going to a match.** The text may have changed since: [`locate`]
//!   (`folder_search/locate.rs`) finds where a result's match is now.
//!
//! [`FolderSearch::step`] looks at the clock after each folder listed and each file opened, and
//! between the tries for a match in an open file ([`pace`]). What it cannot interrupt is one such
//! try: a single call of the regex engine, which can read an open file of [`MAX_FILE_BYTES`] to
//! its end. That takes a fraction of a second for most queries and can take seconds for a regex
//! the engine is slow at; a step, and noticing that the search is cancelled, can take that much
//! longer than the budget.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use web_time::{Duration, Instant};

use crate::encoding::{self, LineEnding};
use crate::image_format;
use crate::platform::{entry_order, same_file_key, same_file_path, Platform, HIDDEN_NAME};
use crate::search::Search;

mod ignored;
mod locate;
mod pace;
mod running;
mod scan;

pub use locate::locate;
pub use running::{Running, POLL_BUDGET};
pub use scan::{FolderMatch, MatchPreview, PREVIEW_CHARS};

use ignored::Rules;
use pace::Pace;
use scan::{FileScan, Progress};

/// The largest file searched, in bytes.
pub const MAX_FILE_BYTES: u64 = 16 << 20;

/// The matches after which the search stops, with [`Summary::truncated`] set.
pub const MAX_MATCHES: usize = 5_000;

/// How many bytes from the start of a file [`looks_binary`] looks at.
pub const BINARY_HEAD: usize = 8 * 1024;

/// What an entry of a folder is to the search.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryKind {
    /// A folder, whose contents are searched.
    Folder,
    /// A regular file.
    File,
    /// A link to something other than a folder: read as the file it leads to.
    LinkedFile,
    /// A link to a folder (a symbolic link, a junction): not followed, but counted.
    LinkedFolder,
    /// Not searched: a FIFO, a device.
    Other,
}

/// One entry of a folder ([`SearchFiles::list_dir`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchEntry {
    /// The entry's file name (no directories).
    pub name: String,
    pub kind: EntryKind,
}

/// What reading a file gave ([`SearchFiles::read_file`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileRead {
    /// The whole file.
    Bytes(Vec<u8>),
    /// The file is larger than the cap.
    TooLarge,
    /// The file's first bytes are binary by [`looks_binary`], so the rest was not read. A
    /// source may give the bytes instead: the search looks again.
    Binary,
}

/// The files a search reads. A source used on a thread is also `Send + Sync`
/// (`Platform::search_files`); the bound is not here because [`PlatformFiles`] is neither.
pub trait SearchFiles {
    /// The entries of the folder at `path`, in any order.
    fn list_dir(&self, path: &Path) -> io::Result<Vec<SearchEntry>>;
    /// The file at `path` (links followed), without reading a file larger than `cap` whole.
    /// Anything but a regular file is an error, and must not block (a FIFO).
    fn read_file(&self, path: &Path, cap: u64) -> io::Result<FileRead>;
    /// As `Platform::canonical_path`.
    fn canonical_path(&self, path: &Path) -> PathBuf;
}

/// [`SearchFiles`] over a [`Platform`], for searching on the UI thread. A platform's listings
/// do not tell links from what they lead to; a folder whose real path is not its place in the
/// folder holding it is taken for a link.
pub struct PlatformFiles(pub Rc<dyn Platform>);

impl SearchFiles for PlatformFiles {
    fn list_dir(&self, path: &Path) -> io::Result<Vec<SearchEntry>> {
        let entries = self.0.list_dir(path)?;
        let real = self.0.canonical_path(path);
        let is_link = |name: &str| {
            let leads_to = self.0.canonical_path(&path.join(name));
            !same_file_path(&leads_to, &real.join(name))
        };
        Ok(entries
            .into_iter()
            .map(|e| SearchEntry {
                kind: match e.is_dir {
                    true if is_link(&e.name) => EntryKind::LinkedFolder,
                    true => EntryKind::Folder,
                    false => EntryKind::File,
                },
                name: e.name,
            })
            .collect())
    }

    fn read_file(&self, path: &Path, cap: u64) -> io::Result<FileRead> {
        let stamp = self
            .0
            .file_stamp(path)
            .ok_or_else(|| crate::platform::not_a_regular_file(path))?;
        if stamp.len > cap {
            return Ok(FileRead::TooLarge);
        }
        self.0.read_file(path).map(FileRead::Bytes)
    }

    fn canonical_path(&self, path: &Path) -> PathBuf {
        self.0.canonical_path(path)
    }
}

/// Whether a file starting with `head` (its first [`BINARY_HEAD`] bytes, or all of a shorter
/// one) is binary: a NUL byte, unless a byte-order mark says it is UTF-16.
pub fn looks_binary(head: &[u8]) -> bool {
    let utf16 = head.starts_with(&[0xFF, 0xFE]) || head.starts_with(&[0xFE, 0xFF]);
    !utf16 && head[..head.len().min(BINARY_HEAD)].contains(&0)
}

/// The matches of one file; never empty.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileMatches {
    /// The file, as the tree names it: the root joined with [`relative`](Self::relative).
    pub path: PathBuf,
    /// The file's path from the root.
    pub relative: PathBuf,
    /// Its matches in text order.
    pub matches: Vec<FolderMatch>,
}

/// How far a search has got.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    /// Files whose text was searched.
    pub files_searched: usize,
    /// Files given as a [`FileMatches`].
    pub files_with_matches: usize,
    /// Matches found, those of a file still being searched included.
    pub matches: usize,
    /// Searched files given up before their end, as the query cost too much there: more of
    /// their text may match.
    pub partly_searched: usize,
    /// Files skipped as larger than [`MAX_FILE_BYTES`], on disk or as an unsaved text.
    pub skipped_too_large: usize,
    /// Files skipped as binary, or as opening in a viewer tab.
    pub skipped_binary: usize,
    /// Files and folders that could not be read.
    pub unreadable: usize,
    /// Files and folders the ignore rules left out. What is in such a folder is not counted.
    pub skipped_ignored: usize,
    /// Links to folders, which are not followed.
    pub linked_folders: usize,
    /// The search stopped at [`MAX_MATCHES`], so there may be more.
    pub truncated: bool,
    /// Nothing is left to search.
    pub done: bool,
}

/// A file or folder still to search.
struct Pending {
    path: PathBuf,
    /// The path the ignore rules see (see [`ignored::above`]).
    git_path: String,
    kind: EntryKind,
    /// The rules that apply in the folder holding it.
    rules: Rules,
}

/// The search of a folder (see the module header).
pub struct FolderSearch {
    root: PathBuf,
    search: Search,
    include_ignored: bool,
    /// The unsaved texts, `None` for one too large to search, by path as given until the search
    /// starts, then by [`same_file_key`].
    overrides: HashMap<PathBuf, Option<Arc<String>>>,
    canonical_root: PathBuf,
    started: bool,
    /// What is left, the next one last.
    pending: Vec<Pending>,
    scan: Option<FileScan>,
    summary: Summary,
}

impl FolderSearch {
    /// A search for `search` in the files beneath `root` (an absolute path). `include_ignored`
    /// searches the files git ignores too. `overrides` holds the text of open tabs with unsaved
    /// edits by the tab's path: a file on disk that is one of them (compared as the workspace
    /// compares paths) has that text searched instead of its bytes. A text of more than
    /// [`MAX_FILE_BYTES`] is skipped as such a file is.
    pub fn new(
        root: PathBuf,
        search: Search,
        include_ignored: bool,
        overrides: HashMap<PathBuf, String>,
    ) -> FolderSearch {
        FolderSearch {
            root,
            search,
            include_ignored,
            overrides: overrides
                .into_iter()
                .map(|(path, text)| {
                    let fits = text.len() as u64 <= MAX_FILE_BYTES;
                    (path, fits.then(|| Arc::new(text)))
                })
                .collect(),
            canonical_root: PathBuf::new(),
            started: false,
            pending: Vec::new(),
            scan: None,
            summary: Summary::default(),
        }
    }

    /// The search with the files at `paths` skipped as too large whatever is on disk: open tabs
    /// whose unsaved text is, for a caller that would rather not copy such a text for
    /// [`new`](Self::new).
    pub fn with_too_large(mut self, paths: Vec<PathBuf>) -> FolderSearch {
        self.overrides.extend(paths.into_iter().map(|p| (p, None)));
        self
    }

    /// How far the search has got.
    pub fn summary(&self) -> Summary {
        self.summary
    }

    /// Search on for about `budget` (always at least one listing, file or try; see the module
    /// header for what can take longer), and give the files whose search finished with matches.
    /// Does nothing once [`Summary::done`].
    pub fn step(&mut self, files: &dyn SearchFiles, budget: Duration) -> Vec<FileMatches> {
        let mut pace = Pace::new(budget);
        let mut found = Vec::new();
        while !self.summary.done {
            found.extend(self.advance(files, &mut pace));
            if pace.is_over(Instant::now()) {
                break;
            }
        }
        found
    }

    /// One piece of work.
    fn advance(&mut self, files: &dyn SearchFiles, pace: &mut Pace) -> Option<FileMatches> {
        if !self.started {
            self.started = true;
            self.start(files);
            return None;
        }
        if self.scan.is_some() {
            return self.advance_scan(pace);
        }
        match self.pending.pop() {
            Some(next) if next.kind == EntryKind::Folder => self.open_folder(files, next),
            Some(next) => self.open_file(files, &next),
            None => self.summary.done = true,
        }
        None
    }

    fn start(&mut self, files: &dyn SearchFiles) {
        self.canonical_root = files.canonical_path(&self.root);
        self.overrides = std::mem::take(&mut self.overrides)
            .into_iter()
            .map(|(path, text)| (same_file_key(&files.canonical_path(&path)), text))
            .collect();
        let (rules, git_path) = if self.include_ignored {
            (None, String::new())
        } else {
            ignored::above(files, &self.canonical_root)
        };
        self.pending.push(Pending {
            path: self.root.clone(),
            git_path,
            kind: EntryKind::Folder,
            rules,
        });
    }

    /// List `folder` and put its entries next, in the tree's order.
    fn open_folder(&mut self, files: &dyn SearchFiles, folder: Pending) {
        let Ok(mut entries) = files.list_dir(&folder.path) else {
            self.summary.unreadable += 1;
            return;
        };
        let mut prefix = folder.git_path;
        if !prefix.is_empty() {
            prefix.push('/');
        }
        let rules = if self.include_ignored {
            None
        } else {
            ignored::inside(files, folder.rules, &folder.path, prefix.len(), &entries)
        };
        entries.retain(|e| e.name != HIDDEN_NAME && e.kind != EntryKind::Other);
        let is_dir = |e: &SearchEntry| e.kind == EntryKind::Folder;
        entries.sort_by(|a, b| entry_order((&a.name, is_dir(a)), (&b.name, is_dir(b))));
        for entry in entries.into_iter().rev() {
            let git_path = format!("{prefix}{}", entry.name);
            if ignored::is_ignored(&rules, &git_path, is_dir(&entry)) {
                self.summary.skipped_ignored += 1;
                continue;
            }
            if entry.kind == EntryKind::LinkedFolder {
                self.summary.linked_folders += 1;
                continue;
            }
            self.pending.push(Pending {
                path: folder.path.join(&entry.name),
                git_path,
                kind: entry.kind,
                rules: rules.clone(),
            });
        }
    }

    /// Start searching the text of `file`, or count why it is skipped.
    fn open_file(&mut self, files: &dyn SearchFiles, file: &Pending) {
        let relative = file
            .path
            .strip_prefix(&self.root)
            .unwrap_or(&file.path)
            .to_path_buf();
        let text = match self.override_for(files, file, &relative) {
            Some(Some(text)) => text,
            Some(None) => {
                self.summary.skipped_too_large += 1;
                return;
            }
            None => match files.read_file(&file.path, MAX_FILE_BYTES) {
                Ok(FileRead::Bytes(bytes)) if !opens_as_text(&file.path, &bytes) => {
                    self.summary.skipped_binary += 1;
                    return;
                }
                // The default ending only names the file's ending; the text has none of it.
                Ok(FileRead::Bytes(bytes)) => {
                    Arc::new(encoding::decode(&bytes, LineEnding::Lf).text)
                }
                Ok(FileRead::TooLarge) => {
                    self.summary.skipped_too_large += 1;
                    return;
                }
                Ok(FileRead::Binary) => {
                    self.summary.skipped_binary += 1;
                    return;
                }
                Err(_) => {
                    self.summary.unreadable += 1;
                    return;
                }
            },
        };
        self.summary.files_searched += 1;
        self.scan = Some(FileScan::new(file.path.clone(), relative, text));
    }

    /// The unsaved text of `file` if it has one (`Some(None)`: too large). Only a link needs the file system to say which file it is:
    /// links to folders are not followed, so anything else is where the root's real path says.
    fn override_for(
        &self,
        files: &dyn SearchFiles,
        file: &Pending,
        relative: &Path,
    ) -> Option<Option<Arc<String>>> {
        if self.overrides.is_empty() {
            return None;
        }
        let canonical = if file.kind == EntryKind::LinkedFile {
            files.canonical_path(&file.path)
        } else {
            self.canonical_root.join(relative)
        };
        self.overrides.get(&same_file_key(&canonical)).cloned()
    }

    /// Search on in the open file; its matches once it is finished or given up, if it has any.
    fn advance_scan(&mut self, pace: &mut Pace) -> Option<FileMatches> {
        let scan = self.scan.as_mut()?;
        let before = scan.found();
        let progress = scan.advance(&self.search, MAX_MATCHES - self.summary.matches, pace);
        self.summary.matches += scan.found() - before;
        if self.summary.matches >= MAX_MATCHES {
            self.summary.truncated = true;
            self.summary.done = true;
            self.pending = Vec::new();
        } else if progress == Progress::Paused {
            return None;
        }
        if progress == Progress::GivenUp {
            self.summary.partly_searched += 1;
        }
        let found = self.scan.take()?.into_matches()?;
        self.summary.files_with_matches += 1;
        Some(found)
    }
}

/// Whether a document opened from these bytes is text in the editor, not a viewer tab
/// (`document/preview.rs`) or a binary file.
fn opens_as_text(path: &Path, bytes: &[u8]) -> bool {
    !looks_binary(bytes)
        && image_format::sniff(bytes).is_none()
        && agg_view3d::model_format(path, bytes).is_none()
}
