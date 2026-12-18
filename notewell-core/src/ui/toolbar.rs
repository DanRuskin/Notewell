//! The toolbar row: icon buttons with tooltips, in groups.
//!
//! - Show / hide the sidebar, at the far left as in VS Code: a plain button (never lit, the
//!   sidebar itself shows whether it is open) whose tooltip says what a click does. Its icon is
//!   agg-gui's stock "panel left" vector icon (`agg_gui::paint_panel_left_icon`), the one icon
//!   that is not a Font Awesome glyph: 4.7 has no panel icon. It is drawn in the button's text
//!   colour, in a box the size of the glyphs beside it ([`SIDEBAR_ICON`]);
//! - New, Open files (a right-click or long press opens the Recent menu instead,
//!   `recent_menu.rs`), Open folder, Save, Save all;
//! - Find (opens the find bar), and Snippets, whose menu opens the user's snippet files to
//!   edit (`snippet_menu.rs`), shown only where the platform has a snippets folder;
//! - word wrap (lights up while on), and the theme button (a moon while dark, a sun while
//!   light) whose menu picks System / Light / Dark (`theme_menu.rs`);
//! - for a Markdown tab only, a segmented Rendered / Source / Split switch on the right; for
//!   an SVG, a Rendered / Source switch (the picture, or its XML in the editor).
//!
//! On a model tab the 3D controls replace Save, Find and Word wrap.
//! On a picture's tab Save and Find are greyed out: Notewell never writes a picture, and a
//! picture has no text to search (`image_viewer.rs`).
//!
//! The row is a `Rebuilder` keyed on what changes its contents (the resolved theme, whether the
//! sidebar is shown, and whether the active tab is Markdown and in which view); the word-wrap
//! toggle's lit state is read live.

use std::cell::Cell;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;
use std::sync::Arc;

use agg_gui::{
    paint_panel_left_icon, Button, FlexRow, HAnchor, Insets, Rebuilder, Rect, SegmentedControl,
    Separator, Size, VAnchor, Widget,
};

use super::kit::chrome_bg;
use super::recent_menu::OpenMenuButton;
use super::snippet_menu::SnippetMenuButton;
use super::state::AppState;
use super::theme_menu::ThemeMenuButton;
use crate::document::MarkdownView;
use crate::fonts::fa;

/// Height of the toolbar row.
pub const TOOLBAR_HEIGHT: f64 = 36.0;
/// Size of the icon buttons' glyphs.
const ICON_FONT_SIZE: f64 = 15.0;
/// Width (and height) of every icon button. The buttons are compact (agg-gui's 48 px
/// touch-target floor would make ten of them alone 500 px), and this width must let the whole
/// row (all ten buttons with the Snippets button, two separators and the Markdown
/// Rendered / Source / Split switch) fit the native window's minimum width, 640 px
/// (`notewell-native/src/main.rs`): at 36 px the row needs 630 px, padding included. It still
/// leaves about 10 px either side of a 15 px glyph to aim at.
pub const ICON_BUTTON: Size = Size::new(36.0, 28.0);
/// The room each side of a group separator: 4 px, so that at the narrowest window (640 px)
/// the whole row, Markdown view switch included, fits inside the window.
const SEPARATOR_SIDE: f64 = 4.0;
/// The sidebar icon's box: about the extent of a Font Awesome glyph at [`ICON_FONT_SIZE`]
/// (the 4.7 glyphs are 13 to 15 px across and 12 to 15 px tall there), a little wider than tall
/// like a window.
pub const SIDEBAR_ICON: Size = Size::new(14.0, 12.0);

/// The toolbar (see the module header).
pub fn build_toolbar(state: &AppState) -> Box<dyn Widget> {
    let (key_state, build_state) = (state.clone(), state.clone());
    Box::new(
        Rebuilder::new(
            move || toolbar_key(&key_state),
            move || build_row(&build_state),
        )
        .with_h_anchor(HAnchor::STRETCH),
    )
}

fn toolbar_key(state: &AppState) -> u64 {
    let ws = state.workspace().borrow();
    let mut h = DefaultHasher::new();
    ws.is_dark().hash(&mut h);
    ws.sidebar_visible().hash(&mut h);
    ws.active_document()
        .and_then(|d| d.model())
        .is_some()
        .hash(&mut h);
    ws.active_document()
        .filter(|d| d.language().is_markdown() || d.is_svg())
        .map(|d| (d.markdown_view, d.is_svg()))
        .hash(&mut h);
    h.finish()
}

/// The Markdown views in the order the segmented control shows them.
const VIEWS: [MarkdownView; 3] = [
    MarkdownView::Rendered,
    MarkdownView::Source,
    MarkdownView::Split,
];

fn build_row(state: &AppState) -> Box<dyn Widget> {
    let (dark, sidebar_visible, markdown_view, svg_view) = {
        let ws = state.workspace().borrow();
        let doc = ws.active_document();
        let view = doc
            .filter(|d| d.language().is_markdown())
            .map(|d| d.markdown_view);
        let svg_view = doc.filter(|d| d.is_svg()).map(|d| d.markdown_view);
        (ws.is_dark(), ws.sidebar_visible(), view, svg_view)
    };
    let model = state.active_model();
    let cmd = agg_gui::platform::primary_modifier_label();
    let mut row = FlexRow::new()
        .with_gap(2.0)
        .with_background(chrome_bg(&agg_gui::current_visuals()))
        .with_inner_padding(Insets::from_sides(6.0, 6.0, 3.0, 3.0))
        .with_h_anchor(HAnchor::STRETCH)
        .with_min_size(Size::new(0.0, TOOLBAR_HEIGHT))
        .with_max_size(Size::new(f64::MAX, TOOLBAR_HEIGHT));
    let mut add = |widget: Box<dyn Widget>| row.push(widget, 0.0);
    add(sidebar_button(state, sidebar_visible, cmd));
    add(button(state, fa::FILE_O, format!("New ({cmd}+N)"), |s| {
        s.new_tab()
    }));
    let open = toggle(
        state,
        fa::FOLDER_OPEN,
        format!("Open files ({cmd}+O); right-click for recent files"),
        |s| s.open_files_dialog(),
    )
    .with_active_fn(|| false);
    add(Box::new(
        OpenMenuButton::new(state, open).with_name("open-button"),
    ));
    add(button(
        state,
        fa::SITEMAP,
        format!("Open folder ({cmd}+Shift+O)"),
        |s| s.open_folder_dialog(),
    ));
    if !model {
        add(Box::new(
            toggle(state, fa::FLOPPY_O, format!("Save ({cmd}+S)"), |s| {
                s.save_active()
            })
            .with_active_fn(|| false)
            .with_enabled_fn(has_text(state)),
        ));
    }
    add(button(
        state,
        fa::FILES_O,
        format!("Save all ({cmd}+Alt+S)"),
        |s| s.save_all(),
    ));
    if !model {
        add(separator());
        add(Box::new(
            toggle(state, fa::SEARCH, format!("Find ({cmd}+F)"), |s| {
                s.open_find(false)
            })
            .with_active_fn(|| false)
            .with_enabled_fn(has_text(state)),
        ));
        if state.platform().snippets_folder().is_some() {
            let snippets =
                toggle(state, fa::CODE, "Snippets".to_owned(), |_| {}).with_active_fn(|| false);
            add(Box::new(
                SnippetMenuButton::new(state, snippets).with_name("snippets-button"),
            ));
        }
        add(separator());
        let wrap = toggle(state, fa::LEVEL_DOWN, "Word wrap".to_owned(), |s| {
            s.toggle_word_wrap()
        })
        .with_active_fn({
            let s = state.clone();
            move || s.workspace().borrow().word_wrap()
        });
        add(Box::new(wrap));
    }
    let theme_icon = if dark { fa::MOON_O } else { fa::SUN_O };
    let theme_button =
        toggle(state, theme_icon, "Theme".to_owned(), |_| {}).with_active_fn(|| false);
    add(Box::new(
        ThemeMenuButton::new(state, theme_button).with_name("theme-button"),
    ));
    // An empty row as the flexible filler: it has no height of its own (a `Spacer` would
    // take the whole height the column offers).
    row.push(Box::new(FlexRow::new()), 1.0);
    if model {
        for action in agg_view3d::ViewAction::ALL {
            let (s, active) = (state.clone(), state.clone());
            let button = Button::new(action.label(), Arc::clone(&state.fonts().ui))
                .with_font_size(12.)
                .with_compact()
                .with_name(action.label())
                .with_ghost()
                .with_focus_on_click(false)
                .with_tooltip(action.hint())
                .with_active_fn(move || active.model_action_active(action))
                .on_click(move || s.model_action(action));
            row.push(Box::new(button), 0.);
        }
    }
    if let Some(view) = markdown_view {
        let selected = Rc::new(Cell::new(
            VIEWS.iter().position(|v| *v == view).unwrap_or(0),
        ));
        let s = state.clone();
        let control = SegmentedControl::new(
            vec!["Rendered", "Source", "Split"],
            selected,
            Arc::clone(&state.fonts().ui),
        )
        .with_compact()
        .with_v_anchor(VAnchor::CENTER)
        .with_name("markdown-view")
        .on_change(move |i| {
            if let Some(view) = VIEWS.get(i) {
                s.set_markdown_view(*view);
            }
        });
        row.push(Box::new(control), 0.0);
    }
    if let Some(view) = svg_view {
        let rendered = view != MarkdownView::Source;
        let selected = Rc::new(Cell::new(if rendered { 0 } else { 1 }));
        let s = state.clone();
        let control = SegmentedControl::new(
            vec!["Rendered", "Source"],
            selected,
            Arc::clone(&state.fonts().ui),
        )
        .with_compact()
        .with_v_anchor(VAnchor::CENTER)
        .with_name("svg-view")
        .on_change(move |i| {
            let view = if i == 0 {
                MarkdownView::Rendered
            } else {
                MarkdownView::Source
            };
            s.set_markdown_view(view);
        });
        row.push(Box::new(control), 0.0);
    }
    Box::new(row.with_name("toolbar"))
}

/// A flat icon button that runs `action`.
fn toggle(
    state: &AppState,
    icon: char,
    tooltip: String,
    action: impl Fn(&AppState) + 'static,
) -> Button {
    let s = state.clone();
    Button::new(icon.to_string(), Arc::clone(&state.fonts().ui))
        .with_font_size(ICON_FONT_SIZE)
        .with_ghost()
        .with_focus_on_click(false)
        .with_compact()
        .with_min_size(ICON_BUTTON)
        .with_tooltip(tooltip)
        .on_click(move || action(&s))
}

/// Whether Save and Find are enabled on this tab.
fn has_text(state: &AppState) -> impl Fn() -> bool + 'static {
    let s = state.clone();
    move || !s.active_is_viewer_only()
}

/// A flat icon button that never lights up.
fn button(
    state: &AppState,
    icon: char,
    tooltip: String,
    action: impl Fn(&AppState) + 'static,
) -> Box<dyn Widget> {
    Box::new(toggle(state, icon, tooltip, action).with_active_fn(|| false))
}

/// The show / hide sidebar button (see the module header): a plain icon button like the
/// others, with the stock "panel left" icon centred on it in the button's text colour.
fn sidebar_button(state: &AppState, visible: bool, cmd: &str) -> Box<dyn Widget> {
    let tooltip = if visible {
        format!("Hide sidebar ({cmd}+B)")
    } else {
        format!("Show sidebar ({cmd}+B)")
    };
    let s = state.clone();
    Box::new(
        Button::new("", Arc::clone(&state.fonts().ui))
            .with_font_size(ICON_FONT_SIZE)
            .with_ghost()
            .with_focus_on_click(false)
            .with_compact()
            .with_min_size(ICON_BUTTON)
            .with_icon_painter(|ctx, size, color| {
                paint_panel_left_icon(ctx, sidebar_icon_rect(size), color)
            })
            .with_tooltip(tooltip)
            .with_active_fn(|| false)
            .on_click(move || s.toggle_sidebar())
            .with_name("sidebar-toggle"),
    )
}

/// Where the sidebar icon sits in a button of `size`: [`SIDEBAR_ICON`], centred.
pub fn sidebar_icon_rect(size: Size) -> Rect {
    Rect::new(
        (size.width - SIDEBAR_ICON.width) / 2.0,
        (size.height - SIDEBAR_ICON.height) / 2.0,
        SIDEBAR_ICON.width,
        SIDEBAR_ICON.height,
    )
}

fn separator() -> Box<dyn Widget> {
    Box::new(
        Separator::vertical()
            .with_margin(Insets::from_sides(SEPARATOR_SIDE, SEPARATOR_SIDE, 4.0, 4.0))
            .with_max_size(Size::new(f64::MAX, TOOLBAR_HEIGHT - 14.0)),
    )
}
