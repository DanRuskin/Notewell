//! The results of the search in the sidebar's files, shown in the tree's place while there is a
//! query (`folder_tree.rs`): a row per file (chevron, icon, name, its folder dimmed, how many
//! matches), and under it a row per match (the line number, and the line around the match with
//! the match marked).
//!
//! A click on a file row collapses or expands it; a click on a match opens the file as the
//! preview tab with the match selected, a double click pins the tab, and the editor takes the
//! keyboard. With the keyboard here Up and Down select a row and show its match while the
//! keyboard stays, Enter goes to the editor, Left and Right collapse and expand, and Esc goes
//! back to the search field. A right-click opens the tree's file menu (`folder_tree_menu.rs`).
//! What the rows are and what the actions do is `AppState`'s (`folder_search_state.rs`).
//!
//! There can be thousands of rows, so only those the `ScrollView` has in view are painted. A
//! line too long for the sidebar starts a little before its match (`fit_preview`), so the
//! match shows however narrow the sidebar is.

use std::cell::Cell;
use std::ops::Range;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use agg_gui::focus::FocusId;
use agg_gui::text::Font;
use agg_gui::{
    Color, DrawCtx, Event, EventResult, HAnchor, Key, Modifiers, MouseButton, NamedTarget, Point,
    Rect, ScrollView, Size, VAnchor, Visuals, Widget, WidgetBase,
};

use super::folder_search_state::{
    ResultFile, ResultRow, Results, FOLDER_SEARCH_FOCUS_ID, RESULTS_FOCUS_ID,
};
use super::folder_tree::{file_icon, ROW_HEIGHT};
use super::folder_tree_menu::{Target, TargetKind, TreeMenu};
use super::kit::{elide, fill_rect, measure, text_left};
use super::state::AppState;
use crate::folder_search::MatchPreview;
use crate::fonts::fa;

const FONT_SIZE: f64 = 13.0;
/// The size of the match rows, the folders and the counts.
const SMALL_FONT_SIZE: f64 = 12.0;
const LEFT_PAD: f64 = 8.0;
const RIGHT_PAD: f64 = 6.0;
/// Where a match row starts: under its file's icon.
const MATCH_INDENT: f64 = LEFT_PAD + 12.0;
/// The least room a file's folder is worth showing in.
const MIN_FOLDER_WIDTH: f64 = 24.0;
/// The most of a row's width the text before a match takes when the line does not fit.
const LEAD_FRACTION: f64 = 0.25;
const ELLIPSIS: &str = "…";

/// The results in their scroll view.
pub(super) fn build_results(state: &AppState) -> Box<dyn Widget> {
    let list = SearchResults::new(state.clone()).with_name("search-results");
    Box::new(
        ScrollView::new(Box::new(list))
            .horizontal(false)
            .with_offset_cell(state.results_offset())
            .with_viewport_cell(state.results_viewport())
            .with_h_anchor(HAnchor::STRETCH)
            .with_v_anchor(VAnchor::STRETCH),
    )
}

/// The list (see the module header).
pub struct SearchResults {
    bounds: Rect,
    children: Vec<Box<dyn Widget>>,
    base: WidgetBase,
    state: AppState,
    /// The part of the list in view, from its top, y down.
    viewport: Rc<Cell<Rect>>,
    hover: Option<usize>,
    focused: bool,
    menu: TreeMenu,
    /// How many rows the last paint drew.
    painted: usize,
}

impl SearchResults {
    fn new(state: AppState) -> SearchResults {
        let mut base = WidgetBase::new();
        base.h_anchor = HAnchor::STRETCH;
        // Focus goes where the press leads (the editor, or here for a file row), and a
        // right-click leaves it alone, as in the tree.
        base.focus_on_click = false;
        SearchResults {
            bounds: Rect::default(),
            children: Vec::new(),
            base,
            viewport: state.results_viewport(),
            state,
            hover: None,
            focused: false,
            menu: TreeMenu::new(),
            painted: 0,
        }
    }

    /// The list-local centre of row `index` (for tests and automation).
    pub fn row_center(&self, index: usize) -> Point {
        Point::new(
            self.bounds.width / 2.0,
            self.bounds.height - (index as f64 + 0.5) * ROW_HEIGHT,
        )
    }

    /// How many rows the last paint drew (for tests).
    pub fn rows_painted(&self) -> usize {
        self.painted
    }

    fn row_at(&self, pos: Point) -> Option<usize> {
        let from_top = self.bounds.height - pos.y;
        if from_top < 0.0 {
            return None;
        }
        let index = (from_top / ROW_HEIGHT).floor() as usize;
        let rows = self.state.with_search_results(|r| r.rows().len());
        (index < rows).then_some(index)
    }

    fn row(&self, pos: Point) -> Option<ResultRow> {
        let index = self.row_at(pos)?;
        self.state
            .with_search_results(|r| r.rows().get(index).copied())
    }

    /// Open the menu for the file of `row`, at `pos` (where it was right-clicked).
    fn open_menu(&mut self, row: ResultRow, pos: Point) {
        let (ResultRow::File(file) | ResultRow::Match(file, _)) = row;
        let path = self
            .state
            .with_search_results(|r| r.files()[file].found.path.clone());
        let root = {
            let ws = self.state.workspace().borrow();
            ws.sidebar_root().map(Path::to_path_buf)
        };
        let Some(root) = root else {
            return;
        };
        let target = Target {
            kind: TargetKind::File,
            path,
            root,
        };
        self.hover = None;
        self.menu.open(&self.state, target, pos);
    }

    fn on_key(&self, key: &Key) -> EventResult {
        match key {
            Key::ArrowUp => self.state.step_search_result(true),
            Key::ArrowDown => self.state.step_search_result(false),
            Key::ArrowLeft => self.state.collapse_search_result(true),
            Key::ArrowRight => self.state.collapse_search_result(false),
            Key::Enter => self.state.activate_search_result(),
            Key::Escape => self.state.focus_later(FOLDER_SEARCH_FOCUS_ID),
            _ => return EventResult::Ignored,
        }
        EventResult::Consumed
    }

    fn paint_rows(&self, ctx: &mut dyn DrawCtx, results: &Results, rows: Range<usize>) {
        let v = ctx.visuals();
        let selected = self.state.selected_result();
        for index in rows {
            let row = results.rows()[index];
            let y = self.bounds.height - (index + 1) as f64 * ROW_HEIGHT;
            let r = Rect::new(0.0, y, self.bounds.width, ROW_HEIGHT);
            let (ResultRow::File(file) | ResultRow::Match(file, _)) = row;
            let file = &results.files()[file];
            let is_selected = selected == Some(row);
            if is_selected {
                fill_rect(
                    ctx,
                    r,
                    if self.focused {
                        v.selection_bg
                    } else {
                        v.selection_bg_unfocused
                    },
                );
            }
            let has_menu = matches!(row, ResultRow::File(_))
                && self.menu.path() == Some(file.found.path.as_path());
            if has_menu || (self.hover == Some(index) && !is_selected) {
                fill_rect(ctx, r, v.widget_bg_hovered.with_alpha(0.6));
            }
            match row {
                ResultRow::File(_) => self.paint_file(ctx, &v, file, r),
                ResultRow::Match(_, m) => self.paint_match(ctx, &v, file, m, r),
            }
        }
    }

    fn paint_file(&self, ctx: &mut dyn DrawCtx, v: &Visuals, file: &ResultFile, r: Rect) {
        let font = &self.state.fonts().ui;
        let cy = r.y + r.height / 2.0;
        let chevron = if file.collapsed {
            fa::CHEVRON_RIGHT
        } else {
            fa::CHEVRON_DOWN
        };
        let mut x = LEFT_PAD;
        ctx.set_fill_color(v.text_dim);
        text_left(ctx, font, 8.0, &chevron.to_string(), x + 1.0, cy);
        x += 12.0;
        let icon = file_icon(&file.name).to_string();
        text_left(ctx, font, 12.0, &icon, x, cy);
        x += 18.0;
        let count = file.found.matches.len().to_string();
        let right = r.width - RIGHT_PAD - measure(font, SMALL_FONT_SIZE, &count);
        text_left(ctx, font, SMALL_FONT_SIZE, &count, right, cy);
        let room = (right - 6.0 - x).max(0.0);
        let name = elide(font, FONT_SIZE, &file.name, room);
        ctx.set_fill_color(v.text_color);
        let used = text_left(ctx, font, FONT_SIZE, &name, x, cy) + 6.0;
        if room - used >= MIN_FOLDER_WIDTH {
            let folder = elide(font, SMALL_FONT_SIZE, &file.folder, room - used);
            ctx.set_fill_color(v.text_dim);
            text_left(ctx, font, SMALL_FONT_SIZE, &folder, x + used, cy);
        }
    }

    fn paint_match(
        &self,
        ctx: &mut dyn DrawCtx,
        v: &Visuals,
        file: &ResultFile,
        index: usize,
        r: Rect,
    ) {
        let font = &self.state.fonts().ui;
        let cy = r.y + r.height / 2.0;
        let matches = &file.found.matches;
        let found = &matches[index];
        // The numbers of a file line up on the right, as wide as its last (greatest) one.
        let number = |line: usize| (line + 1).to_string();
        let widest = matches.last().map_or(String::new(), |m| number(m.line));
        let column = measure(font, SMALL_FONT_SIZE, &"0".repeat(widest.len()));
        let line = number(found.line);
        let indent = column - measure(font, SMALL_FONT_SIZE, &line);
        ctx.set_fill_color(v.text_dim);
        text_left(ctx, font, SMALL_FONT_SIZE, &line, MATCH_INDENT + indent, cy);
        let x = MATCH_INDENT + column + 8.0;
        let room = (r.width - RIGHT_PAD - x).max(0.0);
        let (text, marked) = fit_preview(font, SMALL_FONT_SIZE, &found.preview, room);
        let before = measure(font, SMALL_FONT_SIZE, &text[..marked.start]);
        let width = measure(font, SMALL_FONT_SIZE, &text[marked]);
        fill_rect(
            ctx,
            Rect::new(x + before, r.y + 3.0, width, r.height - 6.0),
            match_mark(v),
        );
        ctx.set_fill_color(v.text_color);
        text_left(ctx, font, SMALL_FONT_SIZE, &text, x, cy);
    }
}

/// What a match is marked with: the theme's warning colour, thinned so the text stays readable,
/// and unlike the selection's so it also shows on the selected row.
fn match_mark(v: &Visuals) -> Color {
    v.warning_color().with_alpha(0.4)
}

/// The part of a match's line to show in `width`, and the match's bytes in it. The line shows
/// from its start when the match fits that way; otherwise from a little before the match, after
/// an ellipsis. What does not fit after that is cut with another.
fn fit_preview(
    font: &Arc<Font>,
    size: f64,
    preview: &MatchPreview,
    width: f64,
) -> (String, Range<usize>) {
    // A tab has no glyph. ASCII controls are one byte, as a space is, so the ranges hold.
    let line = preview.text.replace(|c: char| c.is_ascii_control(), " ");
    let found = preview.range.clone();
    let wide = |text: &str| measure(font, size, text);
    let dots = wide(ELLIPSIS);
    let cut_start = if preview.cut_start { ELLIPSIS } else { "" };
    let goes_on = found.end < line.len() || preview.cut_end;
    let to_match = wide(cut_start) + wide(&line[..found.end]) + if goes_on { dots } else { 0.0 };
    let (lead, start) = if to_match <= width {
        (cut_start, 0)
    } else {
        let spare = width - wide(&line[found.clone()]) - 2.0 * dots;
        // More than the usual lead when what follows the match leaves room for it.
        let after = wide(&line[found.start..]) + if preview.cut_end { dots } else { 0.0 };
        let room = spare
            .clamp(0.0, width * LEAD_FRACTION)
            .max(width - dots - after);
        let start = line[..found.start]
            .char_indices()
            .rev()
            .map(|(at, _)| at)
            .take_while(|&at| wide(&line[at..found.start]) <= room)
            .last()
            .unwrap_or(found.start);
        (if start > 0 { ELLIPSIS } else { cut_start }, start)
    };
    let cut_end = if preview.cut_end { ELLIPSIS } else { "" };
    let whole = format!("{lead}{}{cut_end}", &line[start..]);
    let (shown, kept) = cut_to(font, size, whole, width);
    let at = |byte: usize| (lead.len() + byte - start).min(kept);
    let marked = at(found.start)..at(found.end);
    (shown, marked)
}

/// `text` cut to `width` with an ellipsis if it is wider, and how many bytes of it are left.
/// Halves its way to the cut: `kit::elide` measures once per character dropped, too often for
/// long lines on every row.
fn cut_to(font: &Arc<Font>, size: f64, text: String, width: f64) -> (String, usize) {
    if measure(font, size, &text) <= width {
        let kept = text.len();
        return (text, kept);
    }
    let cuts: Vec<usize> = text.char_indices().map(|(at, _)| at).collect();
    let cut = |at: usize| format!("{}{ELLIPSIS}", &text[..at]);
    let fitting = cuts.partition_point(|&at| measure(font, size, &cut(at)) <= width);
    match fitting {
        0 => (String::new(), 0),
        n => (cut(cuts[n - 1]), cuts[n - 1]),
    }
}

impl Widget for SearchResults {
    crate::widget_common!("SearchResults");

    fn layout(&mut self, available: Size) -> Size {
        let rows = self.state.with_search_results(|r| r.rows().len());
        Size::new(available.width, rows as f64 * ROW_HEIGHT + 4.0)
    }

    fn paint(&mut self, ctx: &mut dyn DrawCtx) {
        self.menu.sync_root_origin(ctx);
        let view = self.viewport.get();
        let state = self.state.clone();
        self.painted = state.with_search_results(|results| {
            let count = results.rows().len();
            let first = ((view.y / ROW_HEIGHT).floor().max(0.0) as usize).min(count);
            let end = ((view.y + view.height) / ROW_HEIGHT).ceil().max(0.0) as usize;
            let rows = first..end.clamp(first, count);
            self.paint_rows(ctx, results, rows.clone());
            rows.len()
        });
    }

    fn is_focusable(&self) -> bool {
        self.state.with_search_results(|r| !r.rows().is_empty())
    }

    fn focus_id(&self) -> Option<FocusId> {
        Some(RESULTS_FOCUS_ID)
    }

    fn on_event(&mut self, event: &Event) -> EventResult {
        if let Some((result, _)) = self.menu.on_event(&self.state, event) {
            return result;
        }
        match event {
            Event::FocusGained | Event::FocusLost => {
                self.focused = matches!(event, Event::FocusGained);
                agg_gui::animation::request_draw();
                EventResult::Ignored
            }
            Event::KeyDown { key, modifiers } if *modifiers == Modifiers::default() => {
                self.on_key(key)
            }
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
                button: button @ (MouseButton::Left | MouseButton::Right),
                ..
            } => match self.row(*pos) {
                Some(row) if *button == MouseButton::Right => {
                    self.open_menu(row, *pos);
                    EventResult::Consumed
                }
                Some(row) => {
                    let pin = agg_gui::event::current_click_count() >= 2;
                    self.state.press_search_result(row, pin);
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

#[cfg(test)]
mod tests {
    use super::*;

    fn fitted(text: &str, found: &str, width: f64) -> (String, String, f64) {
        let fonts = crate::fonts::install_theme_and_fonts(1.0).expect("bundled fonts load");
        let start = text.find(found).expect("in the text");
        let preview = MatchPreview {
            text: text.to_owned(),
            range: start..start + found.len(),
            cut_start: false,
            cut_end: false,
        };
        let (shown, marked) = fit_preview(&fonts.ui, 12.0, &preview, width);
        let used = measure(&fonts.ui, 12.0, &shown);
        let marked = shown[marked].to_owned();
        (shown, marked, used)
    }

    #[test]
    fn a_line_that_fits_shows_whole_and_a_long_one_shows_its_match() {
        let whole = fitted("let\tx = needle;", "needle", 300.0);
        assert_eq!((&*whole.0, &*whole.1), ("let x = needle;", "needle"));
        let line = format!("{}é needle after{}", "word ".repeat(30), " more".repeat(30));
        for width in [70.0, 100.0, 200.0, 400.0] {
            let (shown, marked, used) = fitted(&line, "needle", width);
            assert_eq!(marked, "needle", "{width}: {shown}");
            assert!(used <= width, "{width}: {shown}");
            assert!(shown.starts_with('…') && shown.ends_with('…'), "{shown}");
        }
        let (shown, _, _) = fitted("some words before the needle", "needle", 100.0);
        assert!(shown.starts_with('…') && shown.ends_with(" needle"));
    }

    #[test]
    fn a_match_wider_than_the_room_shows_its_start() {
        let (shown, marked, used) = fitted("a needlessly long match", "needlessly long", 50.0);
        assert!(used <= 50.0 && marked.starts_with("need"), "{shown}");
        for width in [0.0, 1.0, 5.0] {
            let (_, _, used) = fitted("é needle é", "needle", width);
            assert!(used <= width);
        }
    }
}
