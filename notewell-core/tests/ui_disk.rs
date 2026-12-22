//! A file changing under an open tab: clean tabs reload silently keeping the caret, dirty tabs
//! get the "changed on disk" banner (Reload after a confirm, or Keep mine), deleted files get
//! the "deleted on disk" banner (Keep open, then Save recreates the file, or Close), Notewell's
//! own saves never trigger it, a save over an unanswered change asks first, and a file touched
//! without changing is left alone. The poll runs on agg-gui's virtual clock.
//!
//! The same poll keeps the sidebar's tree up to date: also while search results hide it, and
//! under an open right-click menu, which stays where it is and for the row it was opened on.
//!
//! `NOTEWELL_SNAPSHOT_DIR=dir cargo test --test ui_disk` writes the two banners there
//! (`disk-changed-banner-*.png`, `disk-deleted-banner-*.png`).

mod common;

use agg_gui::clock;
use agg_gui::{DocumentTabs, Widget};
use common::search::{Search, ROOT};
use common::{Harness, DESKTOP, NARROW};
use notewell_core::samples::demo_platform;
use notewell_core::ui::disk_state::{DiskQuestion, DISK_POLL};
use notewell_core::ui::folder_tree::FolderTree;
use notewell_core::{DiskState, MemoryPlatform, Platform};
use std::path::{Path, PathBuf};

const NOTES: &str = "/notewell/notes.txt";

fn platform() -> MemoryPlatform {
    let p = demo_platform();
    p.insert_file(NOTES, "alpha\nbeta\ngamma\n");
    p
}

fn harness(size: agg_gui::Size) -> Harness {
    let mut h = Harness::with_workspace(size, platform(), None);
    h.open(&[NOTES]);
    h
}

fn disk_state(h: &Harness) -> DiskState {
    h.state
        .workspace()
        .borrow()
        .active_document()
        .expect("open")
        .disk_state()
}

fn is_dirty(h: &Harness) -> bool {
    h.state
        .workspace()
        .borrow()
        .active_document()
        .expect("open")
        .is_dirty()
}

#[test]
fn a_clean_tab_reloads_and_keeps_the_caret() {
    let mut h = harness(DESKTOP);
    {
        let mut ws = h.state.workspace().borrow_mut();
        let doc = ws.active_document_mut().expect("open");
        doc.set_cursor("alpha\nbe".len());
    }
    let edit = h
        .state
        .workspace()
        .borrow()
        .active_document()
        .expect("open")
        .edit_state();
    h.platform
        .change_externally(NOTES, "alpha\r\nBETA!\r\ngamma\r\ndelta\r\n");
    assert!(h.state.check_disk_now(), "the change is noticed");
    h.settle();
    assert_eq!(h.active_text(), "alpha\nBETA!\ngamma\ndelta\n");
    let ws = h.state.workspace().borrow();
    let doc = ws.active_document().expect("open");
    assert_eq!(doc.cursor(), "alpha\nbe".len(), "the caret stays put");
    assert!(!doc.is_dirty());
    assert_eq!(doc.disk_state(), DiskState::InSync);
    assert_eq!(
        doc.line_ending(),
        notewell_core::LineEnding::CrLf,
        "endings detected as on open"
    );
    assert!(
        std::rc::Rc::ptr_eq(&edit, &doc.edit_state()),
        "the same buffer, so the editor keeps its scroll"
    );
    drop(ws);
    assert!(!h.has("disk-banner"), "no banner for a clean reload");
}

#[test]
fn the_caret_is_clamped_into_a_shorter_file() {
    let h = harness(DESKTOP);
    {
        let mut ws = h.state.workspace().borrow_mut();
        ws.active_document_mut().expect("open").set_cursor(15);
    }
    h.platform.change_externally(NOTES, "é");
    h.state.check_disk_now();
    let ws = h.state.workspace().borrow();
    let doc = ws.active_document().expect("open");
    assert_eq!(doc.text(), "é");
    assert_eq!(doc.cursor(), 2, "clamped to the end, on a char boundary");
}

#[test]
fn the_poll_runs_every_couple_of_seconds() {
    let _clock = clock::scoped_virtual(None);
    let mut h = harness(DESKTOP);
    h.state.check_disk_now();
    h.platform.change_externally(NOTES, "changed\n");
    assert!(!h.state.poll_disk(), "not again within the interval");
    h.settle();
    assert_eq!(h.active_text(), "alpha\nbeta\ngamma\n");
    clock::advance(DISK_POLL);
    h.settle();
    assert_eq!(h.active_text(), "changed\n", "the frame's sync polled");
}

#[test]
fn a_touched_but_identical_file_is_left_alone() {
    let h = harness(DESKTOP);
    let version = h.state.workspace().borrow().version();
    assert!(h.platform.touch(NOTES));
    assert!(!h.state.check_disk_now(), "same bytes: nothing to do");
    assert_eq!(h.state.workspace().borrow().version(), version);
    let reloads = h
        .state
        .workspace()
        .borrow()
        .active_document()
        .expect("open")
        .reload_count();
    assert_eq!(reloads, 0, "not even reloaded");
    // And the same for a dirty tab: no banner.
    h.append_to_active("mine\n");
    assert!(h.platform.touch(NOTES));
    h.state.check_disk_now();
    assert_eq!(disk_state(&h), DiskState::InSync);
}

#[test]
fn notewells_own_save_does_not_trigger_the_banner() {
    let mut h = harness(DESKTOP);
    h.append_to_active("mine\n");
    h.state.save_active();
    assert_eq!(
        h.platform.file(NOTES).expect("file"),
        b"alpha\nbeta\ngamma\nmine\n"
    );
    assert!(!h.state.check_disk_now(), "our own write is not a change");
    h.append_to_active("more\n");
    assert!(!h.state.check_disk_now());
    h.settle();
    assert_eq!(disk_state(&h), DiskState::InSync);
    assert!(!h.has("disk-banner"));
}

#[test]
fn a_dirty_tab_gets_the_banner_and_keep_mine_answers_it() {
    let mut h = harness(DESKTOP);
    h.append_to_active("mine\n");
    h.platform.change_externally(NOTES, "theirs\n");
    h.state.check_disk_now();
    h.settle();
    assert_eq!(disk_state(&h), DiskState::Changed);
    assert!(h.has("disk-banner"));
    assert!(h.has("disk-reload") && h.has("disk-keep-mine"));
    assert_eq!(h.active_text(), "alpha\nbeta\ngamma\nmine\n", "edits kept");
    let banner = h.rect("disk-banner");
    let editor = h.rect("editor-area");
    assert!(
        banner.y >= editor.y + editor.height - 0.5,
        "the banner sits above the editor"
    );
    h.snapshot("disk-changed-banner");

    h.click_named("disk-keep-mine");
    assert_eq!(disk_state(&h), DiskState::InSync);
    assert!(!h.has("disk-banner"), "answered");
    assert!(is_dirty(&h));
    // Answered until the disk changes again: polls stay quiet, a save just writes.
    assert!(!h.state.check_disk_now());
    h.state.save_active();
    assert_eq!(h.state.disk_question(), None, "no question after Keep mine");
    assert_eq!(
        h.platform.file(NOTES).expect("file"),
        b"alpha\nbeta\ngamma\nmine\n"
    );
    // Typing back to the loaded text after Keep mine still leaves something to save.
    h.platform.change_externally(NOTES, "theirs again\n");
    h.append_to_active("x");
    h.state.check_disk_now();
    h.settle();
    assert_eq!(
        disk_state(&h),
        DiskState::Changed,
        "a new change asks again"
    );
}

#[test]
fn reload_on_a_dirty_tab_confirms_then_drops_the_edits() {
    let mut h = harness(NARROW);
    h.append_to_active("mine\n");
    h.platform.change_externally(NOTES, "theirs\n");
    h.state.check_disk_now();
    h.settle();
    h.snapshot("disk-changed-banner");
    h.click_named("disk-reload");
    let doc = h
        .state
        .workspace()
        .borrow()
        .active_document()
        .map(notewell_core::ui::state::doc_id);
    assert_eq!(
        h.state.disk_question(),
        Some(DiskQuestion::Reload(doc.expect("open"))),
        "asks before dropping the edits"
    );
    assert!(h.has("disk-confirm"));
    h.click_named("disk-cancel");
    assert_eq!(h.state.disk_question(), None);
    assert_eq!(
        h.active_text(),
        "alpha\nbeta\ngamma\nmine\n",
        "cancel keeps them"
    );
    assert_eq!(disk_state(&h), DiskState::Changed, "still unanswered");

    h.click_named("disk-reload");
    h.click_named("disk-confirm");
    assert_eq!(h.active_text(), "theirs\n");
    assert!(!is_dirty(&h));
    assert_eq!(disk_state(&h), DiskState::InSync);
    assert!(!h.has("disk-banner"));
}

#[test]
fn saving_over_an_unanswered_change_asks_first() {
    let mut h = harness(DESKTOP);
    h.append_to_active("mine\n");
    h.platform.change_externally(NOTES, "theirs\n");
    h.state.check_disk_now();
    h.settle();

    h.state.save_active();
    h.settle();
    assert!(
        matches!(h.state.disk_question(), Some(DiskQuestion::Overwrite(_))),
        "Save asks"
    );
    assert_eq!(
        h.platform.file(NOTES).expect("file"),
        b"theirs\n",
        "nothing written yet"
    );
    h.snapshot("disk-overwrite-question");
    h.click_named("disk-cancel");
    assert_eq!(h.platform.file(NOTES).expect("file"), b"theirs\n");

    h.state.save_all();
    h.settle();
    assert!(
        matches!(h.state.disk_question(), Some(DiskQuestion::Overwrite(_))),
        "Save all asks too"
    );
    h.click_named("disk-confirm");
    assert_eq!(
        h.platform.file(NOTES).expect("file"),
        b"alpha\nbeta\ngamma\nmine\n",
        "Overwrite writes"
    );
    assert!(!is_dirty(&h));
    assert_eq!(disk_state(&h), DiskState::InSync);
    assert!(!h.state.check_disk_now(), "and the write is ours");
}

#[test]
fn closing_a_dirty_tab_with_save_over_a_change_asks_too() {
    let mut h = harness(DESKTOP);
    h.append_to_active("mine\n");
    h.platform.change_externally(NOTES, "theirs\n");
    h.state.check_disk_now();
    h.state.close_active();
    h.settle();
    h.state.confirm_save();
    h.settle();
    assert!(matches!(
        h.state.disk_question(),
        Some(DiskQuestion::Overwrite(_))
    ));
    assert_eq!(h.platform.file(NOTES).expect("file"), b"theirs\n");
    assert_eq!(h.state.workspace().borrow().len(), 1, "the tab stays open");
}

#[test]
fn a_deleted_file_gets_its_banner_and_save_recreates_it() {
    let mut h = harness(DESKTOP);
    assert!(h.platform.remove_file(NOTES));
    h.state.check_disk_now();
    h.settle();
    assert_eq!(disk_state(&h), DiskState::Deleted);
    assert!(h.has("disk-keep-open") && h.has("disk-close"));
    assert_eq!(
        missing_marks(&h),
        vec![true],
        "the tab shows the file is missing"
    );
    h.snapshot("disk-deleted-banner");

    h.click_named("disk-keep-open");
    assert_eq!(disk_state(&h), DiskState::DeletedKept);
    assert!(!h.has("disk-banner"));
    assert!(is_dirty(&h), "the tab needs saving now");
    assert_eq!(missing_marks(&h), vec![true]);
    assert!(
        !h.state.check_disk_now(),
        "no new banner while it stays gone"
    );

    h.state.save_active();
    h.settle();
    assert_eq!(
        h.state.disk_question(),
        None,
        "a deleted file is just recreated"
    );
    assert_eq!(
        h.platform.file(NOTES).expect("recreated"),
        b"alpha\nbeta\ngamma\n"
    );
    assert_eq!(disk_state(&h), DiskState::InSync);
    assert!(!is_dirty(&h));
    assert_eq!(missing_marks(&h), vec![false]);
}

/// Which tabs are drawn as missing on disk (struck through), left to right.
fn missing_marks(h: &Harness) -> Vec<bool> {
    h.widget::<DocumentTabs>("DocumentTabs")
        .tabs()
        .iter()
        .map(|t| t.missing)
        .collect()
}

#[test]
fn close_on_the_deleted_banner_closes_the_tab() {
    let mut h = harness(DESKTOP);
    h.platform.remove_file(NOTES);
    h.state.check_disk_now();
    h.settle();
    h.click_named("disk-close");
    assert_eq!(h.state.workspace().borrow().len(), 0);
}

#[test]
fn a_read_failure_that_is_not_a_deletion_changes_nothing() {
    let h = harness(DESKTOP);
    h.platform.change_externally(NOTES, "theirs\n");
    h.platform
        .fail_reads(NOTES, std::io::ErrorKind::PermissionDenied);
    assert!(!h.state.check_disk_now());
    assert_eq!(h.active_text(), "alpha\nbeta\ngamma\n");
    h.platform.clear_read_failure(NOTES);
    assert!(h.state.check_disk_now(), "retried at the next check");
    assert_eq!(h.active_text(), "theirs\n");
}

#[test]
fn a_file_that_comes_back_unchanged_is_in_sync_again() {
    let h = harness(DESKTOP);
    let bytes = h.platform.file(NOTES).expect("file");
    h.platform.remove_file(NOTES);
    h.state.check_disk_now();
    assert_eq!(disk_state(&h), DiskState::Deleted);
    h.platform.insert_file(NOTES, bytes);
    h.state.check_disk_now();
    assert_eq!(disk_state(&h), DiskState::InSync);
    assert!(h.platform.file_stamp(Path::new(NOTES)).is_some());
}

#[test]
fn a_read_only_tab_reloads_like_a_clean_one() {
    let p = platform();
    p.insert_file("/notewell/bad.txt", vec![0xff, 0xfe, 0x00, 0xd8]);
    let mut h = Harness::with_workspace(DESKTOP, p, None);
    h.open(&["/notewell/bad.txt"]);
    assert!(
        h.state.active_read_only(),
        "bytes that do not decode open read-only"
    );
    h.platform
        .change_externally("/notewell/bad.txt", "now text\n");
    h.state.check_disk_now();
    h.settle();
    assert_eq!(h.active_text(), "now text\n");
    assert!(!h.state.active_read_only());
}

const MORE: [&str; 2] = ["/notewell/two.txt", "/notewell/three.txt"];

/// The harness with NOTES and the two MORE files open, all three with unsaved edits.
fn three_dirty_tabs() -> Harness {
    let p = platform();
    for path in MORE {
        p.insert_file(path, "one\n");
    }
    let mut h = Harness::with_workspace(DESKTOP, p, None);
    h.open(&[NOTES, MORE[0], MORE[1]]);
    {
        let mut ws = h.state.workspace().borrow_mut();
        for i in 0..3 {
            let doc = ws.document_mut(i).expect("open");
            let text = doc.text() + "mine\n";
            doc.set_text(text);
        }
    }
    h.settle();
    h
}

/// The name of the document the disk sheet asks about, if it asks to overwrite.
fn overwrite_question(h: &Harness) -> Option<String> {
    match h.state.disk_question() {
        Some(DiskQuestion::Overwrite(doc)) => Some(h.state.disk_question_name(doc)),
        _ => None,
    }
}

#[test]
fn save_all_asks_about_each_changed_file_in_turn() {
    let mut h = three_dirty_tabs();
    for path in [NOTES, MORE[0], MORE[1]] {
        h.platform.change_externally(path, "theirs\n");
    }
    h.state.save_all();
    h.settle();
    assert_eq!(overwrite_question(&h).as_deref(), Some("notes.txt"));
    h.click_named("disk-confirm");
    assert_eq!(
        h.platform.file(NOTES).expect("file"),
        b"alpha\nbeta\ngamma\nmine\n"
    );
    assert_eq!(
        overwrite_question(&h).as_deref(),
        Some("two.txt"),
        "goes on"
    );
    h.click_named("disk-cancel");
    assert_eq!(h.platform.file(MORE[0]).expect("file"), b"theirs\n", "kept");
    assert_eq!(
        overwrite_question(&h).as_deref(),
        Some("three.txt"),
        "goes on"
    );
    h.click_named("disk-confirm");
    assert_eq!(h.platform.file(MORE[1]).expect("file"), b"one\nmine\n");
    assert_eq!(h.state.disk_question(), None, "all answered");
}

#[test]
fn close_others_overwrites_a_changed_file_and_goes_on() {
    let mut h = three_dirty_tabs();
    h.platform.change_externally(MORE[0], "theirs\n");
    h.state.close_others(0);
    h.settle();
    assert_eq!(h.state.pending_close_name().as_deref(), Some("two.txt"));
    h.state.confirm_save();
    h.settle();
    assert_eq!(overwrite_question(&h).as_deref(), Some("two.txt"));
    h.click_named("disk-confirm");
    assert_eq!(h.platform.file(MORE[0]).expect("file"), b"one\nmine\n");
    assert_eq!(
        h.state.pending_close_name().as_deref(),
        Some("three.txt"),
        "the close goes on to the next dirty tab"
    );
    h.state.confirm_discard();
    h.settle();
    assert_eq!(h.state.workspace().borrow().len(), 1);
    assert_eq!(h.platform.file(MORE[1]).expect("file"), b"one\n");
}

#[test]
fn cancel_on_the_overwrite_question_stops_the_close() {
    let mut h = three_dirty_tabs();
    h.platform.change_externally(MORE[0], "theirs\n");
    h.state.close_others(0);
    h.settle();
    h.state.confirm_save();
    h.settle();
    h.click_named("disk-cancel");
    assert_eq!(h.state.pending_close_name(), None);
    assert_eq!(h.state.workspace().borrow().len(), 3, "nothing more closes");
    assert_eq!(h.platform.file(MORE[0]).expect("file"), b"theirs\n");
}

const BIG: &str = "/notewell/big.log";

/// The harness with a clean tab over a file too large to reload silently, which another
/// program has just changed (the poll has seen it).
fn clean_large_file_changed() -> (Harness, String) {
    use notewell_core::disk_watch::SILENT_RELOAD_LIMIT;
    let line = "a log line of ordinary length, as a log file has\n";
    let big = line.repeat(SILENT_RELOAD_LIMIT as usize / line.len() + 1);
    let p = platform();
    p.insert_file(BIG, big.clone());
    let mut h = Harness::with_workspace(DESKTOP, p, None);
    h.open(&[BIG]);
    h.platform.change_externally(BIG, big.clone() + "theirs\n");
    assert!(h.state.check_disk_now());
    h.settle();
    (h, big)
}

#[test]
fn a_clean_tab_offers_reload_or_dismiss() {
    let (mut h, big) = clean_large_file_changed();
    assert!(h.has("disk-reload") && h.has("disk-dismiss"));
    assert!(!h.has("disk-keep-mine"), "nothing of the user's to keep");
    h.click_named("disk-dismiss");
    assert!(!h.has("disk-banner"));
    assert!(!is_dirty(&h), "dismissing does not make the tab dirty");
    assert_eq!(h.active_text(), big, "the old text stays");
    assert!(!h.state.check_disk_now(), "the change counts as seen");
    assert!(!h.has("disk-banner"));

    h.platform.change_externally(BIG, big.clone() + "again\n");
    assert!(h.state.check_disk_now(), "a further change asks again");
    h.settle();
    assert!(h.has("disk-dismiss"));
    h.click_named("disk-dismiss");

    h.append_to_active("mine\n");
    h.settle();
    h.state.save_active();
    h.settle();
    assert!(
        matches!(h.state.disk_question(), Some(DiskQuestion::Overwrite(_))),
        "saving edits over the dismissed change still asks: {}",
        h.state.message()
    );
    assert_eq!(
        h.platform.file(BIG).expect("file"),
        (big + "again\n").into_bytes()
    );
}

#[test]
fn reload_on_a_clean_tab_needs_no_confirm() {
    let (mut h, big) = clean_large_file_changed();
    h.click_named("disk-reload");
    assert_eq!(h.state.disk_question(), None);
    assert_eq!(h.active_text(), big + "theirs\n");
    assert_eq!(disk_state(&h), DiskState::InSync);
    assert!(!h.has("disk-banner"));
}

#[test]
fn sidebar_tracks_external_changes_in_root_and_expanded_folders() {
    let _clock = clock::scoped_virtual(None);
    let mut h = Harness::new(DESKTOP);
    let tree = |h: &Harness| h.widget::<FolderTree>("FolderTree").row_paths();
    let row = h
        .widget::<FolderTree>("FolderTree")
        .row_center(Path::new("/notewell/notewell-core"))
        .unwrap();
    let rect = h.rect("folder-tree");
    let (x, y) = h.shell(rect.x + row.x, rect.y + row.y);
    h.click_at(x, y, agg_gui::MouseButton::Left);
    assert!(!h.state.check_disk_now());
    assert_eq!(
        h.widget::<FolderTree>("FolderTree").next_draw_deadline(),
        Some(clock::now() + DISK_POLL)
    );
    let nested = Path::new("/notewell/notewell-core/new.txt");
    h.platform.insert_file(NOTES, "root");
    h.platform.insert_file(nested, "nested");
    assert!(!h.state.poll_disk());
    clock::advance(DISK_POLL);
    assert!(h.state.poll_disk());
    assert!(agg_gui::animation::layout_requested());
    h.settle();
    assert!(tree(&h).contains(&NOTES.into()));
    assert!(tree(&h).contains(&nested.into()));
    assert!(h.platform.remove_file(NOTES));
    assert!(h.platform.remove_file(nested));
    clock::advance(DISK_POLL);
    h.settle();
    assert!(!tree(&h).contains(&NOTES.into()));
    assert!(!tree(&h).contains(&nested.into()));
    assert!(!h.state.check_disk_now());
}

#[test]
fn sidebar_shows_a_new_save_before_the_next_poll() {
    let _clock = clock::scoped_virtual(None);
    let mut h = Harness::new(DESKTOP);
    h.state.new_tab();
    h.platform.queue_save_path(Some(NOTES.into()));
    h.state.save_active_as();
    h.settle();
    assert!(h
        .widget::<FolderTree>("FolderTree")
        .row_center(Path::new(NOTES))
        .is_some());
}

/// `relative` in the folder [`Search`] has in its sidebar.
fn work(relative: &str) -> PathBuf {
    Path::new(ROOT).join(relative)
}

#[test]
fn expanding_a_folder_lists_it_again_between_polls() {
    let _clock = clock::scoped_virtual(None);
    let mut s = Search::new(DESKTOP);
    s.click_tree("src");
    s.click_tree("src");
    s.h.platform.insert_file(work("src/clicked.rs"), "x\n");
    s.click_tree("src");
    assert!(s.tree_rows().contains(&work("src/clicked.rs")));
    // The same through the menu.
    for label in ["Collapse", "Expand"] {
        s.h.platform.insert_file(work("src/menu.rs"), "x\n");
        s.click_tree_with("src", agg_gui::MouseButton::Right);
        s.choose("FolderTree", "folder-tree", label);
    }
    assert!(s.tree_rows().contains(&work("src/menu.rs")));
}

#[test]
fn files_created_while_search_results_hide_the_tree_are_in_it_afterwards() {
    let _clock = clock::scoped_virtual(None);
    let mut s = Search::with_files(DESKTOP, |p| {
        for i in 0..100 {
            p.insert_file(work(&format!("many{i:03}.txt")), "x\n");
        }
    });
    s.click_tree("src");
    for _ in 0..8 {
        s.h.wheel_over("sidebar", -1.0, agg_gui::Modifiers::default());
    }
    let top = |s: &Search| {
        let tree = s.h.rect("folder-tree");
        tree.y + tree.height
    };
    let (scrolled, mut want) = (top(&s), s.tree_rows());
    assert!(want.contains(&work("src/main.rs")), "expanded");
    s.search("needle");
    assert!(!s.has("folder-tree"));

    // One the poll sees while the results show, one it sees in the frame the tree returns.
    s.h.platform.insert_file(work("src/polled.rs"), "x\n");
    clock::advance(DISK_POLL);
    s.settle();
    assert!(!s.has("folder-tree"), "the results stay");
    s.h.platform.insert_file(work("zz-late.txt"), "x\n");
    clock::advance(DISK_POLL);
    s.click_named("folder-search-clear");

    let main = want.iter().position(|p| *p == work("src/main.rs"));
    want.insert(main.expect("listed") + 1, work("src/polled.rs"));
    want.push(work("zz-late.txt"));
    assert_eq!(s.tree_rows(), want, "both are listed, `src` still expanded");
    assert_eq!(top(&s), scrolled, "scrolled as before");
}

#[test]
fn an_open_tree_menu_stays_put_and_for_its_file_while_rows_come_and_go() {
    let _clock = clock::scoped_virtual(None);
    let _clip = agg_gui::clipboard::simulate();
    const COPY: (&str, &str, &str) = ("FolderTree", "folder-tree", "Copy Path");
    for adds in [true, false] {
        // `above.txt` sorts before the clicked `guide.md`.
        let mut s = Search::with_files(DESKTOP, |p| {
            if !adds {
                p.insert_file(work("above.txt"), "x\n");
            }
        });
        let index = |s: &Search| s.tree_rows().iter().position(|p| *p == work("guide.md"));
        let before = index(&s).expect("listed");
        s.click_tree_with("guide.md", agg_gui::MouseButton::Right);
        let at = s.menu_point(COPY.0, COPY.1, COPY.2);
        if adds {
            s.h.platform.insert_file(work("above.txt"), "x\n");
        } else {
            assert!(s.h.platform.remove_file(work("above.txt")));
        }
        clock::advance(DISK_POLL);
        s.settle();
        let moved = if adds { before + 1 } else { before - 1 };
        assert_eq!(index(&s), Some(moved), "the row moved under the menu");
        assert_eq!(
            s.menu_point(COPY.0, COPY.1, COPY.2),
            at,
            "the menu did not (a row added: {adds})"
        );
        s.h.click_at(at.0, at.1, agg_gui::MouseButton::Left);
        let copied = agg_gui::clipboard::get_text().unwrap_or_default();
        assert_eq!(copied.replace('\\', "/"), format!("{ROOT}/guide.md"));
    }
}
