//! Unit tests of `document.rs`: the caret's line and column, the line count, what makes a
//! document dirty, and an untitled document needing a path to save.

use super::*;
use crate::platform::MemoryPlatform;

#[test]
fn cursor_line_col_counts_chars() {
    let mut doc = Document::new_untitled(1);
    doc.set_text("ab\nçé🙂x".to_owned());
    doc.set_cursor("ab\nçé🙂".len());
    assert_eq!(doc.cursor_line_col(), (2, 4));
    doc.set_cursor(0);
    assert_eq!(doc.cursor_line_col(), (1, 1));
}

#[test]
fn line_count_follows_the_text() {
    let mut doc = Document::new_untitled(2);
    assert_eq!(doc.line_count(), 1);
    doc.set_text("a\n\nb\n".to_owned());
    assert_eq!(doc.line_count(), 4);
    doc.set_cursor(3);
    assert_eq!(doc.cursor_line_col(), (3, 1));
}

#[test]
fn dirty_follows_text_and_line_ending() {
    let p = MemoryPlatform::new().with_file("/d/a.txt", "one\n");
    let mut doc = Document::open_with_default_ending(&p, Path::new("/d/a.txt"), LineEnding::Lf)
        .expect("open");
    assert!(!doc.is_dirty());
    doc.set_text("two\n".to_owned());
    assert!(doc.is_dirty());
    doc.set_text("one\n".to_owned());
    assert!(!doc.is_dirty());
    doc.set_line_ending(LineEnding::CrLf);
    assert!(doc.is_dirty());
    doc.save(&p).expect("save");
    assert!(!doc.is_dirty());
    assert_eq!(p.file("/d/a.txt").expect("file"), b"one\r\n");
}

#[test]
fn untitled_needs_a_path() {
    let p = MemoryPlatform::new();
    let mut doc = Document::new_untitled(3);
    assert_eq!(doc.name(), "Untitled-3");
    assert!(matches!(doc.save(&p), Err(SaveError::NoPath)));
}
