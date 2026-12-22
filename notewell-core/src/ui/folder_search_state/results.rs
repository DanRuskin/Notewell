//! What the sidebar's search found (`folder_search_state.rs`), as the rows its list shows: a row
//! per file, and under each file that is not collapsed one per match.

use std::path::PathBuf;

use crate::folder_search::FileMatches;
use crate::search::Search;
use crate::ui::folder_tree::folder_name;
use crate::ui::state::native_path;

/// A file with matches, as the list shows it.
pub struct ResultFile {
    pub found: FileMatches,
    /// The file's name.
    pub name: String,
    /// Its folder from the sidebar's root, as this system writes it; empty in the root itself.
    pub folder: String,
    /// Its matches are not listed.
    pub collapsed: bool,
}

/// One row of the list: a file, or one of its matches, by index.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResultRow {
    File(usize),
    Match(usize, usize),
}

/// What one search found so far, as the list shows it.
#[derive(Default)]
pub struct Results {
    pub(super) files: Vec<ResultFile>,
    pub(super) rows: Vec<ResultRow>,
    pub(super) matches: usize,
    /// What was searched for; `None` before the first search.
    pub(super) search: Option<Search>,
    /// The sidebar's root then.
    pub(super) root: PathBuf,
}

impl Results {
    pub fn files(&self) -> &[ResultFile] {
        &self.files
    }

    /// The rows the list shows, top to bottom.
    pub fn rows(&self) -> &[ResultRow] {
        &self.rows
    }

    pub(super) fn extend(&mut self, found: Vec<FileMatches>) {
        for found in found {
            let relative = found.path.strip_prefix(&self.root).unwrap_or(&found.path);
            let folder = relative.parent().map(native_path).unwrap_or_default();
            self.matches += found.matches.len();
            self.files.push(ResultFile {
                name: folder_name(&found.path),
                folder,
                collapsed: false,
                found,
            });
            self.push_rows(self.files.len() - 1);
        }
    }

    fn push_rows(&mut self, file: usize) {
        self.rows.push(ResultRow::File(file));
        if !self.files[file].collapsed {
            let matches = self.files[file].found.matches.len();
            self.rows
                .extend((0..matches).map(|m| ResultRow::Match(file, m)));
        }
    }

    pub(super) fn set_collapsed(&mut self, file: usize, collapsed: bool) {
        self.files[file].collapsed = collapsed;
        self.rows.clear();
        for file in 0..self.files.len() {
            self.push_rows(file);
        }
    }
}
