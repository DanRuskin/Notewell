//! Files that arrive without a path (dropped on the browser's page, or picked with its file
//! picker): the names [`super::MemoryPlatform`] keeps them under in [`DROPPED_FOLDER`]
//! (`Platform::import_file`), and letting them go once no tab shows them
//! (`Platform::release_imported_files`, called by `ui::AppState` after tabs close), so the web
//! demo holds a dropped file only while it is open.

use std::io;
use std::path::{Path, PathBuf};

use super::{memory_key, MemoryPlatform};

/// The folder of a [`MemoryPlatform`] that holds the files dropped or picked in the browser
/// ([`Platform::import_file`]).
pub const DROPPED_FOLDER: &str = "/dropped";

/// The file name a dropped file is kept under: the last component of `name` (a browser gives
/// a bare name, but nothing makes it), or `dropped file` when that is empty or a dot name.
pub fn dropped_file_name(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or("").trim();
    if last.is_empty() || last == "." || last == ".." {
        "dropped file".to_owned()
    } else {
        last.to_owned()
    }
}

/// `name` as the `n`th of a run of files of that name: `name` itself for 1, then
/// `notes (2).md`, `notes (3).md`... (the number goes before the last extension; a name with
/// none, or a dot file, takes it at the end: `.bashrc (2)`).
pub fn numbered_file_name(name: &str, n: usize) -> String {
    if n <= 1 {
        return name.to_owned();
    }
    let path = Path::new(name);
    match (path.file_stem(), path.extension()) {
        (Some(stem), Some(ext)) => {
            format!("{} ({n}).{}", stem.to_string_lossy(), ext.to_string_lossy())
        }
        _ => format!("{name} ({n})"),
    }
}

impl MemoryPlatform {
    /// `Platform::import_file`: keep `bytes` under the first free name in [`DROPPED_FOLDER`]
    /// (see [`numbered_file_name`]), or return the file already kept with the same bytes.
    /// The bytes are moved in, not copied.
    pub(super) fn import_dropped(&self, name: &str, bytes: Vec<u8>) -> io::Result<PathBuf> {
        let name = dropped_file_name(name);
        for n in 1.. {
            let path = PathBuf::from(format!("{DROPPED_FOLDER}/{}", numbered_file_name(&name, n)));
            let key = memory_key(&path);
            let kept_is_same = self.files.borrow().get(&key).map(|kept| *kept == bytes);
            match kept_is_same {
                Some(true) => return Ok(path),
                Some(false) => {}
                None if self.is_dir(&key) => {}
                None => {
                    self.insert_file(&path, bytes);
                    return Ok(path);
                }
            }
        }
        Err(io::Error::other(format!("no free name for {name}")))
    }

    /// `Platform::release_imported_files`: remove every file in [`DROPPED_FOLDER`] that
    /// `in_use` does not claim, returning their paths.
    pub(super) fn release_dropped(&self, in_use: &dyn Fn(&Path) -> bool) -> Vec<PathBuf> {
        let prefix = format!("{DROPPED_FOLDER}/");
        let unused: Vec<String> = self
            .files
            .borrow()
            .keys()
            .filter(|key| key.starts_with(&prefix) && !in_use(Path::new(key.as_str())))
            .cloned()
            .collect();
        for key in &unused {
            self.remove_file(key);
        }
        unused.into_iter().map(PathBuf::from).collect()
    }
}
