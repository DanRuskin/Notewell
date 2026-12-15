//! Headless tests of the window's layout and the toolbar's sidebar toggle: the toolbar and the
//! status bar run the full width, the sidebar runs between them, and the tab strip (with the
//! find bar and the editor under it) sits beside the sidebar, not above it, or takes the whole
//! width while the sidebar is hidden. The sidebar toggle is the toolbar's first button, never
//! lit, drawn in the theme's text colour, crisp at device scale 1 and 2.
//!
//! `NOTEWELL_SNAPSHOT_DIR=dir cargo test --test ui_layout` also writes the screens as PNGs
//! there (the window with the sidebar hidden, and crops of the toolbar's left end at 1x and
//! 2x in dark and light), for checking the look by eye.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use agg_gui::DocumentTabs;
use agg_gui::{
    find_widget_by_id, find_widget_by_type, find_widget_screen_rect, App, Framebuffer, GfxCtx,
    Modifiers, MouseButton, Rect, Size, Splitter, ThemePreference,
};
use notewell_core::samples::{demo_path, demo_platform, DEMO_ROOT};
use notewell_core::ui::folder_tree::HEADER_HEIGHT;
use notewell_core::ui::toolbar::{sidebar_icon_rect, ICON_BUTTON, SIDEBAR_ICON};
use notewell_core::{build_app, install_theme_and_fonts, AppState, Platform, Workspace};

const DESKTOP: Size = Size::new(1280.0, 800.0);
/// Positions in logical units agree to within this.
const EPS: f64 = 0.5;

struct Harness {
    state: AppState,
    app: App,
    /// The window in logical units.
    size: Size,
    scale: f64,
}

impl Harness {
    /// The app at `scale` over the sample folder, with the sidebar on it and one file open.
    fn new(size: Size, scale: f64) -> Harness {
        let fonts = install_theme_and_fonts(scale).expect("bundled fonts load");
        let platform = Rc::new(demo_platform());
        let mut workspace = Workspace::new();
        workspace.set_sidebar_root(Some(PathBuf::from(DEMO_ROOT)));
        let state = AppState::with_theme_detector(
            workspace,
            platform as Rc<dyn Platform>,
            fonts,
            Rc::new(|| ThemePreference::Dark),
        );
        let app = build_app(state.clone());
        let mut h = Harness {
            state,
            app,
            size,
            scale,
        };
        h.state
            .open_paths(&[demo_path("notewell-core/src/workspace.rs")]);
        h.settle();
        h
    }

    fn device_size(&self) -> (u32, u32) {
        (
            (self.size.width * self.scale).round() as u32,
            (self.size.height * self.scale).round() as u32,
        )
    }

    /// Lay out and paint one frame; returns RGBA pixels, top row first, in device pixels.
    fn frame(&mut self) -> Vec<u8> {
        let (w, h) = self.device_size();
        self.app.layout(Size::new(w as f64, h as f64));
        let mut fb = Framebuffer::new(w, h);
        {
            let mut ctx = GfxCtx::new(&mut fb);
            self.app.paint(&mut ctx);
        }
        fb.pixels_flipped()
    }

    fn settle(&mut self) {
        for _ in 0..3 {
            self.frame();
        }
    }

    /// The screen rectangle (logical, Y up) of the widget named `name`.
    fn rect(&self, name: &str) -> Rect {
        find_widget_screen_rect(self.app.root(), name)
            .unwrap_or_else(|| panic!("no widget named {name}"))
    }

    fn has(&self, name: &str) -> bool {
        find_widget_screen_rect(self.app.root(), name).is_some()
    }

    /// Click the centre of the widget named `name`, then move the pointer off the window's
    /// widgets (into the editor) so nothing stays hovered.
    fn click(&mut self, name: &str) {
        let r = self.rect(name);
        let (x, y) = (
            (r.x + r.width / 2.0) * self.scale,
            (self.size.height - (r.y + r.height / 2.0)) * self.scale,
        );
        let mods = Modifiers::default();
        self.app.on_mouse_move(x, y);
        self.app
            .on_mouse_down_clicks(x, y, MouseButton::Left, mods, 1);
        self.app.on_mouse_up(x, y, MouseButton::Left, mods);
        self.app.on_mouse_move(
            self.size.width * 0.7 * self.scale,
            self.size.height * 0.5 * self.scale,
        );
        self.settle();
    }

    fn tooltip(&self, name: &str) -> String {
        find_widget_by_id(self.app.root(), name)
            .and_then(|w| w.widget_base())
            .and_then(|b| b.tooltip.clone())
            .unwrap_or_default()
    }

    fn first_tab_rect(&self) -> Rect {
        let tabs = find_widget_by_type(self.app.root(), "DocumentTabs")
            .and_then(|w| w.as_any())
            .and_then(|a| a.downcast_ref::<DocumentTabs>())
            .expect("the tab strip");
        let local = tabs.tab_rect(0).expect("a tab is open");
        let strip = self.rect("doc-tabs");
        Rect::new(strip.x + local.x, strip.y, local.width, local.height)
    }

    /// The pixels (RGBA rows, top first) of `r` (logical, Y up) in `frame`.
    fn crop(&self, frame: &[u8], r: Rect) -> (Vec<u8>, u32, u32) {
        let (fw, fh) = self.device_size();
        let x0 = (r.x * self.scale).round().max(0.0) as u32;
        let top = ((self.size.height - (r.y + r.height)) * self.scale)
            .round()
            .max(0.0) as u32;
        let w = ((r.width * self.scale).round() as u32).min(fw - x0);
        let h = ((r.height * self.scale).round() as u32).min(fh - top);
        let mut out = Vec::with_capacity((w * h * 4) as usize);
        for y in top..top + h {
            let start = ((y * fw + x0) * 4) as usize;
            out.extend_from_slice(&frame[start..start + (w * 4) as usize]);
        }
        (out, w, h)
    }

    fn write_png(&self, name: &str, pixels: &[u8], w: u32, h: u32) {
        let Ok(dir) = std::env::var("NOTEWELL_SNAPSHOT_DIR") else {
            return;
        };
        let png = agg_gui::encode_png_rgba_at_density(pixels, w, h, 1).expect("encodes");
        std::fs::create_dir_all(&dir).expect("snapshot folder");
        std::fs::write(Path::new(&dir).join(format!("{name}.png")), png).expect("writes snapshot");
    }

    fn snapshot(&mut self, name: &str) {
        let frame = self.frame();
        let (w, h) = self.device_size();
        self.write_png(
            &format!("{name}-{}x{}", self.size.width, self.size.height),
            &frame,
            w,
            h,
        );
    }
}

fn close(a: f64, b: f64, what: &str) {
    assert!((a - b).abs() <= EPS, "{what}: {a} vs {b}");
}

#[test]
fn the_tabs_sit_beside_the_sidebar_between_toolbar_and_status_bar() {
    let h = Harness::new(DESKTOP, 1.0);
    let toolbar = h.rect("toolbar");
    let status = h.rect("status-bar");
    let sidebar = h.rect("sidebar");
    let tree = h.rect("folder-tree");
    let tabs = h.rect("doc-tabs");
    // Toolbar and status bar run the full width.
    close(toolbar.x, 0.0, "toolbar left");
    close(toolbar.width, DESKTOP.width, "toolbar width");
    close(status.x, 0.0, "status bar left");
    close(status.width, DESKTOP.width, "status bar width");
    // The sidebar runs from under the toolbar down to the status bar.
    close(sidebar.x, 0.0, "sidebar left");
    close(
        sidebar.y + sidebar.height,
        toolbar.y,
        "sidebar top meets the toolbar",
    );
    close(
        sidebar.y,
        status.y + status.height,
        "sidebar bottom meets the status bar",
    );
    // The tab strip starts right of the sidebar and the splitter bar, at the sidebar's top.
    let splitter = find_widget_by_type(h.app.root(), "Splitter")
        .and_then(|w| w.as_any())
        .and_then(|a| a.downcast_ref::<Splitter>())
        .expect("the sidebar splitter");
    let bar = splitter.bar_rect();
    let sidebar_right = sidebar.x + sidebar.width;
    close(tabs.x, sidebar_right + bar.width, "tab strip left edge");
    close(tabs.x + tabs.width, DESKTOP.width, "tab strip right edge");
    close(
        tabs.y + tabs.height,
        toolbar.y,
        "tab strip top meets the toolbar",
    );
    // The header and the tab strip are one height, so their bottom edges line up.
    close(tabs.height, HEADER_HEIGHT, "header and tab strip height");
    close(
        sidebar.y + sidebar.height - HEADER_HEIGHT,
        tabs.y,
        "header bottom and tab strip bottom",
    );
    // The first tab is beside the folder tree, not above it.
    let tab = h.first_tab_rect();
    assert!(
        tab.x >= tree.x + tree.width - EPS,
        "first tab {tab:?} overlaps the tree {tree:?} horizontally"
    );
    assert!(
        tab.y >= tree.y + tree.height - EPS,
        "first tab {tab:?} is below the tree's top {tree:?}"
    );
}

#[test]
fn hiding_the_sidebar_gives_the_tabs_the_full_width() {
    let mut h = Harness::new(DESKTOP, 1.0);
    let cmd = agg_gui::platform::primary_modifier_label();
    assert_eq!(
        h.tooltip("sidebar-toggle"),
        format!("Hide sidebar ({cmd}+B)")
    );
    h.click("sidebar-toggle");
    assert!(!h.state.workspace().borrow().sidebar_visible());
    assert!(!h.has("sidebar"), "the sidebar is gone");
    let tabs = h.rect("doc-tabs");
    close(tabs.x, 0.0, "tab strip left edge");
    close(tabs.width, DESKTOP.width, "tab strip width");
    let toolbar = h.rect("toolbar");
    close(
        tabs.y + tabs.height,
        toolbar.y,
        "tab strip top meets the toolbar",
    );
    assert_eq!(
        h.tooltip("sidebar-toggle"),
        format!("Show sidebar ({cmd}+B)")
    );
    h.snapshot("sidebar-hidden");
    h.click("sidebar-toggle");
    assert!(h.state.workspace().borrow().sidebar_visible());
    assert!(h.has("sidebar"), "the sidebar is back");
}

#[test]
fn the_sidebar_toggle_is_the_first_toolbar_button() {
    let h = Harness::new(DESKTOP, 1.0);
    let toggle = h.rect("sidebar-toggle");
    let toolbar = h.rect("toolbar");
    // Only the toolbar's left padding is to its left.
    assert!(
        toggle.x - toolbar.x <= 8.0,
        "the toggle starts at {} in a toolbar at {}",
        toggle.x,
        toolbar.x
    );
    let theme = h.rect("theme-button");
    assert!(toggle.x < theme.x);
}

/// The toggle never lights up, and its icon is drawn in the theme's text colour, in dark and
/// light, at device scale 1 and 2.
#[test]
fn the_sidebar_toggle_is_never_lit_and_draws_in_the_text_colour() {
    for scale in [1.0, 2.0] {
        for preference in [ThemePreference::Dark, ThemePreference::Light] {
            let mut h = Harness::new(DESKTOP, scale);
            h.state.set_theme_preference(preference);
            h.settle();
            let button = h.rect("sidebar-toggle");
            let shown = h.frame();
            let (open_px, _, _) = h.crop(&shown, button);
            h.click("sidebar-toggle");
            let hidden = h.frame();
            let (closed_px, _, _) = h.crop(&hidden, button);
            assert!(
                open_px == closed_px,
                "the button looks different with the sidebar open ({preference:?}, {scale}x)"
            );
            // The icon's outline is solid ink in the text colour.
            let text = agg_gui::current_visuals().text_color;
            let want = [text.r, text.g, text.b].map(|c| (c * 255.0).round() as i32);
            let ink = open_px
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|p| (0..3).all(|i| (p[i] as i32 - want[i]).abs() <= 2))
                .count() as f64;
            // Every pixel of the straight runs is solid: the box's sides between the rounded
            // corners and the divider, each one line thick.
            let (w, ht) = (SIDEBAR_ICON.width * scale, SIDEBAR_ICON.height * scale);
            let (line, radius) = ((scale * 1.2).round().max(1.0), (2.0 * scale).round());
            let straight =
                line * (2.0 * (w - 2.0 * radius) + 2.0 * (ht - 2.0 * radius) + (ht - 2.0 * line));
            assert!(
                ink >= straight,
                "{ink} text-coloured pixels in the button, the icon's straight runs alone \
                 are {straight} ({preference:?}, {scale}x)"
            );
            // Crops of the toolbar's left end for the eye.
            let toolbar = h.rect("toolbar");
            let left_end = Rect::new(0.0, toolbar.y, 200.0, toolbar.height);
            let (px, cw, ch) = h.crop(&shown, left_end);
            let theme = if preference == ThemePreference::Dark {
                "dark"
            } else {
                "light"
            };
            h.write_png(&format!("toolbar-left-{theme}-{scale}x"), &px, cw, ch);
        }
    }
}

/// The icon box is centred on the button.
#[test]
fn the_sidebar_icon_is_centred() {
    let r = sidebar_icon_rect(ICON_BUTTON);
    close(r.x + r.width / 2.0, ICON_BUTTON.width / 2.0, "centre x");
    close(r.y + r.height / 2.0, 14.0, "centre y");
}
