//! The toolbar's Snippets button and its menu: VS Code's "Configure Snippets", where the
//! snippet file itself is the editor.
//!
//! The menu offers the snippet file of the active tab's language ("Snippets for Markdown
//! (markdown.json)"; plain text with no tab open), the global file ("Snippets for all languages
//! (global.code-snippets)"), and after a separator the other snippet files already in the
//! folder (`Platform::snippets_folder`), by name, at most [`MAX_OTHER_FILES`]. The language
//! and global rows name a file as the folder spells it: the user's `Markdown.JSON` is the
//! Markdown row (the loader reads it as the Markdown file too), so it is neither hidden nor
//! shadowed by a new `markdown.json`, and its name keeps its case when saved.
//!
//! Choosing a row opens the file as an ordinary pinned tab and a recent file, but leaves the
//! sidebar as it is: the config folder is not the user's workspace. A file already open in a
//! tab is only activated, even when it has gone from disk under unsaved edits. A language or
//! global file that does not exist yet is first created with the starting text of
//! `snippets::new_snippet_file_text`, by `Platform::create_new_file`, which never replaces a
//! file: one that exists (even one that appeared since the menu opened) is opened as it is,
//! byte for byte. An "other" file is only ever opened; one that has gone since the menu
//! listed it is reported. Saving the file then reloads the snippets (`snippet_state.rs`).
//!
//! A platform without a snippets folder (the web demo) shows no button (`toolbar.rs`). A file
//! that cannot be created or opened is reported in the status bar.
//!
//! [`SnippetMenuButton`] wraps the toolbar's icon `Button` and hosts agg-gui's `PopupMenu` as
//! the theme button does (`theme_menu.rs`): the click asks for the menu, the next layout opens
//! it hanging from the button, events reach it while it is open, and it paints from the global
//! overlay. Unlike the theme and Recent menus, whose short labels fit agg-gui's fixed popup
//! width, its labels carry file names, so the popup fits its widest row
//! (`MenuWidth::FitContent`); agg-gui keeps it inside the window, sliding it left and, only
//! when the window is narrower than a row, eliding that label.

use std::cell::Cell;
use std::io;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use agg_gui::widgets::menu::{
    menu_row_name, MenuEntry, MenuItem, MenuResponse, MenuWidth, PopupMenu,
};
use agg_gui::{
    current_viewport, Button, DrawCtx, Event, EventResult, NamedTarget, Point, Rect, Size, Widget,
    WidgetBase,
};

use super::state::{changed, AppState};
use crate::fonts::fa;
use crate::language::Language;
use crate::snippets::{
    is_snippet_file_name, language_snippet_file, new_snippet_file_text, vscode_language_id,
    GLOBAL_SNIPPET_FILE,
};

const FONT_SIZE: f64 = 13.0;
const OPEN_PREFIX: &str = "snippets.open:";
/// The most other snippet files the menu lists (a folder of hundreds would not fit a menu).
pub const MAX_OTHER_FILES: usize = 20;

/// What a row of the Snippets menu opens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SnippetFileKind {
    /// The active tab's language's file.
    Language,
    /// The global file, [`GLOBAL_SNIPPET_FILE`].
    Global,
    /// Another snippet file already in the folder.
    Other,
}

/// One row of the Snippets menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SnippetMenuEntry {
    /// The row's label.
    pub label: String,
    /// The file it opens, in the snippets folder.
    pub file_name: String,
    /// The language a new language file is said to be for ("Markdown").
    pub language_name: Option<String>,
    pub kind: SnippetFileKind,
}

impl AppState {
    /// The Snippets menu's rows (see the module header); empty when the platform has no
    /// snippets folder.
    pub fn snippet_menu_entries(&self) -> Vec<SnippetMenuEntry> {
        let Some(folder) = self.platform().snippets_folder() else {
            return Vec::new();
        };
        let (language, path) = {
            let ws = self.workspace().borrow();
            match ws.active_document() {
                Some(doc) => (doc.language(), doc.path().map(PathBuf::from)),
                None => (Language::Plain, None),
            }
        };
        let id = vscode_language_id(language, path.as_deref());
        // A finer id than Notewell's language (`javascriptreact`) is named by the id itself.
        let name = if vscode_language_id(language, None) == id {
            language.display_name().to_owned()
        } else {
            id.to_owned()
        };
        let on_disk: Vec<String> = self
            .platform()
            .list_dir(&folder)
            .unwrap_or_default()
            .into_iter()
            .filter(|e| !e.is_dir && is_snippet_file_name(&e.name))
            .map(|e| e.name)
            .collect();
        let language_file = name_on_disk(&on_disk, &language_snippet_file(id));
        let global_file = name_on_disk(&on_disk, GLOBAL_SNIPPET_FILE);
        let mut entries = vec![
            SnippetMenuEntry {
                label: format!("Snippets for {name} ({language_file})"),
                file_name: language_file.clone(),
                language_name: Some(name),
                kind: SnippetFileKind::Language,
            },
            SnippetMenuEntry {
                label: format!("Snippets for all languages ({global_file})"),
                file_name: global_file.clone(),
                language_name: None,
                kind: SnippetFileKind::Global,
            },
        ];
        let mut others: Vec<String> = on_disk
            .into_iter()
            .filter(|n| *n != language_file && *n != global_file)
            .collect();
        others.sort_by(|a, b| {
            a.to_lowercase()
                .cmp(&b.to_lowercase())
                .then_with(|| a.cmp(b))
        });
        others.truncate(MAX_OTHER_FILES);
        entries.extend(others.into_iter().map(|file_name| SnippetMenuEntry {
            label: file_name.clone(),
            file_name,
            language_name: None,
            kind: SnippetFileKind::Other,
        }));
        entries
    }

    /// Open the snippet file of `entry` from the snippets folder in a tab. A tab that has it
    /// open is only activated, whatever is on disk (the file may have been deleted under
    /// unsaved edits, and writing a template there would invite a reload that discards
    /// them). Otherwise the language and global rows create a missing file (and the folder)
    /// with its starting text first; a file that is there is never changed, and an "other"
    /// file that has gone since the menu listed it is reported, not recreated. The sidebar
    /// root stays as it is (`Workspace::open_pinned`). Problems go to the status bar.
    pub fn open_snippet_file(&self, entry: &SnippetMenuEntry) {
        let platform = Rc::clone(self.platform());
        let Some(folder) = platform.snippets_folder() else {
            self.set_message("There is no snippets folder here");
            return;
        };
        let path = folder.join(&entry.file_name);
        let open_in_tab = self.workspace().borrow().find(&*platform, &path).is_some();
        if !open_in_tab {
            if platform.list_dir(&path).is_ok() {
                self.set_message(format!(
                    "{} is a folder, not a snippet file",
                    path.display()
                ));
                return;
            }
            if entry.kind == SnippetFileKind::Other {
                if platform.file_stamp(&path).is_none() {
                    self.set_message(format!("{} is no longer there", path.display()));
                    return;
                }
            } else {
                let text = new_snippet_file_text(&entry.file_name, entry.language_name.as_deref());
                match platform.create_new_file(&path, text.as_bytes()) {
                    Ok(()) => self.set_message(format!("Created {}", path.display())),
                    Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {}
                    Err(err) => {
                        self.set_message(format!("Could not create {}: {err}", path.display()));
                        return;
                    }
                }
            }
        }
        let opened = self.workspace().borrow_mut().open_pinned(&*platform, &path);
        match opened {
            Ok(_) => changed(),
            Err(err) => self.set_message(format!("Could not open {}: {err}", path.display())),
        }
    }
}

/// The name `wanted` as the folder listing `on_disk` spells it: the exact name when it is
/// there, else the first that differs only in case (a case-insensitive file system opens the
/// user's `Markdown.JSON` as `markdown.json`, and a save could then change the name's case on
/// disk; a case-sensitive one would create a second file beside it), else `wanted` itself.
fn name_on_disk(on_disk: &[String], wanted: &str) -> String {
    if on_disk.iter().any(|n| n == wanted) {
        return wanted.to_owned();
    }
    let mut matches: Vec<&String> = on_disk
        .iter()
        .filter(|n| n.eq_ignore_ascii_case(wanted))
        .collect();
    matches.sort();
    matches
        .first()
        .map_or_else(|| wanted.to_owned(), |n| (*n).clone())
}

/// The automation name agg-gui gives the menu row labelled `label`.
pub fn snippet_row_name(label: &str) -> String {
    menu_row_name(&MenuItem::action(label, ""))
}

/// The Snippets button and its menu (see the module header).
pub struct SnippetMenuButton {
    bounds: Rect,
    children: Vec<Box<dyn Widget>>,
    base: WidgetBase,
    state: AppState,
    menu: PopupMenu,
    /// Set by the button's click; the next layout opens the menu.
    open_request: Rc<Cell<bool>>,
    /// The rows of the open menu, by index.
    entries: Vec<SnippetMenuEntry>,
}

impl SnippetMenuButton {
    /// Wrap `button` (an icon button with no click action of its own).
    pub fn new(state: &AppState, button: Button) -> SnippetMenuButton {
        let open_request = Rc::new(Cell::new(false));
        let request = Rc::clone(&open_request);
        let button = button.on_click(move || {
            request.set(true);
            agg_gui::animation::request_draw();
        });
        SnippetMenuButton {
            bounds: Rect::default(),
            children: vec![Box::new(button)],
            base: WidgetBase::new(),
            state: state.clone(),
            menu: PopupMenu::new(Vec::new()).with_width(MenuWidth::FitContent),
            open_request,
            entries: Vec::new(),
        }
    }

    pub fn with_name(mut self, name: &str) -> SnippetMenuButton {
        self.base.name = Some(name.to_owned());
        self
    }

    pub fn is_open(&self) -> bool {
        self.menu.is_open()
    }

    /// The labels of the open menu's rows, in order (empty while closed).
    pub fn labels(&self) -> Vec<String> {
        if !self.menu.is_open() {
            return Vec::new();
        }
        self.entries.iter().map(|e| e.label.clone()).collect()
    }

    /// Where the row labelled `label` is drawn while the menu is open, in this widget's local
    /// space.
    pub fn row_rect(&self, label: &str) -> Option<Rect> {
        let mut out = Vec::new();
        self.menu
            .named_row_targets(&snippet_row_name(label), current_viewport(), &mut out);
        out.first().map(|t| t.rect_local)
    }

    fn open(&mut self) {
        self.entries = self.state.snippet_menu_entries();
        let folder = self.state.platform().snippets_folder();
        let mut items: Vec<MenuEntry> = Vec::new();
        for (i, entry) in self.entries.iter().enumerate() {
            if entry.kind == SnippetFileKind::Other
                && self.entries.get(i.wrapping_sub(1)).map(|e| &e.kind)
                    != Some(&SnippetFileKind::Other)
            {
                items.push(MenuEntry::Separator);
            }
            let icon = match entry.kind {
                SnippetFileKind::Global => fa::GLOBE,
                SnippetFileKind::Language | SnippetFileKind::Other => fa::FILE_CODE_O,
            };
            let mut item =
                MenuItem::action(entry.label.clone(), format!("{OPEN_PREFIX}{i}")).icon(icon);
            if let Some(folder) = &folder {
                item = item.tooltip(folder.join(&entry.file_name).display().to_string());
            }
            items.push(item.into());
        }
        self.menu.replace_items(items);
        self.menu
            .set_measure_font(Arc::clone(&self.state.fonts().ui), FONT_SIZE);
        self.menu.open_at_local(Point::new(0.0, 0.0));
    }

    fn run(&self, action: &str) {
        let entry = action
            .strip_prefix(OPEN_PREFIX)
            .and_then(|i| i.parse::<usize>().ok())
            .and_then(|i| self.entries.get(i));
        if let Some(entry) = entry {
            self.state.open_snippet_file(entry);
        }
    }
}

impl Widget for SnippetMenuButton {
    crate::widget_common!("SnippetMenuButton");

    fn layout(&mut self, available: Size) -> Size {
        if self.open_request.take() {
            self.open();
        }
        let size = match self.children.first_mut() {
            Some(button) => {
                let size = button.layout(available);
                button.set_bounds(Rect::new(0.0, 0.0, size.width, size.height));
                size
            }
            None => Size::new(0.0, 0.0),
        };
        self.bounds.width = size.width;
        self.bounds.height = size.height;
        size
    }

    fn paint(&mut self, ctx: &mut dyn DrawCtx) {
        self.menu.sync_root_origin(ctx);
    }

    fn on_event(&mut self, event: &Event) -> EventResult {
        if !self.menu.is_open() {
            return EventResult::Ignored;
        }
        if matches!(event, Event::MouseUp { .. }) && self.menu.take_suppress_mouse_up() {
            return EventResult::Consumed;
        }
        let (result, response) = self.menu.handle_local_event(event, current_viewport());
        match response {
            MenuResponse::Action(action) => {
                self.menu.close();
                self.run(&action);
                EventResult::Consumed
            }
            MenuResponse::Closed => EventResult::Consumed,
            MenuResponse::None => result,
        }
    }

    fn has_active_modal(&self) -> bool {
        self.menu.is_open()
    }

    fn hit_test_global_overlay(&self, _local_pos: Point) -> bool {
        self.menu.is_open()
    }

    fn keeps_focus_on_press(&self) -> bool {
        true
    }

    fn paint_global_overlay(&mut self, ctx: &mut dyn DrawCtx) {
        if self.menu.is_open() {
            let font = Arc::clone(&self.state.fonts().ui);
            self.menu
                .paint_local(ctx, font, FONT_SIZE, current_viewport());
        }
    }

    fn find_named_targets(&self, name: &str, out: &mut Vec<NamedTarget>) {
        self.menu.named_row_targets(name, current_viewport(), out);
    }
}
