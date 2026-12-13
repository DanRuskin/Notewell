//! Workspace operations (tabs, previews, closing, saving, titles), the session round trip, and
//! the web demo's sample folder.

use std::path::{Path, PathBuf};

use notewell_core::document::Document;
use notewell_core::encoding::LineEnding;
use notewell_core::platform::{MemoryPlatform, Platform};
use notewell_core::samples::{demo_path, demo_platform, DEMO_ROOT, SAMPLE_FILES, SAMPLE_PICTURES};
use notewell_core::{CloseOutcome, MarkdownView, SaveOutcome, Workspace};

fn p(s: &str) -> PathBuf {
    PathBuf::from(s)
}

fn tree() -> MemoryPlatform {
    MemoryPlatform::new()
        .with_file("/proj/a.txt", "alpha\n")
        .with_file("/proj/b.rs", "fn b() {}\n")
        .with_file("/proj/c.md", "# C\n")
        .with_file("/proj/src/mod.rs", "mod a;\n")
        .with_file("/proj/widgets/mod.rs", "mod w;\n")
}

fn workspace() -> Workspace {
    let mut ws = Workspace::new();
    ws.set_default_line_ending(LineEnding::Lf);
    ws
}

fn names(ws: &Workspace) -> Vec<String> {
    ws.documents().iter().map(|d| d.name().to_owned()).collect()
}

#[test]
fn opening_files_and_folders() {
    let platform = tree();
    let mut ws = workspace();
    let failures = ws.open_paths(&platform, &[p("/proj/a.txt"), p("/proj/missing.txt")]);
    assert_eq!(failures.len(), 1);
    assert_eq!(names(&ws), ["a.txt"]);
    assert_eq!(ws.sidebar_root(), Some(Path::new("/proj")));
    ws.open_paths(&platform, &[p("/proj/src"), p("/proj/b.rs")]);
    assert_eq!(ws.sidebar_root(), Some(Path::new("/proj/src")));
    assert_eq!(ws.active_index(), Some(1));
    // Re-opening activates instead of duplicating.
    let before = ws.version();
    ws.open_paths(&platform, &[p("/proj/a.txt")]);
    assert_eq!(names(&ws), ["a.txt", "b.rs"]);
    assert_eq!(ws.active_index(), Some(0));
    assert!(ws.version() > before);
}

#[test]
fn preview_tabs_are_replaced_until_pinned_or_edited() {
    let platform = tree();
    let mut ws = workspace();
    ws.open_paths(&platform, &[p("/proj/a.txt")]);
    ws.open_preview(&platform, Path::new("/proj/b.rs"))
        .expect("preview");
    assert_eq!(names(&ws), ["a.txt", "b.rs"]);
    assert!(ws.documents()[1].preview);
    ws.open_preview(&platform, Path::new("/proj/c.md"))
        .expect("preview");
    assert_eq!(names(&ws), ["a.txt", "c.md"], "preview replaced in place");
    assert_eq!(ws.active_index(), Some(1));

    ws.pin(1);
    ws.open_preview(&platform, Path::new("/proj/b.rs"))
        .expect("preview");
    assert_eq!(names(&ws), ["a.txt", "c.md", "b.rs"]);

    // Editing the preview keeps it.
    ws.document_mut(2)
        .expect("doc")
        .set_text("edited".to_owned());
    assert!(ws.pin_edited_previews());
    ws.open_preview(&platform, Path::new("/proj/src/mod.rs"))
        .expect("preview");
    assert_eq!(names(&ws), ["a.txt", "c.md", "b.rs", "mod.rs"]);

    // Opening the preview's file for real pins it.
    ws.open_paths(&platform, &[p("/proj/src/mod.rs")]);
    assert!(!ws.documents()[3].preview);
}

#[test]
fn duplicate_names_get_their_folder() {
    let platform = tree();
    let mut ws = workspace();
    ws.open_paths(
        &platform,
        &[
            p("/proj/src/mod.rs"),
            p("/proj/widgets/mod.rs"),
            p("/proj/a.txt"),
        ],
    );
    ws.new_tab();
    assert_eq!(
        ws.tab_titles(),
        ["mod.rs — src", "mod.rs — widgets", "a.txt", "Untitled-1"]
    );
}

#[test]
fn tabs_cycle_and_move() {
    let platform = tree();
    let mut ws = workspace();
    ws.open_paths(
        &platform,
        &[p("/proj/a.txt"), p("/proj/b.rs"), p("/proj/c.md")],
    );
    assert_eq!(ws.active_index(), Some(2));
    ws.next_tab();
    assert_eq!(ws.active_index(), Some(0));
    ws.prev_tab();
    assert_eq!(ws.active_index(), Some(2));
    ws.move_tab(2, 0);
    assert_eq!(names(&ws), ["c.md", "a.txt", "b.rs"]);
    assert_eq!(
        ws.active_index(),
        Some(0),
        "the moved active tab stays active"
    );
    ws.activate(1);
    ws.move_tab(0, 2);
    assert_eq!(names(&ws), ["a.txt", "b.rs", "c.md"]);
    assert_eq!(ws.active_index(), Some(0), "a.txt is still active");
}

#[test]
fn closing_asks_for_dirty_tabs() {
    let platform = tree();
    let mut ws = workspace();
    ws.open_paths(
        &platform,
        &[p("/proj/a.txt"), p("/proj/b.rs"), p("/proj/c.md")],
    );
    ws.document_mut(1)
        .expect("doc")
        .set_text("changed".to_owned());
    assert_eq!(ws.close(1), CloseOutcome::NeedsConfirm);
    assert_eq!(ws.len(), 3);
    assert_eq!(ws.close(7), CloseOutcome::NoSuchTab);
    assert_eq!(ws.close(2), CloseOutcome::Closed);
    assert_eq!(ws.active_index(), Some(1));
    ws.force_close(1);
    assert_eq!(names(&ws), ["a.txt"]);

    ws.open_paths(
        &platform,
        &[p("/proj/b.rs"), p("/proj/c.md"), p("/proj/src/mod.rs")],
    );
    ws.document_mut(2)
        .expect("doc")
        .set_text("dirty".to_owned());
    let left = ws.close_others(1);
    assert_eq!(names(&ws), ["b.rs", "c.md"]);
    assert_eq!(left, [1]);
    assert_eq!(ws.active_index(), Some(0));
    let left = ws.close_to_right(0);
    assert_eq!(left, [1]);
    ws.force_close(1);
    ws.force_close(0);
    assert!(ws.is_empty());
    assert_eq!(ws.window_title(), "Notewell");
}

#[test]
fn saving_and_titles() {
    let platform = tree();
    let mut ws = workspace();
    ws.open_paths(&platform, &[p("/proj/a.txt")]);
    ws.new_tab();
    ws.active_document_mut()
        .expect("doc")
        .set_text("new text".to_owned());
    assert_eq!(ws.window_title(), "● Untitled-1 — Notewell");

    // Cancelling the dialog saves nothing.
    assert_eq!(
        ws.save_active(&platform).expect("ok"),
        SaveOutcome::Cancelled
    );
    platform.queue_save_path(Some(p("/proj/new.md")));
    assert_eq!(ws.save_active(&platform).expect("ok"), SaveOutcome::Saved);
    assert_eq!(
        platform.save_requests().last().map(|r| r.0.clone()),
        Some("Untitled-1.txt".to_owned())
    );
    assert_eq!(platform.file("/proj/new.md").expect("saved"), b"new text");
    assert_eq!(ws.window_title(), "new.md — Notewell");
    assert!(ws.active_document().expect("doc").language().is_markdown());

    ws.document_mut(0)
        .expect("doc")
        .set_text("alpha 2\n".to_owned());
    assert!(ws.save_all(&platform).is_empty());
    assert_eq!(platform.file("/proj/a.txt").expect("saved"), b"alpha 2\n");

    ws.set_markdown_view(MarkdownView::Split);
    assert_eq!(
        ws.active_document().expect("doc").markdown_view,
        MarkdownView::Split
    );
}

#[test]
fn session_round_trip() {
    let platform = tree();
    let mut ws = workspace();
    ws.open_paths(
        &platform,
        &[p("/proj/a.txt"), p("/proj/c.md"), p("/proj/b.rs")],
    );
    ws.document_mut(0)
        .expect("doc")
        .set_text("unsaved alpha\n".to_owned());
    ws.document_mut(0).expect("doc").set_cursor(3);
    ws.activate(1);
    ws.set_markdown_view(MarkdownView::Source);
    ws.new_tab();
    ws.active_document_mut()
        .expect("doc")
        .set_text("scratch".to_owned());
    ws.set_word_wrap(true);
    ws.toggle_sidebar();
    ws.activate(1);
    let json = ws.to_session_json();
    assert!(!json.contains("fn b()"), "clean tabs store no text");

    // c.md disappears with nothing unsaved; a.txt disappears with unsaved text.
    platform.remove_file("/proj/c.md");
    platform.remove_file("/proj/a.txt");
    let back = Workspace::restore(&platform, &json);
    assert_eq!(names(&back), ["a.txt", "b.rs", "Untitled-1"]);
    let a = back.document(0).expect("a");
    assert!(a.is_dirty());
    assert_eq!(a.path(), Some(Path::new("/proj/a.txt")));
    assert_eq!(a.text(), "unsaved alpha\n");
    assert_eq!(a.cursor(), 3);
    assert!(!back.document(1).expect("b").is_dirty());
    assert_eq!(back.document(2).expect("u").text(), "scratch");
    assert!(back.word_wrap());
    assert!(!back.sidebar_visible());
    assert_eq!(back.sidebar_root(), Some(Path::new("/proj")));
    assert_eq!(
        back.active_index(),
        Some(1),
        "the skipped active tab falls to its successor"
    );

    // The untitled counter continues past restored untitled tabs.
    let mut back = back;
    back.new_tab();
    assert_eq!(back.active_document().expect("doc").name(), "Untitled-2");

    // Unsaved text over a file that still exists comes back dirty; markdown view kept.
    let platform = tree();
    let mut ws = workspace();
    ws.open_paths(&platform, &[p("/proj/c.md")]);
    ws.set_markdown_view(MarkdownView::Split);
    ws.active_document_mut()
        .expect("doc")
        .set_text("# Changed\n".to_owned());
    ws.save_session(&platform);
    let back = Workspace::load_session(&platform);
    let c = back.document(0).expect("c");
    assert!(c.is_dirty());
    assert_eq!(c.text(), "# Changed\n");
    assert_eq!(c.markdown_view, MarkdownView::Split);
}

#[test]
fn corrupt_sessions_give_an_empty_workspace() {
    let platform = tree();
    for json in [
        "",
        "{",
        "null",
        "[1,2]",
        r#"{"version": 99, "tabs": []}"#,
        "\u{0}",
    ] {
        assert!(Workspace::restore(&platform, json).is_empty(), "{json:?}");
    }
    assert!(Workspace::load_session(&platform).is_empty());
}

#[test]
fn demo_platform_lists_folders_first() {
    let platform = demo_platform();
    let root = platform.list_dir(Path::new(DEMO_ROOT)).expect("root");
    let first_file = root.iter().position(|e| !e.is_dir).expect("files");
    assert!(root[..first_file].iter().all(|e| e.is_dir));
    assert!(root[first_file..].iter().all(|e| !e.is_dir));
    let dirs: Vec<_> = root
        .iter()
        .filter(|e| e.is_dir)
        .map(|e| e.name.as_str())
        .collect();
    assert_eq!(dirs, [".github", "assets", "notewell-core", "web"]);
    for (relative, contents) in SAMPLE_FILES {
        assert_eq!(
            platform.read_file(&demo_path(relative)).expect("sample"),
            contents.as_bytes()
        );
    }
    for (relative, bytes) in SAMPLE_PICTURES {
        assert_eq!(
            platform
                .read_file(&demo_path(relative))
                .expect("sample picture"),
            *bytes
        );
    }
    let mut ws = workspace();
    ws.open_paths(&platform, &[demo_path("README.md")]);
    assert_eq!(ws.sidebar_root(), Some(Path::new(DEMO_ROOT)));
}

#[test]
fn the_untitled_counter_saturates() {
    let platform = tree();
    let json = r#"{"version": 1, "tabs": [{"untitled_name": "Untitled-4294967295",
        "unsaved_text": "x", "line_ending": "Lf"}]}"#;
    let mut ws = Workspace::restore(&platform, json);
    assert_eq!(names(&ws), ["Untitled-4294967295"]);
    ws.new_tab();
    ws.new_tab();
    assert_eq!(ws.len(), 3, "no overflow panic");
    let json = r#"{"version": 1, "untitled_counter": 4294967295, "tabs": []}"#;
    let mut ws = Workspace::restore(&platform, json);
    ws.new_tab();
    assert_eq!(ws.len(), 1);
}

#[test]
fn unsaved_text_over_a_now_unreadable_encoding_is_recovered() {
    let platform = tree();
    let mut ws = workspace();
    ws.open_paths(&platform, &[p("/proj/a.txt")]);
    ws.active_document_mut()
        .expect("doc")
        .set_text("my edits\n".to_owned());
    let json = ws.to_session_json();
    // Between runs the file is replaced by bytes that are not UTF-8.
    platform.insert_file("/proj/a.txt", b"bad \xFF\xFE bytes".to_vec());
    let mut back = Workspace::restore(&platform, &json);
    assert_eq!(names(&back), ["a.txt", "a.txt (recovered)"]);
    let original = back.document(0).expect("original");
    assert!(original.is_read_only());
    assert!(!original.is_dirty());
    let recovered = back.document(1).expect("recovered");
    assert!(recovered.is_untitled(), "no path: it goes through Save As");
    assert!(recovered.is_dirty());
    assert_eq!(recovered.text(), "my edits\n");
    let notices = back.take_notices();
    assert_eq!(notices.len(), 1);
    assert!(notices[0].contains("a.txt"), "{notices:?}");
    assert!(back.take_notices().is_empty());
}

#[test]
fn unsaved_text_over_a_changed_file_becomes_a_conflict_tab() {
    let platform = tree();
    let mut ws = workspace();
    ws.open_paths(&platform, &[p("/proj/a.txt"), p("/proj/b.rs")]);
    ws.document_mut(0)
        .expect("doc")
        .set_text("my edits\n".to_owned());
    ws.document_mut(1)
        .expect("doc")
        .set_text("fn mine() {}\n".to_owned());
    let json = ws.to_session_json();
    // a.txt is edited elsewhere between runs; b.rs is not.
    platform.insert_file("/proj/a.txt", "edited elsewhere\n");
    let mut back = Workspace::restore(&platform, &json);
    assert_eq!(names(&back), ["a.txt", "a.txt (conflict)", "b.rs"]);
    let disk = back.document(0).expect("disk version");
    assert!(!disk.is_dirty());
    assert_eq!(disk.text(), "edited elsewhere\n");
    let conflict = back.document(1).expect("conflict");
    assert!(conflict.is_untitled() && conflict.is_dirty());
    assert_eq!(conflict.text(), "my edits\n");
    let b = back.document(2).expect("b");
    assert_eq!(b.path(), Some(Path::new("/proj/b.rs")));
    assert_eq!(
        b.text(),
        "fn mine() {}\n",
        "an unchanged base restores in place"
    );
    let notices = back.take_notices();
    assert_eq!(notices.len(), 1);
    assert!(
        notices[0].contains("a.txt changed on disk since your unsaved edits"),
        "{notices:?}"
    );
    // Saving the session again keeps the conflict text (as an untitled tab).
    let again = Workspace::restore(&platform, &back.to_session_json());
    assert_eq!(names(&again), ["a.txt", "a.txt (conflict)", "b.rs"]);
}

#[test]
fn sessions_without_a_fingerprint_restore_unsaved_text_in_place() {
    let platform = tree();
    let json = r#"{"version": 1, "tabs": [{"path": "/proj/a.txt",
        "unsaved_text": "old session edits\n", "line_ending": "Lf"}]}"#;
    let mut back = Workspace::restore(&platform, json);
    assert_eq!(names(&back), ["a.txt"]);
    let a = back.document(0).expect("a");
    assert_eq!(a.path(), Some(Path::new("/proj/a.txt")));
    assert_eq!(a.text(), "old session edits\n");
    assert!(a.is_dirty());
    assert!(back.take_notices().is_empty());
}

#[test]
fn unreadable_files_keep_their_tabs_and_refuse_to_save() {
    let platform = tree();
    let mut ws = workspace();
    ws.open_paths(&platform, &[p("/proj/a.txt"), p("/proj/b.rs")]);
    ws.document_mut(1)
        .expect("doc")
        .set_text("fn mine() {}\n".to_owned());
    let json = ws.to_session_json();
    platform.fail_reads("/proj/a.txt", std::io::ErrorKind::PermissionDenied);
    platform.fail_reads("/proj/b.rs", std::io::ErrorKind::PermissionDenied);
    let mut back = Workspace::restore(&platform, &json);
    assert_eq!(names(&back), ["a.txt", "b.rs"], "no tab is forgotten");
    let a = back.document(0).expect("a");
    assert!(a.is_read_only() && !a.is_dirty());
    assert_eq!(a.text(), "");
    assert!(a
        .read_only_reason()
        .expect("reason")
        .contains("Could not read"));
    let b = back.document(1).expect("b");
    assert!(b.is_read_only() && b.is_dirty());
    assert_eq!(b.text(), "fn mine() {}\n");
    assert_eq!(b.path(), Some(Path::new("/proj/b.rs")));
    assert_eq!(back.take_notices().len(), 2);

    // Neither save can overwrite the unseen files.
    back.activate(0);
    assert!(back.save_active(&platform).is_err());
    back.activate(1);
    assert!(back.save_active(&platform).is_err());
    assert_eq!(platform.file("/proj/a.txt").expect("a"), b"alpha\n");
    assert_eq!(platform.file("/proj/b.rs").expect("b"), b"fn b() {}\n");

    // The session still names both; once readable they come back normally.
    let json = back.to_session_json();
    platform.clear_read_failure("/proj/a.txt");
    platform.clear_read_failure("/proj/b.rs");
    let again = Workspace::restore(&platform, &json);
    assert_eq!(names(&again), ["a.txt", "b.rs"]);
    assert_eq!(again.document(0).expect("a").text(), "alpha\n");
    assert!(!again.document(0).expect("a").is_read_only());
    assert_eq!(again.document(1).expect("b").text(), "fn mine() {}\n");
    assert!(again.document(1).expect("b").is_dirty());

    // Save As to a new file keeps the edits of an unreadable tab.
    back.activate(1);
    platform.queue_save_path(Some(p("/proj/mine.rs")));
    assert_eq!(
        back.save_active_as(&platform).expect("save as"),
        SaveOutcome::Saved
    );
    assert_eq!(
        platform.file("/proj/mine.rs").expect("written"),
        b"fn mine() {}\n"
    );
}

#[test]
fn read_only_tabs_save_as_to_a_new_file() {
    let platform = tree();
    platform.insert_file("/proj/bad.txt", b"x\xFFy\n".to_vec());
    let mut ws = workspace();
    ws.open_paths(&platform, &[p("/proj/bad.txt")]);
    assert!(ws.active_document().expect("doc").is_read_only());
    assert!(
        ws.save_active(&platform).is_err(),
        "plain save stays refused"
    );
    platform.queue_save_path(Some(p("/proj/bad.txt")));
    assert!(ws.save_active_as(&platform).is_err(), "not over itself");
    platform.queue_save_path(Some(p("/proj/good.txt")));
    assert_eq!(
        ws.save_active_as(&platform).expect("save as"),
        SaveOutcome::Saved
    );
    let doc = ws.active_document().expect("doc");
    assert!(!doc.is_read_only());
    assert_eq!(doc.path(), Some(Path::new("/proj/good.txt")));
    assert_eq!(
        platform.file("/proj/good.txt").expect("written"),
        "x\u{FFFD}y\n".as_bytes()
    );
    assert_eq!(platform.file("/proj/bad.txt").expect("kept"), b"x\xFFy\n");
}

#[test]
fn one_file_gets_one_tab_however_its_path_is_spelt() {
    let platform = tree();
    let mut ws = workspace();
    ws.open_paths(&platform, &[p("/proj/a.txt"), p("/proj/src/../a.txt")]);
    ws.open_paths(&platform, &[p("/proj/./a.txt")]);
    assert_eq!(names(&ws), ["a.txt"]);
    assert_eq!(ws.find(&platform, Path::new("/proj/x/../a.txt")), Some(0));
    if cfg!(windows) {
        ws.open_paths(&platform, &[p("/PROJ/A.TXT")]);
        assert_eq!(names(&ws), ["a.txt"], "Windows paths ignore case");
    }

    // Duplicate paths in a session come back as one tab.
    let json = r#"{"version": 1, "active": 2, "tabs": [{"path": "/proj/a.txt"},
        {"path": "/proj/b.rs"}, {"path": "/proj/./a.txt"}]}"#;
    let back = Workspace::restore(&platform, json);
    assert_eq!(names(&back), ["a.txt", "b.rs"]);
    assert_eq!(
        back.active_index(),
        Some(0),
        "the repeat's tab stays active"
    );
}

#[test]
fn save_as_onto_a_file_open_in_another_tab() {
    let platform = tree();
    let mut ws = workspace();
    ws.open_paths(&platform, &[p("/proj/a.txt"), p("/proj/b.rs")]);
    ws.new_tab();
    ws.active_document_mut()
        .expect("doc")
        .set_text("new\n".to_owned());

    // b.rs is clean: its tab closes and the untitled tab takes the file.
    platform.queue_save_path(Some(p("/proj/./b.rs")));
    assert_eq!(
        ws.save_active_as(&platform).expect("save as"),
        SaveOutcome::Saved
    );
    assert_eq!(names(&ws), ["a.txt", "b.rs"]);
    assert_eq!(ws.active_index(), Some(1));
    assert_eq!(ws.active_document().expect("doc").text(), "new\n");
    assert_eq!(platform.file("/proj/b.rs").expect("b"), b"new\n");

    // a.txt is dirty: refused, nothing written, both tabs stay.
    ws.document_mut(0)
        .expect("a")
        .set_text("unsaved a\n".to_owned());
    platform.queue_save_path(Some(p("/proj/a.txt")));
    let err = ws.save_active_as(&platform).expect_err("refused");
    assert!(matches!(err, notewell_core::SaveError::OpenInAnotherTab(_)));
    assert!(err.to_string().contains("open in another tab"));
    assert_eq!(names(&ws), ["a.txt", "b.rs"]);
    assert_eq!(platform.file("/proj/a.txt").expect("a"), b"alpha\n");
}

#[test]
fn document_ids_are_unique_and_never_reused() {
    let first = Document::new_untitled(1);
    let id = first.id();
    drop(first);
    // A new document may well get the freed buffer's address; it never gets the old id.
    let second = Document::new_untitled(2);
    assert_ne!(second.id(), id);
    let third = Document::new_untitled(3);
    assert_ne!(third.id(), second.id());
}

/// Restored unsaved text is where undo stops, as text opened from a file is: undo never empties
/// the tab or brings back the file's text over the edits the session kept.
#[test]
fn restored_unsaved_text_is_where_undo_stops() {
    let platform = tree();
    let in_place = r#"{"version": 1, "tabs": [{"path": "/proj/a.txt",
        "unsaved_text": "old session edits\n", "line_ending": "Lf"}]}"#;
    let back = Workspace::restore(&platform, in_place);
    let a = back.document(0).expect("a");
    assert_eq!(a.text(), "old session edits\n");
    assert!(!a.history().can_undo(), "restored in place");

    let missing = r#"{"version": 1, "tabs": [{"path": "/proj/gone.txt",
        "unsaved_text": "kept\n", "line_ending": "Lf"}]}"#;
    let back = Workspace::restore(&platform, missing);
    let gone = back.document(0).expect("gone");
    assert_eq!(gone.text(), "kept\n");
    assert!(!gone.history().can_undo(), "restored for a missing file");
}
