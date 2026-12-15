//! Headless UI tests of user snippets in the editor (`ui/snippet_suggest.rs`): typing a prefix
//! in an editable code editor (a Markdown Source view and a Split view's source side too)
//! lists the matching snippets of the document's language (and the
//! global ones), Tab inserts the chosen one expanded at that moment (the date it was inserted)
//! as one undo step with the caret where the snippet puts it, Enter always starts a new line,
//! and Escape closes the list so Tab indents again. A read-only tab offers nothing. Saving a
//! file in the snippets folder reloads the snippets at once, and a broken snippet file costs
//! only its own snippets, with the problem in the status bar (`ui/snippet_state.rs`). A
//! snippet's `$CLIPBOARD` inserts the clipboard's text literally; an accepted multi-line
//! snippet saves with the file's own line endings and BOM; with the Find bar open, Escape
//! closes the list first and the bar second; a list whose text a reload from disk replaced
//! accepts nothing.
//!
//! The real widget tree over a `MemoryPlatform` (`common/mod.rs`) with a stopped clock, keys
//! sent through the same `App` entry points the shells use, the clipboard a simulated one
//! (`agg_gui::clipboard::simulate`), since a snippet may read it, so the tests never touch the
//! user's.

mod common;

use std::path::PathBuf;

use agg_gui::{Key, Modifiers, TextArea};
use common::{Harness, DESKTOP};
use notewell_core::samples::demo_platform;
use notewell_core::snippets::LocalDateTime;
use notewell_core::{MarkdownView, MemoryPlatform};

/// The user's snippet file, as VS Code keeps it.
const USER_FILE: &str = "{\n\t// Place your snippets for plaintext here.\n\t\"Current Date\": {\n\t\t\"prefix\": \"curdate\",\n\t\t\"body\": [\n\t\t\t\"${CURRENT_MONTH}/${CURRENT_DATE}/${CURRENT_YEAR_SHORT}\"\n\t\t],\n\t\t\"description\": \"Inserts the current date in MM/DD/YYYY format\"\n\t}\n}\n";

const TXT: &str = "/test/notes.txt";
const MD: &str = "/test/notes.md";
const RS: &str = "/test/main.rs";
const TEXT: &str = "start\nab  cd\nend";
const SNIPPETS: &str = "/config/snippets";

/// Where typing goes in [`TEXT`]: between the two spaces of the middle line.
fn middle() -> usize {
    TEXT.find("ab ").expect("fixture") + 3
}

fn user_files() -> Vec<(String, String)> {
    vec![
        ("markdown.json".to_owned(), USER_FILE.to_owned()),
        ("plaintext.json".to_owned(), USER_FILE.to_owned()),
    ]
}

/// The demo platform with the test files, `snippets` as the snippet files and the clock
/// stopped on 2026-12-14.
fn platform_with(snippets: Vec<(String, String)>) -> MemoryPlatform {
    let platform = demo_platform();
    for path in [TXT, MD, RS] {
        platform.insert_file(path, TEXT.as_bytes().to_vec());
    }
    platform.set_snippet_files(snippets);
    platform.set_local_date_time(LocalDateTime::new(2026, 12, 14, 9, 30, 0, 60).expect("valid"));
    platform
}

/// The app over [`platform_with`]`(snippets)` with `path` open and the caret at [`middle`].
fn harness_with(snippets: Vec<(String, String)>, path: &str) -> Harness {
    let mut h = Harness::with_workspace(DESKTOP, platform_with(snippets), None);
    h.open(&[path]);
    if path.ends_with(".md") {
        h.state.set_markdown_view(MarkdownView::Source);
        h.settle();
    }
    place_caret(&mut h, middle());
    h
}

fn harness(path: &str) -> Harness {
    harness_with(user_files(), path)
}

fn place_caret(h: &mut Harness, at: usize) {
    {
        let ws = h.state.workspace().borrow();
        let edit = ws.active_document().expect("a document").edit_state();
        let mut st = edit.borrow_mut();
        st.cursor = at;
        st.anchor = at;
    }
    h.settle();
}

fn caret(h: &Harness) -> usize {
    let ws = h.state.workspace().borrow();
    let edit = ws.active_document().expect("a document").edit_state();
    let cursor = edit.borrow().cursor;
    cursor
}

fn press(h: &mut Harness, key: Key) {
    h.app.on_key_down(key.clone(), Modifiers::default());
    h.app.on_key_up(key, Modifiers::default());
    h.settle();
}

fn type_text(h: &mut Harness, text: &str) {
    for ch in text.chars() {
        h.app.on_key_down(Key::Char(ch), Modifiers::default());
        h.app.on_key_up(Key::Char(ch), Modifiers::default());
    }
    h.settle();
}

/// The labels the editor's suggestion list shows; empty while it is closed.
fn listed(h: &Harness) -> Vec<String> {
    let area: &TextArea = h.widget("TextArea");
    let controller = area
        .text_suggestions()
        .expect("an editable editor has a suggestion controller");
    if controller.is_open() {
        controller.labels()
    } else {
        Vec::new()
    }
}

/// [`TEXT`] with `typed` at [`middle`].
fn with_typed(typed: &str) -> String {
    let at = middle();
    format!("{}{typed}{}", &TEXT[..at], &TEXT[at..])
}

fn accept_curdate_in(path: &str) {
    let _clip = agg_gui::clipboard::simulate();
    let mut h = harness(path);
    type_text(&mut h, "cu");
    assert_eq!(listed(&h), vec!["curdate"]);
    let area: &TextArea = h.widget("TextArea");
    let suggestions = area.text_suggestions().expect("a controller").suggestions();
    let row = &suggestions.suggestions[0];
    assert_eq!(row.detail.as_deref(), Some("Current Date"));
    assert_eq!(
        row.description.as_deref(),
        Some("Inserts the current date in MM/DD/YYYY format")
    );

    press(&mut h, Key::Tab);
    assert_eq!(h.active_text(), with_typed("12/14/26"));
    assert_eq!(caret(&h), middle() + "12/14/26".len(), "after the date");
    assert!(listed(&h).is_empty(), "accepting closes the list");

    h.command_key(Key::Char('z'), false);
    assert_eq!(
        h.active_text(),
        with_typed("cu"),
        "one undo brings back the word"
    );
}

#[test]
fn tab_inserts_the_date_in_a_text_tab_as_one_undo_step() {
    accept_curdate_in(TXT);
}

#[test]
fn tab_inserts_the_date_in_the_markdown_source_view() {
    accept_curdate_in(MD);
}

#[test]
fn the_split_views_source_side_offers_snippets_too() {
    let _clip = agg_gui::clipboard::simulate();
    let mut h = harness(MD);
    h.state.set_markdown_view(MarkdownView::Split);
    h.settle();
    place_caret(&mut h, middle());
    type_text(&mut h, "cu");
    assert_eq!(listed(&h), vec!["curdate"]);
    press(&mut h, Key::Tab);
    assert_eq!(h.active_text(), with_typed("12/14/26"));
}

#[test]
fn one_letter_lists_nothing() {
    let _clip = agg_gui::clipboard::simulate();
    let mut h = harness(TXT);
    type_text(&mut h, "c");
    assert!(listed(&h).is_empty());
}

#[test]
fn enter_starts_a_new_line_instead_of_inserting() {
    let _clip = agg_gui::clipboard::simulate();
    let mut h = harness(TXT);
    type_text(&mut h, "cu");
    assert_eq!(listed(&h), vec!["curdate"]);
    press(&mut h, Key::Enter);
    assert_eq!(h.active_text(), with_typed("cu\n"), "a new line, no date");
    assert!(listed(&h).is_empty());
}

#[test]
fn escape_closes_the_list_and_tab_indents_again() {
    let _clip = agg_gui::clipboard::simulate();
    let mut h = harness(TXT);
    type_text(&mut h, "cu");
    press(&mut h, Key::Escape);
    assert!(listed(&h).is_empty());
    assert_eq!(h.active_text(), with_typed("cu"));
    press(&mut h, Key::Tab);
    let text = h.active_text();
    assert!(!text.contains("12/14/26"), "{text:?}");
    let indent = &text[middle() + 2..caret(&h)];
    assert!(
        !indent.is_empty() && indent.chars().all(|c| c == ' ' || c == '\t'),
        "Tab indents: {text:?}"
    );
}

#[test]
fn a_language_without_snippets_lists_nothing() {
    let _clip = agg_gui::clipboard::simulate();
    let mut h = harness(RS);
    type_text(&mut h, "cu");
    assert!(listed(&h).is_empty(), "there is no rust.json");
}

#[test]
fn global_snippets_apply_in_every_language() {
    let _clip = agg_gui::clipboard::simulate();
    let mut files = user_files();
    files.push((
        "x.code-snippets".to_owned(),
        r#"{ "Everywhere": { "prefix": "evx", "body": "E" } }"#.to_owned(),
    ));
    for path in [TXT, MD, RS] {
        let mut h = harness_with(files.clone(), path);
        type_text(&mut h, "ev");
        assert_eq!(listed(&h), vec!["evx"], "in {path}");
    }
}

#[test]
fn the_caret_goes_to_the_final_tab_stop() {
    let _clip = agg_gui::clipboard::simulate();
    let files = vec![(
        "plaintext.json".to_owned(),
        r#"{ "Brackets": { "prefix": "brk", "body": "[$0]" } }"#.to_owned(),
    )];
    let mut h = harness_with(files, TXT);
    type_text(&mut h, "br");
    press(&mut h, Key::Tab);
    assert_eq!(h.active_text(), with_typed("[]"));
    assert_eq!(caret(&h), middle() + 1, "between the brackets");
    type_text(&mut h, "x");
    assert_eq!(h.active_text(), with_typed("[x]"));
}

#[test]
fn a_multi_line_body_takes_the_lines_indentation() {
    let _clip = agg_gui::clipboard::simulate();
    let files = vec![(
        "plaintext.json".to_owned(),
        r#"{ "Two lines": { "prefix": "twol", "body": ["first", "second"] } }"#.to_owned(),
    )];
    let mut h = harness_with(files, TXT);
    place_caret(&mut h, "start\n".len());
    type_text(&mut h, "    tw");
    press(&mut h, Key::Tab);
    assert_eq!(h.active_text(), "start\n    first\n    secondab  cd\nend");
    assert_eq!(caret(&h), "start\n    first\n    second".len());
}

#[test]
fn a_read_only_tab_never_lists_snippets() {
    let _clip = agg_gui::clipboard::simulate();
    let platform = platform_with(user_files());
    platform.insert_file("/test/bad.txt", b"cu \xff\xfe broken\n".to_vec());
    let mut h = Harness::with_workspace(DESKTOP, platform, None);
    h.open(&["/test/bad.txt"]);
    assert!(h.state.active_read_only(), "the fixture opens read-only");
    let area: &TextArea = h.widget("TextArea");
    assert!(area.text_suggestions().is_none(), "no controller at all");
    place_caret(&mut h, 2);
    type_text(&mut h, "cu");
    let area: &TextArea = h.widget("TextArea");
    assert!(area.text_suggestions().is_none());
}

#[test]
fn saving_a_snippet_file_makes_its_snippets_available_at_once() {
    let _clip = agg_gui::clipboard::simulate();
    let platform = platform_with(Vec::new());
    platform.set_snippets_folder(Some(PathBuf::from(SNIPPETS)));
    let file = format!("{SNIPPETS}/plaintext.json");
    platform.insert_file(&file, USER_FILE.as_bytes().to_vec());
    let mut h = Harness::with_workspace(DESKTOP, platform, None);
    h.open(&[TXT]);
    place_caret(&mut h, middle());
    type_text(&mut h, "zz");
    assert!(listed(&h).is_empty(), "no such snippet yet");
    press(&mut h, Key::Escape);
    press(&mut h, Key::Backspace);
    press(&mut h, Key::Backspace);

    h.open(&[file.as_str()]);
    {
        let ws = h.state.workspace().borrow();
        let edit = ws.active_document().expect("a document").edit_state();
        let mut st = edit.borrow_mut();
        st.text = st.text.replace("curdate", "zzdate");
        st.note_text_change();
    }
    h.settle();
    h.state.save_active();
    h.settle();
    assert_eq!(
        h.platform.file(&file).map(String::from_utf8),
        Some(Ok(USER_FILE.replace("curdate", "zzdate")))
    );

    h.state.activate(0);
    h.settle();
    place_caret(&mut h, middle());
    type_text(&mut h, "zz");
    assert_eq!(listed(&h), vec!["zzdate"], "the saved file is read again");
    press(&mut h, Key::Escape);
    press(&mut h, Key::Backspace);
    press(&mut h, Key::Backspace);
    type_text(&mut h, "cu");
    assert!(listed(&h).is_empty(), "the old prefix is gone");
}

#[test]
fn a_broken_snippet_file_leaves_the_others_working_and_says_so() {
    let _clip = agg_gui::clipboard::simulate();
    let mut files = user_files();
    files.insert(
        0,
        ("broken.json".to_owned(), "{ \"a\": nonsense".to_owned()),
    );
    let mut h = harness_with(files, TXT);
    assert!(
        h.state.message().contains("broken.json"),
        "the status bar names the file: {:?}",
        h.state.message()
    );
    type_text(&mut h, "cu");
    assert_eq!(listed(&h), vec!["curdate"]);
    press(&mut h, Key::Tab);
    assert_eq!(h.active_text(), with_typed("12/14/26"));
}

#[test]
fn saving_without_accepting_a_snippet_writes_the_file_back_byte_for_byte() {
    let _clip = agg_gui::clipboard::simulate();
    let original: &[u8] = b"\xef\xbb\xbfone\r\ntwo cu\r\nthree";
    let platform = platform_with(user_files());
    platform.insert_file("/test/crlf.txt", original.to_vec());
    let mut h = Harness::with_workspace(DESKTOP, platform, None);
    h.open(&["/test/crlf.txt"]);
    let end = h.active_text().len();
    place_caret(&mut h, end);
    type_text(&mut h, " cu");
    assert_eq!(listed(&h), vec!["curdate"]);
    press(&mut h, Key::Escape);
    for _ in 0..3 {
        press(&mut h, Key::Backspace);
    }
    h.state.save_active();
    h.settle();
    assert_eq!(h.platform.file("/test/crlf.txt").as_deref(), Some(original));
}

#[test]
fn clipboard_text_is_inserted_literally() {
    let _clip = agg_gui::clipboard::simulate();
    agg_gui::clipboard::set_text("cost $5 ${1:x} $0");
    let files = vec![(
        "plaintext.json".to_owned(),
        r#"{ "Paste": { "prefix": "clip", "body": "<$CLIPBOARD>" } }"#.to_owned(),
    )];
    let mut h = harness_with(files, TXT);
    type_text(&mut h, "cl");
    assert_eq!(listed(&h), vec!["clip"]);
    press(&mut h, Key::Tab);
    let inserted = "<cost $5 ${1:x} $0>";
    assert_eq!(h.active_text(), with_typed(inserted));
    assert_eq!(caret(&h), middle() + inserted.len(), "after the insert");
}

#[test]
fn an_accepted_multi_line_snippet_saves_with_the_files_line_endings_and_bom() {
    let _clip = agg_gui::clipboard::simulate();
    let files = vec![(
        "plaintext.json".to_owned(),
        r#"{ "Two lines": { "prefix": "twol", "body": ["first", "second"] } }"#.to_owned(),
    )];
    let platform = platform_with(files);
    platform.insert_file(
        "/test/crlf.txt",
        b"\xef\xbb\xbfone\r\ntwo \r\nthree".to_vec(),
    );
    let mut h = Harness::with_workspace(DESKTOP, platform, None);
    h.open(&["/test/crlf.txt"]);
    place_caret(&mut h, "one\ntwo ".len());
    type_text(&mut h, "tw");
    assert_eq!(listed(&h), vec!["twol"]);
    press(&mut h, Key::Tab);
    assert_eq!(h.active_text(), "one\ntwo first\nsecond\nthree");
    h.state.save_active();
    h.settle();
    assert_eq!(
        h.platform.file("/test/crlf.txt").as_deref(),
        Some(b"\xef\xbb\xbfone\r\ntwo first\r\nsecond\r\nthree".as_slice())
    );
}

#[test]
fn with_the_find_bar_open_escape_closes_the_list_first_and_the_bar_second() {
    let _clip = agg_gui::clipboard::simulate();
    let mut h = harness(TXT);
    h.command_key(Key::Char('f'), false);
    assert!(h.state.find_open());
    agg_gui::focus::request_focus(notewell_core::ui::editor::EDITOR_FOCUS_ID);
    h.settle();
    place_caret(&mut h, middle());
    type_text(&mut h, "cu");
    assert_eq!(listed(&h), vec!["curdate"], "typed into the editor");
    press(&mut h, Key::Escape);
    assert!(listed(&h).is_empty(), "the first Escape closes the list");
    assert!(h.state.find_open(), "and only the list");
    press(&mut h, Key::Escape);
    assert!(!h.state.find_open(), "the second closes the Find bar");
    assert_eq!(h.active_text(), with_typed("cu"));
}

#[test]
fn a_reload_from_disk_under_an_open_list_keeps_tab_from_accepting() {
    let _clip = agg_gui::clipboard::simulate();
    let platform = platform_with(user_files());
    platform.insert_file("/test/clean.txt", b"say cu".to_vec());
    let mut h = Harness::with_workspace(DESKTOP, platform, None);
    h.open(&["/test/clean.txt"]);
    place_caret(&mut h, "say cu".len());
    // Ctrl+Space lists without typing, so the tab stays clean and reloads.
    let ctrl = Modifiers {
        ctrl: true,
        ..Modifiers::default()
    };
    h.app.on_key_down(Key::Char(' '), ctrl);
    h.app.on_key_up(Key::Char(' '), ctrl);
    h.settle();
    assert_eq!(listed(&h), vec!["curdate"]);
    h.platform
        .change_externally("/test/clean.txt", "zzzzzz world");
    assert!(h.state.check_disk_now(), "the change is noticed");
    h.settle();
    assert_eq!(h.active_text(), "zzzzzz world", "reloaded");
    assert!(listed(&h).is_empty(), "the list over the old text is gone");
    press(&mut h, Key::Tab);
    let text = h.active_text();
    assert!(!text.contains("12/14/26"), "Tab accepted nothing: {text:?}");
    assert!(text.starts_with("zzzzzz"), "{text:?}");
}

#[test]
fn the_line_number_is_the_carets_line() {
    let _clip = agg_gui::clipboard::simulate();
    let files = vec![(
        "plaintext.json".to_owned(),
        r#"{ "Line": { "prefix": "lnum", "body": "line $TM_LINE_NUMBER" } }"#.to_owned(),
    )];
    let mut h = harness_with(files, TXT);
    type_text(&mut h, "ln");
    assert_eq!(listed(&h), vec!["lnum"]);
    press(&mut h, Key::Tab);
    assert_eq!(h.active_text(), with_typed("line 2"), "the middle line");
}
