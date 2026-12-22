//! Driving the search in the sidebar's files (`ui_folder_search.rs`,
//! `ui_folder_search_open.rs`): the shared [`Harness`] over a small folder with known matches,
//! typing in the search field, waiting for a search to end (a frame at a time, no sleeping),
//! reading the results as lines of text, and clicking their rows.

use std::path::{Path, PathBuf};

use agg_gui::widgets::menu::{menu_row_name, MenuItem};
use agg_gui::{find_widget_by_type, Key, Modifiers, MouseButton, Size};
use notewell_core::samples::demo_platform;
use notewell_core::ui::folder_search_results::SearchResults;
use notewell_core::ui::folder_search_state::ResultRow;
use notewell_core::ui::folder_tree::FolderTree;
use notewell_core::{MemoryPlatform, Workspace};

use super::{command, Harness};

/// The folder in the sidebar.
pub const ROOT: &str = "/work";

/// Its files. "needle" (in any case) is in three of them.
const FILES: [(&str, &str); 5] = [
    (
        "docs/deep/notes.txt",
        "one\ntwo\na needle in hay\nNeedle again\n",
    ),
    ("src/main.rs", "fn main() {\n    let needle = 1;\n}\n"),
    ("guide.md", "# Guide\n\nThe needle here.\n"),
    ("out/log.txt", "buried\n"),
    (".gitignore", "out/\n"),
];

pub struct Search {
    pub h: Harness,
}

impl Search {
    pub fn new(size: Size) -> Search {
        Search::with_files(size, |_| {})
    }

    /// The folder with what `add` puts in it as well.
    pub fn with_files(size: Size, add: impl FnOnce(&MemoryPlatform)) -> Search {
        let platform = MemoryPlatform::new();
        for (path, text) in FILES {
            platform.insert_file(format!("{ROOT}/{path}"), text);
        }
        add(&platform);
        let mut workspace = Workspace::new();
        workspace.set_sidebar_root(Some(PathBuf::from(ROOT)));
        Search {
            h: Harness::with_workspace(size, platform, Some(workspace)),
        }
    }

    /// Notewell's own sources, the web demo's folder.
    pub fn over_the_samples(size: Size) -> Search {
        Search {
            h: Harness::with_workspace(size, demo_platform(), None),
        }
    }

    pub fn settle(&mut self) {
        self.h.settle();
    }

    /// Frames until no search is due or runs. A search still waiting for the pause after a
    /// keystroke never ends this way: press Enter or move the clock first.
    pub fn finish(&mut self) {
        for _ in 0..10_000 {
            self.h.app.layout(self.h.size);
            if !self.h.state.folder_search_busy() {
                return self.settle();
            }
        }
        panic!("the search does not end");
    }

    pub fn press(&mut self, key: Key) {
        let mods = Modifiers::default();
        self.h.app.on_key_down(key.clone(), mods);
        self.h.app.on_key_up(key, mods);
        self.settle();
    }

    pub fn press_command_shift(&mut self, c: char) {
        let mods = command(true);
        self.h.app.on_key_down(Key::Char(c), mods);
        self.h.app.on_key_up(Key::Char(c), mods);
        self.settle();
    }

    pub fn type_text(&mut self, text: &str) {
        for c in text.chars() {
            self.press(Key::Char(c));
        }
    }

    /// Click the field (which selects what it holds), type `query` over it, press Enter and
    /// wait for the search to end.
    pub fn search(&mut self, query: &str) {
        self.click_named("folder-search-query");
        self.command_a();
        self.type_text(query);
        self.press(Key::Enter);
        self.finish();
    }

    fn command_a(&mut self) {
        self.h.command_key(Key::Char('a'), false);
    }

    pub fn click_named(&mut self, name: &str) {
        self.h.click_named(name);
    }

    pub fn has(&self, name: &str) -> bool {
        self.h.has(name)
    }

    pub fn query(&self) -> String {
        self.h.state.folder_search_query_cell().borrow().clone()
    }

    pub fn status(&self) -> String {
        self.h.state.folder_search_status().0
    }

    /// The rows of the results: "folder/name: matches" for a file, "line: preview" for a match.
    pub fn listed(&self) -> Vec<String> {
        self.h.state.with_search_results(|results| {
            let line = |row: &ResultRow| match *row {
                ResultRow::File(file) => {
                    let file = &results.files()[file];
                    let folder = file.folder.replace('\\', "/");
                    let slash = if folder.is_empty() { "" } else { "/" };
                    let matches = file.found.matches.len();
                    format!("{folder}{slash}{}: {matches}", file.name)
                }
                ResultRow::Match(file, index) => {
                    let found = &results.files()[file].found.matches[index];
                    format!("{}: {}", found.line + 1, found.preview.text)
                }
            };
            results.rows().iter().map(line).collect()
        })
    }

    pub fn results(&self) -> &SearchResults {
        self.h.widget("SearchResults")
    }

    /// Shell coordinates of the middle of `row`.
    pub fn row_point(&self, row: ResultRow) -> (f64, f64) {
        let index = self
            .h
            .state
            .with_search_results(|r| r.rows().iter().position(|at| *at == row))
            .unwrap_or_else(|| panic!("{row:?} is not listed"));
        let center = self.results().row_center(index);
        let list = self.h.rect("search-results");
        self.h.shell(list.x + center.x, list.y + center.y)
    }

    pub fn click_row_with(&mut self, row: ResultRow, button: MouseButton) {
        let (x, y) = self.row_point(row);
        self.h.click_at(x, y, button);
    }

    pub fn click_row(&mut self, row: ResultRow) {
        self.click_row_with(row, MouseButton::Left);
    }

    pub fn double_click_row(&mut self, row: ResultRow) {
        let (x, y) = self.row_point(row);
        let (left, mods) = (MouseButton::Left, Modifiers::default());
        self.h.app.on_mouse_move(x, y);
        for clicks in 1..=2 {
            self.h.app.on_mouse_down_clicks(x, y, left, mods, clicks);
            self.h.app.on_mouse_up(x, y, left, mods);
        }
        self.settle();
    }

    pub fn tree_rows(&self) -> Vec<PathBuf> {
        self.h.widget::<FolderTree>("FolderTree").row_paths()
    }

    /// Click the tree row of `relative` (a path below [`ROOT`]) with `button`.
    pub fn click_tree_with(&mut self, relative: &str, button: MouseButton) {
        let path = Path::new(ROOT).join(relative);
        let center = self
            .h
            .widget::<FolderTree>("FolderTree")
            .row_center(&path)
            .unwrap_or_else(|| panic!("{relative} is not in the tree"));
        let tree = self.h.rect("folder-tree");
        let (x, y) = self.h.shell(tree.x + center.x, tree.y + center.y);
        self.h.click_at(x, y, button);
    }

    pub fn click_tree(&mut self, relative: &str) {
        self.click_tree_with(relative, MouseButton::Left);
    }

    /// The middle, in shell coordinates, of the entry `label` of the menu open in the widget of
    /// `type_name` named `name`.
    pub fn menu_point(&self, type_name: &str, name: &str, label: &str) -> (f64, f64) {
        let host = find_widget_by_type(self.h.app.root(), type_name).expect("the menu's host");
        let mut out = Vec::new();
        host.find_named_targets(&menu_row_name(&MenuItem::action(label, "")), &mut out);
        let row = out
            .first()
            .unwrap_or_else(|| panic!("no entry {label}"))
            .rect_local;
        let at = self.h.rect(name);
        self.h.shell(
            at.x + row.x + row.width / 2.0,
            at.y + row.y + row.height / 2.0,
        )
    }

    /// Click the entry `label` of the menu open in the widget of `type_name` named `name`.
    pub fn choose(&mut self, type_name: &str, name: &str, label: &str) {
        let (x, y) = self.menu_point(type_name, name, label);
        self.h.click_at(x, y, MouseButton::Left);
    }

    /// The active tab's name and whether it is the preview.
    pub fn active_tab(&self) -> (String, bool) {
        let ws = self.h.state.workspace().borrow();
        let doc = ws.active_document().expect("a tab");
        (doc.name().to_owned(), doc.preview)
    }

    /// The active document's selection as `(anchor, caret)`.
    pub fn selection(&self) -> (usize, usize) {
        let ws = self.h.state.workspace().borrow();
        let edit = ws.active_document().expect("a tab").edit_state();
        let st = edit.borrow();
        (st.anchor, st.cursor)
    }

    pub fn select(&mut self, anchor: usize, caret: usize) {
        {
            let ws = self.h.state.workspace().borrow();
            let edit = ws.active_document().expect("a tab").edit_state();
            let mut st = edit.borrow_mut();
            (st.anchor, st.cursor) = (anchor, caret);
        }
        self.settle();
    }

    pub fn selected_text(&self) -> String {
        let (a, b) = self.selection();
        self.h.active_text()[a.min(b)..a.max(b)].to_owned()
    }

    /// Replace the active document's text, as an edit would.
    pub fn set_text(&mut self, text: &str) {
        {
            let mut ws = self.h.state.workspace().borrow_mut();
            let doc = ws.active_document_mut().expect("a tab");
            doc.set_text(text.to_owned());
        }
        self.settle();
    }
}
