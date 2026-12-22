//! The seam between the core and the shells: everything Notewell needs from the outside world.
//!
//! The core never touches `std::fs`, a file dialog or browser storage directly; it asks a
//! [`Platform`]. `notewell-native` implements it over the disk, `rfd` dialogs and a session
//! file in the user's config folder; `notewell-web` and the tests use [`MemoryPlatform`], an
//! in-memory file tree with scripted dialog answers (the web demo seeds it with Notewell's own
//! sources, see `samples.rs`).
//!
//! [`Platform::file_stamp`] is how the core notices a file changing under an open tab
//! (`disk_watch.rs`): a cheap length-and-modified-time look, confirmed by reading the file
//! and comparing [`Fingerprint`](crate::fingerprint::Fingerprint)s before anything is done
//! about it, because a modified time alone can change without the bytes changing (a touch, a
//! checkout) and can stay put while they do (coarse clocks).
//!
//! A document opens and saves its file without extra copies of a large text:
//! [`Platform::read_file_with_capacity`] reads into a buffer already as large as the editor's
//! buffer will be, so the text is made in it (`encoding/load.rs`), and
//! [`Platform::write_file_with`] lets a save hand over the encoded text in chunks
//! (`encoding/stream.rs`). Both have defaults over `read_file` and `write_file` (a reallocation,
//! and the whole file in memory) for platforms where a copy costs nothing worth saving.

use std::cell::{Cell, RefCell};
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use crate::folder_search::SearchFiles;
use crate::snippets::LocalDateTime;

mod desktop;
mod dropped;
mod snippet_source;

pub use dropped::{dropped_file_name, numbered_file_name, DROPPED_FOLDER};

/// The one entry name neither the sidebar nor the search across it shows: a repository's
/// internals, or a submodule's pointer file.
pub const HIDDEN_NAME: &str = ".git";

/// One entry of a folder listing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirEntry {
    /// The entry's file name (no directories).
    pub name: String,
    /// True for a folder.
    pub is_dir: bool,
}

/// What a quick look at a file says about it: its length and a modification mark. Two stamps
/// of the same file compare equal while nothing has written to it; a different stamp is only a
/// hint that it changed (the watcher confirms by reading).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FileStamp {
    /// The file's length in bytes.
    pub len: u64,
    /// An opaque modification mark, only ever compared for equality: the modified time in
    /// nanoseconds since the Unix epoch natively, a write counter in [`MemoryPlatform`].
    pub modified: u128,
}

/// Services the shells supply. Methods take `&self`; implementations use interior mutability
/// where they need to change state.
pub trait Platform {
    /// The whole file at `path`.
    fn read_file(&self, path: &Path) -> io::Result<Vec<u8>>;
    /// Replace (or create) the file at `path` with `bytes`.
    ///
    /// The contract: on `Ok` the file holds exactly `bytes`; on `Err` the file holds what it
    /// held before (a failed save never leaves a half-written file). The native shell meets it
    /// by writing a temporary file beside the target and renaming it over the target.
    fn write_file(&self, path: &Path, bytes: &[u8]) -> io::Result<()>;
    /// Create the file at `path` holding `bytes`, making any missing folders above it, but only
    /// when nothing is there yet: an existing file (or folder, or link) is never touched and the
    /// answer is an [`io::ErrorKind::AlreadyExists`] error. The check and the creation are one
    /// step (natively `OpenOptions::create_new`), so a file another program makes in between is
    /// not replaced either. Used to make a new snippet file (`ui/snippet_menu.rs`), where
    /// [`write_file`](Self::write_file)'s replacing would risk rewriting the user's file.
    ///
    /// The default refuses ([`io::ErrorKind::Unsupported`]): a platform that cannot promise
    /// not to replace a file must not pretend to.
    fn create_new_file(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        let _ = bytes;
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            format!("{} cannot be created on this platform", path.display()),
        ))
    }
    /// [`read_file`](Self::read_file) into a buffer with room for at least `capacity(len)`
    /// bytes, `len` being the file's length, so whoever makes the file's text in the buffer
    /// can keep it without growing it. The default reads, then grows the buffer (a copy).
    fn read_file_with_capacity(
        &self,
        path: &Path,
        capacity: &dyn Fn(usize) -> usize,
    ) -> io::Result<Vec<u8>> {
        let mut bytes = self.read_file(path)?;
        let want = capacity(bytes.len());
        if want > bytes.capacity() {
            bytes.reserve_exact(want - bytes.len());
        }
        Ok(bytes)
    }
    /// [`write_file`](Self::write_file) with the bytes `write` hands the writer it is given, in
    /// as many pieces as it likes, under the same contract: on `Ok` the file holds exactly
    /// those bytes, on `Err` (the platform's or one `write` returns) what it held before. The
    /// default gathers the bytes in memory and calls `write_file`; the native shell streams
    /// them into its temporary file.
    fn write_file_with(
        &self,
        path: &Path,
        write: &mut dyn FnMut(&mut dyn io::Write) -> io::Result<()>,
    ) -> io::Result<()> {
        let mut bytes = Vec::new();
        write(&mut bytes)?;
        self.write_file(path, &bytes)
    }
    /// The stamp of the file at `path` (see [`FileStamp`]); `None` when there is no file there
    /// (or it is a folder, or it cannot be looked at).
    fn file_stamp(&self, path: &Path) -> Option<FileStamp>;
    /// The bytes of the picture file at `path`, for a Markdown view (`ui/doc_images.rs`):
    /// only a regular file that is not a link, at most `cap` bytes. A document's picture is
    /// a path anyone could have written, so this is stricter than [`read_file`](Self::read_file):
    /// a link in the document's folder must not lead to a network share or a device, and a
    /// file growing past `cap` while it is read is cut off and refused rather than read whole.
    ///
    /// The default (for platforms without links, like the browser's) asks
    /// [`file_stamp`](Self::file_stamp) whether it is a regular file within `cap`, then reads
    /// it and checks the length again. The native shell checks the final path component with
    /// `symlink_metadata`, opens the file once, checks the open handle and reads at most
    /// `cap + 1` bytes; [`MemoryPlatform`] refuses its links
    /// ([`MemoryPlatform::insert_link`]).
    fn read_picture(&self, path: &Path, cap: u64) -> io::Result<Vec<u8>> {
        let stamp = self
            .file_stamp(path)
            .ok_or_else(|| not_a_regular_file(path))?;
        if stamp.len > cap {
            return Err(too_large(path, cap));
        }
        let bytes = self.read_file(path)?;
        if bytes.len() as u64 > cap {
            return Err(too_large(path, cap));
        }
        Ok(bytes)
    }
    /// The entries of the folder at `path`, sorted with [`sort_entries`]. Errors when `path` is
    /// not a folder (which is how the core tells folders from files).
    fn list_dir(&self, path: &Path) -> io::Result<Vec<DirEntry>>;
    /// The platform's files for a search on a thread (`folder_search.rs`); `None`, the default,
    /// where they can only be read on the UI thread, which then searches a piece per frame.
    fn search_files(&self) -> Option<Arc<dyn SearchFiles + Send + Sync>> {
        None
    }
    /// Ask the user for files to open; empty when cancelled.
    fn pick_open_files(&self) -> Vec<PathBuf>;
    /// Ask the user for a folder to show in the sidebar; `None` when cancelled.
    fn pick_folder(&self) -> Option<PathBuf>;
    /// Ask the user where to save, suggesting `suggested_name` in `start_dir`; `None` when
    /// cancelled.
    fn pick_save_path(&self, suggested_name: &str, start_dir: Option<&Path>) -> Option<PathBuf>;
    /// The session JSON saved last time, if any.
    fn load_session(&self) -> Option<String>;
    /// Persist the session JSON (see `session.rs`).
    fn save_session(&self, json: &str);
    /// Show `title` as the window (or browser tab) title.
    fn set_window_title(&self, _title: &str) {}
    /// The form of `path` used to tell whether two paths name the same file (compare the
    /// results with [`same_file_path`]). The default resolves `.` and `..` lexically; the
    /// native shell also resolves links and the real spelling through the file system.
    fn canonical_path(&self, path: &Path) -> PathBuf {
        lexical_normalize(path)
    }
    /// A url the bytes of the file at `path` can be fetched from over http when
    /// [`read_file`](Self::read_file) cannot supply them. Only pictures in Markdown ask
    /// (`ui/doc_images.rs`): the web demo publishes its sample folder's pictures beside the
    /// page rather than compiling them in. `None` by default, natively and in the tests, so
    /// nothing is ever fetched there.
    fn published_url(&self, _path: &Path) -> Option<String> {
        None
    }
    /// A path holding `bytes`, for a file whose contents arrived without a path of their own
    /// (dropped on the browser's page, or picked with its file picker), so it opens like any
    /// other file (`AppState::open_dropped_files`). Natively a drop carries paths, so the
    /// default refuses; [`MemoryPlatform`] keeps the file under [`DROPPED_FOLDER`]. A file kept
    /// there before is never replaced by different bytes (an earlier drop of the same name,
    /// perhaps edited and saved since, or a second file of that name in the same drop): the new
    /// one takes the first free name of [`numbered_file_name`]'s, and the same bytes dropped
    /// again are the file already kept.
    fn import_file(&self, name: &str, bytes: Vec<u8>) -> io::Result<PathBuf> {
        drop(bytes);
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            format!("{name} arrived without a path, which this platform cannot open"),
        ))
    }
    /// Let go of the files [`Self::import_file`] kept that `in_use` says no tab shows any more,
    /// returning their paths, so a browser tab does not hold every file ever dropped on it.
    /// The default kept none, so has none to let go.
    fn release_imported_files(&self, in_use: &dyn Fn(&Path) -> bool) -> Vec<PathBuf> {
        let _ = in_use;
        Vec::new()
    }
    /// Whether there is a desktop to hand a path to: a file manager
    /// ([`show_in_file_manager`](Self::show_in_file_manager)) and default apps
    /// ([`open_in_default_app`](Self::open_in_default_app)). The sidebar's menu lists its
    /// entries for them only when there is. `false` by default, as in a browser.
    fn can_show_in_file_manager(&self) -> bool {
        false
    }
    /// Show the file or folder at `path` in the system's file manager, selected where the
    /// file manager can. `Ok` means it was asked to; a path that no longer exists is an
    /// [`io::ErrorKind::NotFound`] error. The default refuses.
    fn show_in_file_manager(&self, path: &Path) -> io::Result<()> {
        Err(no_desktop(path))
    }
    /// Open the file at `path` in the app the system opens such files with, with the errors
    /// of [`show_in_file_manager`](Self::show_in_file_manager). The default refuses.
    fn open_in_default_app(&self, path: &Path) -> io::Result<()> {
        Err(no_desktop(path))
    }
    /// The local date and time now, which snippet date variables read (`snippets/`). The
    /// default knows no time zone and reports UTC; the shells report the local zone.
    fn local_date_time(&self) -> LocalDateTime {
        LocalDateTime::utc_now()
    }
    /// The user's snippet files, each a file name and its text (`snippets::SnippetSet`); none
    /// by default.
    fn snippet_files(&self) -> Vec<(String, String)> {
        Vec::new()
    }
    /// The folder [`snippet_files`](Self::snippet_files) reads, for opening it; `None` where
    /// there is no such folder (the default).
    fn snippets_folder(&self) -> Option<PathBuf> {
        None
    }
}

/// `path` with `.` dropped and `..` popping the previous component (kept at the start of a
/// relative path, dropped above a root). No file-system access.
pub fn lexical_normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                let last = out.components().next_back();
                match last {
                    Some(Component::Normal(_)) => {
                        out.pop();
                    }
                    Some(Component::RootDir | Component::Prefix(_)) => {}
                    Some(Component::ParentDir | Component::CurDir) | None => {
                        out.push(Component::ParentDir.as_os_str())
                    }
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// True when two paths (already passed through [`Platform::canonical_path`]) name the same
/// file: component by component, ignoring case on Windows (whose file systems do), exactly
/// elsewhere. This and [`same_file_key`] are the only places path case folding happens.
pub fn same_file_path(a: &Path, b: &Path) -> bool {
    if cfg!(windows) {
        let mut a = a.components();
        let mut b = b.components();
        loop {
            match (a.next(), b.next()) {
                (None, None) => return true,
                (Some(x), Some(y)) => {
                    let x = x.as_os_str().to_string_lossy().to_lowercase();
                    let y = y.as_os_str().to_string_lossy().to_lowercase();
                    if x != y {
                        return false;
                    }
                }
                _ => return false,
            }
        }
    } else {
        a == b
    }
}

/// A map key for `path` (already passed through [`Platform::canonical_path`]): the keys of two
/// paths are equal exactly when [`same_file_path`] says they name the same file.
pub fn same_file_key(path: &Path) -> PathBuf {
    if cfg!(windows) {
        path.components()
            .map(|c| c.as_os_str().to_string_lossy().to_lowercase())
            .collect()
    } else {
        path.to_path_buf()
    }
}

/// Sort a folder listing the way the sidebar shows it ([`entry_order`]).
pub fn sort_entries(entries: &mut [DirEntry]) {
    entries.sort_by(|a, b| entry_order((&a.name, a.is_dir), (&b.name, b.is_dir)));
}

/// The sidebar's order of two entries of a folder, each a name and whether it is a folder:
/// folders first, then names compared case-insensitively (ties broken case-sensitively so the
/// order is total).
pub fn entry_order(a: (&str, bool), b: (&str, bool)) -> Ordering {
    b.1.cmp(&a.1)
        .then_with(|| a.0.to_lowercase().cmp(&b.0.to_lowercase()))
        .then_with(|| a.0.cmp(b.0))
}

/// An in-memory [`Platform`]: a writable file tree keyed by forward-slash paths rooted at `/`
/// (for example `/notewell/README.md`), queues of scripted dialog answers, a session string and
/// the last window title. Used by the tests and by the web demo.
///
/// Folders exist implicitly above every file, and explicitly when added with
/// [`MemoryPlatform::insert_dir`] (for empty folders). Writing a file requires its folder to
/// exist, as on a real disk.
///
/// Every write (through [`Platform::write_file`] or [`insert_file`](Self::insert_file)) gives
/// the file a new [`FileStamp`] mark, as a real write moves the modified time. Tests play
/// another program with [`change_externally`](Self::change_externally),
/// [`touch`](Self::touch) and [`remove_file`](Self::remove_file).
#[derive(Debug, Default)]
pub struct MemoryPlatform {
    files: RefCell<BTreeMap<String, Vec<u8>>>,
    dirs: RefCell<BTreeSet<String>>,
    open_answers: RefCell<VecDeque<Vec<PathBuf>>>,
    folder_answers: RefCell<VecDeque<Option<PathBuf>>>,
    save_answers: RefCell<VecDeque<Option<PathBuf>>>,
    save_requests: RefCell<Vec<(String, Option<PathBuf>)>>,
    session: RefCell<Option<String>>,
    title: RefCell<String>,
    read_failures: RefCell<BTreeMap<String, io::ErrorKind>>,
    /// Each file's modification mark (see [`FileStamp::modified`]).
    marks: RefCell<BTreeMap<String, u128>>,
    /// The last mark handed out.
    last_mark: Cell<u128>,
    /// How many times [`Platform::canonical_path`] was called (tests count the work).
    canonical_calls: Cell<usize>,
    /// How many times [`Platform::read_file`] was called for each key (tests count the work).
    reads: RefCell<BTreeMap<String, usize>>,
    /// Symbolic links: a key and the key it points at. Only a link as the last component of
    /// a path is followed (enough for the picture tests), by [`Platform::read_file`] and
    /// [`Platform::file_stamp`] as a real file system does.
    links: RefCell<BTreeMap<String, String>>,
    /// The fixed clock and snippet files the tests set (`platform/snippet_source.rs`).
    snippets: RefCell<snippet_source::SnippetSource>,
    /// The paths handed to the desktop the tests turned on (`platform/desktop.rs`).
    desktop: RefCell<desktop::DesktopRecord>,
}

impl MemoryPlatform {
    /// An empty tree with no queued dialog answers and no session.
    pub fn new() -> MemoryPlatform {
        MemoryPlatform::default()
    }

    /// Builder form of [`insert_file`](Self::insert_file).
    pub fn with_file(self, path: impl AsRef<Path>, bytes: impl Into<Vec<u8>>) -> MemoryPlatform {
        self.insert_file(path, bytes);
        self
    }

    /// Add or replace a file (its folders spring into existence). It gets a new stamp.
    pub fn insert_file(&self, path: impl AsRef<Path>, bytes: impl Into<Vec<u8>>) {
        let key = memory_key(path.as_ref());
        self.mark(&key);
        self.files.borrow_mut().insert(key, bytes.into());
    }

    /// Another program writes `bytes` to the file at `path` (an alias of
    /// [`insert_file`](Self::insert_file) that says what the test means).
    pub fn change_externally(&self, path: impl AsRef<Path>, bytes: impl Into<Vec<u8>>) {
        self.insert_file(path, bytes);
    }

    /// Another program touches the file at `path`: a new modification mark, the same bytes.
    /// Returns whether the file exists.
    pub fn touch(&self, path: impl AsRef<Path>) -> bool {
        let key = memory_key(path.as_ref());
        if !self.files.borrow().contains_key(&key) {
            return false;
        }
        self.mark(&key);
        true
    }

    /// Give the file under `key` the next modification mark.
    fn mark(&self, key: &str) {
        let next = self.last_mark.get() + 1;
        self.last_mark.set(next);
        self.marks.borrow_mut().insert(key.to_owned(), next);
    }

    /// Add a folder (needed only for empty ones).
    pub fn insert_dir(&self, path: impl AsRef<Path>) {
        self.dirs.borrow_mut().insert(memory_key(path.as_ref()));
    }

    /// Add a symbolic link at `path` pointing at `target` (see the `links` field).
    pub fn insert_link(&self, path: impl AsRef<Path>, target: impl AsRef<Path>) {
        self.links
            .borrow_mut()
            .insert(memory_key(path.as_ref()), memory_key(target.as_ref()));
    }

    /// The key `path` reads from: its link's target when it is a link, else its own.
    fn followed_key(&self, path: &Path) -> String {
        let key = memory_key(path);
        self.links.borrow().get(&key).cloned().unwrap_or(key)
    }

    /// Delete a file; returns whether it existed.
    pub fn remove_file(&self, path: impl AsRef<Path>) -> bool {
        let key = memory_key(path.as_ref());
        self.marks.borrow_mut().remove(&key);
        self.files.borrow_mut().remove(&key).is_some()
    }

    /// The bytes of a file, if it exists.
    pub fn file(&self, path: impl AsRef<Path>) -> Option<Vec<u8>> {
        self.files.borrow().get(&memory_key(path.as_ref())).cloned()
    }

    /// Every file path in the tree, sorted.
    pub fn file_paths(&self) -> Vec<String> {
        self.files.borrow().keys().cloned().collect()
    }

    /// True when `path` is a folder (explicit, implied by a file below it, or the root).
    pub fn is_dir(&self, path: impl AsRef<Path>) -> bool {
        let key = memory_key(path.as_ref());
        if key == "/" || self.dirs.borrow().contains(&key) {
            return true;
        }
        let prefix = format!("{key}/");
        self.files.borrow().keys().any(|k| k.starts_with(&prefix))
            || self.dirs.borrow().iter().any(|d| d.starts_with(&prefix))
    }

    /// Queue the answer for the next [`Platform::pick_open_files`].
    pub fn queue_open_files(&self, paths: Vec<PathBuf>) {
        self.open_answers.borrow_mut().push_back(paths);
    }

    /// Queue the answer for the next [`Platform::pick_folder`].
    pub fn queue_folder(&self, path: Option<PathBuf>) {
        self.folder_answers.borrow_mut().push_back(path);
    }

    /// Queue the answer for the next [`Platform::pick_save_path`].
    pub fn queue_save_path(&self, path: Option<PathBuf>) {
        self.save_answers.borrow_mut().push_back(path);
    }

    /// Every `(suggested_name, start_dir)` the save dialog was asked with, oldest first.
    pub fn save_requests(&self) -> Vec<(String, Option<PathBuf>)> {
        self.save_requests.borrow().clone()
    }

    /// The stored session JSON.
    pub fn session(&self) -> Option<String> {
        self.session.borrow().clone()
    }

    /// Replace the stored session JSON (or clear it with `None`).
    pub fn set_session(&self, json: Option<String>) {
        *self.session.borrow_mut() = json;
    }

    /// Make every later [`Platform::read_file`] of `path` fail with `kind` (a permission error,
    /// say), until [`clear_read_failure`](Self::clear_read_failure).
    pub fn fail_reads(&self, path: impl AsRef<Path>, kind: io::ErrorKind) {
        self.read_failures
            .borrow_mut()
            .insert(memory_key(path.as_ref()), kind);
    }

    /// Let reads of `path` succeed again.
    pub fn clear_read_failure(&self, path: impl AsRef<Path>) {
        self.read_failures
            .borrow_mut()
            .remove(&memory_key(path.as_ref()));
    }

    /// How many times [`Platform::canonical_path`] has been called so far.
    pub fn canonical_path_calls(&self) -> usize {
        self.canonical_calls.get()
    }

    /// How many times [`Platform::read_file`] has been called for `path` so far (failed
    /// reads included).
    pub fn read_calls(&self, path: impl AsRef<Path>) -> usize {
        self.reads
            .borrow()
            .get(&memory_key(path.as_ref()))
            .copied()
            .unwrap_or(0)
    }

    /// The last title passed to [`Platform::set_window_title`].
    pub fn window_title(&self) -> String {
        self.title.borrow().clone()
    }
}

impl Platform for MemoryPlatform {
    fn read_file(&self, path: &Path) -> io::Result<Vec<u8>> {
        *self.reads.borrow_mut().entry(memory_key(path)).or_insert(0) += 1;
        if let Some(kind) = self.read_failures.borrow().get(&memory_key(path)) {
            return Err(io::Error::new(
                *kind,
                format!("{} cannot be read (simulated)", path.display()),
            ));
        }
        let key = self.followed_key(path);
        self.file(&key).ok_or_else(|| not_found(path))
    }

    fn import_file(&self, name: &str, bytes: Vec<u8>) -> io::Result<PathBuf> {
        self.import_dropped(name, bytes)
    }

    fn release_imported_files(&self, in_use: &dyn Fn(&Path) -> bool) -> Vec<PathBuf> {
        self.release_dropped(in_use)
    }

    fn can_show_in_file_manager(&self) -> bool {
        self.desktop.borrow().allowed
    }

    fn show_in_file_manager(&self, path: &Path) -> io::Result<()> {
        self.record_shown(path)
    }

    fn open_in_default_app(&self, path: &Path) -> io::Result<()> {
        self.record_opened(path)
    }

    fn local_date_time(&self) -> LocalDateTime {
        self.snippet_clock()
    }

    fn snippet_files(&self) -> Vec<(String, String)> {
        self.snippet_source_files()
    }

    fn snippets_folder(&self) -> Option<PathBuf> {
        self.snippets.borrow().folder.clone()
    }

    fn write_file(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        let key = memory_key(path);
        let parent = key.rsplit_once('/').map_or("/", |(p, _)| p);
        let parent = if parent.is_empty() { "/" } else { parent };
        if !self.is_dir(parent) {
            return Err(not_found(Path::new(parent)));
        }
        if self.is_dir(&key) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("{key} is a folder"),
            ));
        }
        self.mark(&key);
        self.files.borrow_mut().insert(key, bytes.to_vec());
        Ok(())
    }

    /// The trait's contract over the tree: nothing (file, folder or link) at `path`, and no
    /// file where a folder above it should be; the folders above become explicit ones.
    fn create_new_file(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        let key = memory_key(path);
        let exists = self.files.borrow().contains_key(&key)
            || self.links.borrow().contains_key(&key)
            || self.is_dir(&key);
        if exists {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("{key} already exists"),
            ));
        }
        let mut folders = Vec::new();
        let mut above = key.as_str();
        while let Some((parent, _)) = above.rsplit_once('/') {
            if parent.is_empty() {
                break;
            }
            if self.files.borrow().contains_key(parent) {
                return Err(io::Error::new(
                    io::ErrorKind::NotADirectory,
                    format!("{parent} is a file, not a folder"),
                ));
            }
            folders.push(parent.to_owned());
            above = parent;
        }
        self.dirs.borrow_mut().extend(folders);
        self.mark(&key);
        self.files.borrow_mut().insert(key, bytes.to_vec());
        Ok(())
    }

    fn file_stamp(&self, path: &Path) -> Option<FileStamp> {
        let key = self.followed_key(path);
        let len = self.files.borrow().get(&key)?.len() as u64;
        let modified = self.marks.borrow().get(&key).copied().unwrap_or(0);
        Some(FileStamp { len, modified })
    }

    fn list_dir(&self, path: &Path) -> io::Result<Vec<DirEntry>> {
        if !self.is_dir(path) {
            return Err(not_found(path));
        }
        let key = memory_key(path);
        let prefix = if key == "/" { key } else { format!("{key}/") };
        let mut seen: BTreeMap<String, bool> = BTreeMap::new();
        let files = self.files.borrow();
        let dirs = self.dirs.borrow();
        let below = files
            .keys()
            .map(|k| (k, false))
            .chain(dirs.iter().map(|d| (d, true)));
        for (full, explicit_dir) in below {
            let Some(rest) = full.strip_prefix(&prefix) else {
                continue;
            };
            if rest.is_empty() {
                continue;
            }
            match rest.split_once('/') {
                Some((name, _)) => {
                    seen.insert(name.to_owned(), true);
                }
                None => {
                    let is_dir = explicit_dir || seen.get(rest).copied().unwrap_or(false);
                    seen.insert(rest.to_owned(), is_dir);
                }
            }
        }
        let mut entries: Vec<DirEntry> = seen
            .into_iter()
            .map(|(name, is_dir)| DirEntry { name, is_dir })
            .collect();
        sort_entries(&mut entries);
        Ok(entries)
    }

    fn pick_open_files(&self) -> Vec<PathBuf> {
        self.open_answers
            .borrow_mut()
            .pop_front()
            .unwrap_or_default()
    }

    fn pick_folder(&self) -> Option<PathBuf> {
        self.folder_answers.borrow_mut().pop_front().flatten()
    }

    fn pick_save_path(&self, suggested_name: &str, start_dir: Option<&Path>) -> Option<PathBuf> {
        self.save_requests
            .borrow_mut()
            .push((suggested_name.to_owned(), start_dir.map(Path::to_path_buf)));
        self.save_answers.borrow_mut().pop_front().flatten()
    }

    fn load_session(&self) -> Option<String> {
        self.session()
    }

    fn save_session(&self, json: &str) {
        self.set_session(Some(json.to_owned()));
    }

    fn set_window_title(&self, title: &str) {
        *self.title.borrow_mut() = title.to_owned();
    }

    fn read_picture(&self, path: &Path, cap: u64) -> io::Result<Vec<u8>> {
        if self.links.borrow().contains_key(&memory_key(path)) {
            return Err(not_a_regular_file(path));
        }
        let stamp = self
            .file_stamp(path)
            .ok_or_else(|| not_a_regular_file(path))?;
        if stamp.len > cap {
            return Err(too_large(path, cap));
        }
        self.read_file(path)
    }

    /// The tree key (either separator, `.` and `..` resolved), as a path.
    fn canonical_path(&self, path: &Path) -> PathBuf {
        self.canonical_calls.set(self.canonical_calls.get() + 1);
        PathBuf::from(memory_key(path))
    }
}

/// The tree key of a path: `/` plus its normal components joined with `/` (either separator is
/// accepted, `.` is dropped and `..` pops).
fn memory_key(path: &Path) -> String {
    let mut parts: Vec<String> = Vec::new();
    for component in path.components() {
        match component {
            Component::Normal(part) => {
                // On Unix a backslash is not a separator; split on it anyway so Windows-style
                // relative names behave the same everywhere.
                for piece in part.to_string_lossy().split('\\') {
                    if !piece.is_empty() {
                        parts.push(piece.to_owned());
                    }
                }
            }
            Component::ParentDir => {
                parts.pop();
            }
            Component::CurDir | Component::RootDir | Component::Prefix(_) => {}
        }
    }
    format!("/{}", parts.join("/"))
}

/// The error of [`Platform::read_picture`] for a path that is not a regular file.
pub fn not_a_regular_file(path: &Path) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        format!(
            "{} is not a regular file (a link, folder or device)",
            path.display()
        ),
    )
}

/// The error of [`Platform::read_picture`] for a file larger than `cap`.
pub fn too_large(path: &Path, cap: u64) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        format!("{} is larger than {cap} bytes", path.display()),
    )
}

/// The error of handing `path` to a desktop where there is none.
fn no_desktop(path: &Path) -> io::Error {
    io::Error::new(
        io::ErrorKind::Unsupported,
        format!("{} has no desktop to go to here", path.display()),
    )
}

fn not_found(path: &Path) -> io::Error {
    io::Error::new(
        io::ErrorKind::NotFound,
        format!("{} does not exist", path.display()),
    )
}

#[cfg(test)]
mod tests;
