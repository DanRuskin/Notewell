//! The find bar: a row between the tab strip and the editor, shown while find is open (part
//! of the column, so it pushes the editor down rather than covering it).
//!
//! Row one: a chevron that shows or hides the replace row, the query field, what the search
//! found ("2 of 5", "No results", or the regex error), previous / next, the Match case (Aa),
//! Whole word (|ab|) and Regex (.*) toggles, and close. Row two (Replace mode, Ctrl+H, or
//! Cmd+Option+F on macOS): the
//! replacement field, Replace and Replace All, disabled for a read-only document.
//!
//! Keys in the query field: Enter / F3 next, Shift+Enter / Shift+F3 previous, Esc closes and
//! hands the keyboard back to the editor; in the replacement field Enter replaces. The state
//! and the actions are `AppState`'s (`find_state.rs`); the bar is a `Rebuilder` keyed on
//! whether it shows and in which mode, and reads the toggles' lit state and the result text
//! live while painting.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use agg_gui::{
    Button, Color, DrawCtx, Event, EventResult, FlexColumn, FlexRow, HAnchor, Insets, Key,
    Modifiers, Rebuilder, Rect, Size, TextField, VAnchor, Widget, WidgetBase,
};

use agg_gui::focus::FocusId;

use super::find_state::{FIND_FOCUS_ID, REPLACE_FOCUS_ID};
use super::kit::{chrome_bg, elide, text_left};
use super::state::AppState;
use crate::fonts::fa;

/// Height of one row of the bar.
pub const FIND_ROW_HEIGHT: f64 = 34.0;
const FIELD_WIDTH: f64 = 300.0;
const FONT_SIZE: f64 = 13.0;
/// Hand the keyboard back to the query / the replacement after a press.
const FIND: Option<FocusId> = Some(FIND_FOCUS_ID);
const REPLACE: Option<FocusId> = Some(REPLACE_FOCUS_ID);
/// The width of an icon button (the replace row's indent matches the chevron's).
const ICON_WIDTH: f64 = 32.0;

/// The bar (see the module header): nothing while find is closed.
pub fn build_find_bar(state: &AppState) -> Box<dyn Widget> {
    let (key_state, build_state) = (state.clone(), state.clone());
    Box::new(
        Rebuilder::new(
            move || find_bar_key(&key_state),
            move || build_bar(&build_state),
        )
        .with_h_anchor(HAnchor::STRETCH),
    )
}

fn find_bar_key(state: &AppState) -> u64 {
    let mut h = DefaultHasher::new();
    state.find_open().hash(&mut h);
    state.find_replace_mode().hash(&mut h);
    state.find_generation().hash(&mut h);
    state.active_read_only().hash(&mut h);
    state.active_is_viewer_only().hash(&mut h);
    state.workspace().borrow().is_dark().hash(&mut h);
    h.finish()
}

fn build_bar(state: &AppState) -> Box<dyn Widget> {
    // A picture's tab has no text: the bar waits, hidden, for the next text tab.
    if !state.find_open() || state.active_is_viewer_only() {
        // An empty row has no height of its own.
        return Box::new(FlexRow::new());
    }
    let visuals = agg_gui::current_visuals();
    let mut column = FlexColumn::new()
        .with_gap(0.0)
        .with_background(chrome_bg(&visuals))
        .with_inner_padding(Insets::from_sides(6.0, 6.0, 2.0, 2.0))
        .with_h_anchor(HAnchor::STRETCH);
    column.push(find_row(state), 0.0);
    if state.find_replace_mode() {
        column.push(replace_row(state), 0.0);
    }
    Box::new(column.with_name("find-bar"))
}

fn row() -> FlexRow {
    FlexRow::new()
        .with_gap(2.0)
        .with_h_anchor(HAnchor::STRETCH)
        .with_min_size(Size::new(0.0, FIND_ROW_HEIGHT))
        .with_max_size(Size::new(f64::MAX, FIND_ROW_HEIGHT))
}

fn find_row(state: &AppState) -> Box<dyn Widget> {
    let chevron = if state.find_replace_mode() {
        fa::CHEVRON_DOWN
    } else {
        fa::CHEVRON_RIGHT
    };
    let mut row = row();
    row.push(
        icon(
            state,
            chevron,
            format!(
                "Toggle replace ({})",
                super::find_state::replace_shortcut_label()
            ),
            None,
            |s| s.toggle_replace_mode(),
        )
        .with_name("find-toggle-replace")
        .boxed(),
        0.0,
    );
    let (change, keys) = (state.clone(), state.clone());
    let query = field(state, "Find")
        .with_text_cell(state.find_query_cell())
        .with_select_all_on_focus(true)
        .with_focus_id(FIND_FOCUS_ID)
        .on_change(move |_| change.find_query_changed())
        .with_key_intercept(move |key, mods| navigation_key(&keys, key, mods))
        .with_name("find-query");
    row.push(Box::new(query), 0.0);
    let status_state = state.clone();
    row.push(
        Box::new(LiveText::new(state, move || status_state.find_status()).with_name("find-status")),
        1.0,
    );
    row.push(
        icon(
            state,
            fa::ARROW_UP,
            "Previous match (Shift+F3)".into(),
            FIND,
            |s| s.find_prev(),
        )
        .with_name("find-prev")
        .boxed(),
        0.0,
    );
    row.push(
        icon(state, fa::ARROW_DOWN, "Next match (F3)".into(), FIND, |s| {
            s.find_next()
        })
        .with_name("find-next")
        .boxed(),
        0.0,
    );
    let toggles: [Toggle; 3] = [
        (
            "Aa",
            "Match case",
            "find-match-case",
            AppState::toggle_match_case,
            |s| s.find_options().match_case,
        ),
        (
            "|ab|",
            "Match whole word",
            "find-whole-word",
            AppState::toggle_whole_word,
            |s| s.find_options().whole_word,
        ),
        (
            ".*",
            "Use regular expression",
            "find-regex",
            AppState::toggle_regex,
            |s| s.find_options().regex,
        ),
    ];
    for (label, tip, name, action, lit) in toggles {
        let s = state.clone();
        let button = text_button(state, label, tip.to_owned(), FIND, action)
            .with_active_fn(move || lit(&s))
            .with_name(name);
        row.push(Box::new(button), 0.0);
    }
    row.push(
        icon(state, fa::TIMES, "Close (Esc)".into(), None, |s| {
            s.close_find()
        })
        .with_name("find-close")
        .boxed(),
        0.0,
    );
    Box::new(row)
}

fn replace_row(state: &AppState) -> Box<dyn Widget> {
    let enabled = !state.active_read_only();
    let mut row = row();
    // Lines the replacement field up under the query field.
    row.push(
        Box::new(
            FlexRow::new()
                .with_min_size(Size::new(ICON_WIDTH, 0.0))
                .with_max_size(Size::new(ICON_WIDTH, 0.0)),
        ),
        0.0,
    );
    let keys = state.clone();
    let replacement = field(state, "Replace")
        .with_text_cell(state.find_replacement_cell())
        .with_focus_id(REPLACE_FOCUS_ID)
        .with_enabled(enabled)
        .with_key_intercept(move |key, mods| match key {
            Key::Enter if !mods.shift => {
                keys.replace_current();
                true
            }
            _ => navigation_key(&keys, key, mods),
        })
        .with_name("find-replacement");
    row.push(Box::new(replacement), 0.0);
    let read_only = |s: &AppState| {
        let s = s.clone();
        move || !s.active_read_only()
    };
    row.push(
        Box::new(
            text_button(
                state,
                "Replace",
                "Replace this match (Enter)".into(),
                REPLACE,
                |s| s.replace_current(),
            )
            .with_active_fn(|| false)
            .with_enabled_fn(read_only(state))
            .with_name("find-replace"),
        ),
        0.0,
    );
    row.push(
        Box::new(
            text_button(
                state,
                "Replace All",
                "Replace every match".into(),
                REPLACE,
                |s| s.replace_all(),
            )
            .with_active_fn(|| false)
            .with_enabled_fn(read_only(state))
            .with_name("find-replace-all"),
        ),
        0.0,
    );
    Box::new(row)
}

/// An option toggle: its label, tooltip, widget name, action, and whether it is lit.
pub(super) type Toggle = (
    &'static str,
    &'static str,
    &'static str,
    fn(&AppState),
    fn(&AppState) -> bool,
);

/// Enter / F3 / Esc in a find bar field; returns whether it took the key.
fn navigation_key(state: &AppState, key: &Key, mods: &Modifiers) -> bool {
    match key {
        Key::Enter | Key::F(3) => {
            if mods.shift {
                state.find_prev();
            } else {
                state.find_next();
            }
            true
        }
        Key::Escape => {
            state.close_find();
            true
        }
        _ => false,
    }
}

fn field(state: &AppState, placeholder: &str) -> TextField {
    TextField::new(Arc::clone(&state.fonts().ui))
        .with_font_size(FONT_SIZE)
        .with_placeholder(placeholder)
        .with_autocorrect(false)
        .with_v_anchor(VAnchor::CENTER)
        .with_min_size(Size::new(FIELD_WIDTH, 0.0))
        .with_max_size(Size::new(FIELD_WIDTH, f64::MAX))
}

/// A flat icon button.
pub(super) fn icon(
    state: &AppState,
    glyph: char,
    tooltip: String,
    refocus: Option<FocusId>,
    action: impl Fn(&AppState) + 'static,
) -> Button {
    text_button(state, &glyph.to_string(), tooltip, refocus, action)
        .with_min_size(Size::new(ICON_WIDTH, 26.0))
        .with_max_size(Size::new(ICON_WIDTH, 26.0))
        .with_active_fn(|| false)
}

/// A flat button with a short text label. A press takes the keyboard from the field that had
/// it (agg-gui's click-to-focus rule clears focus on a button that does not take it), so a
/// button that keeps the user in a field names it in `refocus` and hands the keyboard back.
pub(super) fn text_button(
    state: &AppState,
    label: &str,
    tooltip: String,
    refocus: Option<FocusId>,
    action: impl Fn(&AppState) + 'static,
) -> Button {
    let s = state.clone();
    Button::new(label, Arc::clone(&state.fonts().ui))
        .with_font_size(FONT_SIZE)
        .with_ghost()
        .with_focus_on_click(false)
        .with_min_size(Size::new(30.0, 26.0))
        .with_v_anchor(VAnchor::CENTER)
        .with_tooltip(tooltip)
        .on_click(move || {
            action(&s);
            if let Some(id) = refocus {
                s.focus_later(id);
            }
        })
}

/// Boxing for the builder chains above.
trait Boxed {
    fn boxed(self) -> Box<dyn Widget>;
}

impl<W: Widget + 'static> Boxed for W {
    fn boxed(self) -> Box<dyn Widget> {
        Box::new(self)
    }
}

/// One line of text read live on every paint, elided to the room it has: the find bar's
/// result and the Go to line sheet's error. The flag the source returns paints it as an
/// error.
pub struct LiveText {
    font_size: f64,
    /// The tooltip, when it offers one: what this gives, else the whole text while it is elided.
    details: Option<Box<dyn Fn() -> Option<String>>>,
    bounds: Rect,
    children: Vec<Box<dyn Widget>>,
    base: WidgetBase,
    state: AppState,
    source: Box<dyn Fn() -> (String, bool)>,
}

impl LiveText {
    pub fn new(state: &AppState, source: impl Fn() -> (String, bool) + 'static) -> LiveText {
        let mut base = WidgetBase::new();
        base.h_anchor = HAnchor::STRETCH;
        LiveText {
            bounds: Rect::default(),
            children: Vec::new(),
            base,
            state: state.clone(),
            source: Box::new(source),
            font_size: FONT_SIZE,
            details: None,
        }
    }

    pub fn with_font_size(mut self, size: f64) -> LiveText {
        self.font_size = size;
        self
    }

    /// Show the whole text as a tooltip while it does not fit.
    pub fn with_tooltip_when_elided(self) -> LiveText {
        self.with_details(|| None)
    }

    /// Show what `details` gives as a tooltip, or, when it gives nothing, the whole text while
    /// it does not fit.
    pub fn with_details(mut self, details: impl Fn() -> Option<String> + 'static) -> LiveText {
        self.details = Some(Box::new(details));
        self
    }

    /// The text it shows now.
    pub fn text(&self) -> String {
        (self.source)().0
    }
}

impl Widget for LiveText {
    crate::widget_common!("LiveText");

    fn layout(&mut self, available: Size) -> Size {
        Size::new(available.width, 24.0)
    }

    fn paint(&mut self, ctx: &mut dyn DrawCtx) {
        let v = ctx.visuals();
        let (w, h) = (self.bounds.width, self.bounds.height);
        let (text, error) = (self.source)();
        let font = Arc::clone(&self.state.fonts().ui);
        let shown = elide(&font, self.font_size, &text, (w - 16.0).max(0.0));
        if let Some(details) = &self.details {
            self.base.tooltip = details().or_else(|| (shown != text).then(|| text.clone()));
        }
        if text.is_empty() {
            return;
        }
        let color = match (error, v.is_dark()) {
            (false, _) => v.text_dim,
            (true, true) => Color::rgb(1.0, 0.5, 0.45),
            (true, false) => Color::rgb(0.75, 0.1, 0.1),
        };
        ctx.set_fill_color(color);
        text_left(ctx, &font, self.font_size, &shown, 8.0, h / 2.0);
    }

    fn on_event(&mut self, _event: &Event) -> EventResult {
        EventResult::Ignored
    }
}
