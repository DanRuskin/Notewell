//! Headless UI tests of the toolbar's Snippets menu (`ui/snippet_menu.rs`): the button shows
//! only where the platform has a snippets folder; its menu offers the active tab's language's
//! file, the global file and the other snippet files in the folder; choosing a missing file
//! creates it (and the folder) from the starting text (`snippets/template.rs`) and opens it,
//! clean, while an existing file is opened byte for byte and an open one only activated (even
//! when deleted under its edits). Then the whole round: create, uncomment the example, save,
//! and type its prefix. A language or global file named in another case is its row, opened
//! and saved under that name; choosing a row leaves the sidebar root as it was. A file that
//! cannot be created, a row naming a folder and an "other" file gone since the menu opened are
//! reported in the status bar and open nothing. The toolbar still fits the narrow window with
//! the button, the whole row (every button, the Snippets button and the Markdown or SVG view
//! switch) fits the native window's minimum width without overlap, and the menu's two fixed
//! rows show their labels in full in the narrow window.
//!
//! The real widget tree over a `MemoryPlatform` (`common/mod.rs`) with a stopped clock.
//! `NOTEWELL_SNAPSHOT_DIR=dir` writes the open menu (`snippet-menu-*.png`) and the narrow
//! toolbar (`snippet-toolbar-fits-*.png`, `snippet-toolbar-min-*.png`, and with the menu open
//! `snippet-toolbar-menu-*.png`).

mod common;

use std::path::PathBuf;
use std::sync::Arc;

use agg_gui::widgets::menu::{current_menu_style, FitMeasure, MenuItem};
use agg_gui::{find_widget_by_id, Key, Modifiers, MouseButton, Point, Size};
use common::{Harness, DESKTOP, NARROW};
use notewell_core::language::Language;
use notewell_core::samples::{demo_path, demo_platform};
use notewell_core::snippets::{
    new_snippet_file_text, vscode_language_id, LocalDateTime, SnippetSet,
};
use notewell_core::ui::snippet_menu::{SnippetMenuButton, MAX_OTHER_FILES};
use notewell_core::{MarkdownView, MemoryPlatform, Workspace};

const FOLDER: &str = "/config/Notewell/snippets";
const MD: &str = "/test/notes.md";
const TXT: &str = "/test/notes.txt";
const RS: &str = "/test/main.rs";
const TEXT: &str = "start\nab  cd\nend";
const MD_LABEL: &str = "Snippets for Markdown (markdown.json)";
const GLOBAL_LABEL: &str = "Snippets for all languages (global.code-snippets)";
const SVG: &str = "/test/box.svg";
/// The native window's minimum size (`notewell-native/src/main.rs`).
const MINIMUM: Size = Size::new(640.0, 400.0);

fn file(name: &str) -> String {
    format!("{FOLDER}/{name}")
}

/// The demo platform with the test files, the snippets folder at [`FOLDER`] (not made yet)
/// and the clock stopped on 2026-12-14.
fn platform() -> MemoryPlatform {
    let platform = demo_platform();
    for path in [MD, TXT, RS] {
        platform.insert_file(path, TEXT.as_bytes().to_vec());
    }
    platform.insert_file(
        SVG,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"20\" height=\"10\">\n\
         <rect width=\"20\" height=\"10\" fill=\"red\"/>\n</svg>\n",
    );
    platform.set_snippets_folder(Some(PathBuf::from(FOLDER)));
    platform.set_local_date_time(LocalDateTime::new(2026, 12, 14, 9, 30, 0, 60).expect("valid"));
    platform
}

/// The app over `platform` with `paths` open (a Markdown tab in its Source view).
fn harness_over(platform: MemoryPlatform, paths: &[&str]) -> Harness {
    let mut h = Harness::with_workspace(DESKTOP, platform, None);
    if !paths.is_empty() {
        h.open(paths);
    }
    if paths.last().is_some_and(|p| p.ends_with(".md")) {
        h.state.set_markdown_view(MarkdownView::Source);
        h.settle();
    }
    h
}

fn harness(paths: &[&str]) -> Harness {
    harness_over(platform(), paths)
}

fn menu(h: &Harness) -> &SnippetMenuButton {
    h.widget::<SnippetMenuButton>("SnippetMenuButton")
}

/// Click the Snippets button and return the menu's labels.
fn open_menu(h: &mut Harness) -> Vec<String> {
    h.click_named("snippets-button");
    assert!(menu(h).is_open(), "the click opens the Snippets menu");
    menu(h).labels()
}

/// Open the menu and click the row labelled `label`.
fn choose(h: &mut Harness, label: &str) {
    open_menu(h);
    click_row(h, label);
}

/// Click the row labelled `label` of the open menu.
fn click_row(h: &mut Harness, label: &str) {
    let row = menu(h)
        .row_rect(label)
        .unwrap_or_else(|| panic!("no row {label}"));
    let button = h.rect("snippets-button");
    let p = Point::new(
        button.x + row.x + row.width / 2.0,
        button.y + row.y + row.height / 2.0,
    );
    let (x, y) = h.shell(p.x, p.y);
    h.click_at(x, y, MouseButton::Left);
    assert!(!menu(h).is_open(), "choosing closes the menu");
}

fn tab_count(h: &Harness) -> usize {
    h.state.workspace().borrow().len()
}

fn active_path(h: &Harness) -> Option<PathBuf> {
    let ws = h.state.workspace().borrow();
    ws.active_document()
        .and_then(|d| d.path().map(PathBuf::from))
}

fn active_is_dirty(h: &Harness) -> bool {
    let ws = h.state.workspace().borrow();
    ws.active_document().expect("a document").is_dirty()
}

/// Replace the active tab's text as typing would.
fn set_active_text(h: &mut Harness, text: &str) {
    {
        let ws = h.state.workspace().borrow();
        let edit = ws.active_document().expect("a document").edit_state();
        let mut st = edit.borrow_mut();
        st.text = text.to_owned();
        st.note_text_change();
    }
    h.settle();
}

/// `template` with its example uncommented, as the user would.
fn uncommented(template: &str) -> String {
    let at = template.find("\t// \"Current date\"").expect("the example");
    format!(
        "{}{}",
        &template[..at],
        template[at..].replace("\t// ", "\t")
    )
}

fn type_text(h: &mut Harness, text: &str) {
    for ch in text.chars() {
        h.app.on_key_down(Key::Char(ch), Modifiers::default());
        h.app.on_key_up(Key::Char(ch), Modifiers::default());
    }
    h.settle();
}

fn press(h: &mut Harness, key: Key) {
    h.app.on_key_down(key.clone(), Modifiers::default());
    h.app.on_key_up(key, Modifiers::default());
    h.settle();
}

#[test]
fn the_menu_offers_the_active_tabs_language_and_the_global_file() {
    for (paths, label) in [
        (&[MD][..], MD_LABEL),
        (&[TXT][..], "Snippets for Plain Text (plaintext.json)"),
        (&[RS][..], "Snippets for Rust (rust.json)"),
        (&[][..], "Snippets for Plain Text (plaintext.json)"),
    ] {
        let mut h = harness(paths);
        assert!(h.has("snippets-button"), "the button shows");
        assert_eq!(
            open_menu(&mut h),
            vec![label.to_owned(), GLOBAL_LABEL.to_owned()],
            "with {paths:?} open"
        );
        assert!(menu(&h).row_rect(label).is_some(), "{label} is drawn");
        h.snapshot(&format!("snippet-menu-{}", paths.len()));
        h.click_at(900.0, 400.0, MouseButton::Left);
        assert!(!menu(&h).is_open(), "a click outside closes it");
        assert_eq!(
            h.platform
                .file_paths()
                .iter()
                .filter(|p| p.starts_with(FOLDER))
                .count(),
            0
        );
    }
}

#[test]
fn no_snippets_folder_no_button() {
    let p = platform();
    p.set_snippets_folder(None);
    let h = harness_over(p, &[MD]);
    assert!(!h.has("snippets-button"));
    assert!(h.has("open-button"), "the rest of the toolbar is there");
}

#[test]
fn choosing_a_missing_file_creates_it_from_the_template_and_opens_it() {
    let mut h = harness(&[MD]);
    assert!(!h.platform.is_dir(FOLDER), "no folder yet");
    choose(&mut h, MD_LABEL);

    let created = h.platform.file(file("markdown.json")).expect("created");
    let text = String::from_utf8(created).expect("UTF-8");
    assert_eq!(
        text,
        new_snippet_file_text("markdown.json", Some("Markdown"))
    );
    assert!(text.contains("Snippets for Markdown."));
    let set = SnippetSet::from_files(&[("markdown.json".to_owned(), text.clone())]);
    assert!(set.errors().is_empty(), "{:?}", set.errors());
    assert!(set.warnings().is_empty(), "{:?}", set.warnings());
    assert!(set.snippets().is_empty(), "everything is commented out");

    assert_eq!(tab_count(&h), 2, "a new tab");
    assert_eq!(active_path(&h), Some(PathBuf::from(file("markdown.json"))));
    assert!(!active_is_dirty(&h), "a new file's tab is clean");
    assert_eq!(h.active_text(), text);
    let language = h
        .state
        .workspace()
        .borrow()
        .active_document()
        .map(|d| d.language());
    assert_eq!(language, Some(Language::Json), "highlighted as JSON");
    assert!(
        h.state.message().contains("Created"),
        "{}",
        h.state.message()
    );
}

#[test]
fn the_global_template_explains_scope_and_its_example_works() {
    let text = new_snippet_file_text("global.code-snippets", None);
    assert!(text.contains("\"scope\": \"markdown,plaintext\""), "{text}");
    assert!(text.contains("Snippets for all languages."));
    let files = [("global.code-snippets".to_owned(), text.clone())];
    let set = SnippetSet::from_files(&files);
    assert!(set.errors().is_empty() && set.warnings().is_empty());
    assert!(set.snippets().is_empty());

    let files = [("global.code-snippets".to_owned(), uncommented(&text))];
    let set = SnippetSet::from_files(&files);
    assert!(set.errors().is_empty() && set.warnings().is_empty());
    let names: Vec<String> = set
        .matches("rust", "cu")
        .into_iter()
        .map(|m| m.prefix)
        .collect();
    assert_eq!(names, vec!["curdate"], "global: every language");

    let mut h = harness(&[]);
    choose(&mut h, GLOBAL_LABEL);
    assert_eq!(
        h.platform.file(file("global.code-snippets")),
        Some(text.into_bytes())
    );
    assert_eq!(
        active_path(&h),
        Some(PathBuf::from(file("global.code-snippets")))
    );
    // A `.code-snippets` file is JSON with comments: it opens as JSON, and its tab's snippets
    // are the `json` ones.
    let ws = h.state.workspace().borrow();
    let doc = ws.active_document().expect("a document");
    assert_eq!(doc.language(), Language::Json);
    assert_eq!(vscode_language_id(doc.language(), doc.path()), "json");
}

#[test]
fn create_uncomment_save_and_use() {
    let _clip = agg_gui::clipboard::simulate();
    let mut h = harness(&[MD]);
    choose(&mut h, MD_LABEL);
    let template = h.active_text();
    set_active_text(&mut h, &uncommented(&template));
    h.state.save_active();
    h.settle();
    assert!(!active_is_dirty(&h));

    h.state.activate(0);
    h.settle();
    {
        let ws = h.state.workspace().borrow();
        let edit = ws.active_document().expect("a document").edit_state();
        let mut st = edit.borrow_mut();
        st.cursor = 0;
        st.anchor = 0;
    }
    h.settle();
    type_text(&mut h, "cu");
    press(&mut h, Key::Tab);
    assert_eq!(h.active_text(), format!("12/14/26{TEXT}"));
}

#[test]
fn a_broken_save_is_reported_and_a_fixed_one_clears_it() {
    let mut h = harness(&[MD]);
    choose(&mut h, MD_LABEL);
    let good = uncommented(&h.active_text());
    let broken = good.replace("\"prefix\": \"curdate\",", "\"prefix\": \"curdate\"");
    set_active_text(&mut h, &broken);
    h.state.save_active();
    h.settle();
    let message = h.state.message();
    assert!(
        message.contains("Snippets: markdown.json"),
        "the problem shows: {message}"
    );

    set_active_text(&mut h, &good);
    h.state.save_active();
    h.settle();
    let message = h.state.message();
    assert!(!message.contains("Snippets:"), "fixed: {message}");
    assert_eq!(h.state.snippets().snippets().len(), 1);
}

#[test]
fn an_existing_file_opens_byte_for_byte_and_only_once() {
    let bytes =
        b"\xef\xbb\xbf{\r\n  // mine\r\n\t\"X\" :{\"prefix\":\"xx\" ,\"body\":\"y\"}   ,\r\n}"
            .to_vec();
    let p = platform();
    p.insert_file(file("markdown.json"), bytes.clone());
    let mut h = harness_over(p, &[MD]);
    choose(&mut h, MD_LABEL);
    assert_eq!(h.platform.file(file("markdown.json")), Some(bytes.clone()));
    assert_eq!(tab_count(&h), 2);
    assert_eq!(active_path(&h), Some(PathBuf::from(file("markdown.json"))));
    assert!(!active_is_dirty(&h));
    assert!(h.active_text().contains("\"prefix\":\"xx\""));

    // From the Markdown tab again: the same tab is activated, not a second one opened.
    h.state.activate(0);
    h.settle();
    choose(&mut h, MD_LABEL);
    assert_eq!(tab_count(&h), 2, "no second tab");
    assert_eq!(active_path(&h), Some(PathBuf::from(file("markdown.json"))));
    assert_eq!(h.platform.file(file("markdown.json")), Some(bytes));
}

#[test]
fn other_snippet_files_are_listed_and_open() {
    let p = platform();
    p.insert_file(file("rust.json"), "{}");
    p.insert_file(file("my.code-snippets"), "{}");
    p.insert_file(file("Markdown.JSON"), "{}");
    p.insert_file(file("notes.txt"), "not a snippet file");
    p.insert_dir(file("folder.json"));
    let mut h = harness_over(p, &[MD]);
    assert_eq!(
        open_menu(&mut h),
        vec![
            "Snippets for Markdown (Markdown.JSON)",
            GLOBAL_LABEL,
            "my.code-snippets",
            "rust.json"
        ],
        "the user's Markdown.JSON is the language row, under its own name; only snippet files \
         are listed"
    );
    h.snapshot("snippet-menu-others");
    h.click_at(900.0, 400.0, MouseButton::Left);
    choose(&mut h, "rust.json");
    assert_eq!(active_path(&h), Some(PathBuf::from(file("rust.json"))));
    assert_eq!(h.platform.file(file("rust.json")), Some(b"{}".to_vec()));
}

/// The snippet files in the folder, by name.
fn folder_files(h: &Harness) -> Vec<String> {
    h.platform
        .file_paths()
        .into_iter()
        .filter_map(|p| p.strip_prefix(&format!("{FOLDER}/")).map(str::to_owned))
        .collect()
}

#[test]
fn a_language_or_global_file_named_in_another_case_is_its_row() {
    let mine = "{\n\t\"Date\": {\"prefix\": \"cu\", \"body\": \"x\"}\n}\n";
    let p = platform();
    p.insert_file(file("Markdown.JSON"), mine);
    p.insert_file(file("Global.Code-Snippets"), "{}");
    let mut h = harness_over(p, &[MD]);
    let md_label = "Snippets for Markdown (Markdown.JSON)";
    let global_label = "Snippets for all languages (Global.Code-Snippets)";
    assert_eq!(open_menu(&mut h), vec![md_label, global_label]);
    h.click_at(900.0, 400.0, MouseButton::Left);

    // The loader reads Markdown.JSON as the Markdown file, so the menu and it agree.
    assert_eq!(h.state.snippets().snippets().len(), 1, "loaded");
    let set = SnippetSet::from_files(&[("Markdown.JSON".to_owned(), mine.to_owned())]);
    assert_eq!(set.matches("markdown", "cu").len(), 1);
    assert!(set.matches("rust", "cu").is_empty());

    choose(&mut h, md_label);
    assert_eq!(active_path(&h), Some(PathBuf::from(file("Markdown.JSON"))));
    assert_eq!(h.active_text(), mine, "the user's file, not a template");
    assert_eq!(
        folder_files(&h),
        vec!["Global.Code-Snippets", "Markdown.JSON"],
        "nothing created"
    );
    set_active_text(&mut h, "{}\n");
    h.state.save_active();
    h.settle();
    assert_eq!(
        h.platform.file(file("Markdown.JSON")),
        Some(b"{}\n".to_vec())
    );
    assert_eq!(
        folder_files(&h),
        vec!["Global.Code-Snippets", "Markdown.JSON"],
        "the save keeps the name on disk"
    );

    choose(&mut h, global_label);
    assert_eq!(
        active_path(&h),
        Some(PathBuf::from(file("Global.Code-Snippets")))
    );
    assert_eq!(folder_files(&h).len(), 2, "nothing created");
}

#[test]
fn of_two_names_differing_in_case_the_exact_one_is_the_row_and_the_other_listed() {
    // A case-sensitive file system can hold both.
    let p = platform();
    p.insert_file(file("markdown.json"), "{}");
    p.insert_file(file("Markdown.JSON"), "{}");
    let mut h = harness_over(p, &[MD]);
    assert_eq!(
        open_menu(&mut h),
        vec![MD_LABEL, GLOBAL_LABEL, "Markdown.JSON"]
    );
}

#[test]
fn choosing_a_row_leaves_the_sidebar_as_it_was() {
    let plain = "Snippets for Plain Text (plaintext.json)";
    let path = PathBuf::from(file("plaintext.json"));
    // No folder open: the snippets folder does not become the workspace.
    let mut h = Harness::with_workspace(DESKTOP, platform(), Some(Workspace::new()));
    choose(&mut h, plain);
    assert_eq!(active_path(&h), Some(path.clone()));
    {
        let ws = h.state.workspace().borrow();
        assert_eq!(ws.sidebar_root(), None, "no sidebar root");
        assert_eq!(ws.recent_files().first(), Some(&path), "a recent file");
    }
    h.state.save_session();
    let restored = Workspace::load_session(&*h.platform);
    assert_eq!(
        restored.sidebar_root(),
        None,
        "the saved session has no root"
    );
    assert_eq!(restored.recent_files().first(), Some(&path));

    // A folder open stays the sidebar root.
    let mut h = harness(&[MD]);
    let root = h
        .state
        .workspace()
        .borrow()
        .sidebar_root()
        .map(PathBuf::from);
    assert!(root.is_some());
    choose(&mut h, MD_LABEL);
    assert_eq!(
        h.state
            .workspace()
            .borrow()
            .sidebar_root()
            .map(PathBuf::from),
        root
    );
}

#[test]
fn an_open_snippet_tab_whose_file_was_deleted_is_activated_not_recreated() {
    let mut h = harness(&[MD]);
    choose(&mut h, MD_LABEL);
    set_active_text(&mut h, "my unsaved edits");
    assert!(
        h.platform.remove_file(file("markdown.json")),
        "deleted outside"
    );
    h.settle();
    h.state.activate(0);
    h.settle();

    choose(&mut h, MD_LABEL);
    assert_eq!(tab_count(&h), 2, "no second tab");
    assert_eq!(active_path(&h), Some(PathBuf::from(file("markdown.json"))));
    assert_eq!(h.active_text(), "my unsaved edits");
    assert!(active_is_dirty(&h));
    assert_eq!(
        h.platform.file(file("markdown.json")),
        None,
        "no template written under the tab"
    );
}

#[test]
fn an_other_file_that_vanished_since_the_menu_opened_is_reported_not_recreated() {
    let p = platform();
    p.insert_file(file("rust.json"), "{}");
    let mut h = harness_over(p, &[MD]);
    assert!(open_menu(&mut h).contains(&"rust.json".to_owned()));
    assert!(h.platform.remove_file(file("rust.json")));
    click_row(&mut h, "rust.json");
    let message = h.state.message();
    assert!(message.contains("rust.json"), "{message}");
    assert_eq!(h.platform.file(file("rust.json")), None, "not recreated");
    assert_eq!(tab_count(&h), 1, "no tab opened");
    assert_eq!(active_path(&h), Some(PathBuf::from(MD)));
}

#[test]
fn a_row_naming_a_folder_is_reported_and_opens_nothing() {
    let p = platform();
    p.insert_dir(file("markdown.json"));
    let mut h = harness_over(p, &[MD]);
    choose(&mut h, MD_LABEL);
    let message = h.state.message();
    assert!(message.contains("is a folder"), "{message}");
    assert_eq!(tab_count(&h), 1, "no tab opened");
    assert!(h.platform.is_dir(file("markdown.json")), "still a folder");
}

#[test]
fn the_other_files_are_capped() {
    let p = platform();
    for i in 0..MAX_OTHER_FILES + 5 {
        p.insert_file(file(&format!("lang{i:02}.json")), "{}");
    }
    let mut h = harness_over(p, &[MD]);
    let labels = open_menu(&mut h);
    assert_eq!(labels.len(), 2 + MAX_OTHER_FILES);
    assert_eq!(labels[2], "lang00.json");
}

#[test]
fn a_file_that_cannot_be_created_is_reported_and_opens_nothing() {
    let p = platform();
    // A file where the snippets folder's parent should be: the folder cannot be made.
    p.insert_file("/config/Notewell", "a file in the way");
    let mut h = harness_over(p, &[MD]);
    choose(&mut h, MD_LABEL);
    let message = h.state.message();
    assert!(message.contains("Could not create"), "{message}");
    assert_eq!(tab_count(&h), 1, "no tab opened");
    assert_eq!(active_path(&h), Some(PathBuf::from(MD)));
    assert_eq!(
        h.platform.file("/config/Notewell"),
        Some(b"a file in the way".to_vec())
    );
}

#[test]
fn the_toolbar_fits_a_narrow_window_with_the_snippets_button() {
    let mut h = Harness::with_workspace(NARROW, platform(), None);
    h.state.open_paths(&[demo_path("README.md")]);
    h.settle();
    let snippets = h.rect("snippets-button");
    let switch = h.rect("markdown-view");
    assert!(
        snippets.x + snippets.width < switch.x,
        "the switch starts at {} after the button ends at {}",
        switch.x,
        snippets.x + snippets.width
    );
    assert!(
        switch.x + switch.width <= NARROW.width - 4.0,
        "the switch ends at {} in a {} px window",
        switch.x + switch.width,
        NARROW.width
    );
    h.snapshot("snippet-toolbar-fits");
}

/// Every widget in the toolbar row ends inside the window and none overlaps the next.
fn assert_toolbar_fits(h: &Harness, switch: &str) {
    let width = h.size.width;
    let toolbar = find_widget_by_id(h.app.root(), "toolbar").expect("the toolbar");
    let origin = h.rect("toolbar");
    let mut right = origin.x;
    for (i, child) in toolbar.children().iter().enumerate() {
        let b = child.bounds();
        let (left, end) = (origin.x + b.x, origin.x + b.x + b.width);
        assert!(
            left >= right - 0.01,
            "toolbar widget {i} starts at {left}, before the previous one ends at {right} \
             ({width} px window)"
        );
        assert!(
            end <= width,
            "toolbar widget {i} ends at {end} in a {width} px window"
        );
        right = end;
    }
    let s = h.rect(switch);
    assert!(
        s.x + s.width <= width - 4.0,
        "the {switch} switch ends at {} in a {width} px window",
        s.x + s.width
    );
    assert!(h.rect("snippets-button").x + h.rect("snippets-button").width <= s.x);
}

#[test]
fn the_whole_toolbar_fits_the_minimum_window_with_the_snippets_button() {
    for (size, name) in [(MINIMUM, "min"), (NARROW, "narrow")] {
        for (path, switch) in [(MD, "markdown-view"), (SVG, "svg-view")] {
            let mut h = Harness::with_workspace(size, platform(), None);
            h.open(&[path]);
            assert!(h.has("snippets-button"));
            assert_toolbar_fits(&h, switch);
            if path == MD {
                h.snapshot(&format!("snippet-toolbar-{name}"));
            }
        }
    }
}

#[test]
fn the_snippets_menu_opens_under_its_button_in_the_narrow_window() {
    let mut h = Harness::with_workspace(NARROW, platform(), None);
    h.open(&[MD]);
    let labels = open_menu(&mut h);
    let row = menu(&h).row_rect(&labels[0]).expect("a row");
    let button = h.rect("snippets-button");
    assert!(
        row.y + row.height <= 0.01,
        "the menu is under the button: {row:?}"
    );
    assert!(
        button.x + row.x + row.width <= NARROW.width,
        "the menu stays in the window"
    );
    h.snapshot("snippet-toolbar-menu");
}

#[test]
fn the_fixed_rows_are_not_cut_off_in_the_narrow_window() {
    let mut h = Harness::with_workspace(NARROW, platform(), None);
    h.open(&[MD]);
    open_menu(&mut h);
    let measure = FitMeasure::new(Arc::clone(&h.state.fonts().ui), 13.0, &current_menu_style());
    let button = h.rect("snippets-button");
    for label in [MD_LABEL, GLOBAL_LABEL] {
        let row = menu(&h).row_rect(label).expect("a row");
        let needed = measure.row_natural_width(&MenuItem::action(label, ""));
        assert!(
            row.width + 0.01 >= needed,
            "{label}: the row is {} px, its label needs {needed}",
            row.width
        );
        assert!(
            button.x + row.x + row.width <= NARROW.width,
            "the menu stays in the window"
        );
    }
}
