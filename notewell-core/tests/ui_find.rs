//! Headless UI tests of Find / Replace and Go to line: the real widget tree (`build_app`) at
//! 1280×800 over the sample folder plus a few small files with known matches, driven with
//! keys and clicks through the same `App` entry points the shells use. A file with more matches
//! than the bar counts in a frame shows the count growing ("+") until it settles, and Find
//! next and previous walk it without a list of the matches.
//!
//! `NOTEWELL_SNAPSHOT_DIR=dir cargo test --test ui_find` also writes `find-1280x800.png`.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use agg_gui::{
    find_widget_by_type, find_widget_screen_rect, App, Framebuffer, GfxCtx, Key, Modifiers,
    MouseButton, Size, TextArea, ThemePreference, Widget,
};
use notewell_core::samples::{demo_path, demo_platform, DEMO_ROOT};
use notewell_core::{
    build_app, install_theme_and_fonts, AppState, MarkdownView, MemoryPlatform, Platform, Workspace,
};

const SIZE: Size = Size::new(1280.0, 800.0);
/// Three "alpha"s at bytes 0, 11 and 23.
const ALPHAS: &str = "alpha beta\nalpha gamma\nalpha\n";

/// How many "alpha"s `/test/many.txt` holds, six bytes apart.
const MANY: usize = 100_000;

/// How many `a`s `/test/run.txt` holds.
const RUN: usize = 5001;

struct Harness {
    state: AppState,
    app: App,
}

impl Harness {
    fn new() -> Harness {
        let fonts = install_theme_and_fonts(1.0).expect("bundled fonts load");
        let platform = demo_platform();
        platform.insert_file("/test/alphas.txt", ALPHAS);
        let lines: String = (1..=300).map(|i| format!("line {i}\n")).collect();
        platform.insert_file("/test/long.txt", lines);
        // More matches than the find bar counts in one frame.
        platform.insert_file("/test/many.txt", "alpha ".repeat(MANY));
        // A run of overlapping matches of "aa", longer than the first window Find previous
        // searches.
        platform.insert_file("/test/run.txt", "a".repeat(RUN));
        // Not UTF-8, so it opens read-only.
        platform.insert_file("/test/bad.txt", b"alpha \xff\xfe broken alpha\n".to_vec());
        let platform: Rc<MemoryPlatform> = Rc::new(platform);
        let mut workspace = Workspace::new();
        workspace.set_sidebar_root(Some(PathBuf::from(DEMO_ROOT)));
        // The OS reads as Dark, so the pixels do not depend on the host's theme.
        let state = AppState::with_theme_detector(
            workspace,
            platform as Rc<dyn Platform>,
            fonts,
            Rc::new(|| ThemePreference::Dark),
        );
        let app = build_app(state.clone());
        let mut h = Harness { state, app };
        h.settle();
        h
    }

    fn frame(&mut self) -> Vec<u8> {
        self.app.layout(SIZE);
        let mut fb = Framebuffer::new(SIZE.width as u32, SIZE.height as u32);
        {
            let mut ctx = GfxCtx::new(&mut fb);
            self.app.paint(&mut ctx);
        }
        fb.pixels_flipped()
    }

    fn settle(&mut self) {
        for _ in 0..3 {
            self.frame();
        }
    }

    fn open(&mut self, path: &str) {
        self.state.open_paths(&[PathBuf::from(path)]);
        self.settle();
    }

    fn key(&mut self, key: Key, mods: Modifiers) {
        self.app.on_key_down(key.clone(), mods);
        self.app.on_key_up(key, mods);
        self.settle();
    }

    fn command_key(&mut self, ch: char) {
        let mac = agg_gui::current_platform() == agg_gui::Platform::MacOS;
        let mods = Modifiers {
            ctrl: !mac,
            meta: mac,
            ..Modifiers::default()
        };
        self.key(Key::Char(ch), mods);
    }

    fn replace_shortcut(&mut self) {
        if agg_gui::current_platform() == agg_gui::Platform::MacOS {
            let mods = Modifiers {
                meta: true,
                alt: true,
                ..Modifiers::default()
            };
            self.key(Key::Char('f'), mods);
        } else {
            self.command_key('h');
        }
    }

    fn shift(&mut self, key: Key) {
        let mods = Modifiers {
            shift: true,
            ..Modifiers::default()
        };
        self.key(key, mods);
    }

    fn press(&mut self, key: Key) {
        self.key(key, Modifiers::default());
    }

    fn type_text(&mut self, text: &str) {
        for ch in text.chars() {
            self.press(Key::Char(ch));
        }
    }

    fn click_named(&mut self, name: &str) {
        let r = find_widget_screen_rect(self.app.root(), name)
            .unwrap_or_else(|| panic!("no widget named {name}"));
        let (x, y) = (r.x + r.width / 2.0, SIZE.height - (r.y + r.height / 2.0));
        let mods = Modifiers::default();
        self.app.on_mouse_move(x, y);
        self.app.on_mouse_down(x, y, MouseButton::Left, mods);
        self.app.on_mouse_up(x, y, MouseButton::Left, mods);
        self.settle();
    }

    fn has_named(&self, name: &str) -> bool {
        find_widget_screen_rect(self.app.root(), name).is_some()
    }

    /// The active document's selection as `(anchor, caret)`.
    fn selection(&self) -> (usize, usize) {
        let ws = self.state.workspace().borrow();
        let edit = ws.active_document().expect("a document").edit_state();
        let st = edit.borrow();
        (st.anchor, st.cursor)
    }

    fn select(&self, anchor: usize, caret: usize) {
        let ws = self.state.workspace().borrow();
        let edit = ws.active_document().expect("a document").edit_state();
        let mut st = edit.borrow_mut();
        st.anchor = anchor;
        st.cursor = caret;
    }

    fn text(&self) -> String {
        let ws = self.state.workspace().borrow();
        ws.active_document().expect("a document").text()
    }

    fn status(&self) -> String {
        self.state.find_status().0
    }

    fn query(&self) -> String {
        self.state.find_query_cell().borrow().clone()
    }

    fn editor_scroll(&self) -> f64 {
        find_widget_by_type(self.app.root(), "TextArea")
            .and_then(|w| w.as_any())
            .and_then(|a| a.downcast_ref::<TextArea>())
            .expect("a code editor")
            .scroll_offset()
    }

    fn snapshot(&mut self, name: &str) {
        let Ok(dir) = std::env::var("NOTEWELL_SNAPSHOT_DIR") else {
            return;
        };
        let pixels = self.frame();
        let (w, h) = (SIZE.width as u32, SIZE.height as u32);
        let png = agg_gui::encode_png_rgba_at_density(&pixels, w, h, 1).expect("encodes");
        std::fs::create_dir_all(&dir).expect("snapshot folder");
        std::fs::write(Path::new(&dir).join(format!("{name}-{w}x{h}.png")), png)
            .expect("writes snapshot");
    }
}

#[test]
fn ctrl_f_opens_the_bar_with_the_selection_selected_in_the_query() {
    let mut h = Harness::new();
    h.open("/test/alphas.txt");
    assert!(!h.has_named("find-bar"));
    h.select(6, 10);
    h.command_key('f');
    assert!(h.state.find_open());
    assert!(h.has_named("find-bar"), "the bar shows");
    assert_eq!(h.query(), "beta");
    // The query field has the keyboard with its text selected: typing replaces it.
    h.type_text("gam");
    assert_eq!(h.query(), "gam");
    assert_eq!(h.text(), ALPHAS, "the document is untouched");
    assert_eq!(h.status(), "1 of 1");
}

#[test]
fn a_multi_line_selection_does_not_become_the_query() {
    let mut h = Harness::new();
    h.open("/test/alphas.txt");
    h.select(0, 16);
    h.command_key('f');
    assert_eq!(h.query(), "");
    assert_eq!(h.status(), "", "an empty query says nothing");
}

#[test]
fn typing_a_query_counts_and_enter_steps_through_the_matches_with_wrap() {
    let mut h = Harness::new();
    h.open("/test/alphas.txt");
    h.command_key('f');
    h.type_text("alpha");
    assert_eq!(h.status(), "1 of 3");
    assert_eq!(h.selection(), (0, 5));
    h.press(Key::Enter);
    assert_eq!(h.selection(), (11, 16));
    assert_eq!(h.status(), "2 of 3");
    h.press(Key::F(3));
    assert_eq!(h.selection(), (23, 28));
    h.press(Key::Enter);
    assert_eq!(h.selection(), (0, 5), "wraps to the first");
    h.shift(Key::Enter);
    assert_eq!(
        h.selection(),
        (23, 28),
        "Shift+Enter wraps back to the last"
    );
    h.shift(Key::F(3));
    assert_eq!(h.status(), "2 of 3");
    h.click_named("find-next");
    assert_eq!(h.status(), "3 of 3");
    h.click_named("find-prev");
    assert_eq!(h.status(), "2 of 3");
    h.type_text("x");
    assert_eq!(h.status(), "No results");
}

#[test]
fn the_toggles_change_the_matches_and_a_bad_regex_shows_an_error() {
    let mut h = Harness::new();
    h.open("/test/alphas.txt");
    h.command_key('f');
    h.type_text("ALPHA");
    assert_eq!(h.status(), "1 of 3");
    h.click_named("find-match-case");
    assert!(h.state.find_options().match_case);
    assert_eq!(h.status(), "No results");
    h.click_named("find-match-case");
    h.click_named("find-regex");
    assert!(h.state.find_options().regex);
    // Put the keyboard back in the query and make it an invalid pattern.
    h.command_key('f');
    h.type_text("(al");
    let (text, error) = h.state.find_status();
    assert!(error, "{text}");
    assert!(text.starts_with("Invalid regex"), "{text}");
    h.snapshot("find-error");
    h.press(Key::Backspace);
    h.press(Key::Backspace);
    h.press(Key::Backspace);
    h.type_text("^al\\w+$");
    assert_eq!(
        h.status(),
        "1 of 1",
        "only the bare line 3 ends after alpha"
    );
    assert_eq!(h.selection(), (23, 28));
}

#[test]
fn replace_and_replace_all_edit_the_document() {
    let mut h = Harness::new();
    h.open("/test/alphas.txt");
    h.replace_shortcut();
    assert!(
        h.has_named("find-replacement"),
        "Replace shortcut shows the replace row"
    );
    h.type_text("alpha");
    *h.state.find_replacement_cell().borrow_mut() = "omega".to_owned();
    h.settle();
    h.click_named("find-replace");
    assert_eq!(h.text(), "omega beta\nalpha gamma\nalpha\n");
    assert_eq!(h.selection(), (11, 16), "the next match is selected");
    h.click_named("find-replace-all");
    assert_eq!(h.text(), "omega beta\nomega gamma\nomega\n");
    assert!(h.state.workspace().borrow().documents()[0].is_dirty());
    assert_eq!(h.state.message(), "Replaced 2 occurrences");
    assert_eq!(h.status(), "No results");
}

#[test]
fn esc_closes_the_bar_and_the_editor_gets_the_keyboard_back() {
    let mut h = Harness::new();
    h.open("/test/alphas.txt");
    h.command_key('f');
    h.type_text("gamma");
    h.press(Key::Escape);
    assert!(!h.state.find_open());
    assert!(!h.has_named("find-bar"));
    assert_eq!(h.query(), "gamma", "the query is kept for next time");
    h.type_text("Z");
    assert_eq!(
        h.text(),
        "alpha beta\nalpha Z\nalpha\n",
        "typing replaced the match"
    );
    // F3 without the bar still finds with the kept query.
    h.command_key('f');
    h.press(Key::Escape);
    h.state.find_query_cell().borrow_mut().clear();
    h.state.find_query_cell().borrow_mut().push_str("alpha");
    h.press(Key::F(3));
    assert_eq!(h.selection(), (19, 24), "the next alpha after the caret");
}

#[test]
fn the_search_state_survives_switching_tabs() {
    let mut h = Harness::new();
    h.open("/test/alphas.txt");
    h.command_key('f');
    h.type_text("line 2");
    assert_eq!(h.status(), "No results");
    h.open("/test/long.txt");
    assert!(h.state.find_open());
    assert_eq!(h.query(), "line 2");
    assert_eq!(h.status(), "? of 111", "line 2, 20-29, 200-299 and 2x");
    h.state.prev_tab();
    h.settle();
    assert_eq!(h.status(), "No results");
}

#[test]
fn finding_a_match_far_down_scrolls_the_editor() {
    let mut h = Harness::new();
    h.open("/test/long.txt");
    assert_eq!(h.editor_scroll(), 0.0);
    h.command_key('f');
    h.type_text("line 250\n");
    assert!(
        h.editor_scroll() > 0.0,
        "the editor scrolled to the match, offset {}",
        h.editor_scroll()
    );
}

#[test]
fn ctrl_g_moves_the_caret_to_a_line_and_scrolls_to_it() {
    let mut h = Harness::new();
    h.open("/test/long.txt");
    h.command_key('g');
    assert!(h.state.goto_visible().get());
    h.type_text("12");
    h.press(Key::Enter);
    assert!(!h.state.goto_visible().get(), "Enter goes and closes");
    let line_col = h.state.workspace().borrow().documents()[0].cursor_line_col();
    assert_eq!(line_col, (12, 1));

    h.command_key('g');
    h.type_text("280:4");
    h.press(Key::Enter);
    let line_col = h.state.workspace().borrow().documents()[0].cursor_line_col();
    assert_eq!(line_col, (280, 4));
    assert!(h.editor_scroll() > 0.0, "the editor scrolled to line 280");

    h.command_key('g');
    h.type_text("9999");
    h.press(Key::Enter);
    let line_col = h.state.workspace().borrow().documents()[0].cursor_line_col();
    assert_eq!(line_col, (301, 1), "clamped to the last line");
}

#[test]
fn go_to_line_explains_bad_input_and_esc_cancels() {
    let mut h = Harness::new();
    h.open("/test/long.txt");
    h.command_key('g');
    h.type_text("abc");
    h.press(Key::Enter);
    assert!(h.state.goto_visible().get(), "the sheet stays open");
    assert!(!h.state.goto_error().is_empty());
    h.snapshot("goto-error");
    h.press(Key::Escape);
    assert!(!h.state.goto_visible().get());
    let line_col = h.state.workspace().borrow().documents()[0].cursor_line_col();
    assert_eq!(line_col, (1, 1), "the caret did not move");
}

#[test]
fn clicking_the_caret_position_opens_go_to_line() {
    let mut h = Harness::new();
    h.open("/test/long.txt");
    let status = find_widget_by_type(h.app.root(), "StatusBar")
        .and_then(|w| w.as_any())
        .and_then(|a| a.downcast_ref::<notewell_core::ui::status_bar::StatusBar>())
        .expect("status bar");
    let r = status.position_rect().expect("position shown");
    let height = status.bounds().height;
    let (x, y) = (r.x + r.width / 2.0, SIZE.height - height / 2.0);
    let mods = Modifiers::default();
    h.app.on_mouse_move(x, y);
    h.app.on_mouse_down(x, y, MouseButton::Left, mods);
    h.app.on_mouse_up(x, y, MouseButton::Left, mods);
    h.settle();
    assert!(h.state.goto_visible().get());
}

#[test]
fn find_on_a_rendered_markdown_tab_switches_it_to_split() {
    let mut h = Harness::new();
    h.open(&demo_path("README.md").to_string_lossy());
    let view = |h: &Harness| h.state.workspace().borrow().documents()[0].markdown_view;
    assert_eq!(view(&h), MarkdownView::Rendered);
    h.command_key('f');
    assert_eq!(view(&h), MarkdownView::Split);
    assert!(find_widget_by_type(h.app.root(), "TextArea").is_some());
    h.type_text("Notewell");
    assert!(h.status().ends_with(&format!(
        "of {}",
        h.text().to_lowercase().matches("notewell").count()
    )));
    assert!(!h.state.workspace().borrow().documents()[0].is_dirty());
}

#[test]
fn the_find_bar_paints_in_replace_mode() {
    let mut h = Harness::new();
    h.open(&demo_path("notewell-core/src/search.rs").to_string_lossy());
    h.state.open_find(true);
    h.settle();
    h.type_text("matches");
    *h.state.find_replacement_cell().borrow_mut() = "found".to_owned();
    h.settle();
    assert!(h.status().contains(" of "), "{}", h.status());
    h.snapshot("find");
    h.press(Key::Escape);
    assert!(!h.state.find_open());
}

#[test]
fn a_read_only_document_is_searched_but_never_replaced() {
    let mut h = Harness::new();
    h.open("/test/bad.txt");
    assert!(h.state.active_read_only());
    h.replace_shortcut();
    h.type_text("alpha");
    assert_eq!(h.status(), "1 of 2", "searching still works");
    let before = h.text();
    h.click_named("find-replace-all");
    h.click_named("find-replace");
    h.state.replace_all();
    assert_eq!(h.text(), before);
    assert!(!h.state.workspace().borrow().documents()[0].is_dirty());
}

#[test]
fn replace_is_ctrl_h_but_cmd_option_f_on_macos() {
    use agg_gui::platform::override_platform_for_thread;
    use notewell_core::ui::find_state::replace_shortcut_label;
    {
        let _mac = override_platform_for_thread(agg_gui::Platform::MacOS);
        let mut h = Harness::new();
        h.open("/test/alphas.txt");
        let cmd = Modifiers {
            meta: true,
            ..Modifiers::default()
        };
        h.key(Key::Char('h'), cmd);
        assert!(!h.state.find_open(), "Cmd+H is the system's Hide");
        h.key(Key::Char('f'), Modifiers { alt: true, ..cmd });
        assert!(h.state.find_open() && h.state.find_replace_mode());
        assert_eq!(replace_shortcut_label(), "Cmd+Option+F");
    }
    for os in [agg_gui::Platform::Windows, agg_gui::Platform::Linux] {
        let _os = override_platform_for_thread(os);
        let mut h = Harness::new();
        h.open("/test/alphas.txt");
        h.key(
            Key::Char('h'),
            Modifiers {
                ctrl: true,
                ..Modifiers::default()
            },
        );
        assert!(h.state.find_open() && h.state.find_replace_mode(), "{os:?}");
        assert_eq!(replace_shortcut_label(), "Ctrl+H");
    }
}

/// F3 / Shift+F3 with the bar closed: the kept query steps through the matches without
/// opening the bar; with no query yet they open the bar to type one (the browser's F3 is
/// claimed in the web build, so this is the only find that runs there).
#[test]
fn f3_and_shift_f3_with_the_bar_closed_use_the_kept_query_or_open_the_bar() {
    let mut h = Harness::new();
    h.open("/test/alphas.txt");
    assert_eq!(h.query(), "");
    h.press(Key::F(3));
    assert!(h.state.find_open(), "F3 with no query opens the bar");
    assert!(h.has_named("find-bar"));
    h.type_text("alpha");
    assert_eq!(h.query(), "alpha", "the query field has the keyboard");
    h.press(Key::Escape);
    assert!(!h.state.find_open());

    h.select(0, 0);
    h.press(Key::F(3));
    assert!(!h.state.find_open(), "a kept query finds without the bar");
    assert_eq!(h.selection(), (0, 5), "the first alpha from the caret");
    h.press(Key::F(3));
    assert_eq!(h.selection(), (11, 16));
    h.press(Key::F(3));
    assert_eq!(h.selection(), (23, 28));
    h.shift(Key::F(3));
    assert_eq!(h.selection(), (11, 16), "Shift+F3 goes back");
    h.shift(Key::F(3));
    assert_eq!(h.selection(), (0, 5));
    h.shift(Key::F(3));
    assert_eq!(h.selection(), (23, 28), "and wraps to the last");
    assert!(!h.state.find_open());
    assert_eq!(h.text(), ALPHAS, "the document is untouched");

    // Shift+F3 with no query opens the bar too.
    let mut h = Harness::new();
    h.open("/test/alphas.txt");
    h.shift(Key::F(3));
    assert!(h.state.find_open(), "Shift+F3 with no query opens the bar");
    h.type_text("beta");
    assert_eq!(h.query(), "beta");
}

/// F3 / Shift+F3 with the bar open step through the matches whether the query field or the
/// editor has the keyboard.
#[test]
fn f3_and_shift_f3_with_the_bar_open_step_from_the_editor_too() {
    let mut h = Harness::new();
    h.open("/test/alphas.txt");
    h.command_key('f');
    h.type_text("alpha");
    assert_eq!(h.selection(), (0, 5));
    agg_gui::focus::request_focus(notewell_core::ui::editor::EDITOR_FOCUS_ID);
    h.settle();
    h.press(Key::F(3));
    assert!(h.state.find_open());
    assert_eq!(h.selection(), (11, 16));
    assert_eq!(h.status(), "2 of 3");
    h.shift(Key::F(3));
    assert_eq!(h.selection(), (0, 5));
    h.shift(Key::F(3));
    assert_eq!(h.selection(), (23, 28), "wraps back to the last");
    assert_eq!(h.query(), "alpha", "F3 typed nothing into the query");
    assert_eq!(h.text(), ALPHAS, "nor into the document");
}

#[test]
fn a_file_of_many_matches_is_counted_over_frames_and_walked() {
    let mut h = Harness::new();
    h.open("/test/many.txt");
    h.command_key('f');
    h.state.find_query_cell().borrow_mut().push_str("alpha");
    h.state.find_query_changed();
    let first = h.status();
    assert!(first.ends_with('+'), "counted over frames: {first}");
    let mut frames = 0;
    while h.status().ends_with('+') {
        h.frame();
        frames += 1;
        assert!(frames < 100, "the count settles");
    }
    assert_eq!(h.status(), format!("1 of {MANY}"));
    h.press(Key::Enter);
    assert_eq!(h.status(), format!("2 of {MANY}"));
    h.shift(Key::Enter);
    h.shift(Key::Enter);
    assert_eq!(
        h.status(),
        format!("{MANY} of {MANY}"),
        "previous wraps to the last"
    );
    h.press(Key::Enter);
    assert_eq!(
        h.status(),
        format!("1 of {MANY}"),
        "next wraps to the first"
    );
    *h.state.find_replacement_cell().borrow_mut() = "beta".to_owned();
    h.state.replace_all();
    h.settle();
    assert!(h.text() == "beta ".repeat(MANY), "every match replaced");
}

#[test]
fn find_previous_and_replace_in_a_run_of_overlapping_matches_use_real_matches() {
    let mut h = Harness::new();
    h.open("/test/run.txt");
    h.command_key('f');
    h.state.find_query_cell().borrow_mut().push_str("aa");
    h.state.find_query_changed();
    while h.status().ends_with('+') {
        h.frame();
    }
    let n = RUN / 2;
    assert_eq!(h.status(), format!("1 of {n}"));
    h.select(RUN, RUN);
    h.state.find_prev();
    assert_eq!(
        h.selection(),
        (RUN - 3, RUN - 1),
        "the last match of the walk"
    );
    assert_eq!(h.status(), format!("{n} of {n}"));
    // From a caret inside a match, Find next selects the match after it.
    h.select(1, 1);
    h.state.find_next();
    assert_eq!(h.selection(), (2, 4));
    h.select(RUN, RUN);
    h.state.find_prev();
    *h.state.find_replacement_cell().borrow_mut() = "b".to_owned();
    h.state.replace_current();
    assert_eq!(
        h.text(),
        format!("{}ba", "a".repeat(RUN - 3)),
        "the match replaced"
    );

    // A regex's match runs back past the window: a+ matches the whole run.
    let mut h = Harness::new();
    h.open("/test/run.txt");
    h.command_key('f');
    h.state.toggle_regex();
    h.state.find_query_cell().borrow_mut().push_str("a+");
    h.state.find_query_changed();
    h.select(RUN, RUN);
    h.state.find_prev();
    assert_eq!(h.selection(), (0, RUN));
    assert_eq!(h.status(), "1 of 1");
}
