//! Headless UI test of the clipboard with nothing selected in the Rendered Markdown view: the
//! rich editor copies and cuts the caret's whole block and pastes a block copied that way above
//! the caret's block (agg-gui's `RichEditorState::line_clipboard_when_empty`), the rendered
//! counterpart of the code editor's line clipboard (`ui_copy_line.rs`). The real widget tree
//! over a `MemoryPlatform` (`common/mod.rs`), keys sent through the same `App` entry points the
//! shells use, on a simulated clipboard (`agg_gui::clipboard::simulate`); the document's text
//! is what the view writes back.

mod common;

use agg_gui::widgets::markdown_editing::RichMarkdownEditor;
use agg_gui::{Key, Modifiers, MouseButton};
use common::{Harness, DESKTOP};
use notewell_core::samples::demo_platform;
use notewell_core::MarkdownView;

const NOTES: &str = "/notewell/blocks.md";
const TEXT: &str = "# Title\n\nFirst para\n\nSecond para\n";

fn harness() -> Harness {
    let p = demo_platform();
    p.insert_file(NOTES, TEXT.as_bytes().to_vec());
    let mut h = Harness::with_workspace(DESKTOP, p, None);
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

fn key(h: &mut Harness, key: Key, modifiers: Modifiers) {
    h.app.on_key_down(key.clone(), modifiers);
    h.app.on_key_up(key, modifiers);
    h.settle();
}

/// Focus the rendered text, then put the caret at the start of block `block` (each block of
/// the fixture is one line, so Down steps a block).
fn caret_in_block(h: &mut Harness, block: usize) {
    h.click_at(700.0, 200.0, MouseButton::Left);
    let ctrl = Modifiers {
        ctrl: true,
        ..Modifiers::default()
    };
    key(h, Key::Home, ctrl);
    for _ in 0..block {
        key(h, Key::ArrowDown, Modifiers::default());
    }
}

fn is_dirty(h: &Harness) -> bool {
    h.state
        .workspace()
        .borrow()
        .active_document()
        .expect("open")
        .is_dirty()
}

fn clipboard() -> Option<String> {
    agg_gui::clipboard::get_text()
}

#[test]
fn the_rendered_view_copies_the_caret_block_when_nothing_is_selected() {
    let _clip = agg_gui::clipboard::simulate();
    let mut h = harness();
    let editor: &RichMarkdownEditor = h.widget("RichMarkdownEditor");
    assert!(editor.editor().state().line_clipboard_when_empty);
    caret_in_block(&mut h, 0);
    h.command_key(Key::Char('c'), false);
    assert_eq!(clipboard().as_deref(), Some("Title\n"));
    let html = agg_gui::clipboard::get_html().unwrap_or_default();
    assert!(html.contains("<h1"), "the heading keeps its style: {html}");
    assert_eq!(h.active_text(), TEXT, "copying leaves the text alone");
    assert!(!is_dirty(&h));
}

#[test]
fn cut_takes_the_caret_block_out_of_the_document() {
    let _clip = agg_gui::clipboard::simulate();
    let mut h = harness();
    caret_in_block(&mut h, 1);
    h.command_key(Key::Char('x'), false);
    assert_eq!(clipboard().as_deref(), Some("First para\n"));
    assert_eq!(h.active_text(), "# Title\n\nSecond para\n");
    assert!(is_dirty(&h), "the cut is written back");
}

#[test]
fn a_copied_block_pastes_above_the_caret_block() {
    let _clip = agg_gui::clipboard::simulate();
    let mut h = harness();
    caret_in_block(&mut h, 0);
    h.command_key(Key::Char('c'), false);
    caret_in_block(&mut h, 2);
    h.command_key(Key::Char('v'), false);
    assert_eq!(
        h.active_text(),
        "# Title\n\nFirst para\n\n# Title\n\nSecond para\n"
    );
    assert!(is_dirty(&h));
}

#[test]
fn a_block_pasted_above_a_paragraph_leaves_that_paragraphs_bytes_alone() {
    // `_em_` and `__b__` are the forms a rewrite from the model would turn into `*em*` and
    // `**b**`: the paragraph below the paste is not edited, so its source must survive.
    const UNDERSCORES: &str = "# Title\n\nFirst para\n\nSome _em_ and __b__ text\n";
    let _clip = agg_gui::clipboard::simulate();
    let p = demo_platform();
    p.insert_file(NOTES, UNDERSCORES.as_bytes().to_vec());
    let mut h = Harness::with_workspace(DESKTOP, p, None);
    h.open(&[NOTES]);
    caret_in_block(&mut h, 1);
    h.command_key(Key::Char('c'), false);
    caret_in_block(&mut h, 2);
    h.command_key(Key::Char('v'), false);
    assert_eq!(
        h.active_text(),
        "# Title\n\nFirst para\n\nFirst para\n\nSome _em_ and __b__ text\n"
    );
}
