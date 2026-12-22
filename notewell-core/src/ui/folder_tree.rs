//! The folder sidebar: a header with the root folder's name, the search field
//! (`folder_search_panel.rs`), and under them `FolderTree`, a lazily expanded tree of the root's
//! files and folders, scrolled by a stock `ScrollView`. While there is a query the results
//! (`folder_search_results.rs`) take the tree's place; the tree is only hidden, so it comes back
//! with its folders expanded and scrolled as they were.
//!
//! The tree caches the listings of the root and the expanded folders, sorted folders first by
//! the platform. The disk poll and successful saves refresh those listings, also while results
//! hide the tree; a collapsed folder's is dropped, so expanding it lists it again. A click on a
//! folder row toggles it; a single click on a file opens it as the preview tab, a double click
//! opens it pinned. The active document's row is highlighted. When the workspace's sidebar root
//! changes the tree starts over from the new root. Entries named exactly `.git` (a repository's
//! internals, or a submodule's pointer file) are not listed; `.github`, `.gitignore` and the
//! like are.
//! A right-click on a row or on the header opens its menu (`folder_tree_menu.rs`) and does
//! nothing else; the row the menu is for keeps the hover fill while it is open.
//! A file named like a picture (a raster's extension, or `.svg`) gets the picture icon; the
//! tab it opens decides by the file's content (`image_format.rs`).

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use agg_gui::{
    Conditional, DrawCtx, Event, EventResult, FlexColumn, HAnchor, MouseButton, NamedTarget, Point,
    Rect, ScrollView, Size, VAnchor, Widget, WidgetBase,
};

use super::folder_tree_menu::{Target, TargetKind, TreeMenu};
use super::kit::{elide, fill_rect, text_left};
use super::state::AppState;
use super::{folder_search_panel, folder_search_results};
use crate::fonts::fa;
use crate::language::Language;
use crate::platform::{DirEntry, Platform, HIDDEN_NAME};

pub(super) type Listings = RefCell<HashMap<PathBuf, Vec<DirEntry>>>;

fn read_listing(platform: &dyn Platform, dir: &Path) -> std::io::Result<Vec<DirEntry>> {
    let mut entries = platform.list_dir(dir)?;
    entries.retain(|e| e.name != HIDDEN_NAME);
    Ok(entries)
}

impl AppState {
    pub(super) fn refresh_sidebar(&self) -> bool {
        let Some(listings) = self.disk_cells().listings.borrow().upgrade() else {
            return false;
        };
        let mut changed = false;
        for (dir, entries) in listings.borrow_mut().iter_mut() {
            let current = match read_listing(&**self.platform(), dir) {
                Ok(current) => current,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
                Err(_) => continue, // Keep the last good listing on transient errors.
            };
            if *entries != current {
                *entries = current;
                changed = true;
            }
        }
        if changed {
            agg_gui::animation::request_layout();
        }
        changed
    }
}

/// Height of one tree row.
pub const ROW_HEIGHT: f64 = 22.0;
/// Height of the header above the tree: the tab strip's, so the header's bottom edge lines
/// up with the tabs' beside it.
pub const HEADER_HEIGHT: f64 = super::doc_tabs::TAB_STRIP_HEIGHT;
const FONT_SIZE: f64 = 13.0;
const INDENT: f64 = 14.0;
const LEFT_PAD: f64 = 8.0;

/// One visible row.
#[derive(Clone, Debug)]
struct Row {
    depth: usize,
    path: PathBuf,
    name: String,
    is_dir: bool,
    expanded: bool,
}

/// The sidebar: header, search panel, and the scrolled tree or the results in its place.
pub fn build_sidebar(state: &AppState) -> Box<dyn Widget> {
    let tree = ScrollView::new(Box::new(
        FolderTree::new(state.clone()).with_name("folder-tree"),
    ))
    .horizontal(false)
    .with_h_anchor(HAnchor::STRETCH)
    .with_v_anchor(VAnchor::STRETCH);
    let (tree_shown, results_shown) = state.sidebar_shown_cells();
    let shown_while = |cell, child| {
        Conditional::new(cell, child)
            .with_h_anchor(HAnchor::STRETCH)
            .with_v_anchor(VAnchor::STRETCH)
    };
    let results = folder_search_results::build_results(state);
    Box::new(
        FlexColumn::new()
            .with_gap(0.0)
            .with_panel_bg()
            .with_h_anchor(HAnchor::STRETCH)
            .with_v_anchor(VAnchor::STRETCH)
            .add(Box::new(
                SidebarHeader::new(state.clone()).with_name("sidebar-header"),
            ))
            .add(folder_search_panel::build_search_panel(state))
            .add_flex(Box::new(shown_while(tree_shown, Box::new(tree))), 1.0)
            .add_flex(Box::new(shown_while(results_shown, results)), 1.0)
            .with_name("sidebar"),
    )
}

/// The root folder's name, above the tree.
struct SidebarHeader {
    bounds: Rect,
    children: Vec<Box<dyn Widget>>,
    base: WidgetBase,
    state: AppState,
    menu: TreeMenu,
}

impl SidebarHeader {
    fn new(state: AppState) -> SidebarHeader {
        let mut base = WidgetBase::new();
        base.h_anchor = HAnchor::STRETCH;
        SidebarHeader {
            bounds: Rect::default(),
            children: Vec::new(),
            base,
            state,
            menu: TreeMenu::new(),
        }
    }

    fn with_name(mut self, name: &str) -> SidebarHeader {
        self.base.name = Some(name.to_owned());
        self
    }
}

impl Widget for SidebarHeader {
    crate::widget_common!("SidebarHeader");

    fn layout(&mut self, available: Size) -> Size {
        Size::new(available.width, HEADER_HEIGHT)
    }

    fn paint(&mut self, ctx: &mut dyn DrawCtx) {
        self.menu.sync_root_origin(ctx);
        let v = ctx.visuals();
        let (w, h) = (self.bounds.width, self.bounds.height);
        fill_rect(ctx, Rect::new(0.0, 0.0, w, 1.0), v.separator);
        let name = self
            .state
            .workspace()
            .borrow()
            .sidebar_root()
            .map(folder_name)
            .unwrap_or_default()
            .to_uppercase();
        let font = Arc::clone(&self.state.fonts().ui);
        ctx.set_fill_color(v.text_dim);
        let icon_w = text_left(
            ctx,
            &font,
            12.0,
            &fa::FOLDER_OPEN.to_string(),
            LEFT_PAD,
            h / 2.0,
        );
        let x = LEFT_PAD + icon_w + 6.0;
        ctx.set_fill_color(v.text_color);
        let label = elide(&font, 11.5, &name, (w - x - LEFT_PAD).max(0.0));
        text_left(ctx, &font, 11.5, &label, x, h / 2.0);
    }

    fn on_event(&mut self, event: &Event) -> EventResult {
        if let Some((result, _)) = self.menu.on_event(&self.state, event) {
            return result;
        }
        let Event::MouseDown {
            pos,
            button: MouseButton::Right,
            ..
        } = event
        else {
            return EventResult::Ignored;
        };
        let root = self
            .state
            .workspace()
            .borrow()
            .sidebar_root()
            .map(Path::to_path_buf);
        let Some(root) = root else {
            return EventResult::Ignored;
        };
        let target = Target {
            kind: TargetKind::Root,
            path: root.clone(),
            root,
        };
        self.menu.open(&self.state, target, *pos);
        EventResult::Consumed
    }

    fn has_active_modal(&self) -> bool {
        self.menu.is_open()
    }

    fn hit_test_global_overlay(&self, _local_pos: Point) -> bool {
        self.menu.is_open()
    }

    fn keeps_focus_on_press(&self) -> bool {
        self.menu.keeps_focus_on_press()
    }

    fn paint_global_overlay(&mut self, ctx: &mut dyn DrawCtx) {
        self.menu.paint(&self.state, ctx);
    }

    fn find_named_targets(&self, name: &str, out: &mut Vec<NamedTarget>) {
        self.menu.named_targets(name, out);
    }
}

/// The lazily expanded tree (see the module header).
pub struct FolderTree {
    bounds: Rect,
    children: Vec<Box<dyn Widget>>,
    base: WidgetBase,
    state: AppState,
    root: Option<PathBuf>,
    expanded: HashSet<PathBuf>,
    listings: Rc<Listings>,
    rows: Vec<Row>,
    hover: Option<usize>,
    menu: TreeMenu,
}

impl FolderTree {
    pub fn new(state: AppState) -> FolderTree {
        let listings = Rc::new(Listings::default());
        state
            .disk_cells()
            .listings
            .replace(Rc::downgrade(&listings));
        let mut base = WidgetBase::new();
        base.h_anchor = HAnchor::STRETCH;
        FolderTree {
            bounds: Rect::default(),
            children: Vec::new(),
            base,
            state,
            root: None,
            expanded: HashSet::new(),
            listings,
            rows: Vec::new(),
            hover: None,
            menu: TreeMenu::new(),
        }
    }

    /// The paths of the visible rows, top to bottom (for tests and automation).
    pub fn row_paths(&self) -> Vec<PathBuf> {
        self.rows.iter().map(|r| r.path.clone()).collect()
    }

    /// The tree-local centre of the row showing `path`, if visible.
    pub fn row_center(&self, path: &Path) -> Option<Point> {
        let i = self.rows.iter().position(|r| r.path == path)?;
        Some(Point::new(
            self.bounds.width / 2.0,
            self.bounds.height - (i as f64 + 0.5) * ROW_HEIGHT,
        ))
    }

    /// Rebuild the visible rows (a new root resets the tree).
    fn refresh_rows(&mut self) {
        let root = self
            .state
            .workspace()
            .borrow()
            .sidebar_root()
            .map(Path::to_path_buf);
        if root != self.root {
            self.root = root.clone();
            self.expanded.clear();
            self.listings.borrow_mut().clear();
        }
        self.rows.clear();
        if let Some(root) = root {
            // Reuse only listings reached by the traversal. Collapsed or removed
            // subtrees drop out of the poll, even if their children were expanded.
            let mut old = self.listings.take();
            self.push_rows(&root, 0, &mut old);
        }
    }

    fn push_rows(&mut self, dir: &Path, depth: usize, old: &mut HashMap<PathBuf, Vec<DirEntry>>) {
        let entries = old
            .remove(dir)
            .unwrap_or_else(|| read_listing(&**self.state.platform(), dir).unwrap_or_default());
        for entry in &entries {
            let path = dir.join(&entry.name);
            let expanded = entry.is_dir && self.expanded.contains(&path);
            self.rows.push(Row {
                depth,
                path: path.clone(),
                name: entry.name.clone(),
                is_dir: entry.is_dir,
                expanded,
            });
            if expanded {
                self.push_rows(&path, depth + 1, old);
            }
        }
        self.listings
            .borrow_mut()
            .insert(dir.to_path_buf(), entries);
    }

    fn row_at(&self, pos: Point) -> Option<usize> {
        let from_top = self.bounds.height - pos.y;
        if from_top < 0.0 {
            return None;
        }
        let i = (from_top / ROW_HEIGHT).floor() as usize;
        (i < self.rows.len()).then_some(i)
    }

    /// Expand the folder at `path`, or collapse it when it is expanded.
    fn toggle(&mut self, path: PathBuf) {
        if !self.expanded.remove(&path) {
            self.expanded.insert(path);
        }
        agg_gui::animation::request_layout();
    }

    /// Open the menu for the row at `index`, at `pos` (where it was right-clicked).
    fn open_menu(&mut self, index: usize, pos: Point) {
        let Some(root) = self.root.clone() else {
            return;
        };
        let row = &self.rows[index];
        let kind = if row.is_dir {
            TargetKind::Folder {
                expanded: row.expanded,
            }
        } else {
            TargetKind::File
        };
        let target = Target {
            kind,
            path: row.path.clone(),
            root,
        };
        self.hover = None;
        self.menu.open(&self.state, target, pos);
    }

    fn on_press(&mut self, index: usize) {
        let row = self.rows[index].clone();
        if row.is_dir {
            self.toggle(row.path);
        } else if agg_gui::event::current_click_count() >= 2 {
            self.state.open_pinned(&row.path);
        } else {
            self.state.open_preview(&row.path);
        }
    }
}

impl Widget for FolderTree {
    crate::widget_common!("FolderTree");

    fn next_draw_deadline(&self) -> Option<web_time::Instant> {
        self.state.next_disk_poll()
    }

    fn layout(&mut self, available: Size) -> Size {
        self.refresh_rows();
        let h = self.rows.len() as f64 * ROW_HEIGHT + 4.0;
        Size::new(available.width, h)
    }

    fn paint(&mut self, ctx: &mut dyn DrawCtx) {
        self.menu.sync_root_origin(ctx);
        let v = ctx.visuals();
        let font = Arc::clone(&self.state.fonts().ui);
        let active = self
            .state
            .workspace()
            .borrow()
            .active_document()
            .and_then(|d| d.path().map(Path::to_path_buf));
        let (w, h) = (self.bounds.width, self.bounds.height);
        for (i, row) in self.rows.iter().enumerate() {
            let top = h - i as f64 * ROW_HEIGHT;
            let r = Rect::new(0.0, top - ROW_HEIGHT, w, ROW_HEIGHT);
            let cy = r.y + ROW_HEIGHT / 2.0;
            let is_active = active.as_deref() == Some(row.path.as_path());
            if is_active {
                fill_rect(ctx, r, v.selection_bg);
            }
            // Over the active row's fill too, so its menu's row shows as well.
            let has_menu = self.menu.path() == Some(row.path.as_path());
            if has_menu || (self.hover == Some(i) && !is_active) {
                fill_rect(ctx, r, v.widget_bg_hovered.with_alpha(0.6));
            }
            let mut x = LEFT_PAD + row.depth as f64 * INDENT;
            ctx.set_fill_color(v.text_dim);
            if row.is_dir {
                let chevron = if row.expanded {
                    fa::CHEVRON_DOWN
                } else {
                    fa::CHEVRON_RIGHT
                };
                text_left(ctx, &font, 8.0, &chevron.to_string(), x + 1.0, cy);
            }
            x += 12.0;
            let icon = if row.is_dir {
                if row.expanded {
                    fa::FOLDER_OPEN_O
                } else {
                    fa::FOLDER
                }
            } else {
                file_icon(&row.name)
            };
            ctx.set_fill_color(if row.is_dir { v.accent } else { v.text_dim });
            text_left(ctx, &font, 12.0, &icon.to_string(), x, cy);
            x += 18.0;
            ctx.set_fill_color(v.text_color);
            let name = elide(&font, FONT_SIZE, &row.name, (w - x - 4.0).max(0.0));
            text_left(ctx, &font, FONT_SIZE, &name, x, cy);
        }
    }

    fn on_event(&mut self, event: &Event) -> EventResult {
        if let Some((result, toggled)) = self.menu.on_event(&self.state, event) {
            if let Some(folder) = toggled {
                self.toggle(folder);
            }
            return result;
        }
        match event {
            Event::MouseMove { pos } => {
                let hover = self.row_at(*pos);
                if hover != self.hover {
                    self.hover = hover;
                    agg_gui::animation::request_draw();
                }
                EventResult::Ignored
            }
            Event::MouseLeave | Event::MouseOut => {
                if self.hover.take().is_some() {
                    agg_gui::animation::request_draw();
                }
                EventResult::Ignored
            }
            Event::MouseDown {
                pos,
                button: MouseButton::Left,
                ..
            } => match self.row_at(*pos) {
                Some(i) => {
                    self.on_press(i);
                    EventResult::Consumed
                }
                None => EventResult::Ignored,
            },
            Event::MouseDown {
                pos,
                button: MouseButton::Right,
                ..
            } => match self.row_at(*pos) {
                Some(i) => {
                    self.open_menu(i, *pos);
                    EventResult::Consumed
                }
                None => EventResult::Ignored,
            },
            _ => EventResult::Ignored,
        }
    }

    fn has_active_modal(&self) -> bool {
        self.menu.is_open()
    }

    fn hit_test_global_overlay(&self, _local_pos: Point) -> bool {
        self.menu.is_open()
    }

    fn keeps_focus_on_press(&self) -> bool {
        self.menu.keeps_focus_on_press()
    }

    fn paint_global_overlay(&mut self, ctx: &mut dyn DrawCtx) {
        self.menu.paint(&self.state, ctx);
    }

    fn find_named_targets(&self, name: &str, out: &mut Vec<NamedTarget>) {
        self.menu.named_targets(name, out);
    }
}

/// The last component of a folder path (the whole path for a root like `C:\` or `/`).
pub(super) fn folder_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

/// The icon of a file called `name`, by its name alone.
pub(super) fn file_icon(name: &str) -> char {
    if agg_view3d::mesh_extension(Path::new(name)).is_some() {
        fa::CUBE
    } else if is_picture_name(name) {
        fa::FILE_IMAGE_O
    } else if Language::from_file_name(name) == Language::Plain {
        fa::FILE_TEXT_O
    } else {
        fa::FILE_CODE_O
    }
}

/// Whether a file called `name` is named like a picture (its icon only).
fn is_picture_name(name: &str) -> bool {
    let path = Path::new(name);
    crate::image_format::picture_extension(path).is_some()
        || path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("svg"))
}
