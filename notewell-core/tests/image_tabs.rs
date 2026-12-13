//! Picture tabs in the model, without widgets: which files open as pictures (by content, not
//! name), that nothing ever writes a picture (save, save as, save all, close, a deleted file
//! kept open), that a change on disk reloads it (and can turn it into text and back), that the
//! session keeps its zoom and pan and decodes it only when shown, and SVG documents (text with
//! a rendering) saving byte for byte.

use std::path::{Path, PathBuf};

use notewell_core::document::PICTURE_READ_ONLY_REASON;
use notewell_core::image_format::ImageFormat;
use notewell_core::viewer::{ImageView, Viewport};
use notewell_core::{DiskState, LineEnding, MemoryPlatform, Platform, SaveError, Workspace};

/// A `w`×`h` PNG filled with `rgba`.
fn png(w: u32, h: u32, rgba: [u8; 4]) -> Vec<u8> {
    let pixels = rgba.repeat((w * h) as usize);
    agg_gui::encode_png_rgba_at_density(&pixels, w, h, 1).expect("encodes")
}

/// A `w`×`h` PNG of noise, which does not compress: about `4 * w * h` bytes.
fn noisy_png(w: u32, h: u32) -> Vec<u8> {
    let mut seed: u32 = 0x9e37_79b9;
    let pixels: Vec<u8> = (0..w * h * 4)
        .map(|_| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            (seed >> 24) as u8
        })
        .collect();
    agg_gui::encode_png_rgba_at_density(&pixels, w, h, 1).expect("encodes")
}

/// A GIF of `frames` 1×1 frames on a `w`×`h` screen: a few bytes a frame, while decoding
/// composites each one onto the whole screen (`w * h * 4` bytes).
fn tiny_frames_gif(w: u16, h: u16, frames: usize) -> Vec<u8> {
    let mut bytes = b"GIF89a".to_vec();
    bytes.extend_from_slice(&w.to_le_bytes());
    bytes.extend_from_slice(&h.to_le_bytes());
    bytes.extend_from_slice(&[0x80, 0, 0, 0, 0, 0, 255, 255, 255]);
    for _ in 0..frames {
        bytes.extend_from_slice(&[0x2c, 0, 0, 0, 0, 1, 0, 1, 0, 0, 2, 2, 0x44, 0x01, 0]);
    }
    bytes.push(0x3b);
    bytes
}

const SVG: &str = "<?xml version=\"1.0\"?>\n<!-- a red box -->\n\
                   <svg xmlns=\"http://www.w3.org/2000/svg\" width=\"20\" height=\"10\">\r\n\
                   <rect width=\"20\" height=\"10\" fill=\"red\"/>\n</svg>\n";

fn workspace() -> Workspace {
    let mut ws = Workspace::new();
    ws.set_default_line_ending(LineEnding::Lf);
    ws
}

fn open(ws: &mut Workspace, p: &MemoryPlatform, path: &str) -> usize {
    let failures = ws.open_paths(p, &[PathBuf::from(path)]);
    assert!(failures.is_empty(), "{failures:?}");
    ws.active_index().expect("a tab is open")
}

#[test]
fn a_picture_opens_as_a_picture_whatever_its_name() {
    let p = MemoryPlatform::new()
        .with_file("/d/photo.png", png(4, 2, [1, 2, 3, 255]))
        .with_file("/d/misnamed.txt", png(3, 3, [9, 9, 9, 255]))
        .with_file("/d/noext", png(1, 1, [0, 0, 0, 0]));
    let mut ws = workspace();
    for path in ["/d/photo.png", "/d/misnamed.txt", "/d/noext"] {
        let i = open(&mut ws, &p, path);
        let doc = ws.document(i).expect("open");
        assert!(doc.is_image(), "{path}");
        assert_eq!(doc.image().map(|im| im.format()), Some(ImageFormat::Png));
        assert!(doc.is_read_only());
        assert_eq!(doc.read_only_reason(), Some(PICTURE_READ_ONLY_REASON));
        assert_eq!(doc.text(), "", "no text is made of a picture");
        assert!(!doc.is_dirty());
    }
}

/// A picture whose decoded pixels would be over agg-gui's decode budget is not decoded: its tab
/// says why. An animated GIF decodes its first frame only, the one the tab shows.
#[test]
fn a_picture_too_big_to_decode_says_so() {
    let bomb = tiny_frames_gif(12000, 12000, 1);
    assert_eq!(bomb.len(), 35, "576 MB of RGBA claimed in 35 bytes");
    let p = MemoryPlatform::new()
        .with_file("/d/bomb.gif", bomb)
        .with_file("/d/long.gif", tiny_frames_gif(1000, 1000, 300));
    let mut ws = workspace();
    let i = open(&mut ws, &p, "/d/bomb.gif");
    let doc = ws.document(i).expect("open");
    assert_eq!(doc.image().map(|im| im.format()), Some(ImageFormat::Gif));
    let err = doc
        .shown_picture()
        .expect("a picture")
        .expect_err("refused");
    assert!(err.contains("too large"), "{err}");
    let i = open(&mut ws, &p, "/d/long.gif");
    let picture = ws
        .document(i)
        .and_then(|d| d.shown_picture())
        .expect("a picture");
    let picture = picture.expect("its first frame");
    assert_eq!((picture.width, picture.height), (1000, 1000));
    assert_eq!(picture.rgba.len(), 1000 * 1000 * 4, "one frame is kept");
}

#[test]
fn text_named_like_a_picture_opens_as_text() {
    let p = MemoryPlatform::new()
        .with_file("/d/fake.png", "just some notes\n")
        .with_file("/d/logo.svg", "not an svg at all\n");
    let mut ws = workspace();
    let i = open(&mut ws, &p, "/d/fake.png");
    let doc = ws.document(i).expect("open");
    assert!(!doc.is_image() && !doc.is_read_only());
    assert_eq!(doc.text(), "just some notes\n");
    let i = open(&mut ws, &p, "/d/logo.svg");
    let doc = ws.document(i).expect("open");
    assert!(
        !doc.is_svg() && !doc.shows_picture(),
        "a .svg that is not one is text"
    );
}

#[test]
fn a_picture_is_decoded_only_when_asked_for() {
    let p = MemoryPlatform::new().with_file("/d/a.png", png(5, 4, [1, 2, 3, 255]));
    let mut ws = workspace();
    let i = open(&mut ws, &p, "/d/a.png");
    let doc = ws.document(i).expect("open");
    let image = doc.image().expect("a picture");
    assert!(!image.is_decoded(), "opening does not decode");
    assert_eq!(doc.picture_size(), None);
    let picture = doc.shown_picture().expect("a picture").expect("decodes");
    assert_eq!((picture.width, picture.height), (5, 4));
    assert!(image.is_decoded());
    assert_eq!(
        image.file_len(),
        p.file("/d/a.png").expect("file").len() as u64
    );
}

/// Every way a save can be asked for, on a picture's tab: none writes, none asks for a path.
#[test]
fn no_save_ever_writes_a_picture() {
    let bytes = png(4, 4, [10, 20, 30, 255]);
    let p = MemoryPlatform::new().with_file("/d/a.png", bytes.clone());
    let stamp = p.file_stamp(Path::new("/d/a.png"));
    let mut ws = workspace();
    let i = open(&mut ws, &p, "/d/a.png");
    p.queue_save_path(Some(PathBuf::from("/d/copy.png")));
    match ws.save_active(&p) {
        Err(SaveError::ReadOnly(reason)) => assert_eq!(reason, PICTURE_READ_ONLY_REASON),
        other => panic!("save: {other:?}"),
    }
    assert!(matches!(ws.save_active_as(&p), Err(SaveError::ReadOnly(_))));
    assert!(ws.save_all(&p).is_empty(), "a clean picture is not saved");
    assert!(p.save_requests().is_empty(), "no save dialog was asked");
    // The document itself refuses too, whatever path it is handed.
    let doc = ws.document_mut(i).expect("open");
    assert!(doc.save(&p).is_err());
    assert!(doc.save_as(&p, Path::new("/d/copy.png")).is_err());
    assert!(doc.save_as(&p, Path::new("/d/a.png")).is_err());
    doc.set_text_from_rendered_view("text".to_owned());
    assert_eq!(doc.text(), "", "the rendered view's write-back is refused");
    assert_eq!(p.file("/d/a.png"), Some(bytes));
    assert_eq!(p.file_stamp(Path::new("/d/a.png")), stamp, "never written");
    assert_eq!(p.file("/d/copy.png"), None);
    assert_eq!(p.file_paths(), vec!["/d/a.png".to_owned()]);
}

#[test]
fn a_picture_closes_without_asking_even_after_its_file_is_deleted() {
    let p = MemoryPlatform::new()
        .with_file("/d/a.png", png(2, 2, [1, 1, 1, 255]))
        .with_file("/d/b.png", png(2, 2, [1, 1, 1, 255]));
    let mut ws = workspace();
    open(&mut ws, &p, "/d/a.png");
    let b = open(&mut ws, &p, "/d/b.png");
    p.remove_file("/d/b.png");
    let report = ws.check_disk(&p);
    assert_eq!(report.deleted, vec!["b.png".to_owned()]);
    ws.keep_open(b);
    let doc = ws.document(b).expect("open");
    assert_eq!(doc.disk_state(), DiskState::DeletedKept);
    assert!(!doc.is_dirty(), "nothing to save, so nothing to ask");
    assert_eq!(ws.close(b), notewell_core::CloseOutcome::Closed);
    assert_eq!(ws.close(0), notewell_core::CloseOutcome::Closed);
    assert!(p.file("/d/b.png").is_none(), "not recreated");
}

#[test]
fn a_changed_picture_reloads_keeping_its_view() {
    // Larger than the text reload limit: a picture still reloads without asking.
    let big = noisy_png(800, 800);
    assert!(big.len() as u64 > notewell_core::disk_watch::SILENT_RELOAD_LIMIT);
    let p = MemoryPlatform::new().with_file("/d/a.png", png(4, 2, [1, 2, 3, 255]));
    let mut ws = workspace();
    let i = open(&mut ws, &p, "/d/a.png");
    let held = ImageView {
        zoom: Some(2.0),
        center: [1.0, 1.0],
    };
    {
        let doc = ws.document_mut(i).expect("open");
        assert!(doc.shown_picture().expect("picture").is_ok());
        let viewer = doc.viewer_mut().expect("viewer");
        viewer.view = held;
        viewer.viewport = Some(Viewport::new(100.0, 100.0, 1.0));
    }
    p.change_externally("/d/a.png", png(6, 3, [4, 5, 6, 255]));
    let report = ws.check_disk(&p);
    assert_eq!(report.reloaded, vec!["a.png".to_owned()]);
    let doc = ws.document(i).expect("open");
    assert!(
        !doc.image().expect("still a picture").is_decoded(),
        "decoded when shown"
    );
    let picture = doc.shown_picture().expect("picture").expect("decodes");
    assert_eq!((picture.width, picture.height), (6, 3));
    assert_eq!(&picture.rgba[..4], &[4, 5, 6, 255]);
    assert_eq!(
        doc.viewer().expect("viewer").view,
        held,
        "the zoom and pan stay"
    );
    assert_eq!(doc.reload_count(), 1);
    // A picture large enough that a text file of its size would only be asked about.
    p.change_externally("/d/a.png", big);
    let report = ws.check_disk(&p);
    assert_eq!(report.reloaded, vec!["a.png".to_owned()], "{report:?}");
    let doc = ws.document(i).expect("open");
    assert_eq!(doc.disk_state(), DiskState::InSync, "nothing to ask");
    let picture = doc.shown_picture().expect("picture").expect("decodes");
    assert_eq!((picture.width, picture.height), (800, 800));
}

#[test]
fn a_reload_can_turn_a_picture_into_text_and_back() {
    let p = MemoryPlatform::new().with_file("/d/a.png", png(2, 2, [1, 2, 3, 255]));
    let mut ws = workspace();
    let i = open(&mut ws, &p, "/d/a.png");
    p.change_externally("/d/a.png", "now it is text\n");
    ws.check_disk(&p);
    let doc = ws.document(i).expect("open");
    assert!(!doc.is_image() && !doc.is_read_only());
    assert_eq!(doc.text(), "now it is text\n");
    assert!(!doc.is_dirty());
    p.change_externally("/d/a.png", png(3, 1, [1, 2, 3, 255]));
    ws.check_disk(&p);
    let doc = ws.document(i).expect("open");
    assert!(doc.is_image() && doc.is_read_only());
    assert_eq!(doc.text(), "");
    assert!(!doc.is_dirty());
}

#[test]
fn a_text_tab_whose_file_becomes_a_picture_shows_the_picture() {
    let p = MemoryPlatform::new().with_file("/d/out.txt", "rendering...\n");
    let mut ws = workspace();
    let i = open(&mut ws, &p, "/d/out.txt");
    p.change_externally("/d/out.txt", png(2, 2, [1, 2, 3, 255]));
    ws.check_disk(&p);
    assert!(ws.document(i).expect("open").is_image());
}

#[test]
fn the_session_keeps_a_pictures_view_and_decodes_it_only_when_shown() {
    let p = MemoryPlatform::new()
        .with_file("/d/a.png", png(40, 20, [1, 2, 3, 255]))
        .with_file("/d/b.png", png(4, 4, [1, 2, 3, 255]));
    let mut ws = workspace();
    let a = open(&mut ws, &p, "/d/a.png");
    open(&mut ws, &p, "/d/b.png");
    let held = ImageView {
        zoom: Some(3.0),
        center: [10.0, 5.0],
    };
    ws.document_mut(a)
        .and_then(|d| d.viewer_mut())
        .expect("viewer")
        .view = held;
    let json = ws.to_session_json();
    assert!(json.contains("image_view"), "{json}");
    assert_eq!(
        json.matches("image_view").count(),
        1,
        "a fitted view is not stored"
    );
    let restored = Workspace::restore(&p, &json);
    assert_eq!(restored.len(), 2);
    let doc = restored.document(0).expect("restored");
    assert!(doc.is_image());
    assert_eq!(doc.viewer().expect("viewer").view, held);
    assert!(
        !doc.image().expect("picture").is_decoded(),
        "restoring decodes nothing"
    );
    let other = restored.document(1).expect("restored");
    assert!(other.viewer().expect("viewer").view.is_fit());
}

#[test]
fn a_corrupt_saved_view_restores_harmlessly() {
    let p = MemoryPlatform::new().with_file("/d/a.png", png(4, 4, [1, 2, 3, 255]));
    let json =
        r#"{"version":1,"tabs":[{"path":"/d/a.png","image_view":{"zoom":-5,"center":[1e300,2]}}]}"#;
    let ws = Workspace::restore(&p, json);
    let doc = ws.document(0).expect("restored");
    assert!(doc.viewer().expect("viewer").view.is_fit());
}

#[test]
fn an_svg_is_text_with_a_rendering_and_saves_byte_for_byte() {
    let p = MemoryPlatform::new().with_file("/d/box.svg", SVG);
    let mut ws = workspace();
    let i = open(&mut ws, &p, "/d/box.svg");
    let doc = ws.document(i).expect("open");
    assert!(doc.is_svg() && !doc.is_image() && !doc.is_read_only());
    assert!(doc.shows_picture(), "Rendered first");
    let picture = doc.shown_picture().expect("svg").expect("renders");
    assert_eq!((picture.size.width, picture.size.height), (20.0, 10.0));
    assert_eq!(&picture.rgba[..4], &[255, 0, 0, 255]);
    let before = p.file_stamp(Path::new("/d/box.svg"));
    ws.save_active(&p).expect("saves");
    assert_ne!(
        p.file_stamp(Path::new("/d/box.svg")),
        before,
        "the save wrote the file"
    );
    assert_eq!(
        p.file("/d/box.svg").expect("file"),
        SVG.as_bytes(),
        "byte for byte, its mixed line endings too"
    );
    // Its source edits and saves as text, and the rendering follows the text.
    ws.set_markdown_view(notewell_core::MarkdownView::Source);
    let doc = ws.document_mut(i).expect("open");
    assert!(!doc.shows_picture());
    doc.set_text(SVG.replace("red", "blue"));
    let picture = doc.shown_picture().expect("svg").expect("renders");
    assert_eq!(&picture.rgba[..4], &[0, 0, 255, 255]);
    assert!(doc.is_dirty());
    // An edited SVG is saved as any edited text file is: its line endings become the
    // document's one ending (the file's mix of LF and CRLF is not kept around an edit).
    ws.save_active(&p).expect("saves");
    let saved = String::from_utf8(p.file("/d/box.svg").expect("file")).expect("UTF-8");
    assert_eq!(saved, SVG.replace("red", "blue").replace("\r\n", "\n"));
}

/// Save As decides again whether the document is an SVG, by its new name: an SVG saved as
/// Markdown is Markdown (its own Rendered view, not a picture), and back again an SVG.
#[test]
fn save_as_markdown_makes_an_svg_markdown() {
    let p = MemoryPlatform::new().with_file("/d/box.svg", SVG);
    let mut ws = workspace();
    let i = open(&mut ws, &p, "/d/box.svg");
    assert!(ws.document(i).expect("open").shows_picture());
    p.queue_save_path(Some(PathBuf::from("/d/box.md")));
    ws.save_active_as(&p).expect("saves");
    let doc = ws.document(i).expect("open");
    assert!(doc.language().is_markdown());
    assert!(
        !doc.is_svg() && !doc.shows_picture(),
        "Markdown, not a picture"
    );
    p.queue_save_path(Some(PathBuf::from("/d/again.svg")));
    ws.save_active_as(&p).expect("saves");
    let doc = ws.document(i).expect("open");
    assert!(doc.is_svg() && doc.shows_picture(), "an SVG again");
}

#[test]
fn markdown_is_never_an_svg() {
    let p = MemoryPlatform::new().with_file("/d/a.md", "<svg width='1' height='1'/>\n# Title\n");
    let mut ws = workspace();
    let i = open(&mut ws, &p, "/d/a.md");
    let doc = ws.document(i).expect("open");
    assert!(!doc.is_svg() && !doc.shows_picture());
}

/// A dropped file never replaces a different one kept before it (an earlier drop, perhaps
/// edited and saved since): it gets a free name beside it. The same bytes again are the same
/// file.
#[test]
fn a_dropped_file_never_replaces_a_different_one() {
    let p = MemoryPlatform::new();
    let import = |name: &str, bytes: &[u8]| p.import_file(name, bytes.to_vec()).expect("kept");
    assert_eq!(
        import("notes.md", b"one"),
        PathBuf::from("/dropped/notes.md")
    );
    assert_eq!(
        import("notes.md", b"one"),
        PathBuf::from("/dropped/notes.md"),
        "the same file"
    );
    assert_eq!(
        import("notes.md", b"two"),
        PathBuf::from("/dropped/notes (2).md")
    );
    assert_eq!(
        import("notes.md", b"three"),
        PathBuf::from("/dropped/notes (3).md")
    );
    assert_eq!(
        import("notes.md", b"two"),
        PathBuf::from("/dropped/notes (2).md")
    );
    p.write_file(Path::new("/dropped/notes.md"), b"edited and saved")
        .expect("saves");
    assert_eq!(
        import("notes.md", b"one"),
        PathBuf::from("/dropped/notes (4).md")
    );
    assert_eq!(
        p.file("/dropped/notes.md"),
        Some(b"edited and saved".to_vec())
    );
    assert_eq!(p.file("/dropped/notes (2).md"), Some(b"two".to_vec()));
    assert_eq!(import(".bashrc", b"a"), PathBuf::from("/dropped/.bashrc"));
    assert_eq!(
        import(".bashrc", b"b"),
        PathBuf::from("/dropped/.bashrc (2)")
    );
    assert_eq!(import("a.tar.gz", b"a"), PathBuf::from("/dropped/a.tar.gz"));
    assert_eq!(
        import("a.tar.gz", b"b"),
        PathBuf::from("/dropped/a.tar (2).gz")
    );
}

#[test]
fn dropped_files_are_kept_under_their_name() {
    let p = MemoryPlatform::new();
    let path = p
        .import_file("pic.png", png(1, 1, [1, 2, 3, 255]))
        .expect("kept");
    assert_eq!(path, PathBuf::from("/dropped/pic.png"));
    let odd = p
        .import_file("../../etc\\passwd", b"x".to_vec())
        .expect("kept");
    assert_eq!(
        odd,
        PathBuf::from("/dropped/passwd"),
        "only the last component"
    );
    let blank = p.import_file("..", b"x".to_vec()).expect("kept");
    assert_eq!(blank, PathBuf::from("/dropped/dropped file"));
}
