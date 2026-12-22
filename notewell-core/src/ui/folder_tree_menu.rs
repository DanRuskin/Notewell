//! The folder sidebar's right-click menu: what it lists for a file row, a folder row and the
//! header (the root folder's name), and what each entry does.
//!
//! [`TreeMenu`] hosts agg-gui's `PopupMenu` for a widget of the sidebar, the way
//! `recent_menu.rs` does for the Open button: `FolderTree` and `SidebarHeader`
//! (`folder_tree.rs`) and the search results (`folder_search_results.rs`) each own one and
//! forward their paint, events and overlay to it. The menu
//! opens at the pointer and paints from the global overlay, so neither the scroll view nor the
//! narrow sidebar cuts it off. It is modal while open: a press outside only closes it, and the
//! wheel does not scroll the tree out from under it. It stays where it opened when the rows
//! change underneath (the disk poll, a running search), so a click lands on the entry aimed at.
//!
//! The path clicked, and the sidebar root its relative path is taken from, are captured when
//! the menu opens ([`Target`]), so an action applies to what was clicked even if the rows have
//! moved since. Everything runs here through `AppState` and `Platform` except Expand /
//! Collapse, which is the tree's own state: [`TreeMenu::on_event`] hands that folder back.
//!
//! The entries that hand a path to the desktop (show it in the file manager, open it in its
//! default app) are listed only where [`Platform::can_show_in_file_manager`] says so; the web
//! demo has no desktop to hand it to, so it has no such rows.
//!
//! [`Platform::can_show_in_file_manager`]: crate::platform::Platform::can_show_in_file_manager

use std::path::{Path, PathBuf};
use std::sync::Arc;

use agg_gui::widgets::menu::{MenuEntry, MenuItem, MenuResponse, PopupMenu};
use agg_gui::{current_viewport, DrawCtx, Event, EventResult, NamedTarget, Point};

use super::folder_tree::folder_name;
use super::state::{native_path, AppState};

const FONT_SIZE: f64 = 13.0;

const OPEN: &str = "open";
const TOGGLE: &str = "toggle";
const SET_ROOT: &str = "set-root";
const FIND: &str = "find-in-folder";
const COPY_PATH: &str = "copy-path";
const COPY_RELATIVE: &str = "copy-relative-path";
const COPY_NAME: &str = "copy-name";
const SHOW: &str = "show-in-file-manager";
const DEFAULT_APP: &str = "open-in-default-app";

/// The label of the entry that searches the files of a folder.
pub const FIND_LABEL: &str = "Find in Folder...";

/// What was right-clicked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TargetKind {
    File,
    Folder {
        expanded: bool,
    },
    /// The sidebar's root folder, from the header.
    Root,
}

/// The path a menu is for, captured when it opens.
#[derive(Clone, Debug)]
pub(super) struct Target {
    pub(super) kind: TargetKind,
    pub(super) path: PathBuf,
    /// The sidebar root at that moment, which Copy Relative Path is relative to.
    pub(super) root: PathBuf,
}

/// The label of the entry that shows a path in the system's file manager, by the name that
/// program goes by on this platform.
pub fn show_in_file_manager_label() -> &'static str {
    match agg_gui::current_platform() {
        agg_gui::Platform::Windows => "Show in File Explorer",
        agg_gui::Platform::MacOS => "Reveal in Finder",
        _ => "Show in File Manager",
    }
}

/// The menu's entries for a target of `kind`; `desktop` adds the ones that need a desktop.
fn entries(kind: TargetKind, desktop: bool) -> Vec<MenuEntry> {
    let item = |label: &str, id: &str| -> MenuEntry { MenuItem::action(label, id).into() };
    let mut out = Vec::new();
    match kind {
        TargetKind::File => out.extend([item("Open", OPEN), MenuEntry::Separator]),
        TargetKind::Folder { expanded } => out.extend([
            item(if expanded { "Collapse" } else { "Expand" }, TOGGLE),
            item("Open as Sidebar Folder", SET_ROOT),
            item(FIND_LABEL, FIND),
            MenuEntry::Separator,
        ]),
        TargetKind::Root => out.extend([item(FIND_LABEL, FIND), MenuEntry::Separator]),
    }
    out.push(item("Copy Path", COPY_PATH));
    if kind != TargetKind::Root {
        out.push(item("Copy Relative Path", COPY_RELATIVE));
    }
    out.push(item("Copy Name", COPY_NAME));
    if desktop {
        out.push(MenuEntry::Separator);
        out.push(item(show_in_file_manager_label(), SHOW));
        if kind == TargetKind::File {
            out.push(item("Open in Default App", DEFAULT_APP));
        }
    }
    out
}

/// Run `action` on `target`. Expand / Collapse is not run here: its folder is returned for the
/// tree to toggle.
fn run(state: &AppState, target: Target, action: &str) -> Option<PathBuf> {
    let Target { path, root, .. } = target;
    match action {
        OPEN => {
            state.open_pinned(&path);
        }
        TOGGLE => return Some(path),
        SET_ROOT => state.set_sidebar_root(path),
        FIND => state.find_in_folder(&path),
        COPY_PATH => state.copy_text(&native_path(&path)),
        COPY_RELATIVE => {
            state.copy_text(&native_path(path.strip_prefix(&root).unwrap_or(&path)));
        }
        COPY_NAME => state.copy_text(&folder_name(&path)),
        SHOW => state.show_in_file_manager(&path),
        DEFAULT_APP => state.open_in_default_app(&path),
        _ => {}
    }
    None
}

impl AppState {
    /// Make `folder` the sidebar's root.
    pub fn set_sidebar_root(&self, folder: PathBuf) {
        self.workspace().borrow_mut().set_sidebar_root(Some(folder));
        super::state::changed();
    }

    /// Show `path` in the system's file manager; a failure goes to the status bar.
    pub fn show_in_file_manager(&self, path: &Path) {
        if let Err(err) = self.platform().show_in_file_manager(path) {
            self.set_message(format!("Could not show {}: {err}", native_path(path)));
        }
    }

    /// Open `path` in the app the system opens such files with; a failure goes to the status
    /// bar.
    pub fn open_in_default_app(&self, path: &Path) {
        if let Err(err) = self.platform().open_in_default_app(path) {
            self.set_message(format!("Could not open {}: {err}", native_path(path)));
        }
    }
}

/// The menu one sidebar widget hosts (see the module header).
pub(super) struct TreeMenu {
    menu: PopupMenu,
    /// What the menu is for, while it is open.
    target: Option<Target>,
}

impl TreeMenu {
    pub(super) fn new() -> TreeMenu {
        TreeMenu {
            menu: PopupMenu::new(Vec::new()),
            target: None,
        }
    }

    pub(super) fn is_open(&self) -> bool {
        self.menu.is_open()
    }

    /// The path the open menu is for; `None` while it is closed.
    pub(super) fn path(&self) -> Option<&Path> {
        self.target
            .as_ref()
            .filter(|_| self.menu.is_open())
            .map(|t| t.path.as_path())
    }

    /// Open the menu for `target` at `pos`, in the host's local space.
    pub(super) fn open(&mut self, state: &AppState, target: Target, pos: Point) {
        let desktop = state.platform().can_show_in_file_manager();
        self.menu.replace_items(entries(target.kind, desktop));
        // At a window position, not `open_at_local`: that follows the host's lower left corner,
        // which moves when rows come or go while the menu is open.
        let origin = self.menu.root_origin();
        self.menu
            .open_at(Point::new(origin.x + pos.x, origin.y + pos.y));
        self.target = Some(target);
        agg_gui::animation::request_draw();
    }

    /// Record where the host is (from its `paint`), which places the menu.
    pub(super) fn sync_root_origin(&mut self, ctx: &dyn DrawCtx) {
        self.menu.sync_root_origin(ctx);
    }

    /// Paint the open menu (from the host's `paint_global_overlay`).
    pub(super) fn paint(&mut self, state: &AppState, ctx: &mut dyn DrawCtx) {
        if self.menu.is_open() {
            let font = Arc::clone(&state.fonts().ui);
            self.menu
                .paint_local(ctx, font, FONT_SIZE, current_viewport());
        }
    }

    /// The open menu's rows named `name` (from the host's `find_named_targets`).
    pub(super) fn named_targets(&self, name: &str, out: &mut Vec<NamedTarget>) {
        self.menu.named_row_targets(name, current_viewport(), out);
    }

    /// Whether a press now being handled leaves the keyboard focus alone: the right press
    /// that opens the menu, and every press while it is open.
    pub(super) fn keeps_focus_on_press(&self) -> bool {
        self.menu.is_open() || agg_gui::event::mouse_button_held(agg_gui::MouseButton::Right)
    }

    /// Offer the menu a host-local event. `None` when it is not the menu's (it is closed);
    /// otherwise the event's result, and the folder to toggle when Expand or Collapse was
    /// chosen.
    pub(super) fn on_event(
        &mut self,
        state: &AppState,
        event: &Event,
    ) -> Option<(EventResult, Option<PathBuf>)> {
        // The release of the press that closed the menu comes back to the host.
        if matches!(event, Event::MouseUp { .. }) && self.menu.take_suppress_mouse_up() {
            return Some((EventResult::Consumed, None));
        }
        if !self.menu.is_open() {
            return None;
        }
        let (result, response) = self.menu.handle_local_event(event, current_viewport());
        Some(match response {
            MenuResponse::Action(action) => {
                self.menu.close();
                let toggle = self
                    .target
                    .take()
                    .and_then(|target| run(state, target, &action));
                (EventResult::Consumed, toggle)
            }
            MenuResponse::Closed => {
                self.target = None;
                (EventResult::Consumed, None)
            }
            // Kept from the scroll view above the tree.
            MenuResponse::None if matches!(event, Event::MouseWheel { .. }) => {
                (EventResult::Consumed, None)
            }
            MenuResponse::None => (result, None),
        })
    }
}
