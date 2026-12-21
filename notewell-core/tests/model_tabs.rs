//! Model previews exercise the real widget tree and document lifecycle.
//! Pixel-level GPU tests live with the shared renderer in agg-view3d.
mod common;

use agg_gui::{Key, Modifiers, MouseButton};
use agg_view3d::ViewAction;
use common::{command, Harness, DESKTOP};
use notewell_core::{Document, LineEnding, MemoryPlatform, Platform, SaveError};
use std::path::Path;

const MODEL: &str = "/parts/crystal.OBJ";
const DATA: &str = include_str!("../../assets/samples/crystal.obj");

fn harness() -> Harness {
    let p = MemoryPlatform::new()
        .with_file(MODEL, DATA)
        .with_file("/notes.txt", "hello");
    let mut h = Harness::with_workspace(DESKTOP, p, None);
    h.open(&[MODEL]);
    assert!(h.has("model-viewer"));
    h
}

fn key(h: &mut Harness, c: char) {
    h.app.on_key_down(Key::Char(c), Modifiers::default());
    h.app.on_key_up(Key::Char(c), Modifiers::default());
    h.settle();
}

fn active<R>(h: &Harness, f: impl FnOnce(&Document) -> R) -> R {
    let ws = h.state.workspace().borrow();
    f(ws.active_document().unwrap())
}

#[test]
fn a_model_is_read_only_even_after_a_save_as_or_find_shortcut() {
    let mut h = harness();
    let stamp = h.platform.file_stamp(Path::new(MODEL));
    active(&h, |doc| {
        assert!(doc.is_viewer_only() && !doc.is_image() && doc.is_read_only());
        assert!(!doc.is_dirty());
        assert_eq!(doc.text(), "");
        assert_eq!(doc.model().unwrap().triangles(), 22);
    });
    h.command_key(Key::Char('f'), false);
    assert!(!h.state.find_open());
    assert!(h.state.message().contains("3D model"));
    h.command_key(Key::Char('g'), false);
    assert!(!h.state.goto_visible().get());
    h.command_key(Key::Char('s'), false);
    h.command_key(Key::Char('s'), true);
    assert!(h.platform.save_requests().is_empty());
    let err = h
        .state
        .workspace()
        .borrow_mut()
        .active_document_mut()
        .unwrap()
        .save_as(&*h.platform, Path::new("/copy.obj"));
    assert!(matches!(err, Err(SaveError::ReadOnly(_))));
    assert_eq!(h.platform.file_stamp(Path::new(MODEL)), stamp);
    assert_eq!(h.platform.file(MODEL).unwrap(), DATA.as_bytes());
    assert!(h.platform.file("/copy.obj").is_none());
    h.command_key(Key::Char('w'), false);
    assert!(h.state.workspace().borrow().is_empty());
}

#[test]
fn mesh_navigation_and_display_settings_belong_to_the_tab() {
    let mut h = harness();
    let camera = |h: &Harness| active(h, |d| d.model().unwrap().viewer.camera.clone());
    let start = camera(&h);
    h.wheel_over("model-viewer", 1., command(false));
    assert!(camera(&h).radius < start.radius);
    h.command_key(Key::Char('='), false);
    assert_eq!(h.state.zoom(), 100);
    let r = h.rect("model-viewer");
    let (x, y) = h.shell(r.x + r.width / 2., r.y + r.height / 2.);
    h.app
        .on_mouse_down_clicks(x, y, MouseButton::Left, Modifiers::default(), 1);
    h.app.on_mouse_move(x + 60., y + 10.);
    h.app
        .on_mouse_up(x + 60., y + 10., MouseButton::Left, Modifiers::default());
    h.settle();
    let rotated = camera(&h);
    assert_ne!(rotated.orientation, start.orientation);
    for c in ['w', 'x', 'o'] {
        key(&mut h, c);
    }
    h.open(&["/notes.txt"]);
    assert!(!h.has("model-viewer"));
    h.open(&[MODEL]);
    assert_eq!(camera(&h).orientation, rotated.orientation);
    active(&h, |doc| {
        let v = &doc.model().unwrap().viewer;
        for action in [
            ViewAction::Light,
            ViewAction::Peel,
            ViewAction::Aa,
            ViewAction::Wire,
            ViewAction::Transparent,
            ViewAction::Ortho,
        ] {
            assert!(action.active(v), "{action:?}");
        }
    });
    h.command_key(Key::Char('0'), false);
    assert_eq!(camera(&h).orientation, start.orientation);
    assert_eq!(camera(&h).radius, start.radius);
}

#[test]
fn a_reload_can_change_the_type_and_a_bad_face_is_safe() {
    let mut h = harness();
    for (bytes, count) in [
        ("v 0 0 0\nf 1 2 3", Some(0)),
        ("ordinary text", None),
        (DATA, Some(22)),
    ] {
        h.platform
            .change_externally(MODEL, bytes.as_bytes().to_vec());
        assert!(h.state.check_disk_now());
        h.settle();
        assert_eq!(h.has("model-viewer"), count.is_some());
        active(&h, |doc| {
            assert_eq!(doc.model().map(|m| m.triangles()), count);
            assert_eq!(doc.is_read_only(), count.is_some());
            assert!(!doc.is_dirty());
        });
    }
}

#[test]
fn models_are_lazy_and_text_is_left_alone() {
    for (name, data) in [
        ("piece.stl", "solid part\n"),
        ("piece.off", "OFF\n"),
        ("piece.PLY", "ply\n"),
        ("piece.obj", DATA),
    ] {
        let d = Document::from_bytes(name.into(), data.as_bytes().to_vec(), LineEnding::Lf);
        assert_eq!(d.model().unwrap().triangles(), 0);
    }
    let d = Document::from_bytes("notes.txt".into(), DATA.as_bytes().to_vec(), LineEnding::Lf);
    assert_eq!(d.text(), DATA);
    assert!(!d.is_viewer_only());
}

#[test]
fn the_controls_fit_at_the_minimum_window_width() {
    let mut h = harness();
    h.size = agg_gui::Size::new(640., 400.);
    h.settle();
    let mut last = h.rect("theme-button");
    for action in ViewAction::ALL {
        let r = h.rect(action.label());
        assert!(
            r.x >= last.x + last.width - 0.5 && r.x + r.width <= h.size.width,
            "{action:?} {r:?} after {last:?}"
        );
        last = r;
    }
    h.click_named("X-ray");
    h.click_named("Peel");
    active(&h, |doc| {
        let v = &doc.model().unwrap().viewer;
        assert!(ViewAction::Transparent.active(v));
        assert!(!ViewAction::Peel.active(v));
    });
}

#[test]
fn the_navigation_ring_and_toolbar_control_the_same_model() {
    use agg_view3d::navigation::{rotated_margin, HudElement};
    let mut h = harness();
    let is_on =
        |h: &Harness, action: ViewAction| active(h, |d| action.active(&d.model().unwrap().viewer));
    let r = h.rect("model-viewer");
    let p = rotated_margin(agg_gui::Size::default(), HudElement::Projection.angle());
    let (x, y) = h.shell(r.x + r.width - p.x, r.y + r.height - p.y);
    let click_projection = |h: &mut Harness| {
        h.app
            .on_mouse_down_clicks(x, y, MouseButton::Left, Modifiers::default(), 1);
        h.app
            .on_mouse_up(x, y, MouseButton::Left, Modifiers::default());
        h.settle();
    };
    assert!(is_on(&h, ViewAction::Navigation));
    click_projection(&mut h);
    assert!(is_on(&h, ViewAction::Ortho));
    h.click_named("Nav");
    assert!(!is_on(&h, ViewAction::Navigation));
    click_projection(&mut h);
    assert!(is_on(&h, ViewAction::Ortho));
    key(&mut h, 'n');
    assert!(is_on(&h, ViewAction::Navigation));
    click_projection(&mut h);
    assert!(!is_on(&h, ViewAction::Ortho));
}

#[test]
fn camera_shortcuts_are_temporary_in_a_model_tab() {
    use agg_view3d::navigation::NavigationMode::{Rotate, Scale, Translate};
    let mut h = harness();
    let r = h.rect("model-viewer");
    let (x, y) = h.shell(r.x + r.width / 2., r.y + r.height / 2.);
    let mode = |h: &Harness| active(h, |d| d.model().unwrap().viewer.navigation.active_mode());
    for (shift, alt, expected) in [(true, false, Translate), (false, true, Scale)] {
        let mods = Modifiers {
            meta: true,
            shift,
            alt,
            ctrl: false,
        };
        h.app.on_mouse_down_clicks(x, y, MouseButton::Left, mods, 1);
        assert_eq!(mode(&h), expected);
        h.app.on_mouse_move(x + 25., y + 15.);
        h.app
            .on_mouse_up(x + 25., y + 15., MouseButton::Left, Modifiers::default());
        assert_eq!(mode(&h), Rotate);
    }
}
