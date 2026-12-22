//! `NativePlatform`: the desktop half of `notewell_core::Platform`.
//!
//! Files through `std::fs` (saves are atomic: a temporary file beside the target, flushed to
//! disk, then renamed over it, so a failed save never leaves a half-written file; a document's
//! save streams its encoded text into that file in chunks, `write_file_with`, and a document's
//! file is read into a buffer with the room its editor keeps, `read_file_with_capacity`), folder
//! listings sorted the way the sidebar shows them (`notewell_core::platform::sort_entries`),
//! paths compared in their real form (`canonical_path`), file stamps (length and modified time,
//! for noticing changes under open tabs) from the file's metadata, the OS open / folder / save dialogs
//! through `rfd`,
//! the session as `session.json` in the user's config folder (`dirs::config_dir()/Notewell`),
//! and the window title through the winit window agg-gui-shell made (set once the window
//! exists, see `main.rs`). A new file that must not replace one (a new snippet file) is made
//! with `OpenOptions::create_new`, so the check and the creation are one step
//! (`create_new_file`). The user's snippet files, their folder and the local time for the
//! snippet date variables come from `snippet_files.rs`; the file manager and the default apps are
//! started by `desktop.rs`. A search across the folder reads the disk from its own thread through
//! `search_files.rs`.
//!
//! A Markdown picture is read with [`Platform::read_picture`], stricter than `read_file`: the
//! last path component must not be a link (`symlink_metadata`), since a link in a document's
//! folder could lead to a network share or a device; links in the folders above are followed,
//! as they are for the document itself. The file is opened once and its open handle checked
//! (a regular file within the cap), then at most `cap + 1` bytes are read, so a file that
//! grows meanwhile is refused rather than read whole. The open is not made non-blocking (that
//! needs `libc`'s flag, a dependency this crate does not have): a FIFO is refused by the
//! `symlink_metadata` check before the open, and only a FIFO swapped in between the check and
//! the open, by someone who can write the document's folder, could block it.

use std::cell::RefCell;
use std::ffi::OsString;
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use agg_gui_shell::winit::window::Window;
use notewell_core::folder_search::SearchFiles;
use notewell_core::platform::{lexical_normalize, not_a_regular_file, sort_entries, too_large};
use notewell_core::snippets::LocalDateTime;
use notewell_core::{DirEntry, FileStamp, Platform};

use crate::search_files::DiskSearchFiles;
use crate::{desktop, snippet_files};

/// The desktop platform (see the module header).
#[derive(Default)]
pub struct NativePlatform {
    window: RefCell<Option<Arc<Window>>>,
}

impl NativePlatform {
    pub fn new() -> NativePlatform {
        NativePlatform::default()
    }

    /// The window whose title [`Platform::set_window_title`] sets.
    pub fn set_window(&self, window: Arc<Window>) {
        *self.window.borrow_mut() = Some(window);
    }
}

/// Where the session is kept: `<config dir>/Notewell/session.json`.
pub fn session_path() -> Option<PathBuf> {
    dirs::config_dir().map(|dir| dir.join("Notewell").join("session.json"))
}

impl Platform for NativePlatform {
    fn read_file(&self, path: &Path) -> io::Result<Vec<u8>> {
        std::fs::read(path)
    }

    fn write_file(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        write_atomically(path, bytes)
    }

    fn create_new_file(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        create_new(path, bytes)
    }

    fn read_file_with_capacity(
        &self,
        path: &Path,
        capacity: &dyn Fn(usize) -> usize,
    ) -> io::Result<Vec<u8>> {
        let mut file = File::open(path)?;
        let len = usize::try_from(file.metadata()?.len()).unwrap_or(usize::MAX);
        let mut bytes = Vec::with_capacity(capacity(len).max(len));
        file.read_to_end(&mut bytes)?;
        Ok(bytes)
    }

    fn write_file_with(
        &self,
        path: &Path,
        write: &mut dyn FnMut(&mut dyn Write) -> io::Result<()>,
    ) -> io::Result<()> {
        write_atomically_with(path, write)
    }

    /// See the module header.
    fn read_picture(&self, path: &Path, cap: u64) -> io::Result<Vec<u8>> {
        if !std::fs::symlink_metadata(path)?.file_type().is_file() {
            return Err(not_a_regular_file(path));
        }
        let file = File::open(path)?;
        let meta = file.metadata()?;
        if !meta.is_file() {
            return Err(not_a_regular_file(path));
        }
        if meta.len() > cap {
            return Err(too_large(path, cap));
        }
        let mut bytes = Vec::with_capacity(meta.len() as usize);
        file.take(cap.saturating_add(1)).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > cap {
            return Err(too_large(path, cap));
        }
        Ok(bytes)
    }

    /// Length and modified time from the metadata (links followed); `None` for a folder or a
    /// path that cannot be looked at. A file system without modified times stamps 0, leaving
    /// the length alone to notice changes.
    fn file_stamp(&self, path: &Path) -> Option<FileStamp> {
        let meta = std::fs::metadata(path).ok()?;
        if !meta.is_file() {
            return None;
        }
        let modified = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_nanos());
        Some(FileStamp {
            len: meta.len(),
            modified,
        })
    }

    /// The real path (links resolved, the file system's spelling) when the file exists, without
    /// Windows' verbatim prefix so it compares equal to ordinary paths; the lexical absolute
    /// form otherwise (a file about to be created).
    fn canonical_path(&self, path: &Path) -> PathBuf {
        canonical_path(path)
    }

    fn search_files(&self) -> Option<Arc<dyn SearchFiles + Send + Sync>> {
        Some(Arc::new(DiskSearchFiles))
    }

    fn list_dir(&self, path: &Path) -> io::Result<Vec<DirEntry>> {
        let mut entries = Vec::new();
        for entry in std::fs::read_dir(path)? {
            let entry = entry?;
            // Use the directory entry on each poll. Only follow links (or fall back
            // when the file type is unavailable) with a separate metadata lookup.
            let is_dir = match entry.file_type() {
                Ok(kind) if !kind.is_symlink() => kind.is_dir(),
                _ => std::fs::metadata(entry.path()).is_ok_and(|m| m.is_dir()),
            };
            entries.push(DirEntry {
                name: entry.file_name().to_string_lossy().into_owned(),
                is_dir,
            });
        }
        sort_entries(&mut entries);
        Ok(entries)
    }

    fn pick_open_files(&self) -> Vec<PathBuf> {
        rfd::FileDialog::new()
            .set_title("Open files")
            .pick_files()
            .unwrap_or_default()
    }

    fn pick_folder(&self) -> Option<PathBuf> {
        rfd::FileDialog::new()
            .set_title("Open folder")
            .pick_folder()
    }

    fn pick_save_path(&self, suggested_name: &str, start_dir: Option<&Path>) -> Option<PathBuf> {
        let mut dialog = rfd::FileDialog::new()
            .set_title("Save as")
            .set_file_name(suggested_name);
        if let Some(dir) = start_dir {
            dialog = dialog.set_directory(dir);
        }
        dialog.save_file()
    }

    fn load_session(&self) -> Option<String> {
        std::fs::read_to_string(session_path()?).ok()
    }

    fn save_session(&self, json: &str) {
        let Some(path) = session_path() else {
            return;
        };
        if let Some(dir) = path.parent() {
            if let Err(err) = std::fs::create_dir_all(dir) {
                eprintln!("notewell: cannot create {}: {err}", dir.display());
                return;
            }
        }
        if let Err(err) = std::fs::write(&path, json) {
            eprintln!(
                "notewell: cannot save the session to {}: {err}",
                path.display()
            );
        }
    }

    fn set_window_title(&self, title: &str) {
        if let Some(window) = self.window.borrow().as_ref() {
            window.set_title(title);
        }
    }

    fn can_show_in_file_manager(&self) -> bool {
        true
    }

    fn show_in_file_manager(&self, path: &Path) -> io::Result<()> {
        desktop::show_in_file_manager(path)
    }

    fn open_in_default_app(&self, path: &Path) -> io::Result<()> {
        desktop::open_in_default_app(path)
    }

    fn local_date_time(&self) -> LocalDateTime {
        snippet_files::local_date_time()
    }

    fn snippet_files(&self) -> Vec<(String, String)> {
        snippet_files::snippets_folder()
            .map(|folder| snippet_files::read_snippet_folder(&folder))
            .unwrap_or_default()
    }

    fn snippets_folder(&self) -> Option<PathBuf> {
        snippet_files::snippets_folder()
    }
}

/// [`Platform::canonical_path`], also for the search's thread (`search_files.rs`).
pub fn canonical_path(path: &Path) -> PathBuf {
    match std::fs::canonicalize(path) {
        Ok(real) => strip_verbatim(real),
        Err(_) => {
            let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
            lexical_normalize(&absolute)
        }
    }
}

/// Make the file `path` holding `bytes` and the folders above it, only when nothing is at
/// `path` (`Platform::create_new_file`). A write that fails after the file was made removes
/// the file again: it is this call's own, so nothing of the user's is lost, and no
/// half-written file is left behind.
fn create_new(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?;
    if let Err(err) = file.write_all(bytes).and_then(|()| file.sync_all()) {
        drop(file);
        let _ = std::fs::remove_file(path);
        return Err(err);
    }
    Ok(())
}

/// Replace `path` with `bytes` atomically (the contract on `Platform::write_file`): write
/// `.<name>.notewell-tmp` in the same folder, flush it to disk, give it the original's
/// permissions, then rename it over the target (`std::fs::rename` replaces an existing file on
/// Windows too). A link is followed, so the file it points at is replaced and the link itself
/// survives. On any failure the temporary file is removed and the target is untouched.
pub fn write_atomically(path: &Path, bytes: &[u8]) -> io::Result<()> {
    write_atomically_with(path, &mut |file| file.write_all(bytes))
}

/// [`write_atomically`] with the bytes `write` hands the temporary file, in as many pieces as
/// it likes (a save streaming its text); an error from `write` fails the save like any other.
pub fn write_atomically_with(
    path: &Path,
    write: &mut dyn FnMut(&mut dyn Write) -> io::Result<()>,
) -> io::Result<()> {
    let target = match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => std::fs::canonicalize(path)?,
        _ => path.to_path_buf(),
    };
    let name = target.file_name().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{} is not a file path", target.display()),
        )
    })?;
    let mut temp_name = OsString::from(".");
    temp_name.push(name);
    temp_name.push(".notewell-tmp");
    let temp = target.with_file_name(temp_name);
    let result = write_and_replace(&temp, &target, write);
    if result.is_err() {
        // Best effort: the temporary file does not exist when creating it was what failed.
        let _ = std::fs::remove_file(&temp);
    }
    result
}

fn write_and_replace(
    temp: &Path,
    target: &Path,
    write: &mut dyn FnMut(&mut dyn Write) -> io::Result<()>,
) -> io::Result<()> {
    let mut file = File::create(temp)?;
    write(&mut file)?;
    file.flush()?;
    file.sync_all()?;
    drop(file);
    if let Ok(meta) = std::fs::metadata(target) {
        if meta.is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("{} is a folder", target.display()),
            ));
        }
        std::fs::set_permissions(temp, meta.permissions())?;
    }
    std::fs::rename(temp, target)
}

/// Undo the verbatim form `std::fs::canonicalize` returns on Windows (`\\?\C:\dir` to
/// `C:\dir`, `\\?\UNC\server\share` to `\\server\share`); other paths are unchanged.
fn strip_verbatim(path: PathBuf) -> PathBuf {
    let text = path.to_string_lossy();
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{rest}"));
    }
    match text.strip_prefix(r"\\?\") {
        Some(rest) if rest.as_bytes().get(1) == Some(&b':') => PathBuf::from(rest),
        _ => path,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fresh folder under the system temp folder, unique to this test.
    fn scratch(test: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("notewell-native-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("make folder");
        dir
    }

    #[test]
    fn writes_replace_the_file_and_leave_no_temporary() {
        let dir = scratch("atomic");
        let file = dir.join("notes.txt");
        let p = NativePlatform::new();
        p.write_file(&file, b"first").expect("create");
        assert_eq!(std::fs::read(&file).expect("read"), b"first");
        p.write_file(&file, b"second, longer").expect("replace");
        assert_eq!(std::fs::read(&file).expect("read"), b"second, longer");
        let names: Vec<_> = std::fs::read_dir(&dir)
            .expect("list")
            .map(|e| e.expect("entry").file_name())
            .collect();
        assert_eq!(names, vec![OsString::from("notes.txt")]);
        std::fs::remove_dir_all(&dir).expect("clean up");
    }

    #[test]
    fn a_failed_write_leaves_the_original_and_no_temporary() {
        let dir = scratch("atomic-fail");
        // The target is a folder: the rename cannot replace it.
        let target = dir.join("folder");
        std::fs::create_dir_all(target.join("inside")).expect("make folder");
        let p = NativePlatform::new();
        assert!(p.write_file(&target, b"x").is_err());
        assert!(target.join("inside").is_dir(), "original untouched");
        assert!(!dir.join(".folder.notewell-tmp").exists());
        // A missing folder fails before anything is written.
        assert!(p.write_file(&dir.join("nowhere/a.txt"), b"x").is_err());
        std::fs::remove_dir_all(&dir).expect("clean up");
    }

    #[test]
    fn a_streamed_write_replaces_the_file_and_a_failed_one_leaves_it() {
        let dir = scratch("atomic-stream");
        let file = dir.join("big.txt");
        let p = NativePlatform::new();
        p.write_file(&file, b"original").expect("create");
        let mut pieces = 0;
        p.write_file_with(&file, &mut |out| {
            for _ in 0..3 {
                out.write_all(b"piece ")?;
                pieces += 1;
            }
            Ok(())
        })
        .expect("streams");
        assert_eq!(pieces, 3);
        assert_eq!(std::fs::read(&file).expect("read"), b"piece piece piece ");
        // A writer that fails halfway (a disk full, an encoding error) leaves the file whole.
        let result = p.write_file_with(&file, &mut |out| {
            out.write_all(b"half of")?;
            Err(io::Error::other("disk full"))
        });
        assert!(result.is_err());
        assert_eq!(std::fs::read(&file).expect("read"), b"piece piece piece ");
        assert!(!dir.join(".big.txt.notewell-tmp").exists());
        std::fs::remove_dir_all(&dir).expect("clean up");
    }

    #[test]
    fn a_read_with_capacity_has_the_room_asked_for() {
        let dir = scratch("capacity");
        let file = dir.join("a.txt");
        let p = NativePlatform::new();
        p.write_file(&file, &[b'x'; 1000]).expect("write");
        let bytes = p
            .read_file_with_capacity(&file, &|len| len * 2)
            .expect("reads");
        assert_eq!(bytes, vec![b'x'; 1000]);
        assert!(bytes.capacity() >= 2000);
        std::fs::remove_dir_all(&dir).expect("clean up");
    }

    #[test]
    fn stamps_follow_writes_and_vanish_with_the_file() {
        let dir = scratch("stamp");
        let file = dir.join("a.txt");
        let p = NativePlatform::new();
        assert_eq!(p.file_stamp(&file), None);
        p.write_file(&file, b"one").expect("write");
        let first = p.file_stamp(&file).expect("stamp");
        assert_eq!(first.len, 3);
        p.write_file(&file, b"three").expect("write");
        assert_eq!(p.file_stamp(&file).expect("stamp").len, 5);
        assert_eq!(p.file_stamp(&dir), None, "a folder has no stamp");
        std::fs::remove_file(&file).expect("remove");
        assert_eq!(p.file_stamp(&file), None);
        std::fs::remove_dir_all(&dir).expect("clean up");
    }

    #[test]
    fn canonical_paths_resolve_dots_and_existing_files() {
        let dir = scratch("canonical");
        std::fs::write(dir.join("a.txt"), "a").expect("write");
        std::fs::create_dir_all(dir.join("sub")).expect("make folder");
        let p = NativePlatform::new();
        let direct = p.canonical_path(&dir.join("a.txt"));
        let dotted = p.canonical_path(&dir.join("sub").join("..").join(".").join("a.txt"));
        assert!(notewell_core::platform::same_file_path(&direct, &dotted));
        assert!(!direct.to_string_lossy().starts_with(r"\\?\"));
        // A file that does not exist yet still normalises.
        let new = p.canonical_path(&dir.join("x").join("..").join("b.txt"));
        assert_eq!(new.file_name().expect("name"), "b.txt");
        assert!(!new.to_string_lossy().contains(".."));
        std::fs::remove_dir_all(&dir).expect("clean up");
    }

    #[test]
    fn sidebar_tracks_files_created_and_removed_on_disk() {
        use agg_gui::{Size, Widget};
        use notewell_core::ui::folder_tree::FolderTree;
        use notewell_core::{install_theme_and_fonts, AppState, Workspace};

        let dir = scratch("sidebar");
        let file = dir.join("external.txt");
        let mut workspace = Workspace::new();
        workspace.set_sidebar_root(Some(dir.clone()));
        let state = AppState::new(
            workspace,
            std::rc::Rc::new(NativePlatform::new()),
            install_theme_and_fonts(1.0).expect("fonts"),
        );
        let mut tree = FolderTree::new(state.clone());
        let size = Size::new(200.0, 400.0);
        tree.layout(size);
        assert!(tree.row_paths().is_empty());
        std::fs::write(&file, "external").expect("create");
        assert!(state.check_disk_now());
        tree.layout(size);
        assert_eq!(tree.row_paths(), vec![file.clone()]);
        std::fs::remove_file(file).expect("remove");
        assert!(state.check_disk_now());
        tree.layout(size);
        assert!(tree.row_paths().is_empty());
        std::fs::remove_dir(dir).expect("clean up");
    }

    #[test]
    fn listing_sorts_folders_first_and_rejects_files() {
        let dir = std::env::temp_dir().join(format!("notewell-native-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("sub")).expect("make folder");
        std::fs::write(dir.join("b.txt"), "b").expect("write");
        std::fs::write(dir.join("A.md"), "a").expect("write");
        let p = NativePlatform::new();
        let names: Vec<(String, bool)> = p
            .list_dir(&dir)
            .expect("list")
            .into_iter()
            .map(|e| (e.name, e.is_dir))
            .collect();
        assert_eq!(
            names,
            vec![
                ("sub".to_owned(), true),
                ("A.md".to_owned(), false),
                ("b.txt".to_owned(), false),
            ]
        );
        assert!(p.list_dir(&dir.join("b.txt")).is_err());
        std::fs::remove_dir_all(&dir).expect("clean up");
    }

    /// A link to `target` at `link`, or `None` where the OS refuses (Windows without the
    /// right to make links).
    fn symlink_file(target: &Path, link: &Path) -> Option<()> {
        #[cfg(unix)]
        return std::os::unix::fs::symlink(target, link).ok();
        #[cfg(windows)]
        return std::os::windows::fs::symlink_file(target, link).ok();
        #[cfg(not(any(unix, windows)))]
        return None;
    }

    #[test]
    fn pictures_are_read_only_from_regular_files_within_the_cap() {
        let dir = scratch("picture");
        let file = dir.join("a.png");
        std::fs::write(&file, b"0123456789").expect("write");
        let p = NativePlatform::new();
        assert_eq!(p.read_picture(&file, 10).expect("reads"), b"0123456789");
        let err = p.read_picture(&file, 9).expect_err("over the cap");
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
        let err = p.read_picture(&dir, 100).expect_err("a folder");
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
        assert!(p.read_picture(&dir.join("none.png"), 100).is_err());
        let link = dir.join("link.png");
        match symlink_file(&file, &link) {
            Some(()) => {
                assert_eq!(
                    p.read_file(&link).expect("plain reads follow links"),
                    b"0123456789"
                );
                let err = p.read_picture(&link, 100).expect_err("a link is refused");
                assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
            }
            None => eprintln!("skipping the link check: this OS refused to make a link"),
        }
        std::fs::remove_dir_all(&dir).expect("clean up");
    }

    #[test]
    fn creating_a_new_file_makes_its_folders_and_never_replaces_one() {
        let dir = scratch("create-new");
        let p = NativePlatform::new();
        let folder = dir.join("Notewell").join("snippets");
        let file = folder.join("markdown.json");
        p.create_new_file(&file, b"{}\n").expect("creates");
        assert_eq!(std::fs::read(&file).expect("read"), b"{}\n");

        let err = p
            .create_new_file(&file, b"template")
            .expect_err("the file is there");
        assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read(&file).expect("read"), b"{}\n", "untouched");
        assert!(
            p.create_new_file(&folder, b"x").is_err(),
            "a folder is there"
        );
        assert!(folder.is_dir());

        // The new folder compares as the saved file's folder, as the snippet reload needs.
        assert!(notewell_core::platform::same_file_path(
            &p.canonical_path(&folder),
            &p.canonical_path(file.parent().expect("parent"))
        ));
        std::fs::remove_dir_all(&dir).expect("clean up");
    }

    #[test]
    fn creating_a_new_file_over_a_link_leaves_the_link_and_its_target() {
        let dir = scratch("create-over-link");
        let target = dir.join("target.json");
        std::fs::write(&target, b"mine").expect("write");
        let link = dir.join("markdown.json");
        let dangling = dir.join("rust.json");
        let p = NativePlatform::new();
        match symlink_file(&target, &link) {
            Some(()) => {
                let err = p
                    .create_new_file(&link, b"template")
                    .expect_err("a link is there");
                assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
                assert_eq!(std::fs::read(&target).expect("read"), b"mine", "untouched");
                assert!(std::fs::symlink_metadata(&link)
                    .expect("still there")
                    .file_type()
                    .is_symlink());

                // A link to nothing is not followed into a new file either.
                let nowhere = dir.join("nowhere.json");
                symlink_file(&nowhere, &dangling).expect("made a link a moment ago");
                let err = p
                    .create_new_file(&dangling, b"template")
                    .expect_err("a link is there");
                assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
                assert!(!nowhere.exists(), "nothing made at the link's target");
            }
            None => eprintln!("skipping the link check: this OS refused to make a link"),
        }
        std::fs::remove_dir_all(&dir).expect("clean up");
    }

    #[test]
    fn creating_under_a_file_fails() {
        let dir = scratch("create-under-file");
        std::fs::write(dir.join("blocker"), "a file").expect("write");
        let p = NativePlatform::new();
        assert!(p
            .create_new_file(&dir.join("blocker").join("a.json"), b"{}")
            .is_err());
        assert_eq!(std::fs::read(dir.join("blocker")).expect("read"), b"a file");
        std::fs::remove_dir_all(&dir).expect("clean up");
    }
}
