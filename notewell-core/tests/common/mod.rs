//! A headless harness shared by the disk, recent-files, zoom, picture and tab-key tests
//! (`ui_disk.rs`, `ui_recent.rs`, `ui_zoom.rs`, `ui_images.rs`, `ui_tab_keys.rs`): the real
//! widget tree (`build_app`) over a `MemoryPlatform`
//! the test keeps a handle to (so it can play another program changing files), laid out and
//! painted into a software framebuffer, with clicks, keys and the wheel sent through the same
//! `App` entry points the shells use. The OS theme reads as Dark, so pixels do not depend on
//! the host.
//!
//! Each harness makes its test thread a UI thread with a queue of its own, as the native shell
//! makes its one window thread the UI thread. libtest runs tests on parallel threads, and a
//! thread bound to no queue shares agg-gui's main queue with every other such thread: its
//! posts, wakeups and the count of picture loads in flight
//! (`remote_images_in_flight_on_this_thread`) would include the other tests' (a picture a
//! parallel test has queued for its next layout made `ui_images.rs` fail about one run in
//! three).
//!
//! [`search::Search`] drives the search in the sidebar's files on top of it.
//!
//! `NOTEWELL_SNAPSHOT_DIR=dir` makes [`Harness::snapshot`] write PNGs there.

#![allow(dead_code)]

pub mod search;

use std::path::{Path, PathBuf};
use std::rc::Rc;

use agg_gui::{
    find_widget_by_type, find_widget_screen_rect, App, Framebuffer, GfxCtx, Key, Modifiers,
    MouseButton, Rect, Size, ThemePreference, Widget,
};
use notewell_core::samples::{demo_platform, DEMO_ROOT};
use notewell_core::{
    build_app, install_theme_and_fonts, AppState, MemoryPlatform, Platform, Workspace,
};

pub const DESKTOP: Size = Size::new(1280.0, 800.0);
pub const NARROW: Size = Size::new(700.0, 500.0);

pub struct Harness {
    pub state: AppState,
    pub app: App,
    pub size: Size,
    pub platform: Rc<MemoryPlatform>,
}

/// The modifiers of the platform's command key (Cmd on macOS, Ctrl elsewhere).
pub fn command(shift: bool) -> Modifiers {
    let mac = agg_gui::current_platform() == agg_gui::Platform::MacOS;
    Modifiers {
        ctrl: !mac,
        meta: mac,
        shift,
        alt: false,
    }
}

impl Harness {
    /// The app over the sample folder, with the sidebar on it and nothing open.
    pub fn new(size: Size) -> Harness {
        Harness::with_workspace(size, demo_platform(), None)
    }

    /// The app over `platform`, with `workspace` (or a fresh one with the sidebar on
    /// [`DEMO_ROOT`]).
    pub fn with_workspace(
        size: Size,
        platform: MemoryPlatform,
        workspace: Option<Workspace>,
    ) -> Harness {
        // Before anything queues work: this test's loads and posts on a queue of its own.
        agg_gui::ui_thread::mark_current_thread_as_ui_thread_with_own_queue();
        let fonts = install_theme_and_fonts(1.0).expect("bundled fonts load");
        let platform = Rc::new(platform);
        let workspace = workspace.unwrap_or_else(|| {
            let mut ws = Workspace::new();
            ws.set_sidebar_root(Some(PathBuf::from(DEMO_ROOT)));
            ws
        });
        let state = AppState::with_theme_detector(
            workspace,
            Rc::clone(&platform) as Rc<dyn Platform>,
            fonts,
            Rc::new(|| ThemePreference::Dark),
        );
        let app = build_app(state.clone());
        let mut h = Harness {
            state,
            app,
            size,
            platform,
        };
        h.settle();
        h
    }

    /// Lay out and paint one frame; returns RGBA pixels, top row first.
    pub fn frame(&mut self) -> Vec<u8> {
        self.app.layout(self.size);
        let mut fb = Framebuffer::new(self.size.width as u32, self.size.height as u32);
        {
            let mut ctx = GfxCtx::new(&mut fb);
            self.app.paint(&mut ctx);
        }
        fb.pixels_flipped()
    }

    /// A few frames, so rebuilt subtrees and focus requests land.
    pub fn settle(&mut self) {
        for _ in 0..3 {
            self.frame();
        }
    }

    pub fn open(&mut self, paths: &[&str]) {
        let paths: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
        self.state.open_paths(&paths);
        self.settle();
    }

    /// The screen rectangle (logical, Y up) of the widget named `name`, if it is in the tree.
    pub fn rect_of(&self, name: &str) -> Option<Rect> {
        find_widget_screen_rect(self.app.root(), name)
    }

    pub fn rect(&self, name: &str) -> Rect {
        self.rect_of(name)
            .unwrap_or_else(|| panic!("no widget named {name}"))
    }

    pub fn has(&self, name: &str) -> bool {
        self.rect_of(name).is_some()
    }

    /// Shell coordinates (Y down) of the point `(x, y)` (logical, Y up).
    pub fn shell(&self, x: f64, y: f64) -> (f64, f64) {
        (x, self.size.height - y)
    }

    /// Press and release `button` at shell coordinates.
    pub fn click_at(&mut self, x: f64, y: f64, button: MouseButton) {
        let mods = Modifiers::default();
        self.app.on_mouse_move(x, y);
        self.app.on_mouse_down_clicks(x, y, button, mods, 1);
        self.app.on_mouse_up(x, y, button, mods);
        self.settle();
    }

    /// Click the centre of the widget named `name` with `button`.
    pub fn click_named_with(&mut self, name: &str, button: MouseButton) {
        let r = self.rect(name);
        let (x, y) = self.shell(r.x + r.width / 2.0, r.y + r.height / 2.0);
        self.click_at(x, y, button);
    }

    pub fn click_named(&mut self, name: &str) {
        self.click_named_with(name, MouseButton::Left);
    }

    /// A key with the command modifier (and Shift when `shift`).
    pub fn command_key(&mut self, key: Key, shift: bool) {
        let mods = command(shift);
        self.app.on_key_down(key.clone(), mods);
        self.app.on_key_up(key, mods);
        self.settle();
    }

    /// The wheel at the centre of the widget named `name`, notches `delta_y` (positive:
    /// forward), with `mods`.
    pub fn wheel_over(&mut self, name: &str, delta_y: f64, mods: Modifiers) {
        let r = self.rect(name);
        let (x, y) = self.shell(r.x + r.width / 2.0, r.y + r.height / 2.0);
        self.app.on_mouse_move(x, y);
        self.app.on_mouse_wheel_xy_mods(x, y, 0.0, delta_y, mods);
        self.settle();
    }

    /// The first widget of type `T` (registered under `type_name`).
    pub fn widget<T: 'static>(&self, type_name: &str) -> &T {
        find_widget_by_type(self.app.root(), type_name)
            .and_then(|w: &dyn Widget| w.as_any())
            .and_then(|a| a.downcast_ref::<T>())
            .unwrap_or_else(|| panic!("no {type_name}"))
    }

    pub fn snapshot(&mut self, name: &str) {
        let Ok(dir) = std::env::var("NOTEWELL_SNAPSHOT_DIR") else {
            return;
        };
        let pixels = self.frame();
        let (w, h) = (self.size.width as u32, self.size.height as u32);
        let png = agg_gui::encode_png_rgba_at_density(&pixels, w, h, 1).expect("encodes");
        std::fs::create_dir_all(&dir).expect("snapshot folder");
        std::fs::write(Path::new(&dir).join(format!("{name}-{w}x{h}.png")), png)
            .expect("writes snapshot");
    }

    /// The active document's text.
    pub fn active_text(&self) -> String {
        self.state
            .workspace()
            .borrow()
            .active_document()
            .map(|d| d.text())
            .unwrap_or_default()
    }

    /// Type `text` at the end of the active document (as an edit would).
    pub fn append_to_active(&self, text: &str) {
        let ws = self.state.workspace().borrow();
        let doc = ws.active_document().expect("a document is open");
        let edit = doc.edit_state();
        let mut st = edit.borrow_mut();
        st.text.push_str(text);
        st.note_text_change();
    }
}
