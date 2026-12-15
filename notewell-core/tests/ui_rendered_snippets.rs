//! Headless UI tests of user snippets in the Rendered Markdown view (`ui/rendered.rs`,
//! `ui/snippet_suggest.rs`): typing a prefix in the rich editor lists the `markdown` snippets
//! whose prefix starts with the word, Tab puts the expanded snippet in place of the word as one
//! undo step, the saved file changing only in the paragraph typed in, Enter starts a new
//! paragraph instead, and `plaintext` snippets are not offered. A Markdown file opened in the
//! view and saved without accepting anything comes back byte for byte.
//!
//! The real widget tree over a `MemoryPlatform` (`common/mod.rs`) with the clock stopped on
//! 2026-12-14, keys sent through the same `App` entry points the shells use, on a simulated
//! clipboard (`agg_gui::clipboard::simulate`), since a snippet may read it. The document's text
//! is what the view writes back.

mod common;

use agg_gui::widgets::markdown_editing::{DocPosition, RichMarkdownEditor};
use agg_gui::{Key, Modifiers, MouseButton};
use common::{Harness, DESKTOP};
use notewell_core::samples::demo_platform;
use notewell_core::snippets::LocalDateTime;
use notewell_core::MarkdownView;

/// The user's snippet file, as VS Code keeps it.
const USER_FILE: &str = "{\n\t\"Current Date\": {\n\t\t\"prefix\": \"curdate\",\n\t\t\"body\": [\n\t\t\t\"${CURRENT_MONTH}/${CURRENT_DATE}/${CURRENT_YEAR_SHORT}\"\n\t\t],\n\t\t\"description\": \"Inserts the current date in MM/DD/YYYY format\"\n\t}\n}\n";

const NOTES: &str = "/notewell/notes.md";
/// Blocks a rewrite would change (`_em_`, `__b__`, a setext heading, `*` bullets) around the
/// paragraph typed in, which has two spaces where the typing goes.
const TEXT: &str = "Title\n=====\n\nSome _em_ and __b__ text\n\nSay  now\n\n* one\n* two\n";

/// The app over [`NOTES`] in the Rendered view, with `snippets` as the snippet files.
fn harness_with(snippets: Vec<(String, String)>) -> Harness {
    let platform = demo_platform();
    platform.insert_file(NOTES, TEXT.as_bytes().to_vec());
    platform.set_snippet_files(snippets);
    platform.set_local_date_time(LocalDateTime::new(2026, 12, 14, 9, 30, 0, 60).expect("valid"));
    let mut h = Harness::with_workspace(DESKTOP, platform, None);
    h.open(&[NOTES]);
    let view = h
        .state
        .workspace()
        .borrow()
        .active_document()
        .expect("open")
        .markdown_view;
    assert_eq!(view, MarkdownView::Rendered);
    h
}

fn harness() -> Harness {
    harness_with(vec![("markdown.json".to_owned(), USER_FILE.to_owned())])
}

fn editor(h: &Harness) -> &RichMarkdownEditor {
    h.widget("RichMarkdownEditor")
}

/// Focus the rendered text, then put the caret between the two spaces of "Say  now": the
/// third block, each block of the fixture one line, so Down steps a block.
fn caret_in_say_now(h: &mut Harness) {
    h.click_at(700.0, 200.0, MouseButton::Left);
    let ctrl = Modifiers {
        ctrl: true,
        ..Modifiers::default()
    };
    h.app.on_key_down(Key::Home, ctrl);
    h.app.on_key_up(Key::Home, ctrl);
    h.settle();
    press(h, Key::ArrowDown);
    press(h, Key::ArrowDown);
    press(h, Key::Home);
    for _ in 0..4 {
        press(h, Key::ArrowRight);
    }
    let caret = editor(h).editor().selection().caret;
    assert_eq!(caret, DocPosition::new(2, 4), "between the two spaces");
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

/// The labels the rich editor's suggestion list shows; empty while it is closed.
fn listed(h: &Harness) -> Vec<String> {
    let controller = editor(h)
        .text_suggestions()
        .expect("the rendered view has a suggestion controller");
    if controller.is_open() {
        controller.labels()
    } else {
        Vec::new()
    }
}

/// [`TEXT`] with `typed` between the two spaces of "Say  now".
fn with_typed(typed: &str) -> String {
    TEXT.replace("Say  now", &format!("Say {typed} now"))
}

#[test]
fn tab_puts_the_date_in_the_paragraph_and_leaves_every_other_block_alone() {
    let _clip = agg_gui::clipboard::simulate();
    let mut h = harness();
    caret_in_say_now(&mut h);
    type_text(&mut h, "cu");
    assert_eq!(listed(&h), vec!["curdate"]);
    press(&mut h, Key::Tab);
    assert!(listed(&h).is_empty(), "accepting closes the list");
    assert_eq!(h.active_text(), with_typed("12/14/26"));

    h.state.save_active();
    h.settle();
    assert_eq!(
        h.platform.file(NOTES).map(String::from_utf8),
        Some(Ok(with_typed("12/14/26"))),
        "the date at its spot, every other block byte for byte"
    );
}

#[test]
fn one_undo_brings_back_the_typed_word() {
    let _clip = agg_gui::clipboard::simulate();
    let mut h = harness();
    caret_in_say_now(&mut h);
    type_text(&mut h, "cu");
    press(&mut h, Key::Tab);
    assert_eq!(h.active_text(), with_typed("12/14/26"));
    h.command_key(Key::Char('z'), false);
    assert_eq!(h.active_text(), with_typed("cu"));
}

#[test]
fn enter_starts_a_new_paragraph_instead_of_inserting() {
    let _clip = agg_gui::clipboard::simulate();
    let mut h = harness();
    caret_in_say_now(&mut h);
    type_text(&mut h, "cu");
    assert_eq!(listed(&h), vec!["curdate"]);
    press(&mut h, Key::Enter);
    assert!(listed(&h).is_empty());
    let text = h.active_text();
    assert!(!text.contains("12/14/26"), "{text:?}");
    assert!(
        text.contains("Say cu\n\n"),
        "a new paragraph after the word: {text:?}"
    );
}

#[test]
fn plaintext_snippets_are_not_offered_in_markdown() {
    let _clip = agg_gui::clipboard::simulate();
    let mut h = harness_with(vec![("plaintext.json".to_owned(), USER_FILE.to_owned())]);
    caret_in_say_now(&mut h);
    type_text(&mut h, "cu");
    assert!(listed(&h).is_empty(), "there is no markdown.json");
}

#[test]
fn opening_in_the_rendered_view_and_saving_without_accepting_keeps_the_file() {
    let _clip = agg_gui::clipboard::simulate();
    let mut h = harness();
    caret_in_say_now(&mut h);
    h.state.save_active();
    h.settle();
    assert_eq!(h.platform.file(NOTES).as_deref(), Some(TEXT.as_bytes()));
    type_text(&mut h, "cu");
    assert_eq!(listed(&h), vec!["curdate"]);
    press(&mut h, Key::Escape);
    assert!(listed(&h).is_empty());
    h.command_key(Key::Char('z'), false);
    h.state.save_active();
    h.settle();
    assert_eq!(h.platform.file(NOTES).as_deref(), Some(TEXT.as_bytes()));
}
