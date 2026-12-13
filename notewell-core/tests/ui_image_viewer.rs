//! The image viewer in the real widget tree (`ui/image_viewer.rs`): a picture's tab shows the
//! picture fitted, over a checkerboard where it is transparent; the wheel, Ctrl+wheel and the
//! keys zoom it (the editor zoom of text tabs untouched), a drag pans it; the status bar shows
//! its format, size and zoom; Find, Go to line and Save do nothing to it; it closes without
//! asking; a change on disk shows; files dropped on the window open (paths natively, contents
//! in the browser); an SVG has Rendered and Source views.
//!
//! `NOTEWELL_SNAPSHOT_DIR=dir cargo test --test ui_image_viewer` writes the viewer fitted and
//! zoomed in (`image-viewer-*.png`) and an SVG rendered (`svg-rendered-*.png`).

mod common;

use std::path::{Path, PathBuf};

use agg_gui::{DroppedFileData, Key, Modifiers, MouseButton};
use common::{command, Harness, DESKTOP};
use notewell_core::document::Document;
use notewell_core::picture::ViewerState;
use notewell_core::viewer::{ImageView, PictureSize};
use notewell_core::{MarkdownView, MemoryPlatform, Platform, Workspace};

const RED: [u8; 4] = [255, 0, 0, 255];
const CLEAR: [u8; 4] = [0, 0, 0, 0];

/// A `w`×`h` PNG whose left half is `left` and right half `right`.
fn halves(w: u32, h: u32, left: [u8; 4], right: [u8; 4]) -> Vec<u8> {
    let mut pixels = Vec::with_capacity((w * h * 4) as usize);
    for _ in 0..h {
        for x in 0..w {
            pixels.extend_from_slice(if x < w / 2 { &left } else { &right });
        }
    }
    agg_gui::encode_png_rgba_at_density(&pixels, w, h, 1).expect("encodes")
}

const SVG: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"200\" height=\"100\">\
                   <rect width=\"200\" height=\"100\" fill=\"#0000ff\"/></svg>\n";

fn harness() -> Harness {
    let platform = MemoryPlatform::new()
        .with_file("/pics/small.png", halves(200, 100, RED, CLEAR))
        .with_file("/pics/big.png", halves(2400, 1200, RED, [0, 255, 0, 255]))
        .with_file("/pics/notes.txt", "some text\n")
        .with_file("/pics/box.svg", SVG);
    let mut ws = Workspace::new();
    ws.set_sidebar_root(Some(PathBuf::from("/pics")));
    Harness::with_workspace(DESKTOP, platform, Some(ws))
}

fn active<R>(h: &Harness, f: impl FnOnce(&Document) -> R) -> R {
    let ws = h.state.workspace().borrow();
    f(ws.active_document().expect("a tab is open"))
}

fn viewer(h: &Harness) -> ViewerState {
    active(h, |d| *d.viewer().expect("a picture"))
}

fn zoom(h: &Harness) -> f64 {
    active(h, |d| {
        let size = d.picture_size().expect("decoded");
        d.viewer().and_then(|v| v.zoom(size)).expect("laid out")
    })
}

fn key(h: &mut Harness, key: Key) {
    h.app.on_key_down(key.clone(), Modifiers::default());
    h.app.on_key_up(key, Modifiers::default());
    h.settle();
}

/// The window's pixel at logical `(x, y)` (Y up).
fn pixel(h: &mut Harness, x: f64, y: f64) -> [u8; 4] {
    let pixels = h.frame();
    let (w, height) = (h.size.width as usize, h.size.height as usize);
    let row = height - 1 - y.floor() as usize;
    let i = (row * w + x.floor() as usize) * 4;
    [pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]]
}

#[test]
fn a_picture_shows_fitted_over_a_checkerboard() {
    let mut h = harness();
    h.open(&["/pics/small.png"]);
    assert!(h.has("image-viewer"), "the viewer, not the text editor");
    assert!(h.rect_of("find-bar").is_none());
    assert!(
        (zoom(&h) - 1.0).abs() < 1e-9,
        "a small picture is not blown up"
    );
    let r = h.rect("image-viewer");
    let (cx, cy) = (r.x + r.width / 2.0, r.y + r.height / 2.0);
    assert_eq!(pixel(&mut h, cx - 50.0, cy), RED, "the opaque half");
    // The transparent half shows the checkerboard: two greys, neither the picture nor the
    // editor's background.
    let a = pixel(&mut h, cx + 4.0, cy + 4.0);
    let b = pixel(&mut h, cx + 12.0, cy + 4.0);
    assert_ne!(a, b, "squares alternate");
    assert!(
        a[0] == a[1] && a[1] == a[2] && b[0] == b[1],
        "{a:?} {b:?} are greys"
    );
    // Outside the picture: the editor's background, no checkerboard.
    let outside = pixel(&mut h, cx + 120.0, cy);
    assert_eq!(outside, pixel(&mut h, cx + 130.0, cy));
    h.snapshot("image-viewer-fitted");
}

#[test]
fn the_status_bar_shows_the_picture() {
    let mut h = harness();
    h.open(&["/pics/big.png"]);
    let r = h.rect("image-viewer");
    let fit = ImageView::fit_zoom(
        PictureSize::new(2400.0, 1200.0),
        notewell_core::viewer::Viewport::new(r.width, r.height, 1.0),
    );
    assert!((zoom(&h) - fit).abs() < 1e-9, "fitted: {}", zoom(&h));
    let bar = h.widget::<notewell_core::ui::status_bar::StatusBar>("StatusBar");
    assert!(bar.position_rect().is_none(), "no caret on a picture");
    assert!(
        bar.line_ending_rect().is_none(),
        "no line ending on a picture"
    );
    assert!(bar.zoom_rect().is_some(), "the zoom is shown");
    // The status bar's zoom click fits a zoomed picture again.
    key(&mut h, Key::Char('1'));
    assert!((zoom(&h) - 1.0).abs() < 1e-9);
    let zoom_rect = h
        .widget::<notewell_core::ui::status_bar::StatusBar>("StatusBar")
        .zoom_rect()
        .expect("shown");
    let bar_rect = h.rect("status-bar");
    let (x, y) = h.shell(
        bar_rect.x + zoom_rect.x + zoom_rect.width / 2.0,
        bar_rect.y + zoom_rect.y + zoom_rect.height / 2.0,
    );
    h.click_at(x, y, MouseButton::Left);
    assert!(viewer(&h).view.is_fit());
}

#[test]
fn the_keys_zoom_the_picture_and_leave_the_text_zoom_alone() {
    let mut h = harness();
    h.open(&["/pics/big.png"]);
    let fit = zoom(&h);
    key(&mut h, Key::Char('1'));
    assert!((zoom(&h) - 1.0).abs() < 1e-9, "1 is 100%");
    key(&mut h, Key::Char('+'));
    assert!((zoom(&h) - 1.5).abs() < 1e-9, "+ steps up");
    key(&mut h, Key::Char('-'));
    key(&mut h, Key::Char('-'));
    assert!((zoom(&h) - 2.0 / 3.0).abs() < 1e-9, "- steps down");
    key(&mut h, Key::Char('0'));
    assert!(viewer(&h).view.is_fit(), "0 fits");
    h.command_key(Key::Char('='), false);
    assert!(zoom(&h) > fit, "Ctrl+= zooms the picture");
    h.command_key(Key::Char('-'), false);
    h.command_key(Key::Char('-'), false);
    assert!(zoom(&h) < fit, "Ctrl+- zooms it out");
    h.command_key(Key::Char('0'), false);
    assert!(viewer(&h).view.is_fit(), "Ctrl+0 fits");
    assert_eq!(h.state.zoom(), 100, "the text zoom did not move");
    // In a text tab the same keys zoom the text, as before.
    h.open(&["/pics/notes.txt"]);
    h.command_key(Key::Char('='), false);
    assert_eq!(h.state.zoom(), 110);
    h.command_key(Key::Char('0'), false);
    assert_eq!(h.state.zoom(), 100);
}

#[test]
fn the_wheel_zooms_around_the_pointer_and_a_drag_pans() {
    let mut h = harness();
    h.open(&["/pics/big.png"]);
    let fit = zoom(&h);
    h.wheel_over("image-viewer", 1.0, Modifiers::default());
    assert!(
        (zoom(&h) - fit * 1.2).abs() < 1e-9,
        "one notch: {}",
        zoom(&h)
    );
    h.wheel_over("image-viewer", 1.0, command(false));
    assert!(
        (zoom(&h) - fit * 1.44).abs() < 1e-9,
        "Ctrl+wheel zooms the picture too"
    );
    assert_eq!(h.state.zoom(), 100, "not the text");
    key(&mut h, Key::Char('1'));
    let before = viewer(&h).view.center;
    let r = h.rect("image-viewer");
    let (x, y) = h.shell(r.x + r.width / 2.0, r.y + r.height / 2.0);
    h.app.on_mouse_move(x, y);
    h.app
        .on_mouse_down_clicks(x, y, MouseButton::Left, Modifiers::default(), 1);
    h.app.on_mouse_move(x + 50.0, y + 20.0);
    h.app
        .on_mouse_up(x + 50.0, y + 20.0, MouseButton::Left, Modifiers::default());
    h.settle();
    let after = viewer(&h).view.center;
    // Dragged right and down by (50, 20) at 100%: the view shows what was left and above.
    assert!(
        (after[0] - (before[0] - 50.0)).abs() < 1e-9,
        "{before:?} {after:?}"
    );
    assert!(
        (after[1] - (before[1] - 20.0)).abs() < 1e-9,
        "{before:?} {after:?}"
    );
    h.snapshot("image-viewer-zoomed");
}

#[test]
fn zoomed_in_pixels_have_hard_edges() {
    let mut h = harness();
    h.open(&["/pics/big.png"]);
    // 16x around the middle of the picture, where its red half meets its green half.
    key(&mut h, Key::Char('1'));
    for _ in 0..8 {
        key(&mut h, Key::Char('+'));
    }
    assert!((zoom(&h) - 16.0).abs() < 1e-9, "{}", zoom(&h));
    let r = h.rect("image-viewer");
    let pixels = h.frame();
    let width = h.size.width as usize;
    let top_row = (h.size.height - (r.y + r.height / 2.0)).floor() as usize;
    let row: Vec<&[u8]> = (r.x.ceil() as usize..(r.x + r.width).floor() as usize)
        .map(|x| &pixels[(top_row * width + x) * 4..][..4])
        .collect();
    assert!(
        row.iter().all(|p| *p == RED || *p == [0, 255, 0, 255]),
        "no blended pixels at the seam"
    );
}

#[test]
fn find_go_to_line_and_save_do_nothing_to_a_picture() {
    let mut h = harness();
    h.open(&["/pics/small.png"]);
    let bytes = h.platform.file("/pics/small.png");
    let stamp = h.platform.file_stamp(Path::new("/pics/small.png"));
    h.command_key(Key::Char('f'), false);
    assert!(!h.state.find_open() || !h.has("find-bar"), "no find bar");
    assert!(
        h.state.message().contains("picture"),
        "{}",
        h.state.message()
    );
    h.command_key(Key::Char('g'), false);
    assert!(!h.state.goto_visible().get(), "no Go to line");
    h.command_key(Key::Char('s'), false);
    assert!(
        h.state.message().contains("never writes"),
        "{}",
        h.state.message()
    );
    h.platform
        .queue_save_path(Some(PathBuf::from("/pics/copy.png")));
    h.command_key(Key::Char('s'), true);
    assert!(
        h.platform.save_requests().is_empty(),
        "Save As asks nothing"
    );
    assert_eq!(h.platform.file("/pics/small.png"), bytes);
    assert_eq!(h.platform.file_stamp(Path::new("/pics/small.png")), stamp);
    assert_eq!(h.platform.file("/pics/copy.png"), None);
    // Closing asks nothing.
    h.command_key(Key::Char('w'), false);
    assert!(!h.state.confirm_visible().get());
    assert!(h.state.workspace().borrow().is_empty());
}

#[test]
fn a_picture_changed_on_disk_shows_its_new_pixels() {
    let mut h = harness();
    h.open(&["/pics/small.png"]);
    let r = h.rect("image-viewer");
    let (cx, cy) = (r.x + r.width / 2.0, r.y + r.height / 2.0);
    assert_eq!(pixel(&mut h, cx - 50.0, cy), RED);
    h.platform
        .change_externally("/pics/small.png", halves(200, 100, [0, 0, 255, 255], CLEAR));
    assert!(h.state.check_disk_now());
    h.settle();
    assert_eq!(pixel(&mut h, cx - 50.0, cy), [0, 0, 255, 255]);
}

#[test]
fn dropped_files_open_in_their_tabs() {
    let mut h = harness();
    // Natively a drop carries paths.
    h.app
        .on_file_dropped(400.0, 300.0, vec![PathBuf::from("/pics/small.png")]);
    h.settle();
    assert!(active(&h, Document::is_image));
    assert!(h.has("image-viewer"));
    // In the browser it carries names and bytes.
    let files = vec![
        DroppedFileData::new("drop.png", halves(10, 10, RED, RED)),
        DroppedFileData::new("drop.txt", b"hello".to_vec()),
    ];
    h.app.on_file_data_dropped(400.0, 300.0, files);
    h.settle();
    let ws = h.state.workspace().borrow();
    let png = ws
        .find(&*h.platform, Path::new("/dropped/drop.png"))
        .expect("the picture opened");
    assert!(ws.document(png).expect("open").is_image());
    let txt = ws
        .find(&*h.platform, Path::new("/dropped/drop.txt"))
        .expect("the text opened");
    assert_eq!(ws.document(txt).expect("open").text(), "hello");
    drop(ws);
    // Two different files of one name in one drop open side by side.
    let files = vec![
        DroppedFileData::new("same.txt", b"first".to_vec()),
        DroppedFileData::new("same.txt", b"second".to_vec()),
    ];
    h.app.on_file_data_dropped(400.0, 300.0, files);
    h.settle();
    let ws = h.state.workspace().borrow();
    let texts: Vec<String> = ["/dropped/same.txt", "/dropped/same (2).txt"]
        .iter()
        .map(|path| {
            let i = ws.find(&*h.platform, Path::new(path)).expect("open");
            ws.document(i).expect("open").text()
        })
        .collect();
    assert_eq!(texts, ["first", "second"]);
}

/// The browser build keeps a dropped file in memory only while a tab shows it: closing its last
/// tab lets it go (and out of the recent files, where it could no longer open), and an edited
/// file saved there stays while its tab is open. Files that were not dropped are never touched.
#[test]
fn a_dropped_file_is_let_go_when_its_tab_closes() {
    let mut h = harness();
    let files = vec![
        DroppedFileData::new("keep.txt", b"text".to_vec()),
        DroppedFileData::new("pic.png", halves(10, 10, RED, RED)),
    ];
    h.app.on_file_data_dropped(400.0, 300.0, files);
    h.settle();
    let index_of = |h: &Harness, path: &str| {
        let ws = h.state.workspace().borrow();
        ws.find(&*h.platform, Path::new(path)).expect("open")
    };
    // The text, edited and saved in memory, stays while its tab is open.
    let text = index_of(&h, "/dropped/keep.txt");
    h.state.activate(text);
    h.settle();
    h.append_to_active(" edited");
    h.command_key(Key::Char('s'), false);
    assert_eq!(
        h.platform.file("/dropped/keep.txt"),
        Some(b"text edited".to_vec())
    );
    let picture = index_of(&h, "/dropped/pic.png");
    h.state.close_tab(picture);
    h.settle();
    assert_eq!(h.platform.file("/dropped/pic.png"), None, "let go");
    assert!(h.platform.file("/dropped/keep.txt").is_some(), "still open");
    h.open(&["/pics/small.png"]);
    let text = index_of(&h, "/dropped/keep.txt");
    h.state.close_tab(text);
    h.settle();
    assert_eq!(h.platform.file("/dropped/keep.txt"), None);
    h.command_key(Key::Char('w'), false);
    assert!(
        h.platform.file("/pics/small.png").is_some(),
        "not a dropped file"
    );
    let recent = h.state.workspace().borrow().recent_files().to_vec();
    assert!(
        recent.iter().all(|p| !p.starts_with("/dropped")),
        "{recent:?}"
    );
    assert!(
        recent.iter().any(|p| p.ends_with("small.png")),
        "{recent:?}"
    );
}

#[test]
fn a_misnamed_file_says_so() {
    let mut h = harness();
    h.platform
        .insert_file("/pics/fake.png", "not a picture\n".as_bytes());
    h.open(&["/pics/fake.png"]);
    assert!(!h.has("image-viewer"), "opened as text");
    assert!(
        h.state.message().contains("opened as text"),
        "{}",
        h.state.message()
    );
    h.platform
        .insert_file("/pics/photo.txt", halves(4, 4, RED, RED));
    h.open(&["/pics/photo.txt"]);
    assert!(h.has("image-viewer"));
    assert!(
        h.state.message().contains("PNG picture"),
        "{}",
        h.state.message()
    );
}

#[test]
fn an_svg_has_rendered_and_source_views() {
    let mut h = harness();
    h.open(&["/pics/box.svg"]);
    assert!(h.has("svg-view"), "the Rendered / Source switch");
    assert!(h.has("image-viewer"), "rendered first");
    let r = h.rect("image-viewer");
    assert_eq!(
        pixel(&mut h, r.x + r.width / 2.0, r.y + r.height / 2.0),
        [0, 0, 255, 255]
    );
    h.snapshot("svg-rendered");
    // Find switches to the source, which it searches.
    h.command_key(Key::Char('f'), false);
    assert_eq!(active(&h, |d| d.markdown_view), MarkdownView::Source);
    assert!(!h.has("image-viewer"));
    assert!(h.has("find-bar"));
    // Back to Rendered: an edit made in the source shows.
    h.state.close_find();
    {
        let ws = h.state.workspace().borrow();
        let doc = ws.active_document().expect("open");
        let edit = doc.edit_state();
        let mut st = edit.borrow_mut();
        st.text = SVG.replace("#0000ff", "#00ff00");
        st.note_text_change();
    }
    h.state.set_markdown_view(MarkdownView::Rendered);
    h.settle();
    let r = h.rect("image-viewer");
    assert_eq!(
        pixel(&mut h, r.x + r.width / 2.0, r.y + r.height / 2.0),
        [0, 255, 0, 255]
    );
}
