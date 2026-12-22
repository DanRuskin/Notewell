//! The folder sidebar's right-click menu (`ui/folder_tree_menu.rs`), driven by real clicks
//! through the `App` (`common/mod.rs`): which entries a file row, a folder row and the header
//! get, what each entry does, that a right-click opens nothing by itself, that the menu opens
//! at the pointer for the right row in a scrolled tree and is not cut off by the sidebar, and
//! that the entries needing a desktop are there only when the platform has one
//! (`MemoryPlatform::allow_desktop`). The clipboard is a simulated one.
//!
//! `NOTEWELL_SNAPSHOT_DIR=dir cargo test --test ui_folder_tree_menu` writes the open menus
//! there (`tree-menu-*.png`).

mod common;

use std::path::{Path, PathBuf};

use agg_gui::widgets::menu::{menu_row_name, MenuItem};
use agg_gui::{
    find_widget_by_type, platform::override_platform_for_thread, Modifiers, MouseButton, Rect, Size,
};
use common::{Harness, DESKTOP, NARROW};
use notewell_core::samples::{demo_path, demo_platform, DEMO_ROOT};
use notewell_core::ui::folder_tree::{FolderTree, ROW_HEIGHT};
use notewell_core::ui::folder_tree_menu::{show_in_file_manager_label, FIND_LABEL};

const HEADER: (&str, &str) = ("SidebarHeader", "sidebar-header");
const TREE: (&str, &str) = ("FolderTree", "folder-tree");

const DEFAULT_APP: &str = "Open in Default App";

/// The sample folder over a platform with a desktop.
fn with_desktop(size: Size) -> Harness {
    let h = Harness::new(size);
    h.platform.allow_desktop();
    h
}

/// `path` as this system writes it.
fn native(path: &str) -> String {
    path.replace('/', std::path::MAIN_SEPARATOR_STR)
}

/// The screen rectangle (logical, Y up) of the open menu's row labelled `label` in `host`.
fn row(h: &Harness, host: (&str, &str), label: &str) -> Option<Rect> {
    let widget = find_widget_by_type(h.app.root(), host.0)?;
    let mut out = Vec::new();
    widget.find_named_targets(&menu_row_name(&MenuItem::action(label, "")), &mut out);
    let (at, r) = (h.rect(host.1), out.first()?.rect_local);
    Some(Rect::new(at.x + r.x, at.y + r.y, r.width, r.height))
}

fn is_open(h: &Harness, host: (&str, &str)) -> bool {
    find_widget_by_type(h.app.root(), host.0)
        .expect("the sidebar is shown")
        .has_active_modal()
}

/// Shell coordinates of the middle of the tree row showing `path`.
fn tree_point(h: &Harness, path: &Path) -> (f64, f64) {
    let center = h
        .widget::<FolderTree>("FolderTree")
        .row_center(path)
        .unwrap_or_else(|| panic!("{} is not in the tree", path.display()));
    let tree = h.rect("folder-tree");
    h.shell(tree.x + center.x, tree.y + center.y)
}

fn right_click(h: &mut Harness, relative: &str) -> (f64, f64) {
    let (x, y) = tree_point(h, &demo_path(relative));
    h.click_at(x, y, MouseButton::Right);
    assert!(is_open(h, TREE), "a right-click on {relative} opens a menu");
    (x, y)
}

fn choose(h: &mut Harness, host: (&str, &str), label: &str) {
    let r = row(h, host, label).unwrap_or_else(|| panic!("no row {label}"));
    let (x, y) = h.shell(r.x + r.width / 2.0, r.y + r.height / 2.0);
    h.click_at(x, y, MouseButton::Left);
    assert!(!is_open(h, host), "choosing {label} closes the menu");
}

/// The open menu lists exactly `want` out of every label the menu knows, top to bottom.
fn assert_rows(h: &Harness, host: (&str, &str), want: &[&str]) {
    let mut shown: Vec<(f64, &str)> = [
        "Open",
        "Expand",
        "Collapse",
        "Open as Sidebar Folder",
        FIND_LABEL,
        "Copy Path",
        "Copy Relative Path",
        "Copy Name",
        show_in_file_manager_label(),
        DEFAULT_APP,
    ]
    .into_iter()
    .filter_map(|label| row(h, host, label).map(|r| (r.y, label)))
    .collect();
    shown.sort_by(|a, b| b.0.total_cmp(&a.0));
    let shown: Vec<&str> = shown.into_iter().map(|(_, label)| label).collect();
    assert_eq!(shown, want);
}

fn clipboard() -> String {
    agg_gui::clipboard::get_text().unwrap_or_default()
}

fn sidebar_root(h: &Harness) -> Option<PathBuf> {
    h.state
        .workspace()
        .borrow()
        .sidebar_root()
        .map(Path::to_path_buf)
}

fn tab_names(h: &Harness) -> Vec<String> {
    let ws = h.state.workspace().borrow();
    ws.documents().iter().map(|d| d.name().to_owned()).collect()
}

#[test]
fn a_file_row_lists_the_file_entries_and_opens_nothing_by_itself() {
    for size in [DESKTOP, NARROW] {
        let mut h = with_desktop(size);
        h.open(&["/notewell/README.md"]);
        right_click(&mut h, "Cargo.toml");
        assert_rows(
            &h,
            TREE,
            &[
                "Open",
                "Copy Path",
                "Copy Relative Path",
                "Copy Name",
                show_in_file_manager_label(),
                DEFAULT_APP,
            ],
        );
        h.snapshot("tree-menu-file");
        assert_eq!(tab_names(&h), ["README.md"], "nothing opened");
        assert_eq!(h.state.workspace().borrow().active_index(), Some(0));
    }
}

#[test]
fn open_opens_a_pinned_tab() {
    let mut h = Harness::new(DESKTOP);
    right_click(&mut h, "Cargo.toml");
    choose(&mut h, TREE, "Open");
    assert_eq!(tab_names(&h), ["Cargo.toml"]);
    let ws = h.state.workspace().borrow();
    assert!(!ws.active_document().expect("a tab").preview, "pinned");
}

#[test]
fn a_folder_row_expands_collapses_and_becomes_the_root() {
    let mut h = with_desktop(DESKTOP);
    let inside = demo_path("notewell-core/src");
    let visible = |h: &Harness| {
        h.widget::<FolderTree>("FolderTree")
            .row_paths()
            .contains(&inside)
    };
    right_click(&mut h, "notewell-core");
    assert!(!visible(&h), "a right-click does not expand");
    assert_rows(
        &h,
        TREE,
        &[
            "Expand",
            "Open as Sidebar Folder",
            FIND_LABEL,
            "Copy Path",
            "Copy Relative Path",
            "Copy Name",
            show_in_file_manager_label(),
        ],
    );
    choose(&mut h, TREE, "Expand");
    assert!(visible(&h));

    right_click(&mut h, "notewell-core");
    assert!(row(&h, TREE, "Expand").is_none());
    h.snapshot("tree-menu-folder");
    choose(&mut h, TREE, "Collapse");
    assert!(!visible(&h));

    right_click(&mut h, "notewell-core");
    choose(&mut h, TREE, "Open as Sidebar Folder");
    assert_eq!(sidebar_root(&h), Some(demo_path("notewell-core")));
    assert!(visible(&h), "the tree lists the new root");
}

#[test]
fn the_copies_put_native_paths_on_the_clipboard_and_say_so() {
    let _clip = agg_gui::clipboard::simulate();
    let mut h = Harness::new(DESKTOP);
    right_click(&mut h, "notewell-core");
    choose(&mut h, TREE, "Expand");
    right_click(&mut h, "notewell-core/src");
    choose(&mut h, TREE, "Expand");
    let file = "notewell-core/src/lib.rs";
    for (label, want) in [
        ("Copy Path", native(&format!("{DEMO_ROOT}/{file}"))),
        ("Copy Relative Path", native(file)),
        ("Copy Name", "lib.rs".to_owned()),
    ] {
        right_click(&mut h, file);
        choose(&mut h, TREE, label);
        assert_eq!(clipboard(), want, "{label}");
        assert_eq!(h.state.message(), format!("Copied {want}"));
    }
    for (label, want) in [
        ("Copy Relative Path", native("notewell-core/src")),
        ("Copy Name", "src".to_owned()),
    ] {
        right_click(&mut h, "notewell-core/src");
        choose(&mut h, TREE, label);
        assert_eq!(clipboard(), want, "{label} of a folder");
    }
    assert!(tab_names(&h).is_empty());
}

#[test]
fn the_header_menu_is_for_the_root_folder() {
    let _clip = agg_gui::clipboard::simulate();
    let mut h = with_desktop(DESKTOP);
    let show = show_in_file_manager_label();
    h.click_named_with(HEADER.1, MouseButton::Right);
    assert_rows(&h, HEADER, &[FIND_LABEL, "Copy Path", "Copy Name", show]);
    h.snapshot("tree-menu-header");
    choose(&mut h, HEADER, "Copy Path");
    assert_eq!(clipboard(), native(DEMO_ROOT));
    h.click_named_with(HEADER.1, MouseButton::Right);
    choose(&mut h, HEADER, "Copy Name");
    assert_eq!(clipboard(), "notewell");
    h.click_named_with(HEADER.1, MouseButton::Right);
    choose(&mut h, HEADER, show);
    assert_eq!(
        h.platform.shown_in_file_manager(),
        [PathBuf::from(DEMO_ROOT)]
    );
}

#[test]
fn the_desktop_entries_hand_the_path_to_the_platform() {
    let mut h = with_desktop(DESKTOP);
    right_click(&mut h, "Cargo.toml");
    choose(&mut h, TREE, show_in_file_manager_label());
    right_click(&mut h, "notewell-core");
    choose(&mut h, TREE, show_in_file_manager_label());
    right_click(&mut h, "README.md");
    choose(&mut h, TREE, DEFAULT_APP);
    assert_eq!(
        h.platform.shown_in_file_manager(),
        [demo_path("Cargo.toml"), demo_path("notewell-core")]
    );
    assert_eq!(h.platform.opened_in_default_app(), [demo_path("README.md")]);
    assert!(tab_names(&h).is_empty());
}

#[test]
fn a_failed_handoff_reaches_the_status_bar() {
    let mut h = with_desktop(DESKTOP);
    for (label, start) in [
        (show_in_file_manager_label(), "Could not show "),
        (DEFAULT_APP, "Could not open "),
    ] {
        h.platform.insert_file(demo_path("Cargo.toml"), "x");
        right_click(&mut h, "Cargo.toml");
        h.platform.remove_file(demo_path("Cargo.toml"));
        choose(&mut h, TREE, label);
        let message = h.state.message();
        assert!(message.starts_with(start), "{message}");
        assert!(message.contains("does not exist"), "{message}");
    }
}

#[test]
fn without_a_desktop_its_entries_are_absent() {
    let _clip = agg_gui::clipboard::simulate();
    let mut h = Harness::new(DESKTOP);
    right_click(&mut h, "Cargo.toml");
    let copies = ["Copy Path", "Copy Relative Path", "Copy Name"];
    assert_rows(&h, TREE, &[&["Open"][..], &copies].concat());
    choose(&mut h, TREE, "Copy Name");
    right_click(&mut h, "notewell-core");
    assert_rows(
        &h,
        TREE,
        &[
            &["Expand", "Open as Sidebar Folder", FIND_LABEL][..],
            &copies,
        ]
        .concat(),
    );
    choose(&mut h, TREE, "Copy Name");
    h.click_named_with(HEADER.1, MouseButton::Right);
    assert_rows(&h, HEADER, &[FIND_LABEL, "Copy Path", "Copy Name"]);
}

#[test]
fn the_file_manager_goes_by_its_name_on_each_platform() {
    for (platform, label) in [
        (agg_gui::Platform::Windows, "Show in File Explorer"),
        (agg_gui::Platform::MacOS, "Reveal in Finder"),
        (agg_gui::Platform::Linux, "Show in File Manager"),
    ] {
        let _as = override_platform_for_thread(platform);
        assert_eq!(show_in_file_manager_label(), label);
    }
}

/// A folder of many files, the tree scrolled part way down it.
fn scrolled(size: Size) -> Harness {
    let platform = demo_platform();
    for i in 0..100 {
        platform.insert_file(demo_path(&format!("many{i:03}.txt")), "x\n");
    }
    platform.allow_desktop();
    let mut h = Harness::with_workspace(size, platform, None);
    let before = h.rect("folder-tree").y;
    let sidebar = h.rect("sidebar");
    let (x, y) = h.shell(sidebar.x + 40.0, sidebar.y + sidebar.height / 2.0);
    h.app.on_mouse_move(x, y);
    for _ in 0..8 {
        h.app
            .on_mouse_wheel_xy_mods(x, y, 0.0, -1.0, Modifiers::default());
        h.settle();
    }
    assert!(
        h.rect("folder-tree").y > before + ROW_HEIGHT,
        "the tree scrolled"
    );
    h
}

/// A file whose row is in the middle of the sidebar.
fn middle_file(h: &Harness) -> PathBuf {
    let sidebar = h.rect("sidebar");
    let middle = h.size.height - (sidebar.y + sidebar.height / 2.0);
    h.widget::<FolderTree>("FolderTree")
        .row_paths()
        .into_iter()
        .find(|p| (tree_point(h, p).1 - middle).abs() <= ROW_HEIGHT / 2.0)
        .expect("a row in the middle")
}

#[test]
fn in_a_scrolled_tree_the_menu_is_at_the_pointer_and_for_the_row_under_it() {
    let _clip = agg_gui::clipboard::simulate();
    for size in [DESKTOP, NARROW] {
        let mut h = scrolled(size);
        let file = middle_file(&h);
        let name = file.file_name().expect("a name").to_string_lossy();
        assert!(name.starts_with("many"), "{name}");
        let (x, y) = tree_point(&h, &file);
        h.click_at(x, y, MouseButton::Right);
        let first = row(&h, TREE, "Open").expect("the menu");
        let top = h.size.height - (first.y + first.height);
        assert!((first.x - x).abs() < 12.0, "{} beside {x}", first.x);
        // Hanging from the pointer, or moved up just enough to fit the window.
        let last = row(&h, TREE, DEFAULT_APP).expect("the whole menu is listed");
        assert!(last.y >= 0.0, "inside the window");
        assert!((top - y).abs() < 12.0 || last.y < 20.0, "{top} beside {y}");
        h.snapshot("tree-menu-scrolled");
        choose(&mut h, TREE, "Copy Name");
        assert_eq!(clipboard(), name);
    }
}

#[test]
fn the_menu_is_painted_beyond_the_sidebar_and_marks_its_row() {
    let mut h = scrolled(DESKTOP);
    let file = middle_file(&h);
    let (_, y) = tree_point(&h, &file);
    let tree = h.rect("folder-tree");
    // Off every row, so nothing is hovered in the frame to compare with.
    h.app.on_mouse_move(900.0, 20.0);
    h.settle();
    let before = h.frame();
    let width = h.size.width as usize;
    let pixel = |frame: &[u8], x: f64, y: f64| -> [u8; 4] {
        let i = (y as usize * width + x as usize) * 4;
        [frame[i], frame[i + 1], frame[i + 2], frame[i + 3]]
    };
    h.click_at(tree.x + tree.width - 30.0, y, MouseButton::Right);
    let copy = row(&h, TREE, "Copy Path").expect("the menu");
    let (right, mid) = (
        copy.x + copy.width,
        h.size.height - copy.y - copy.height / 2.0,
    );
    assert!(right > tree.x + tree.width + 20.0, "past the sidebar");
    // The pointer moves onto the menu, away from the row: the mark is not the hover.
    h.app.on_mouse_move(right - 20.0, mid);
    h.settle();
    let after = h.frame();
    let mark = (tree.x + 3.0, y);
    assert_ne!(
        pixel(&before, mark.0, mark.1),
        pixel(&after, mark.0, mark.1),
        "the row is marked"
    );
    let above = y - ROW_HEIGHT;
    assert_eq!(
        pixel(&before, mark.0, above),
        pixel(&after, mark.0, above),
        "and only that row"
    );
    assert_ne!(
        pixel(&before, right - 20.0, mid),
        pixel(&after, right - 20.0, mid),
        "the menu shows outside the sidebar"
    );
    // The active document's row, already filled as the selection, is marked too.
    h.click_at(900.0, 700.0, MouseButton::Left);
    h.state.open_preview(&file);
    h.settle();
    let active = h.frame();
    h.click_at(tree.x + tree.width - 30.0, y, MouseButton::Right);
    h.app.on_mouse_move(right - 20.0, mid);
    let marked = h.frame();
    assert_ne!(
        pixel(&active, mark.0, mark.1),
        pixel(&marked, mark.0, mark.1),
        "the active row is marked"
    );
    h.click_at(900.0, 700.0, MouseButton::Left);
    h.state.close_active();
    h.settle();
    h.click_at(tree.x + tree.width - 30.0, y, MouseButton::Right);
    // A press elsewhere closes it, and takes the mark away.
    h.click_at(900.0, 700.0, MouseButton::Left);
    assert!(!is_open(&h, TREE));
    let closed = h.frame();
    assert_eq!(
        pixel(&before, mark.0, mark.1),
        pixel(&closed, mark.0, mark.1)
    );
}

#[test]
fn the_action_is_for_the_file_clicked_even_if_the_rows_have_moved() {
    let _clip = agg_gui::clipboard::simulate();
    let mut h = Harness::new(DESKTOP);
    right_click(&mut h, "README.md");
    // The sidebar goes to another folder while the menu is open.
    h.state.set_sidebar_root(demo_path("notewell-core"));
    h.settle();
    choose(&mut h, TREE, "Copy Relative Path");
    assert_eq!(clipboard(), "README.md");
    assert_eq!(sidebar_root(&h), Some(demo_path("notewell-core")));
}

#[test]
fn the_wheel_does_not_scroll_the_tree_under_its_menu() {
    let mut h = scrolled(DESKTOP);
    let (x, y) = tree_point(&h, &middle_file(&h));
    h.click_at(x, y, MouseButton::Right);
    let at = h.rect("folder-tree").y;
    h.app
        .on_mouse_wheel_xy_mods(x - 20.0, y, 0.0, -2.0, Modifiers::default());
    h.settle();
    assert_eq!(h.rect("folder-tree").y, at);
    assert!(is_open(&h, TREE));
}

#[test]
fn a_right_click_leaves_the_keyboard_in_the_editor() {
    let _clip = agg_gui::clipboard::simulate();
    let mut h = Harness::new(DESKTOP);
    h.open(&["/notewell/Cargo.toml"]);
    h.click_named("editor-area");
    assert!(h.app.focused_is_text_input(), "the editor has the keyboard");
    right_click(&mut h, "README.md");
    choose(&mut h, TREE, "Copy Name");
    assert!(h.app.focused_is_text_input());
}
