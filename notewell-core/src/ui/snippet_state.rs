//! The app's user snippets: one [`SnippetSet`] per app, read from `Platform::snippet_files` as
//! `AppState` starts and shared by every editor's suggestion list (`snippet_suggest.rs`).
//!
//! The set is read again whenever Notewell saves a file directly in the snippets folder
//! (`Platform::snippets_folder`), so a snippet file edited in Notewell takes effect as it is
//! saved, without a restart. Every save goes through `Workspace::save_at`, which records the
//! saved files (`Workspace::take_saved_paths`); the frame sync after the save
//! (`AppState::sync_frame`) looks at them.
//!
//! A snippet file that cannot be read, or an entry left out of one, never stops the others:
//! the problems go to the status bar's message, after whatever it already says (the session
//! restore's notices at startup, "Saved markdown.json" after a save), and
//! [`AppState::snippets`] keeps them all (`SnippetSet::errors`, `SnippetSet::warnings`).

use std::cell::{Ref, RefCell};

use super::state::AppState;
use crate::platform::{same_file_path, Platform};
use crate::snippets::SnippetSet;

/// The loaded snippets (see the module header).
pub(super) struct SnippetCells {
    set: RefCell<SnippetSet>,
}

impl SnippetCells {
    /// The snippets `platform` lists now.
    pub(super) fn load(platform: &dyn Platform) -> SnippetCells {
        SnippetCells {
            set: RefCell::new(SnippetSet::from_files(&platform.snippet_files())),
        }
    }

    /// The set, unless it is being replaced (never while a frame runs; the suggestion list
    /// then offers nothing rather than panic).
    pub(super) fn try_set(&self) -> Option<Ref<'_, SnippetSet>> {
        self.set.try_borrow().ok()
    }
}

impl AppState {
    /// The loaded snippets, with the problems reading them.
    pub fn snippets(&self) -> Ref<'_, SnippetSet> {
        self.snippet_cells().set.borrow()
    }

    /// Read the snippet files again, and show any problem with them in the status bar.
    pub fn reload_snippets(&self) {
        let set = SnippetSet::from_files(&self.platform().snippet_files());
        let problems = snippet_problems(&set);
        *self.snippet_cells().set.borrow_mut() = set;
        if let Some(problems) = problems {
            let message = self.message();
            if !message.contains(&problems) {
                self.set_message(append_message(&message, &problems));
            }
        }
    }

    /// Reload the snippets when a file saved since the last look is directly in the snippets
    /// folder (from `sync_frame`, every frame: cheap while nothing was saved).
    pub(super) fn reload_snippets_after_saves(&self) {
        let saved = self.workspace().borrow_mut().take_saved_paths();
        if saved.is_empty() {
            return;
        }
        let platform = self.platform();
        let Some(folder) = platform.snippets_folder() else {
            return;
        };
        let folder = platform.canonical_path(&folder);
        let in_folder = saved.iter().any(|path| {
            path.parent()
                .is_some_and(|parent| same_file_path(&platform.canonical_path(parent), &folder))
        });
        if in_folder {
            self.reload_snippets();
        }
    }
}

/// One status-bar line about what went wrong reading the snippet files: the first problem (a
/// file that could not be read before an entry left out) and how many more; `None` when
/// nothing did.
pub(super) fn snippet_problems(set: &SnippetSet) -> Option<String> {
    let mut all = set
        .errors()
        .iter()
        .map(ToString::to_string)
        .chain(set.warnings().iter().cloned());
    let first = all.next()?;
    let more = all.count();
    Some(match more {
        0 => format!("Snippets: {first}"),
        1 => format!("Snippets: {first} (and 1 more problem)"),
        n => format!("Snippets: {first} (and {n} more problems)"),
    })
}

/// `extra` after `message`, as the restore notices are joined.
pub(super) fn append_message(message: &str, extra: &str) -> String {
    if message.is_empty() {
        extra.to_owned()
    } else {
        format!("{message}; {extra}")
    }
}
