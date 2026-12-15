//! The snippet services of [`super::MemoryPlatform`]: a clock the tests can stop at a fixed
//! local date and time (`Platform::local_date_time`), and the snippet files and folder they
//! set (`Platform::snippet_files`, `Platform::snippets_folder`), so a snippet test reads the
//! same text whatever the day and wherever it runs. See `snippets/` for what reads them.
//!
//! The snippet files are the ones set, then, as the desktop reads its folder
//! (`notewell-native/src/snippet_files.rs`), every `*.json` and `*.code-snippets` file directly
//! in the folder set, from the platform's own file tree: so a test can edit a snippet file in
//! the app, save it, and see the app read it again.

use std::path::{Path, PathBuf};

use super::{MemoryPlatform, Platform};
use crate::snippets::{is_snippet_file_name, LocalDateTime};

/// What a [`MemoryPlatform`] answers about snippets.
#[derive(Clone, Debug, Default)]
pub(super) struct SnippetSource {
    /// The fixed local time; `None` reads the real time in UTC.
    pub(super) clock: Option<LocalDateTime>,
    /// The snippet files, each a name and its text.
    pub(super) files: Vec<(String, String)>,
    /// The folder they are said to come from.
    pub(super) folder: Option<PathBuf>,
}

impl MemoryPlatform {
    /// Stop the clock at `now`: every later `Platform::local_date_time` reports it.
    pub fn set_local_date_time(&self, now: LocalDateTime) {
        self.snippets.borrow_mut().clock = Some(now);
    }

    /// Replace the snippet files `Platform::snippet_files` lists first (name and text each).
    pub fn set_snippet_files(&self, files: Vec<(String, String)>) {
        self.snippets.borrow_mut().files = files;
    }

    /// Set the folder `Platform::snippets_folder` names, whose snippet files
    /// `Platform::snippet_files` lists after the set ones.
    pub fn set_snippets_folder(&self, folder: Option<PathBuf>) {
        self.snippets.borrow_mut().folder = folder;
    }

    /// `Platform::snippet_files`: the set files, then those in the folder (see the module
    /// header) sorted by name; a folder file that is not UTF-8 is passed over.
    pub(super) fn snippet_source_files(&self) -> Vec<(String, String)> {
        let (mut files, folder) = {
            let source = self.snippets.borrow();
            (source.files.clone(), source.folder.clone())
        };
        if let Some(folder) = folder {
            files.extend(self.folder_snippet_files(&folder));
        }
        files
    }

    fn folder_snippet_files(&self, folder: &Path) -> Vec<(String, String)> {
        let Ok(entries) = self.list_dir(folder) else {
            return Vec::new();
        };
        let mut found: Vec<(String, String)> = entries
            .into_iter()
            .filter(|e| !e.is_dir && is_snippet_file_name(&e.name))
            .filter_map(|e| {
                let bytes = self.read_file(&folder.join(&e.name)).ok()?;
                Some((e.name, String::from_utf8(bytes).ok()?))
            })
            .collect();
        found.sort();
        found
    }

    /// `Platform::local_date_time`: the fixed time when set, else now in UTC.
    pub(super) fn snippet_clock(&self) -> LocalDateTime {
        self.snippets
            .borrow()
            .clock
            .unwrap_or_else(LocalDateTime::utc_now)
    }
}
