//! Headless UI test of the clipboard with nothing selected: the code editor copies and cuts the
//! caret's whole line, and pastes a line copied that way above the caret's line (agg-gui's
//! `TextArea::with_line_clipboard_when_empty`), as VS Code does. The real widget tree
//! over a `MemoryPlatform` (`common/mod.rs`), the chord sent through the same `App` entry points
//! the shells use, the clipboard a simulated one (`agg_gui::clipboard::simulate`) so the test
//! never touches the user's.

mod common;

use agg_gui::{Key, TextArea};
use common::{Harness, DESKTOP};
use notewell_core::samples::demo_platform;

const LINES: &str = "/test/lines.txt";
const TEXT: &str = "first line\nsecond line\nthird line";

fn harness() -> Harness {
    let platform = demo_platform();
    platform.insert_file(LINES, TEXT.as_bytes().to_vec());
    let mut h = Harness::with_workspace(DESKTOP, platform, None);
    h.open(&[LINES]);
    h
}

fn is_dirty(h: &Harness) -> bool {
    h.state
        .workspace()
        .borrow()
        .active_document()
        .expect("a document")
        .is_dirty()
}

fn caret(h: &Harness) -> usize {
    h.state
        .workspace()
        .borrow()
        .active_document()
        .expect("a document")
        .edit_state()
        .borrow()
        .cursor
}

/// Put the caret at byte `at` of the active document with nothing selected.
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

#[test]
fn the_code_editor_copies_the_caret_line_when_nothing_is_selected() {
    let _clip = agg_gui::clipboard::simulate();
    let mut h = harness();
    let area: &TextArea = h.widget("TextArea");
    assert!(area.line_clipboard_when_empty());
    let at = TEXT.find("cond").expect("fixture text");
    place_caret(&mut h, at);
    agg_gui::clipboard::set_text("SENTINEL");
    h.command_key(Key::Char('c'), false);
    assert_eq!(
        agg_gui::clipboard::get_text().as_deref(),
        Some("second line\n")
    );
    assert_eq!(h.active_text(), TEXT, "copying leaves the text alone");
    let ws = h.state.workspace().borrow();
    let edit = ws.active_document().expect("a document").edit_state();
    let st = edit.borrow();
    assert_eq!((st.anchor, st.cursor), (at, at), "the caret stays put");
}

#[test]
fn the_last_line_is_copied_with_a_newline_added() {
    let _clip = agg_gui::clipboard::simulate();
    let mut h = harness();
    place_caret(&mut h, TEXT.len());
    h.command_key(Key::Char('c'), false);
    assert_eq!(
        agg_gui::clipboard::get_text().as_deref(),
        Some("third line\n")
    );
}

#[test]
fn cut_with_nothing_selected_takes_the_caret_line_out() {
    let _clip = agg_gui::clipboard::simulate();
    let mut h = harness();
    let at = TEXT.find("cond").expect("fixture text");
    place_caret(&mut h, at);
    h.command_key(Key::Char('x'), false);
    assert_eq!(
        agg_gui::clipboard::get_text().as_deref(),
        Some("second line\n")
    );
    assert_eq!(h.active_text(), "first line\nthird line");
    assert!(is_dirty(&h), "the cut is an edit");
    assert_eq!(caret(&h), "first line\nth".len(), "same column, next line");

    h.command_key(Key::Char('z'), false);
    assert_eq!(h.active_text(), TEXT, "one undo step brings it back");
}

#[test]
fn a_copied_line_pastes_above_the_caret_line() {
    let _clip = agg_gui::clipboard::simulate();
    let mut h = harness();
    place_caret(&mut h, 2); // "fi|rst line"
    h.command_key(Key::Char('c'), false);
    let at = TEXT.find("ird").expect("fixture text"); // "th|ird line"
    place_caret(&mut h, at);
    h.command_key(Key::Char('v'), false);
    assert_eq!(
        h.active_text(),
        "first line\nsecond line\nfirst line\nthird line"
    );
    assert!(is_dirty(&h));
    assert_eq!(
        caret(&h),
        at + "first line\n".len(),
        "the caret stays in its line"
    );

    h.command_key(Key::Char('v'), false);
    assert_eq!(
        h.active_text(),
        "first line\nsecond line\nfirst line\nfirst line\nthird line",
        "a second paste stacks above"
    );
}

#[test]
fn text_copied_some_other_way_pastes_at_the_caret() {
    let _clip = agg_gui::clipboard::simulate();
    let mut h = harness();
    place_caret(&mut h, 2);
    h.command_key(Key::Char('c'), false);
    agg_gui::clipboard::set_text("X\n");
    place_caret(&mut h, 2);
    h.command_key(Key::Char('v'), false);
    assert_eq!(h.active_text(), "fiX\nrst line\nsecond line\nthird line");
}
