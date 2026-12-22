//! Searching the files of the folder sidebar from its search field, driven by real keys, clicks
//! and the wheel through the `App` (`common/mod.rs`): what the field, the option toggles, the
//! status line and the results show, what a click and the keys do, and where the match is
//! selected when the file's text has changed since. `ui_folder_search_open.rs` covers the ways
//! in: Ctrl+Shift+F, "Find in Folder..." and a changed sidebar root.
//!
//! The delay after a keystroke runs on agg-gui's clock, which `a_pause_in_typing_searches`
//! stops and moves on; every other test presses Enter.
//!
//! `NOTEWELL_SNAPSHOT_DIR=dir cargo test --test ui_folder_search` writes `folder-search-*.png`.

mod common;

use std::path::PathBuf;
use std::time::Duration;

use agg_gui::frame_policy::{LayoutTracker, TickMode};
use agg_gui::{clock, Framebuffer, GfxCtx, Key, Modifiers, MouseButton, ThemePreference};
use common::search::{Search, ROOT};
use common::{DESKTOP, NARROW};
use notewell_core::ui::folder_search_state::{ResultRow, SEARCH_DELAY};
use notewell_core::ui::folder_tree::ROW_HEIGHT;
use notewell_core::MarkdownView;

use ResultRow::{File, Match};

#[test]
fn typing_finds_matches_in_files_never_expanded_and_clearing_brings_the_tree_back() {
    let mut s = Search::new(DESKTOP);
    // One folder open, so there is an expansion to come back to.
    s.click_tree("src");
    let rows = s.tree_rows();
    assert!(rows.contains(&PathBuf::from(format!("{ROOT}/src/main.rs"))));
    s.click_named("folder-search-query");
    s.type_text("needle");
    s.press(Key::Enter);
    assert_eq!(
        s.listed(),
        [
            "docs/deep/notes.txt: 2",
            "3: a needle in hay",
            "4: Needle again",
            "src/main.rs: 1",
            "2: let needle = 1;",
            "guide.md: 1",
            "3: The needle here.",
        ],
        "the tree's order, folders first"
    );
    assert_eq!(s.status(), "4 matches in 3 files");
    assert!(!s.has("folder-tree"), "the results take the tree's place");
    s.click_named("folder-search-clear");
    assert!(s.has("folder-tree") && !s.has("search-results"));
    assert_eq!(s.tree_rows(), rows, "expanded as before");
    assert!(s.h.app.focused_is_text_input(), "still in the field");
    s.type_text("x");
    assert_eq!(s.query(), "x");
}

#[test]
fn the_tree_keeps_its_scroll_position_under_the_results() {
    let mut s = Search::with_files(DESKTOP, |p| {
        for i in 0..100 {
            p.insert_file(format!("{ROOT}/many{i:03}.txt"), "x\n");
        }
    });
    for _ in 0..8 {
        s.h.wheel_over("sidebar", -1.0, Modifiers::default());
    }
    let at = s.h.rect("folder-tree").y;
    s.search("needle");
    s.press(Key::Escape);
    assert_eq!(s.h.rect("folder-tree").y, at);
}

#[test]
fn a_pause_in_typing_searches() {
    let _clock = clock::scoped_virtual(None);
    let mut s = Search::new(DESKTOP);
    s.click_named("folder-search-query");
    s.type_text("needl");
    clock::advance(SEARCH_DELAY - Duration::from_millis(1));
    s.settle();
    assert_eq!(s.status(), "Searching...");
    assert!(s.listed().is_empty(), "not before the pause is over");
    s.type_text("e");
    let due = s.h.app.next_draw_deadline().expect("a frame is asked for");
    assert!(due <= clock::now() + SEARCH_DELAY);
    clock::advance(Duration::from_millis(2));
    s.settle();
    assert!(s.listed().is_empty(), "each keystroke starts it over");
    clock::advance(SEARCH_DELAY);
    assert!(
        s.h.app.wants_draw(),
        "the pause being over asks for a frame"
    );
    s.finish();
    assert_eq!(s.status(), "4 matches in 3 files");
}

/// The harness lays out every frame; a shell does so only when something asks (`frame_policy`).
/// The search must get all the frames it needs that way, and none once it is done.
#[test]
fn a_shell_that_draws_only_when_asked_finishes_the_search_and_then_rests() {
    let _clock = clock::scoped_virtual(None);
    let mut s = Search::with_files(DESKTOP, |p| {
        for i in 0..300 {
            p.insert_file(format!("{ROOT}/pad{i:03}.txt"), "a needle\n".repeat(300));
        }
    });
    s.click_named("folder-search-query");
    let mut shell = LayoutTracker::new();
    let mut rest = |s: &mut Search| {
        for frames in 0..10_000 {
            let size = s.h.size;
            let painted = shell.tick(&mut s.h.app, size, TickMode::Reactive, |app| {
                let mut fb = Framebuffer::new(size.width as u32, size.height as u32);
                app.paint(&mut GfxCtx::new(&mut fb));
            });
            if !painted {
                return frames;
            }
        }
        panic!("it never rests");
    };
    for c in "needle".chars() {
        s.h.app.on_key_down(Key::Char(c), Modifiers::default());
        s.h.app.on_key_up(Key::Char(c), Modifiers::default());
    }
    rest(&mut s);
    assert_eq!(
        s.status(),
        "Searching...",
        "resting until the pause is over"
    );
    clock::advance(SEARCH_DELAY);
    assert!(rest(&mut s) >= 1);
    // Four in the three usual files, then 300 in each of the others up to the limit.
    assert_eq!(
        s.status(),
        "5000 matches in 20 files, first 5000 matches shown"
    );
    assert!(!s.h.state.folder_search_busy());
}

#[test]
fn the_old_results_stay_until_the_new_search_has_some() {
    let _clock = clock::scoped_virtual(None);
    let mut s = Search::new(DESKTOP);
    s.search("needle");
    let before = s.listed();
    s.type_text(" in");
    s.settle();
    assert_eq!(s.listed(), before, "the last search's");
    clock::advance(SEARCH_DELAY);
    s.finish();
    assert_eq!(s.listed(), ["docs/deep/notes.txt: 1", "3: a needle in hay"]);
}

#[test]
fn a_click_selects_the_match_in_a_preview_tab_and_a_double_click_pins_it() {
    let mut s = Search::new(DESKTOP);
    s.search("needle");
    s.click_row(Match(0, 1));
    assert_eq!(s.active_tab(), ("notes.txt".into(), true));
    assert_eq!(s.selected_text(), "Needle");
    assert_eq!(s.selection(), (24, 30), "anchor at the start");
    assert!(
        s.h.app.focused_is_text_input(),
        "the editor has the keyboard"
    );
    s.click_row(Match(1, 0));
    assert_eq!(s.active_tab(), ("main.rs".into(), true));
    assert_eq!(s.h.state.workspace().borrow().documents().len(), 1);
    s.double_click_row(Match(1, 0));
    assert_eq!(s.active_tab(), ("main.rs".into(), false), "pinned");
    assert_eq!(s.selected_text(), "needle");
}

#[test]
fn a_match_far_down_is_scrolled_into_view() {
    let mut s = Search::with_files(DESKTOP, |p| {
        p.insert_file(
            format!("{ROOT}/long.txt"),
            format!("{}far down\n", "line\n".repeat(500)),
        );
    });
    s.search("far down");
    s.click_row(Match(0, 0));
    assert_eq!(s.selected_text(), "far down");
    let editor = s.h.widget::<agg_gui::TextArea>("TextArea");
    assert!(editor.scroll_offset() > 1000.0);
}

#[test]
fn unsaved_text_is_searched_in_place_of_the_file() {
    let mut s = Search::new(DESKTOP);
    s.h.open(&[&format!("{ROOT}/src/main.rs")]);
    s.h.append_to_active("// brand new words\n");
    s.settle();
    s.search("brand new");
    assert_eq!(
        s.listed(),
        ["src/main.rs: 1", "4: // brand new words"],
        "found though not saved"
    );
    s.click_row(Match(0, 0));
    assert_eq!(s.selected_text(), "brand new");
}

#[test]
fn a_result_gone_stale_goes_to_the_nearest_place_that_still_fits() {
    let mut s = Search::new(DESKTOP);
    s.search("needle");
    s.click_row(Match(1, 0));
    let go = |s: &mut Search, text: &str| {
        s.set_text(text);
        s.click_row(Match(1, 0));
        (s.selection(), s.selected_text())
    };
    let same_line = go(&mut s, "fn main() {\n    let mut needle = 1;\n}\n");
    assert_eq!(same_line, ((24, 30), "needle".into()));
    let nearest = go(&mut s, "// é\n\n\n\nfn needle() {}\n");
    assert_eq!(nearest.1, "needle");
    assert_eq!(go(&mut s, "one\ntwo\nthree\n"), ((4, 4), String::new()));
    assert_eq!(go(&mut s, "é"), ((0, 0), String::new()));
    assert_eq!(go(&mut s, ""), ((0, 0), String::new()));
}

#[test]
fn a_file_that_is_gone_is_said_in_the_status_bar() {
    let mut s = Search::new(DESKTOP);
    s.search("needle");
    s.h.platform.remove_file(format!("{ROOT}/src/main.rs"));
    s.click_row(Match(1, 0));
    let message = s.h.state.message();
    assert!(message.starts_with("Could not open "), "{message}");
    assert!(s.h.state.workspace().borrow().documents().is_empty());
}

#[test]
fn the_toggles_search_again_at_once() {
    let mut s = Search::new(DESKTOP);
    s.search("needle");
    s.click_named("folder-search-match-case");
    s.finish();
    assert_eq!(s.status(), "3 matches in 3 files", "not Needle");
    assert!(s.h.app.focused_is_text_input(), "back in the field");
    s.click_named("folder-search-match-case");
    s.search("need");
    assert_eq!(s.status(), "4 matches in 3 files");
    s.click_named("folder-search-whole-word");
    s.finish();
    assert_eq!(s.status(), "No results (ignored files not searched)");
    s.click_named("folder-search-whole-word");
    s.click_named("folder-search-regex");
    s.search("^a n\\w+");
    assert_eq!(s.listed(), ["docs/deep/notes.txt: 1", "3: a needle in hay"]);
    let find = s.h.state.find_options();
    assert!(!find.regex, "the find bar's options are its own");
}

#[test]
fn ignored_files_are_searched_when_asked_for() {
    let mut s = Search::new(DESKTOP);
    s.search("buried");
    assert_eq!(s.status(), "No results (ignored files not searched)");
    s.click_named("folder-search-ignored");
    s.finish();
    assert_eq!(s.listed(), ["out/log.txt: 1", "1: buried"]);
    assert_eq!(s.status(), "1 match in 1 file");
    s.search("nowhere at all");
    assert_eq!(s.status(), "No results", "they were searched");
}

#[test]
fn a_bad_regex_says_what_is_wrong_and_clears_the_results() {
    let mut s = Search::new(DESKTOP);
    s.search("needle");
    s.click_named("folder-search-regex");
    s.search("nee(");
    let (text, error) = s.h.state.folder_search_status();
    assert!(error && text.starts_with("Invalid regex: "), "{text}");
    assert!(s.listed().is_empty());
    s.h.snapshot("folder-search-regex-error");
    s.search("nee(d)");
    assert_eq!(s.status(), "4 matches in 3 files");
}

#[test]
fn files_that_cannot_be_searched_are_counted() {
    let mut s = Search::new(DESKTOP);
    s.h.platform
        .fail_reads(format!("{ROOT}/guide.md"), std::io::ErrorKind::Other);
    s.search("needle");
    assert_eq!(
        s.status(),
        "3 matches in 2 files, 1 file too large or unreadable skipped"
    );
}

#[test]
fn the_keys_walk_the_results() {
    let mut s = Search::new(DESKTOP);
    s.search("needle");
    s.press(Key::ArrowDown);
    assert_eq!(s.h.state.selected_result(), Some(Match(0, 0)));
    assert_eq!(s.active_tab().0, "notes.txt", "shown while walking");
    assert!(
        !s.h.app.focused_is_text_input(),
        "the results keep the keys"
    );
    s.press(Key::ArrowDown);
    assert_eq!(s.selection(), (24, 30));
    s.press(Key::ArrowDown);
    assert_eq!(s.h.state.selected_result(), Some(File(1)));
    s.press(Key::ArrowDown);
    assert_eq!(s.active_tab(), ("main.rs".into(), true));
    s.press(Key::ArrowLeft);
    assert_eq!(s.h.state.selected_result(), Some(File(1)), "to its file");
    s.press(Key::ArrowLeft);
    assert_eq!(s.listed().len(), 6, "collapsed");
    s.press(Key::ArrowRight);
    assert_eq!(s.listed().len(), 7, "expanded");
    s.press(Key::ArrowRight);
    assert_eq!(s.h.state.selected_result(), Some(Match(1, 0)));
    s.press(Key::ArrowUp);
    s.press(Key::Enter);
    assert_eq!(s.listed().len(), 6, "Enter collapses a file");
    s.press(Key::ArrowUp);
    assert_eq!(s.selected_text(), "Needle");
    s.press(Key::Escape);
    assert!(s.h.app.focused_is_text_input(), "back in the field");
    s.press(Key::ArrowDown);
    assert_eq!(s.h.state.selected_result(), Some(Match(0, 1)), "kept");
    s.press(Key::Enter);
    assert!(s.h.app.focused_is_text_input());
    s.press(Key::Char('Z'));
    assert!(s.h.active_text().contains("\nZ again"), "typed over it");
}

/// The results of "needle" show, and the query is now "far down", not searched for yet.
fn with_a_new_query_typed() -> Search {
    let mut s = Search::with_files(DESKTOP, |p| {
        p.insert_file(
            format!("{ROOT}/long.txt"),
            format!("{}far down\n", "line\n".repeat(500)),
        );
    });
    s.search("needle");
    s.h.command_key(Key::Char('a'), false);
    s.type_text("far down");
    assert_eq!(s.query(), "far down");
    assert!(s.h.state.folder_search_busy());
    assert_eq!(s.listed().len(), 7, "the old results");
    s
}

fn nothing_opened(s: &Search) -> bool {
    s.h.state.workspace().borrow().documents().is_empty()
}

#[test]
fn down_with_old_results_searches_and_goes_to_the_new_ones() {
    let _clock = clock::scoped_virtual(None);
    let mut s = with_a_new_query_typed();
    s.h.app.on_key_down(Key::ArrowDown, Modifiers::default());
    assert!(nothing_opened(&s), "not an old match");
    s.finish();
    assert_eq!(s.listed(), ["long.txt: 1", "501: far down"]);
    assert_eq!(s.h.state.selected_result(), Some(Match(0, 0)));
    assert_eq!(s.active_tab(), ("long.txt".into(), true));
    assert_eq!(s.selected_text(), "far down");
    let editor = s.h.widget::<agg_gui::TextArea>("TextArea");
    assert!(editor.scroll_offset() > 1000.0, "scrolled to it");
    assert!(
        !s.h.app.focused_is_text_input(),
        "the results have the keys"
    );
    s.press(Key::ArrowUp);
    assert_eq!(s.h.state.selected_result(), Some(File(0)));
}

#[test]
fn enter_with_old_results_only_searches() {
    let _clock = clock::scoped_virtual(None);
    let mut s = with_a_new_query_typed();
    s.press(Key::Enter);
    s.finish();
    assert_eq!(s.listed(), ["long.txt: 1", "501: far down"]);
    assert!(nothing_opened(&s));
    assert!(s.h.app.focused_is_text_input());
}

#[test]
fn down_waits_no_longer_after_typing_escape_or_a_click_elsewhere() {
    let _clock = clock::scoped_virtual(None);
    let mods = Modifiers::default();
    let finished = |mut s: Search| {
        clock::advance(SEARCH_DELAY);
        s.finish();
        assert!(nothing_opened(&s));
        assert_eq!(s.h.state.selected_result(), None);
        s
    };
    // Typing: the shorter query finds the same line, in its own time.
    let mut s = with_a_new_query_typed();
    s.h.app.on_key_down(Key::ArrowDown, mods);
    s.h.app.on_key_down(Key::Backspace, mods);
    let s = finished(s);
    assert_eq!(s.listed(), ["long.txt: 1", "501: far down"]);
    assert!(s.h.app.focused_is_text_input());

    let mut s = with_a_new_query_typed();
    s.h.app.on_key_down(Key::ArrowDown, mods);
    s.h.app.on_key_down(Key::Escape, mods);
    assert_eq!(finished(s).query(), "");

    // A click into the editor area, and one back into the field.
    let mut s = with_a_new_query_typed();
    let middle = |s: &Search, name: &str| {
        let r = s.h.rect(name);
        s.h.shell(r.x + r.width / 2.0, r.y + r.height / 2.0)
    };
    let (away, field) = (middle(&s, "editor-area"), middle(&s, "folder-search-query"));
    s.h.app.on_key_down(Key::ArrowDown, mods);
    for (x, y) in [away, field] {
        let left = MouseButton::Left;
        s.h.app.on_mouse_move(x, y);
        s.h.app.on_mouse_down_clicks(x, y, left, mods, 1);
        s.h.app.on_mouse_up(x, y, left, mods);
    }
    let s = finished(s);
    assert_eq!(s.listed(), ["long.txt: 1", "501: far down"]);
    assert!(s.h.app.focused_is_text_input());
}

#[test]
fn down_with_nothing_found_stays_in_the_field() {
    let _clock = clock::scoped_virtual(None);
    let mut s = Search::new(DESKTOP);
    s.search("needle");
    s.type_text(" that is nowhere");
    s.press(Key::ArrowDown);
    s.finish();
    assert!(s.listed().is_empty() && nothing_opened(&s));
    s.search("needle");
    assert!(
        nothing_opened(&s),
        "the wish is not kept for a later search"
    );
    assert!(s.h.app.focused_is_text_input());
}

#[test]
fn escape_clears_the_query_then_goes_to_the_editor() {
    let mut s = Search::new(DESKTOP);
    s.h.open(&[&format!("{ROOT}/src/main.rs")]);
    s.search("needle");
    s.press(Key::Escape);
    assert_eq!(s.query(), "");
    s.press(Key::Escape);
    s.press(Key::Char('Q'));
    assert_eq!(s.query(), "");
    assert!(s.h.active_text().contains('Q'));
}

#[test]
fn a_click_on_a_file_collapses_it_and_keeps_the_keyboard_there() {
    let mut s = Search::new(DESKTOP);
    s.search("needle");
    s.click_row(File(0));
    assert_eq!(
        s.listed()[..2],
        ["docs/deep/notes.txt: 2", "src/main.rs: 1"]
    );
    assert!(s.h.state.workspace().borrow().documents().is_empty());
    s.press(Key::ArrowRight);
    assert_eq!(s.listed().len(), 7);
}

#[test]
fn hiding_and_showing_the_sidebar_keeps_the_results() {
    let mut s = Search::new(DESKTOP);
    s.search("needle");
    s.click_row(File(0));
    let before = s.listed();
    s.h.state.toggle_sidebar();
    s.settle();
    assert!(!s.has("search-results"));
    s.h.state.toggle_sidebar();
    s.settle();
    assert!(s.has("search-results") && !s.has("folder-tree"));
    assert_eq!(s.listed(), before, "collapsed as before too");
    assert_eq!(s.status(), "4 matches in 3 files");
}

#[test]
fn a_rendered_markdown_tab_shows_its_source_with_the_match() {
    let mut s = Search::new(DESKTOP);
    s.h.open(&[&format!("{ROOT}/guide.md")]);
    s.h.state.set_markdown_view(MarkdownView::Rendered);
    s.search("needle");
    s.click_row(Match(2, 0));
    let view = {
        let ws = s.h.state.workspace().borrow();
        ws.active_document().expect("a tab").markdown_view
    };
    assert_eq!(view, MarkdownView::Split);
    assert_eq!(s.selected_text(), "needle");
}

#[test]
fn thousands_of_matches_paint_only_the_rows_in_view() {
    let mut s = Search::with_files(DESKTOP, |p| {
        p.insert_file(format!("{ROOT}/many.txt"), "pin pin pin\n".repeat(4000));
    });
    s.search("pin");
    assert_eq!(
        s.status(),
        "5000 matches in 1 file, first 5000 matches shown"
    );
    assert_eq!(s.listed().len(), 5001);
    let most = (DESKTOP.height / ROW_HEIGHT) as usize + 2;
    let painted = s.results().rows_painted();
    assert!((10..=most).contains(&painted), "{painted}");
    // Down past the bottom scrolls the selected row into view.
    s.press(Key::ArrowDown);
    for _ in 0..40 {
        s.press(Key::ArrowDown);
    }
    let (x, y) = s.row_point(Match(0, 40));
    let sidebar = s.h.rect("sidebar");
    assert!(y < DESKTOP.height - sidebar.y, "{y} is in view at {x}");
    assert!(s.results().rows_painted() <= most);
}

#[test]
fn a_narrow_sidebar_holds_the_field_the_toggles_and_the_match() {
    let mut s = Search::with_files(NARROW, |p| {
        let line = format!(
            "{} the needle {}\n",
            "long ".repeat(60),
            "after ".repeat(60)
        );
        p.insert_file(format!("{ROOT}/wide.txt"), line);
    });
    s.search("needle");
    let sidebar = s.h.rect("sidebar");
    for name in [
        "folder-search-query",
        "folder-search-match-case",
        "folder-search-whole-word",
        "folder-search-regex",
        "folder-search-ignored",
        "folder-search-clear",
        "folder-search-status",
        "search-results",
    ] {
        let r = s.h.rect(name);
        assert!(r.width > 0.0 && r.height > 0.0, "{name} {r:?}");
        assert!(r.x >= sidebar.x, "{name}");
        assert!(r.x + r.width <= sidebar.x + sidebar.width + 0.5, "{name}");
    }
}

#[test]
fn a_right_click_on_a_result_opens_the_files_menu() {
    let _clip = agg_gui::clipboard::simulate();
    let mut s = Search::new(DESKTOP);
    s.h.open(&[&format!("{ROOT}/src/main.rs")]);
    s.search("needle");
    s.h.click_named("editor-area");
    for row in [File(0), Match(0, 1)] {
        s.click_row_with(row, MouseButton::Right);
        assert!(s.h.app.focused_is_text_input(), "the editor keeps the keys");
        s.choose("SearchResults", "search-results", "Copy Relative Path");
        let copied = agg_gui::clipboard::get_text().unwrap_or_default();
        assert_eq!(copied.replace('\\', "/"), "docs/deep/notes.txt");
    }
    assert_eq!(s.active_tab().0, "main.rs", "nothing opened");
}

#[test]
fn the_results_look_right_in_both_themes_and_sizes() {
    for size in [DESKTOP, NARROW] {
        for (theme, name) in [
            (ThemePreference::Dark, "dark"),
            (ThemePreference::Light, "light"),
        ] {
            let mut s = Search::over_the_samples(size);
            s.h.state.set_theme_preference(theme);
            s.search("sidebar");
            // Which files match changes with the sources, so not one at a fixed place.
            let file = s.h.state.with_search_results(|results| {
                let mut files = results.files().iter();
                files.position(|f| f.found.matches.len() >= 3)
            });
            s.click_row(Match(file.expect("a file with three matches"), 2));
            s.h.snapshot(&format!("folder-search-{name}"));
            s.press_command_shift('f');
            s.press(Key::ArrowDown);
            s.press(Key::ArrowDown);
            s.h.snapshot(&format!("folder-search-keys-{name}"));
            s.h.state
                .find_in_folder(&notewell_core::samples::demo_path("notewell-core/src/ui"));
            s.finish();
            s.h.snapshot(&format!("folder-search-limit-{name}"));
            s.press(Key::Escape);
            s.h.state.clear_folder_search_limit();
            s.h.app.on_mouse_move(600.0, 300.0);
            s.settle();
            s.h.snapshot(&format!("folder-search-empty-{name}"));
        }
    }
}
