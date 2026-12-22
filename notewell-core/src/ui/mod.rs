//! The widget tree, top to bottom:
//!
//! 1. [`toolbar`] — the sidebar toggle, file actions, view toggles, the Markdown view switch,
//!    across the whole window;
//! 2. the body — the folder sidebar ([`folder_tree`], with [`folder_tree_menu`], its
//!    right-click menu, the search field of `folder_search_panel` and the
//!    [`folder_search_results`] that take the tree's place) and the editor column side by side in a `Splitter`, or the editor
//!    column alone (the full width) while the sidebar is hidden or there is no folder. As in
//!    VS Code the sidebar runs from under the toolbar down to the status bar, and the tabs sit
//!    beside it rather than above it. The editor column is
//!    [`doc_tabs`] (agg-gui's `DocumentTabs` strip on the workspace, with [`doc_tabs_menu`], its
//!    right-click menu), then,
//!    while find is open, the [`find_bar`], then, while the file changed or vanished on disk,
//!    the [`disk_banner`], then the editor area ([`editor`], with [`gutter`] and [`rendered`],
//!    or [`image_viewer`] for a picture,
//!    [`doc_images`] serving the Markdown views' pictures by [`image_paths`]' rules, inside
//!    [`zoom`]'s Ctrl+wheel catcher). The sidebar's header is as tall as the tab strip, so their bottom
//!    edges make one line;
//! 3. [`status_bar`] — caret position, language, encoding, line ending, the last message,
//!    across the whole window.
//!
//! The column sits in [`file_drop`]'s `FileDrops`, which opens files dropped on the window.
//! Above it all sit the "Save changes?" sheet ([`confirm`]), the Go to line sheet
//! ([`goto_line`]) and the disk question sheet ([`disk_sheet`], Reload over edits / Overwrite
//! a changed file), then a zero-size [`LateFocus`] that makes `AppState::focus_later`'s focus
//! request after everything else has laid out. [`state`] holds `AppState`, the actions every
//! part triggers ([`find_state`] the find and Go to line ones,
//! [`folder_search_state`] the search in the sidebar's files, [`theme_state`] the theme and
//! following the OS theme, [`disk_state`] the files changing on disk, [`zoom`] the editor
//! zoom, [`snippet_state`] the user snippets, which [`snippet_suggest`] lists in the editor as
//! a prefix is typed); [`theme_menu`] is the toolbar's theme button and its menu,
//! [`recent_menu`] the Open button's Recent menu and its actions, [`snippet_menu`] the
//! Snippets button's menu, which opens (or first creates) a snippet file to edit; [`kit`] the
//! shared drawing helpers.
//!
//! The tree is built once. The parts whose contents change are `Rebuilder`s keyed on what
//! they show (the toolbar, the body, the find bar, the editor area, the sheet); showing or
//! hiding the sidebar rebuilds the body, editor column included (the find bar's text and the
//! sidebar's width live in `AppState`, so they carry over); the tab strip, the tree and
//! the status bar read the workspace live while painting. Typing does not bump
//! `Workspace::version`, so a zero-height [`FrameSync`] widget runs `AppState::sync_frame`
//! on every layout (pinning an edited preview tab, updating the window title, moving the search
//! in the sidebar's files along, for which it also asks for the frames).
//!
//! Shortcuts go through `App::set_global_key_handler` (keys the focused widget left alone),
//! with the platform's command key (Cmd on macOS, Ctrl elsewhere): N new, O open files,
//! Shift+O open folder, S save, Shift+S save as, Alt+S save all, W close, B sidebar, F find,
//! Shift+F search in the sidebar's files,
//! H replace (Option+F on macOS, where Cmd+H is the system's Hide; [`is_replace_shortcut`]),
//! G go to line, Shift+T reopen the last closed tab, = or + zoom in, - zoom out,
//! 0 reset the zoom (on a picture's tab the zoom keys zoom the picture and 0 fits it, and
//! Find, Go to line and Save say why they do nothing there, `image_viewer.rs`), PageDown / PageUp (without Shift, which moves a tab in the tab strip) and
//! Tab / Shift+Tab (without Alt) next / previous tab. Ctrl+Tab is also taken with plain Ctrl on
//! macOS, where Cmd+Tab is the system's app switcher. agg-gui offers Ctrl/Cmd+Tab to this
//! handler before its own focus traversal and never to the focused widget, so the editor
//! (which takes a plain Tab to indent) cannot keep it. The handler claims it only with two or
//! more tabs open; otherwise, and for keys it does not use, it answers `false` and agg-gui's
//! traversal moves the keyboard on. Without a modifier, F3 / Shift+F3 find the next / previous
//! match, Esc closes the find bar, and F6 / Shift+F6 move the keyboard to the next / previous
//! area (agg-gui's focus traversal, as Tab does outside the editor; the Windows pane-cycling
//! key), so the keyboard can always leave the editor.
//!
//! F3 / Shift+F3 outside the find bar's fields use the kept query, bar open or closed, and open
//! the bar when there is no query yet (`AppState::find_again`).
//!
//! In the browser: the web build claims these shortcuts from the page
//! ([`crate::web_keys`], which also lists the ones the browser keeps and why), but browsers
//! that reserve a chord (Ctrl+N, Ctrl+W, Ctrl+Tab, Ctrl+PageUp / PageDown) still act on it, so
//! there a click on a tab is the way that always works. F6 also moves the browser's focus to
//! its address bar.

pub mod confirm;
pub mod disk_banner;
pub mod disk_sheet;
pub mod disk_state;
pub mod doc_images;
pub mod doc_tabs;
pub mod doc_tabs_menu;
pub mod editor;
pub mod file_drop;
pub mod find_bar;
pub mod find_state;
mod folder_search_panel;
pub mod folder_search_results;
pub mod folder_search_state;
pub mod folder_tree;
pub mod folder_tree_menu;
pub mod goto_line;
pub mod gutter;
pub mod image_paths;
pub mod image_viewer;
pub mod kit;
mod model_viewer;
pub mod recent_menu;
pub mod rendered;
pub mod snippet_menu;
pub mod snippet_state;
pub mod snippet_suggest;
pub mod state;
pub mod status_bar;
pub mod theme_menu;
pub mod theme_state;
pub mod toolbar;
pub mod zoom;

use agg_gui::platform::command_modifier_pressed;
use agg_gui::{
    App, DrawCtx, Event, EventResult, FlexColumn, HAnchor, Key, Modifiers, Rebuilder, Rect, Size,
    Splitter, Stack, VAnchor, Widget, WidgetBase,
};

pub use state::AppState;

/// The whole app over `state`. Call `fonts::install_theme_and_fonts` first.
pub fn build_app(state: AppState) -> App {
    build_app_with(state, Vec::new())
}

/// [`build_app`] with `overlays` stacked above the app: sheets a shell owns, such as the native
/// shell's crash-report prompt (the crash reporter is native-only, so the core does not
/// depend on it).
pub fn build_app_with(state: AppState, overlays: Vec<Box<dyn Widget>>) -> App {
    let mut root = build_root(&state);
    if !overlays.is_empty() {
        let mut stack = Stack::new().add(root);
        for overlay in overlays {
            stack = stack.add(overlay);
        }
        root = Box::new(stack);
    }
    let mut app = App::new(root);
    app.set_global_key_handler(move |key, mods| handle_shortcut(&state, &key, mods));
    app
}

/// The root widget (see the module header).
pub fn build_root(state: &AppState) -> Box<dyn Widget> {
    // Keep overflowing documents discoverable without hovering, in both shells.
    agg_gui::set_scroll_visibility(agg_gui::ScrollBarVisibility::AlwaysVisible);
    agg_gui::set_scroll_style(agg_gui::ScrollBarStyle::solid());
    let column = FlexColumn::new()
        .with_gap(0.0)
        .with_panel_bg()
        .with_h_anchor(HAnchor::STRETCH)
        .with_v_anchor(VAnchor::STRETCH)
        .add(Box::new(FrameSync::new(state.clone())))
        .add(toolbar::build_toolbar(state))
        .add_flex(build_body(state), 1.0)
        .add(Box::new(
            status_bar::StatusBar::new(state.clone()).with_name("status-bar"),
        ));
    Box::new(
        Stack::new()
            .add(Box::new(file_drop::FileDrops::new(state, Box::new(column))))
            .add(confirm::build_confirm_sheet(state))
            .add(goto_line::build_goto_sheet(state))
            .add(disk_sheet::build_disk_sheet(state))
            .add(Box::new(LateFocus::new(state.clone()))),
    )
}

/// The sidebar and the editor column, or the editor column alone.
fn build_body(state: &AppState) -> Box<dyn Widget> {
    let (key_state, build_state) = (state.clone(), state.clone());
    Box::new(
        Rebuilder::new(
            move || u64::from(shows_sidebar(&key_state)),
            move || {
                let editor = build_editor_column(&build_state);
                if !shows_sidebar(&build_state) {
                    return editor;
                }
                Box::new(
                    Splitter::new(folder_tree::build_sidebar(&build_state), editor)
                        .with_ratio_handle(build_state.sidebar_ratio())
                        .with_h_anchor(HAnchor::STRETCH)
                        .with_v_anchor(VAnchor::STRETCH),
                )
            },
        )
        .with_h_anchor(HAnchor::STRETCH)
        .with_v_anchor(VAnchor::STRETCH),
    )
}

/// The tab strip, the find bar and the editor area, top to bottom.
fn build_editor_column(state: &AppState) -> Box<dyn Widget> {
    Box::new(
        FlexColumn::new()
            .with_gap(0.0)
            .with_h_anchor(HAnchor::STRETCH)
            .with_v_anchor(VAnchor::STRETCH)
            .add(Box::new(doc_tabs::build_doc_tabs(state)))
            .add(find_bar::build_find_bar(state))
            .add(disk_banner::build_disk_banner(state))
            .add_flex(editor::build_editor_area(state), 1.0),
    )
}

fn shows_sidebar(state: &AppState) -> bool {
    let ws = state.workspace().borrow();
    ws.sidebar_visible() && ws.sidebar_root().is_some()
}

/// Run a shortcut; returns whether `key` was one.
pub fn handle_shortcut(state: &AppState, key: &Key, mods: Modifiers) -> bool {
    if *key == Key::Tab && (mods.ctrl || command_modifier_pressed(mods)) && !mods.alt {
        // Plain Ctrl too: on macOS Cmd+Tab never reaches the window. With fewer than two tabs
        // the chord is left to agg-gui's focus traversal (see the module header).
        if state.workspace().borrow().documents().len() < 2 {
            return false;
        }
        switch_tab(state, mods.shift);
        return true;
    }
    if !command_modifier_pressed(mods) {
        return match key {
            Key::F(3) if !mods.alt => {
                state.find_again(mods.shift);
                true
            }
            Key::Escape if state.find_open() => {
                state.close_find();
                true
            }
            Key::F(6) if !mods.alt => {
                agg_gui::focus::request_focus_traversal(!mods.shift);
                true
            }
            _ => false,
        };
    }
    match key {
        Key::Char(c) => match c.to_ascii_lowercase() {
            't' if mods.shift => state.reopen_closed_tab(),
            '=' | '+' => state.zoom_in(),
            '-' | '_' => state.zoom_out(),
            '0' => state.zoom_reset(),
            'n' => state.new_tab(),
            'o' if mods.shift => state.open_folder_dialog(),
            'o' => state.open_files_dialog(),
            's' if mods.alt => state.save_all(),
            's' if mods.shift => state.save_active_as(),
            's' => state.save_active(),
            'w' => state.close_active(),
            'b' => state.toggle_sidebar(),
            _ if is_replace_shortcut(*c, mods, mac()) => state.open_find(true),
            'f' if mods.shift && !mods.alt => state.open_folder_search(),
            'f' => state.open_find(false),
            'g' => state.open_goto(),
            _ => return false,
        },
        // With Shift these move a tab in the tab strip instead.
        Key::PageDown | Key::PageUp if !mods.shift => switch_tab(state, matches!(key, Key::PageUp)),
        _ => return false,
    }
    true
}

/// The previous tab when `back`, else the next one; both wrap at the ends.
fn switch_tab(state: &AppState, back: bool) {
    if back {
        state.prev_tab();
    } else {
        state.next_tab();
    }
}

/// Whether the macOS shortcut conventions apply (from agg-gui's current platform).
fn mac() -> bool {
    agg_gui::current_platform() == agg_gui::Platform::MacOS
}

/// Whether `c` with `mods` (the command key already held) is Find and replace: Cmd+Option+F
/// on macOS (`mac`), where Cmd+H is the system's Hide, and Ctrl+H elsewhere.
pub fn is_replace_shortcut(c: char, mods: Modifiers, mac: bool) -> bool {
    let c = c.to_ascii_lowercase();
    if mac {
        c == 'f' && mods.alt
    } else {
        c == 'h'
    }
}

/// A zero-height widget that runs `AppState::sync_frame` on every layout (see the module
/// header).
pub struct FrameSync {
    bounds: Rect,
    children: Vec<Box<dyn Widget>>,
    base: WidgetBase,
    state: AppState,
}

impl FrameSync {
    pub fn new(state: AppState) -> FrameSync {
        let mut base = WidgetBase::new();
        base.h_anchor = HAnchor::STRETCH;
        FrameSync {
            bounds: Rect::default(),
            children: Vec::new(),
            base,
            state,
        }
    }
}

impl Widget for FrameSync {
    crate::widget_common!("FrameSync");

    fn layout(&mut self, available: Size) -> Size {
        self.state.sync_frame();
        Size::new(available.width, 0.0)
    }

    /// The search in the sidebar's files moves along in `sync_frame`: frames one after another
    /// while it runs, whether or not the sidebar shows.
    fn needs_draw(&self) -> bool {
        self.state.folder_search_wants_frame()
    }

    fn next_draw_deadline(&self) -> Option<web_time::Instant> {
        self.state.folder_search_due()
    }

    fn paint(&mut self, _ctx: &mut dyn DrawCtx) {}

    fn hit_test(&self, _local_pos: agg_gui::Point) -> bool {
        false
    }

    fn on_event(&mut self, _event: &Event) -> EventResult {
        EventResult::Ignored
    }
}

/// A zero-size widget, last in the root `Stack`, that makes the focus request
/// `AppState::focus_later` left once the rest of the tree has laid out, so it wins over the
/// request a rebuilt editor makes while it builds. For the same reason it selects the match of a
/// search result whose file was just opened (`AppState::select_pending_match`).
pub struct LateFocus {
    bounds: Rect,
    children: Vec<Box<dyn Widget>>,
    base: WidgetBase,
    state: AppState,
}

impl LateFocus {
    pub fn new(state: AppState) -> LateFocus {
        LateFocus {
            bounds: Rect::default(),
            children: Vec::new(),
            base: WidgetBase::new(),
            state,
        }
    }
}

impl Widget for LateFocus {
    crate::widget_common!("LateFocus");

    fn layout(&mut self, _available: Size) -> Size {
        if let Some(id) = self.state.take_pending_focus() {
            agg_gui::focus::request_focus(id);
        }
        self.state.select_pending_match();
        Size::new(0.0, 0.0)
    }

    fn paint(&mut self, _ctx: &mut dyn DrawCtx) {}

    fn hit_test(&self, _local_pos: agg_gui::Point) -> bool {
        false
    }

    fn on_event(&mut self, _event: &Event) -> EventResult {
        EventResult::Ignored
    }
}
