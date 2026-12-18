//! The status bar along the bottom: the caret's line and column (a click opens Go to line),
//! the editor zoom (always shown, as in Windows Notepad; a click resets it to 100%), the
//! language, the encoding, the line ending (a click switches it between LF and CRLF),
//! "Read-only" when the document is, and on the left the last message (a save error, an open
//! failure, "Saved x", "Replaced n occurrences").
//!
//! A tab showing a picture (`image_viewer.rs`) has picture items instead: the format, the
//! size in pixels, the file's size and the picture's zoom (a click fits it to the tab). The
//! caret, encoding and line-ending items have nothing to act on there, so they are not shown.
//!
//! It reads the workspace live on every paint, so it follows typing and caret moves without a
//! rebuild. The items are laid out right to left; each one's rectangle is remembered for the
//! click test.

use std::sync::Arc;

use agg_gui::{
    DrawCtx, Event, EventResult, HAnchor, MouseButton, Point, Rect, Size, Widget, WidgetBase,
};

use super::kit::{chrome_bg, contains, elide, fill_rect, text_left, text_width};
use super::state::AppState;
use crate::document::Document;

/// Height of the bar.
pub const STATUS_BAR_HEIGHT: f64 = 24.0;
const FONT_SIZE: f64 = 12.0;
const ITEM_PAD: f64 = 10.0;

/// The items a click does something on.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Clickable {
    /// "Ln x, Col y": Go to line.
    Position,
    /// The line ending: switch it.
    LineEnding,
    /// The zoom percentage: back to 100%.
    Zoom,
}

/// The bar (see the module header).
pub struct StatusBar {
    bounds: Rect,
    children: Vec<Box<dyn Widget>>,
    base: WidgetBase,
    state: AppState,
    position_rect: Option<Rect>,
    line_ending_rect: Option<Rect>,
    zoom_rect: Option<Rect>,
    hover: Option<Clickable>,
    /// The caret position's tooltip, naming the platform's shortcut.
    position_tip: String,
    /// The zoom item's tooltip, naming the platform's shortcut.
    zoom_tip: String,
    /// The zoom item's tooltip on a picture.
    picture_zoom_tip: String,
}

impl StatusBar {
    pub fn new(state: AppState) -> StatusBar {
        let mut base = WidgetBase::new();
        base.h_anchor = HAnchor::STRETCH;
        StatusBar {
            bounds: Rect::default(),
            children: Vec::new(),
            base,
            state,
            position_rect: None,
            line_ending_rect: None,
            zoom_rect: None,
            hover: None,
            position_tip: format!(
                "Go to line ({}+G)",
                agg_gui::platform::primary_modifier_label()
            ),
            zoom_tip: format!(
                "Zoom: click to reset to 100% ({}+0)",
                agg_gui::platform::primary_modifier_label()
            ),
            picture_zoom_tip: format!(
                "Zoom: click to fit the picture to the tab ({}+0 or 0; 1 for 100%)",
                agg_gui::platform::primary_modifier_label()
            ),
        }
    }

    /// Where the caret-position item was last painted (bar-local), if it was.
    pub fn position_rect(&self) -> Option<Rect> {
        self.position_rect
    }

    /// The clickable item under bar-local `p`.
    fn clickable_at(&self, p: Point) -> Option<Clickable> {
        let on = |r: Option<Rect>| r.is_some_and(|r| contains(r, p));
        if on(self.position_rect) {
            Some(Clickable::Position)
        } else if on(self.line_ending_rect) {
            Some(Clickable::LineEnding)
        } else if on(self.zoom_rect) {
            Some(Clickable::Zoom)
        } else {
            None
        }
    }

    /// Where the line-ending item was last painted (bar-local), if it was.
    pub fn line_ending_rect(&self) -> Option<Rect> {
        self.line_ending_rect
    }

    /// Where the zoom item was last painted (bar-local), if it was.
    pub fn zoom_rect(&self) -> Option<Rect> {
        self.zoom_rect
    }

    /// The items, left to right, with what a click on each does.
    fn items(&self) -> Vec<(String, Option<Clickable>)> {
        let ws = self.state.workspace().borrow();
        let Some(doc) = ws.active_document() else {
            return Vec::new();
        };
        if let Some(model) = doc.model() {
            return vec![
                (model.viewer.navigation.hint().to_owned(), None),
                (model.format.to_ascii_uppercase(), None),
                (format!("{} triangles", model.triangles()), None),
                (file_size_text(model.file_len), None),
                ("Read-only".to_owned(), None),
            ];
        }
        if doc.shows_picture() {
            return picture_items(doc);
        }
        let (line, col) = doc.cursor_line_col();
        let mut items = vec![
            (format!("Ln {line}, Col {col}"), Some(Clickable::Position)),
            (format!("{}%", ws.zoom()), Some(Clickable::Zoom)),
        ];
        if doc.is_read_only() {
            items.push(("Read-only".to_owned(), None));
        }
        items.push((doc.language().display_name().to_owned(), None));
        items.push((doc.encoding().display_name().to_owned(), None));
        let ending = if doc.has_mixed_endings() {
            format!("Mixed ({})", doc.line_ending().display_name())
        } else {
            doc.line_ending().display_name().to_owned()
        };
        items.push((ending, Some(Clickable::LineEnding)));
        items
    }
}

impl Widget for StatusBar {
    crate::widget_common!("StatusBar");

    fn layout(&mut self, available: Size) -> Size {
        Size::new(available.width, STATUS_BAR_HEIGHT)
    }

    fn paint(&mut self, ctx: &mut dyn DrawCtx) {
        let v = ctx.visuals();
        let (w, h) = (self.bounds.width, self.bounds.height);
        fill_rect(ctx, Rect::new(0.0, 0.0, w, h), chrome_bg(&v));
        fill_rect(ctx, Rect::new(0.0, h - 1.0, w, 1.0), v.separator);
        let font = Arc::clone(&self.state.fonts().ui);
        let items = self.items();
        let mut x = w;
        self.line_ending_rect = None;
        self.position_rect = None;
        self.zoom_rect = None;
        for (item, clickable) in items.iter().rev() {
            let iw = text_width(ctx, &font, FONT_SIZE, item) + ITEM_PAD * 2.0;
            x -= iw;
            let r = Rect::new(x, 0.0, iw, h);
            let clickable = *clickable;
            match clickable {
                Some(Clickable::LineEnding) => self.line_ending_rect = Some(r),
                Some(Clickable::Position) => self.position_rect = Some(r),
                Some(Clickable::Zoom) => self.zoom_rect = Some(r),
                None => {}
            }
            if clickable.is_some() && clickable == self.hover {
                fill_rect(ctx, r, v.widget_bg_hovered);
            }
            ctx.set_fill_color(v.text_color);
            text_left(ctx, &font, FONT_SIZE, item, x + ITEM_PAD, h / 2.0);
        }
        let message = self.state.message();
        if !message.is_empty() {
            let room = (x - ITEM_PAD * 2.0).max(0.0);
            let message = elide(&font, FONT_SIZE, &message, room);
            ctx.set_fill_color(v.text_dim);
            text_left(ctx, &font, FONT_SIZE, &message, ITEM_PAD, h / 2.0);
        }
    }

    fn on_event(&mut self, event: &Event) -> EventResult {
        match event {
            Event::MouseMove { pos } => {
                let hover = self.clickable_at(*pos);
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
            } => match self.clickable_at(*pos) {
                Some(Clickable::LineEnding) => {
                    self.state.toggle_line_ending();
                    EventResult::Consumed
                }
                Some(Clickable::Position) => {
                    self.state.open_goto();
                    EventResult::Consumed
                }
                Some(Clickable::Zoom) => {
                    self.state.zoom_reset();
                    EventResult::Consumed
                }
                None => EventResult::Ignored,
            },
            _ => EventResult::Ignored,
        }
    }

    fn tooltip_text(&self) -> Option<&str> {
        match self.hover? {
            Clickable::LineEnding => Some("Line ending: click to switch between LF and CRLF"),
            Clickable::Position => Some(&self.position_tip),
            Clickable::Zoom if self.state.active_shows_picture() => Some(&self.picture_zoom_tip),
            Clickable::Zoom => Some(&self.zoom_tip),
        }
    }

    fn tooltip_key(&self) -> Option<u64> {
        match self.hover? {
            Clickable::LineEnding => Some(1),
            Clickable::Position => Some(2),
            Clickable::Zoom => Some(3),
        }
    }
}

/// The items of a tab showing a picture (see the module header), left to right.
fn picture_items(doc: &Document) -> Vec<(String, Option<Clickable>)> {
    let mut items = Vec::new();
    let format = match doc.image() {
        Some(image) => image.format().display_name(),
        None => "SVG",
    };
    items.push((format.to_owned(), None));
    if let Some(size) = doc.picture_size() {
        items.push((
            format!("{} × {} px", size.width.round(), size.height.round()),
            None,
        ));
    }
    let file_len = match doc.image() {
        Some(image) => Some(image.file_len()),
        None => doc.disk_stamp().map(|stamp| stamp.len),
    };
    if let Some(len) = file_len {
        items.push((file_size_text(len), None));
    }
    let zoom = doc
        .picture_size()
        .zip(doc.viewer())
        .and_then(|(size, viewer)| viewer.zoom(size));
    if let Some(zoom) = zoom {
        items.push((zoom_text(zoom), Some(Clickable::Zoom)));
    }
    items
}

/// A file's size as the status bar says it: bytes, KB or MB (of 1024).
pub fn file_size_text(len: u64) -> String {
    const KB: f64 = 1024.0;
    let bytes = len as f64;
    if bytes < KB {
        format!("{len} bytes")
    } else if bytes < KB * KB {
        format!("{:.1} KB", bytes / KB)
    } else {
        format!("{:.1} MB", bytes / (KB * KB))
    }
}

/// A picture's zoom (screen pixels per picture pixel) as a percentage: whole percent, with
/// one decimal below 10%.
pub fn zoom_text(zoom: f64) -> String {
    let percent = zoom * 100.0;
    if percent < 9.95 {
        format!("{percent:.1}%")
    } else {
        format!("{percent:.0}%")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_and_zooms_read_naturally() {
        assert_eq!(file_size_text(0), "0 bytes");
        assert_eq!(file_size_text(1023), "1023 bytes");
        assert_eq!(file_size_text(1536), "1.5 KB");
        assert_eq!(file_size_text(55 * 1024 * 1024 + 900 * 1024), "55.9 MB");
        assert_eq!(zoom_text(1.0), "100%");
        assert_eq!(zoom_text(2.0 / 3.0), "67%");
        assert_eq!(zoom_text(0.2), "20%");
        assert_eq!(zoom_text(0.05), "5.0%");
        assert_eq!(zoom_text(0.0999), "10%", "no 10.0% beside 9.9%");
        assert_eq!(zoom_text(64.0), "6400%");
    }
}
