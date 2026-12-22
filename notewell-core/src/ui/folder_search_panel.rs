//! The search panel at the top of the folder sidebar (`folder_tree.rs`): the field "Search in
//! files", always there, and under it, as they apply, the folder the search is limited to with an
//! x to remove the limit, and, while there is a query, the option toggles with a clear button and
//! the status line. The results themselves are `folder_search_results.rs`.
//!
//! Keys in the field: Enter searches now, Down goes to the results (once there are some for the
//! query as it is now, while the field keeps the keyboard), Esc clears the query (or,
//! when it is empty, hands the keyboard to the editor). The state and the actions are
//! `AppState`'s (`folder_search_state.rs`).
//!
//! The field is built once with the sidebar, so it keeps its caret while the rows under it (a
//! `Rebuilder` keyed on which of them show) come and go. The sidebar can be narrow: the field
//! takes its width, the toggles are small enough to stay on one row, and the limit and the
//! status are elided with the whole text as their tooltip. The status's tooltip also lists what
//! was not searched when the line only counts it.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use agg_gui::{
    DrawCtx, Event, EventResult, FlexColumn, FlexRow, HAnchor, Insets, Key, Rebuilder, Rect, Size,
    TextField, Widget, WidgetBase,
};

use super::find_bar::{icon, text_button, LiveText, Toggle};
use super::folder_search_state::FOLDER_SEARCH_FOCUS_ID;
use super::state::AppState;
use crate::fonts::fa;

/// The height of the limit's and the toggles' rows.
const ROW: f64 = 26.0;
/// The size of a toggle: five fit the narrowest usual sidebar (140 px of a 700 px window).
const TOGGLE: Size = Size::new(24.0, 22.0);
const FONT_SIZE: f64 = 13.0;
const SMALL_FONT_SIZE: f64 = 12.0;

/// The panel (see the module header).
pub(super) fn build_search_panel(state: &AppState) -> Box<dyn Widget> {
    let (key_state, build_state) = (state.clone(), state.clone());
    let details = Rebuilder::new(
        move || details_key(&key_state),
        move || build_details(&build_state),
    )
    .with_h_anchor(HAnchor::STRETCH);
    Box::new(
        FlexColumn::new()
            .with_gap(0.0)
            .with_inner_padding(Insets::from_sides(6.0, 6.0, 4.0, 4.0))
            .with_h_anchor(HAnchor::STRETCH)
            .add(Box::new(QueryField::new(state)))
            .add(Box::new(details))
            .with_name("folder-search"),
    )
}

fn details_key(state: &AppState) -> u64 {
    let mut h = DefaultHasher::new();
    state.folder_search_active().hash(&mut h);
    state.folder_search_limit().is_some().hash(&mut h);
    state.workspace().borrow().is_dark().hash(&mut h);
    h.finish()
}

fn build_details(state: &AppState) -> Box<dyn Widget> {
    let mut column = FlexColumn::new()
        .with_gap(0.0)
        .with_h_anchor(HAnchor::STRETCH);
    if state.folder_search_limit().is_some() {
        column.push(limit_row(state), 0.0);
    }
    if state.folder_search_active() {
        column.push(options_row(state), 0.0);
        let (status, details) = (state.clone(), state.clone());
        column.push(
            Box::new(
                LiveText::new(state, move || status.folder_search_status())
                    .with_font_size(SMALL_FONT_SIZE)
                    .with_details(move || details.folder_search_status_details())
                    .with_name("folder-search-status"),
            ),
            0.0,
        );
    }
    Box::new(column)
}

fn row() -> FlexRow {
    FlexRow::new()
        .with_gap(1.0)
        .with_h_anchor(HAnchor::STRETCH)
        .with_min_size(Size::new(0.0, ROW))
        .with_max_size(Size::new(f64::MAX, ROW))
}

/// "in notewell-core/src" and the x that removes the limit.
fn limit_row(state: &AppState) -> Box<dyn Widget> {
    let limit = state.clone();
    let text = LiveText::new(state, move || {
        let folder = limit.folder_search_limit();
        (folder.map_or(String::new(), |f| format!("in {f}")), false)
    })
    .with_font_size(SMALL_FONT_SIZE)
    .with_tooltip_when_elided()
    .with_name("folder-search-limit");
    let mut row = row();
    row.push(Box::new(text), 1.0);
    row.push(
        Box::new(
            icon(
                state,
                fa::TIMES,
                "Search the whole sidebar folder".into(),
                Some(FOLDER_SEARCH_FOCUS_ID),
                AppState::clear_folder_search_limit,
            )
            .with_font_size(SMALL_FONT_SIZE)
            .with_min_size(TOGGLE)
            .with_max_size(TOGGLE)
            .with_name("folder-search-clear-limit"),
        ),
        0.0,
    );
    Box::new(row)
}

fn options_row(state: &AppState) -> Box<dyn Widget> {
    let eye = fa::EYE.to_string();
    let toggles: [Toggle; 3] = [
        (
            "Aa",
            "Match case",
            "folder-search-match-case",
            AppState::toggle_folder_search_match_case,
            |s| s.folder_search_options().match_case,
        ),
        (
            "|ab|",
            "Match whole word",
            "folder-search-whole-word",
            AppState::toggle_folder_search_whole_word,
            |s| s.folder_search_options().whole_word,
        ),
        (
            ".*",
            "Use regular expression",
            "folder-search-regex",
            AppState::toggle_folder_search_regex,
            |s| s.folder_search_options().regex,
        ),
    ];
    let mut row = row();
    for (label, tip, name, action, lit) in toggles {
        row.push(toggle(state, label, tip, name, action, lit), 0.0);
    }
    row.push(
        toggle(
            state,
            &eye,
            "Search ignored files too",
            "folder-search-ignored",
            AppState::toggle_folder_search_ignored,
            AppState::folder_search_includes_ignored,
        ),
        0.0,
    );
    row.push(
        toggle(
            state,
            &fa::TIMES.to_string(),
            "Clear (Esc)",
            "folder-search-clear",
            AppState::clear_folder_search,
            |_| false,
        ),
        0.0,
    );
    Box::new(row)
}

fn toggle(
    state: &AppState,
    label: &str,
    tip: &str,
    name: &str,
    action: fn(&AppState),
    lit: fn(&AppState) -> bool,
) -> Box<dyn Widget> {
    let s = state.clone();
    let back = Some(FOLDER_SEARCH_FOCUS_ID);
    Box::new(
        text_button(state, label, tip.to_owned(), back, action)
            .with_font_size(SMALL_FONT_SIZE)
            .with_compact()
            .with_label_pad_h(0.0)
            .with_min_size(TOGGLE)
            .with_max_size(TOGGLE)
            .with_active_fn(move || lit(&s))
            .with_name(name),
    )
}

/// The query's `TextField`, which selects all its text whenever the search is opened
/// (`AppState::open_folder_search`): the field does that by itself only when it takes the
/// keyboard, not when it has it already.
struct QueryField {
    bounds: Rect,
    /// The field.
    children: Vec<Box<dyn Widget>>,
    base: WidgetBase,
    state: AppState,
}

impl QueryField {
    fn new(state: &AppState) -> QueryField {
        let (change, keys) = (state.clone(), state.clone());
        let field = TextField::new(Arc::clone(&state.fonts().ui))
            .with_font_size(FONT_SIZE)
            .with_placeholder("Search in files")
            .with_autocorrect(false)
            .with_h_anchor(HAnchor::STRETCH)
            .with_text_cell(state.folder_search_query_cell())
            .with_select_all_on_focus(true)
            .with_focus_id(FOLDER_SEARCH_FOCUS_ID)
            .on_change(move |_| change.folder_search_query_changed())
            .with_key_intercept(move |key, _| query_key(&keys, key))
            .with_name("folder-search-query");
        let mut base = WidgetBase::new();
        base.h_anchor = HAnchor::STRETCH;
        QueryField {
            bounds: Rect::default(),
            children: vec![Box::new(field)],
            base,
            state: state.clone(),
        }
    }
}

/// Enter / Down / Esc in the field; returns whether it took the key.
fn query_key(state: &AppState, key: &Key) -> bool {
    match key {
        Key::Enter => state.run_folder_search(),
        Key::ArrowDown => state.enter_search_results(),
        Key::Escape => state.escape_folder_search(),
        _ => return false,
    }
    true
}

impl Widget for QueryField {
    crate::widget_common!("FolderSearchField");

    fn layout(&mut self, available: Size) -> Size {
        let Some(field) = self.children.first_mut() else {
            return Size::ZERO;
        };
        let size = field.layout(available);
        field.set_bounds(Rect::new(0.0, 0.0, size.width, size.height));
        if self.state.take_select_query() {
            let field = field.as_any_mut().and_then(|f| f.downcast_mut());
            if let Some(field) = field {
                TextField::select_all(field);
            }
        }
        size
    }

    fn paint(&mut self, _ctx: &mut dyn DrawCtx) {}

    /// The field leaves the loss of its focus to its parents to see too.
    fn on_event(&mut self, event: &Event) -> EventResult {
        if matches!(event, Event::FocusLost) {
            self.state.left_folder_search_field();
        }
        EventResult::Ignored
    }
}
