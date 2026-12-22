//! The ways into the search in the sidebar's files, and the folder it covers: Ctrl+Shift+F
//! (Cmd+Shift+F on macOS) with the sidebar hidden, with text selected in the editor and with no
//! folder open; "Find in Folder..." from a folder row and from the header, the limit it shows
//! and removing it; and another folder becoming the sidebar's root. The search itself is in
//! `ui_folder_search.rs`.

mod common;

use std::path::{Path, PathBuf};

use agg_gui::{platform::override_platform_for_thread, Key, Modifiers, MouseButton};
use common::search::{Search, ROOT};
use common::DESKTOP;
use notewell_core::ui::folder_search_state::ResultRow;
use notewell_core::ui::folder_tree_menu::FIND_LABEL;
use notewell_core::ui::handle_shortcut;

/// "Find in Folder..." from the tree row of `relative`.
fn find_in(s: &mut Search, relative: &str) {
    s.click_tree_with(relative, MouseButton::Right);
    s.choose("FolderTree", "folder-tree", FIND_LABEL);
}

#[test]
fn the_shortcut_shows_a_hidden_sidebar_and_focuses_the_field() {
    let mut s = Search::new(DESKTOP);
    s.h.state.toggle_sidebar();
    s.settle();
    assert!(!s.has("folder-search-query"));
    s.press_command_shift('F');
    assert!(s.has("folder-search-query"));
    s.type_text("needle");
    assert_eq!(s.query(), "needle");
    assert!(!s.h.state.find_open(), "not the find bar");
}

#[test]
fn the_shortcut_searches_for_the_selection_and_selects_the_query() {
    let mut s = Search::new(DESKTOP);
    s.h.open(&[&format!("{ROOT}/docs/deep/notes.txt")]);
    s.select(10, 16);
    s.press_command_shift('f');
    s.finish();
    assert_eq!(s.query(), "needle");
    assert_eq!(s.status(), "4 matches in 3 files", "at once");
    s.type_text("two");
    assert_eq!(s.query(), "two", "typed over the selected query");
    // Again with the keyboard already in the field, and more than one line selected.
    s.select(0, 7);
    s.press_command_shift('f');
    s.type_text("hay");
    assert_eq!(s.query(), "hay");
}

#[test]
fn the_shortcut_on_a_match_opened_from_the_results_keeps_the_search() {
    let mut s = Search::new(DESKTOP);
    s.search("needle");
    s.click_named("folder-search-regex");
    s.search("needle|hay");
    let before = s.listed();
    s.click_row(ResultRow::Match(0, 2));
    assert_eq!(s.selected_text(), "Needle");
    s.press_command_shift('f');
    assert_eq!(s.query(), "needle|hay");
    assert_eq!(s.listed(), before);
    assert!(!s.h.state.folder_search_busy(), "nothing searched again");
    assert_eq!(s.h.state.selected_result(), Some(ResultRow::Match(0, 2)));
    s.type_text("two");
    assert_eq!(s.query(), "two", "the query was selected");
    // Another selection of the user's own is a new query, the same words elsewhere too.
    s.search("needle|hay");
    s.click_row(ResultRow::Match(0, 2));
    s.select(10, 16);
    s.press_command_shift('f');
    assert_eq!(s.query(), "needle");
    // With the query cleared there is no search to keep.
    s.click_row(ResultRow::Match(0, 1));
    s.h.state.clear_folder_search();
    s.press_command_shift('f');
    assert_eq!(s.query(), "Needle");
}

#[test]
fn a_selection_is_searched_for_as_it_is_written_with_regex_on() {
    let mut s = Search::with_files(DESKTOP, |p| {
        p.insert_file(format!("{ROOT}/call.txt"), "f(a.b)\nfaxb\n");
    });
    s.h.open(&[&format!("{ROOT}/call.txt")]);
    s.search("x");
    s.click_named("folder-search-regex");
    s.select(0, 6);
    s.press_command_shift('f');
    s.finish();
    assert_eq!(s.query(), r"f\(a\.b\)");
    assert_eq!(s.listed(), ["call.txt: 1", "1: f(a.b)"]);
}

#[test]
fn without_a_folder_the_status_bar_says_to_open_one() {
    let mut s = Search::new(DESKTOP);
    s.h.state.workspace().borrow_mut().set_sidebar_root(None);
    s.settle();
    s.press_command_shift('f');
    assert_eq!(s.h.state.message(), "Open a folder to search in its files");
    assert!(!s.has("sidebar"));
}

#[test]
fn the_find_and_replace_shortcuts_are_as_before() {
    let mut s = Search::new(DESKTOP);
    s.h.open(&[&format!("{ROOT}/guide.md")]);
    s.h.command_key(Key::Char('f'), false);
    assert!(s.h.state.find_open() && !s.h.state.find_replace_mode());
    s.h.state.close_find();
    let _mac = override_platform_for_thread(agg_gui::Platform::MacOS);
    let mods = Modifiers {
        meta: true,
        alt: true,
        ..Modifiers::default()
    };
    assert!(handle_shortcut(&s.h.state, &Key::Char('f'), mods));
    assert!(s.h.state.find_replace_mode(), "Cmd+Option+F replaces");
    s.h.state.close_find();
    let mods = Modifiers {
        meta: true,
        shift: true,
        ..Modifiers::default()
    };
    assert!(handle_shortcut(&s.h.state, &Key::Char('f'), mods));
    assert!(!s.h.state.find_open(), "Cmd+Shift+F is the sidebar's");
}

#[test]
fn find_in_folder_limits_the_search_until_the_limit_is_removed() {
    let mut s = Search::new(DESKTOP);
    s.click_tree("docs");
    find_in(&mut s, "docs/deep");
    let limit = |s: &Search| {
        s.h.state
            .folder_search_limit()
            .map(|l| l.replace('\\', "/"))
    };
    assert_eq!(limit(&s).as_deref(), Some("docs/deep"));
    assert!(s.has("folder-search-limit") && s.has("folder-tree"));
    s.type_text("needle");
    s.press(Key::Enter);
    s.finish();
    assert_eq!(
        s.listed()[0],
        "docs/deep/notes.txt: 2",
        "the folder is still shown from the sidebar's root"
    );
    assert_eq!(s.status(), "2 matches in 1 file");
    s.click_named("folder-search-clear-limit");
    s.finish();
    assert_eq!(limit(&s), None);
    assert!(!s.has("folder-search-limit"));
    assert_eq!(s.status(), "4 matches in 3 files");
}

#[test]
fn find_in_folder_from_the_header_searches_everything() {
    let mut s = Search::new(DESKTOP);
    find_in(&mut s, "src");
    assert!(s.has("folder-search-limit"));
    s.h.click_named_with("sidebar-header", MouseButton::Right);
    s.choose("SidebarHeader", "sidebar-header", FIND_LABEL);
    assert!(!s.has("folder-search-limit"));
    s.type_text("ne");
    assert_eq!(s.query(), "ne", "the field has the keyboard");
}

#[test]
fn another_sidebar_folder_restarts_the_search_there() {
    let mut s = Search::new(DESKTOP);
    find_in(&mut s, "src");
    s.search("needle");
    assert_eq!(s.status(), "1 match in 1 file");
    s.h.state.set_sidebar_root(Path::new(ROOT).join("docs"));
    s.finish();
    assert_eq!(s.h.state.folder_search_limit(), None, "not in the new root");
    assert_eq!(s.listed()[0], "deep/notes.txt: 2");
    assert_eq!(s.status(), "2 matches in 1 file");
    s.h.state.set_sidebar_root(PathBuf::from("/nowhere"));
    s.finish();
    assert!(s.listed().is_empty());
}

#[test]
fn a_limit_inside_a_new_root_stays() {
    let mut s = Search::new(DESKTOP);
    s.click_tree("docs");
    find_in(&mut s, "docs/deep");
    s.h.state.set_sidebar_root(Path::new(ROOT).join("docs"));
    s.settle();
    assert_eq!(s.h.state.folder_search_limit().as_deref(), Some("deep"));
}
