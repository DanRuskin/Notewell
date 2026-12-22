//! The unsaved texts a search in the sidebar's files (`folder_search_state.rs`) looks in instead
//! of the files on disk. The search runs on its own thread, so it needs a copy of each; the copy
//! is made on the UI thread, so only of the tabs the search can come across.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::folder_search::MAX_FILE_BYTES;
use crate::platform::{lexical_normalize, same_file_key, Platform};
use crate::workspace::Workspace;

/// The unsaved texts of the files in a folder.
pub(super) struct Unsaved {
    /// By the path of their tab.
    pub texts: HashMap<PathBuf, String>,
    /// The tabs whose text is larger than the search takes: skipped as such a file is, not
    /// searched for what is on disk, which is not what the tab shows.
    pub too_large: Vec<PathBuf>,
}

/// The texts of the tabs with unsaved changes to a file inside `folder`: by the tab's path (which
/// can be a link there to a file elsewhere) or by the real one. A file outside that the folder
/// has a link to is not known to be one, so there the search reads the disk.
pub(super) fn texts_in(ws: &Workspace, platform: &dyn Platform, folder: &Path) -> Unsaved {
    let real = |path: &Path| same_file_key(&platform.canonical_path(path));
    let named_folder = lexical_normalize(folder);
    let mut real_folder = None;
    let mut unsaved = Unsaved {
        texts: HashMap::new(),
        too_large: Vec::new(),
    };
    for doc in ws.documents().iter().filter(|d| d.is_dirty()) {
        let Some(path) = doc.path() else {
            continue;
        };
        let real_folder = real_folder.get_or_insert_with(|| real(folder));
        let named_inside = lexical_normalize(path).starts_with(&named_folder);
        if !named_inside && !real(path).starts_with(real_folder) {
            continue;
        }
        let edit = doc.edit_state();
        let text = &edit.borrow().text;
        if text.len() as u64 > MAX_FILE_BYTES {
            unsaved.too_large.push(path.to_path_buf());
        } else {
            unsaved.texts.insert(path.to_path_buf(), text.clone());
        }
    }
    unsaved
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::MemoryPlatform;

    #[test]
    fn only_edited_files_in_the_folder_that_are_not_too_large_are_copied() {
        let platform = MemoryPlatform::new();
        let paths = [
            "/r/in/edited.txt",
            "/r/in/saved.txt",
            "/r/in/huge.txt",
            "/r/inside.txt",
            "/r/in/../in/dots.txt",
            "/r/in/../out.txt",
        ];
        for path in paths {
            platform.insert_file(path, "needle on disk");
        }
        let mut ws = Workspace::new();
        ws.open_paths(&platform, &paths.map(PathBuf::from));
        ws.new_tab();
        for (index, path) in paths.iter().enumerate() {
            let text = match *path {
                "/r/in/saved.txt" => continue,
                "/r/in/huge.txt" => "x".repeat(MAX_FILE_BYTES as usize + 1),
                _ => format!("{path} edited"),
            };
            let doc = ws.document_mut(index).expect("opened");
            doc.set_text(text);
        }
        let unsaved = texts_in(&ws, &platform, Path::new("/r/in"));
        let mut names: Vec<_> = unsaved.texts.keys().collect();
        names.sort();
        let of = |index: usize| ws.document(index).and_then(|d| d.path()).expect("a file");
        let mut wanted = [of(0), of(4)];
        wanted.sort();
        assert_eq!(names, wanted);
        assert_eq!(unsaved.texts[of(0)], "/r/in/edited.txt edited");
        assert_eq!(unsaved.too_large, [of(2)]);
    }
}
