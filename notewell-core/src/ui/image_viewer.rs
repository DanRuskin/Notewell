//! The image viewer: what the editor area shows for a picture's tab and for an SVG in its
//! Rendered view (`editor.rs`), and the `AppState` actions that zoom it.
//!
//! [`ImageViewer`] reads its document live on every paint (by [`DocId`]), so a reload from disk
//! or an SVG edited in the Source view shows without a rebuild, and keeps nothing of its own
//! but a drag in progress: the zoom and pan live in the document's [`ViewerState`], so they
//! survive tab switches and go into the session. It records the viewport it was laid out in
//! there too, which the keyboard's zoom steps and the status bar's percentage need.
//!
//! Painting asks the document for its pixels (`Document::shown_picture`), which decodes a
//! raster the first time its tab is shown (`picture.rs`), and draws them where the view puts
//! them (`viewer.rs`), over a checkerboard where the picture is transparent. At 100% and above
//! a raster is drawn with hard-edged pixels, so zooming in shows the real pixels; below it is
//! drawn smooth. An SVG is drawn smooth at every zoom, from a raster made at the resolution the
//! zoom needs. A picture that cannot be shown says why, in the middle of the tab.
//!
//! Input:
//!
//! - the wheel, with or without Ctrl (a trackpad's two-finger scroll and pinch arrive as
//!   wheel events), zooms around the pointer; [`ZoomWheel`](super::zoom::ZoomWheel), which
//!   zooms the text of a text tab, lets it through here;
//! - dragging pans (a picture larger than the tab; a fitted picture is all in view);
//! - a double click switches between fit and 100% at the pointer;
//! - with the keyboard on the viewer (it takes it when shown, as the text editor does, under
//!   the editor's focus id): `0` fits, `1` is 100%, `+` / `=` and `-` step through
//!   `viewer::ZOOM_LADDER`, the arrow keys pan by a tenth of the tab. The editor zoom's own
//!   shortcuts mean the same here: Ctrl+= / Ctrl+- step and Ctrl+0 fits (`zoom.rs`), as does
//!   a click on the status bar's percentage.

use std::sync::Arc;

use agg_gui::{
    CursorIcon, DrawCtx, Event, EventResult, HAnchor, ImageSampling, Key, MouseButton, Point, Rect,
    Size, VAnchor, Widget, WidgetBase,
};

use super::editor::EDITOR_FOCUS_ID;
use super::kit::{editor_bg, fill_rect, text_centered};
use super::state::{changed, doc_id, AppState, DocId};
use crate::document::Document;
use crate::fonts::fa;
use crate::picture::ViewerState;
use crate::viewer::{ImageView, PictureSize, Viewport, WHEEL_FACTOR};

/// The side of a checkerboard square, in logical units.
const CHECKER: f64 = 8.0;
/// The most wheel notches one event zooms by (a browser's Ctrl+wheel can report several).
const MAX_NOTCHES: f64 = 3.0;

impl AppState {
    /// Whether the active tab shows a picture (a raster's, or an SVG's Rendered view).
    pub fn active_shows_picture(&self) -> bool {
        self.workspace()
            .borrow()
            .active_document()
            .is_some_and(Document::shows_picture)
    }

    /// Whether the active tab is a raster picture's.
    pub fn active_is_image(&self) -> bool {
        self.workspace()
            .borrow()
            .active_document()
            .is_some_and(Document::is_image)
    }

    /// Tell the user when the active tab's name and content disagree about being a picture
    /// (`image_format.rs`: the content decides): a picture's name over text, or a picture
    /// named like something else.
    pub fn note_picture_name_mismatch(&self) {
        let message = {
            let ws = self.workspace().borrow();
            let Some(doc) = ws.active_document() else {
                return;
            };
            let named = doc.path().and_then(crate::image_format::picture_extension);
            match (doc.image(), named) {
                (None, Some(ext)) => Some(format!(
                    "{} is named like a picture (.{ext}) but holds no picture this viewer \
                     knows; opened as text",
                    doc.name()
                )),
                (Some(image), None) => Some(format!(
                    "{} is a {} picture, whatever its name says",
                    doc.name(),
                    image.format().display_name()
                )),
                _ => None,
            }
        };
        if let Some(message) = message {
            self.set_message(message);
        }
    }

    /// Zoom the active picture `steps` rungs of the zoom ladder (negative: out), around the
    /// middle of the tab.
    pub fn picture_zoom_steps(&self, steps: i32) {
        self.update_active_view(|view, size, viewport| view.stepped(steps, size, viewport));
    }

    /// Fit the active picture to the tab.
    pub fn picture_fit(&self) {
        self.update_active_view(|_, _, _| ImageView::fit());
    }

    /// Show the active picture at 100%, around the middle of the tab.
    pub fn picture_actual_size(&self) {
        self.update_active_view(|view, size, viewport| {
            let middle = [viewport.width / 2.0, viewport.height / 2.0];
            view.zoomed_to_at(1.0, middle, size, viewport)
        });
    }

    /// The active picture's view through `change`, once it has a size and a viewport.
    fn update_active_view(
        &self,
        change: impl FnOnce(ImageView, PictureSize, Viewport) -> ImageView,
    ) {
        let mut ws = self.workspace().borrow_mut();
        let Some(doc) = ws.active_document_mut().filter(|d| d.shows_picture()) else {
            return;
        };
        let Some(size) = doc.picture_size() else {
            return;
        };
        let Some(viewer) = doc.viewer_mut() else {
            return;
        };
        let Some(viewport) = viewer.viewport else {
            return;
        };
        let view = change(viewer.view, size, viewport);
        if view != viewer.view {
            viewer.view = view;
            drop(ws);
            changed();
        }
    }
}

/// The viewer over one document (see the module header).
pub struct ImageViewer {
    bounds: Rect,
    children: Vec<Box<dyn Widget>>,
    base: WidgetBase,
    state: AppState,
    doc: DocId,
    /// The pointer's last position while dragging.
    drag: Option<Point>,
    /// The checkerboard last drawn: its key and pixels (see [`checkerboard`]).
    checker: Option<(CheckerKey, Arc<Vec<u8>>)>,
}

impl ImageViewer {
    /// The viewer of document `doc`; it takes the keyboard when shown.
    pub fn new(state: &AppState, doc: DocId) -> ImageViewer {
        let mut base = WidgetBase::new();
        base.h_anchor = HAnchor::STRETCH;
        base.v_anchor = VAnchor::STRETCH;
        agg_gui::focus::request_focus(EDITOR_FOCUS_ID);
        ImageViewer {
            bounds: Rect::default(),
            children: Vec::new(),
            base,
            state: state.clone(),
            doc,
            drag: None,
            checker: None,
        }
    }

    fn viewport(&self) -> Viewport {
        Viewport::new(
            self.bounds.width,
            self.bounds.height,
            agg_gui::device_scale(),
        )
    }

    /// Change the document's view with `change` (given its view, the picture's size and the
    /// viewport); nothing when the picture has no size yet.
    fn update(&self, change: impl FnOnce(ImageView, PictureSize, Viewport) -> ImageView) {
        let viewport = self.viewport();
        let mut ws = self.state.workspace().borrow_mut();
        let Some(index) = ws.documents().iter().position(|d| doc_id(d) == self.doc) else {
            return;
        };
        let Some(doc) = ws.document_mut(index) else {
            return;
        };
        let Some(size) = doc.picture_size() else {
            return;
        };
        if let Some(viewer) = doc.viewer_mut() {
            let view = change(viewer.view, size, viewport);
            if view != viewer.view {
                viewer.view = view;
                agg_gui::animation::request_draw();
            }
        }
    }

    /// The document's pixels, its view, and whether it is an SVG, as of now.
    fn shown(&self) -> Option<(Result<crate::picture::Picture, String>, ViewerState, bool)> {
        let ws = self.state.workspace().borrow();
        let doc = ws.documents().iter().find(|d| doc_id(d) == self.doc)?;
        let picture = doc.shown_picture()?;
        Some((picture, *doc.viewer()?, doc.is_svg()))
    }

    /// Whether the picture is held larger than fits (a drag pans it).
    fn pannable(&self) -> bool {
        self.shown()
            .is_some_and(|(_, viewer, _)| !viewer.view.is_fit())
    }

    /// The checkerboard pixels for `key`, made once per key.
    fn checker_pixels(&mut self, key: CheckerKey) -> Arc<Vec<u8>> {
        match &self.checker {
            Some((held, pixels)) if *held == key => Arc::clone(pixels),
            _ => {
                let pixels = Arc::new(checkerboard(key));
                self.checker = Some((key, Arc::clone(&pixels)));
                pixels
            }
        }
    }

    fn paint_failure(&self, ctx: &mut dyn DrawCtx, reason: &str) {
        let v = ctx.visuals();
        let (w, h) = (self.bounds.width, self.bounds.height);
        let font = Arc::clone(&self.state.fonts().ui);
        ctx.set_fill_color(v.text_dim);
        text_centered(
            ctx,
            &font,
            40.0,
            &fa::PICTURE_O.to_string(),
            w / 2.0,
            h / 2.0 + 40.0,
        );
        ctx.set_fill_color(v.text_color);
        let line = format!("Cannot show the picture: {reason}");
        text_centered(ctx, &font, 14.0, &line, w / 2.0, h / 2.0);
    }
}

impl Widget for ImageViewer {
    crate::widget_common!("ImageViewer");

    fn layout(&mut self, available: Size) -> Size {
        let viewport = Viewport::new(available.width, available.height, agg_gui::device_scale());
        let mut ws = self.state.workspace().borrow_mut();
        let index = ws.documents().iter().position(|d| doc_id(d) == self.doc);
        if let Some(viewer) = index
            .and_then(|i| ws.document_mut(i))
            .and_then(Document::viewer_mut)
        {
            viewer.viewport = Some(viewport);
        }
        available
    }

    fn is_focusable(&self) -> bool {
        true
    }

    fn focus_id(&self) -> Option<agg_gui::focus::FocusId> {
        Some(EDITOR_FOCUS_ID)
    }

    fn paint(&mut self, ctx: &mut dyn DrawCtx) {
        let v = ctx.visuals();
        let (w, h) = (self.bounds.width, self.bounds.height);
        fill_rect(ctx, Rect::new(0.0, 0.0, w, h), editor_bg(&v));
        let Some((picture, viewer, svg)) = self.shown() else {
            return;
        };
        let picture = match picture {
            Ok(picture) => picture,
            Err(reason) => return self.paint_failure(ctx, &reason),
        };
        let viewport = self.viewport();
        let placed = viewer.view.placed(picture.size, viewport);
        let visible = intersect(
            Rect::new(placed.x, placed.y, placed.width, placed.height),
            Rect::new(0.0, 0.0, w, h),
        );
        let Some(visible) = visible else {
            return;
        };
        ctx.save();
        ctx.clip_rect(visible.x, visible.y, visible.width, visible.height);
        let key = CheckerKey::new(placed.x, placed.y, visible, v.is_dark());
        let checker = self.checker_pixels(key);
        let (cx, cy) = key.origin(placed.x, placed.y);
        ctx.draw_image_rgba_arc_sampled(
            &checker,
            key.cols,
            key.rows,
            cx,
            cy,
            f64::from(key.cols) * CHECKER,
            f64::from(key.rows) * CHECKER,
            ImageSampling::Nearest,
        );
        let zoom = viewer.view.zoom(picture.size, viewport);
        let sampling = if !svg && zoom >= 1.0 - 1e-9 {
            ImageSampling::Nearest
        } else {
            ImageSampling::Smooth
        };
        ctx.draw_image_rgba_arc_sampled(
            &picture.rgba,
            picture.width,
            picture.height,
            placed.x,
            placed.y,
            placed.width,
            placed.height,
            sampling,
        );
        ctx.restore();
    }

    fn on_event(&mut self, event: &Event) -> EventResult {
        match event {
            Event::MouseWheel { pos, delta_y, .. } => {
                let notches = delta_y.clamp(-MAX_NOTCHES, MAX_NOTCHES);
                let factor = WHEEL_FACTOR.powf(notches);
                let at = [pos.x, pos.y];
                self.update(|view, size, viewport| view.zoomed_by_at(factor, at, size, viewport));
                EventResult::Consumed
            }
            Event::MouseDown {
                pos,
                button: MouseButton::Left,
                ..
            } => {
                if agg_gui::event::is_double_click() {
                    let at = [pos.x, pos.y];
                    self.update(|view, size, viewport| {
                        if view.is_fit() {
                            view.zoomed_to_at(1.0, at, size, viewport)
                        } else {
                            ImageView::fit()
                        }
                    });
                    self.drag = None;
                } else {
                    self.drag = Some(*pos);
                    if self.pannable() {
                        agg_gui::set_cursor_icon(CursorIcon::Grabbing);
                    }
                }
                EventResult::Consumed
            }
            Event::MouseMove { pos } => {
                if let Some(last) = self.drag {
                    let (dx, dy) = (pos.x - last.x, pos.y - last.y);
                    self.drag = Some(*pos);
                    self.update(|view, size, viewport| view.panned(dx, dy, size, viewport));
                    agg_gui::set_cursor_icon(CursorIcon::Grabbing);
                    return EventResult::Consumed;
                }
                if self.pannable() {
                    agg_gui::set_cursor_icon(CursorIcon::Grab);
                }
                EventResult::Ignored
            }
            Event::MouseUp {
                button: MouseButton::Left,
                ..
            } => {
                self.drag = None;
                EventResult::Consumed
            }
            Event::KeyDown { key, modifiers } => {
                if modifiers.ctrl || modifiers.meta || modifiers.alt {
                    return EventResult::Ignored;
                }
                let pan = |dx: f64, dy: f64| {
                    move |view: ImageView, size, viewport: Viewport| {
                        view.panned(dx * viewport.width, dy * viewport.height, size, viewport)
                    }
                };
                match key {
                    Key::Char('0') => self.state.picture_fit(),
                    Key::Char('1') => self.state.picture_actual_size(),
                    Key::Char('+' | '=') => self.state.picture_zoom_steps(1),
                    Key::Char('-' | '_') => self.state.picture_zoom_steps(-1),
                    // An arrow moves the view that way: the picture moves the other way.
                    Key::ArrowLeft => self.update(pan(0.1, 0.0)),
                    Key::ArrowRight => self.update(pan(-0.1, 0.0)),
                    Key::ArrowUp => self.update(pan(0.0, -0.1)),
                    Key::ArrowDown => self.update(pan(0.0, 0.1)),
                    _ => return EventResult::Ignored,
                }
                EventResult::Consumed
            }
            _ => EventResult::Ignored,
        }
    }
}

/// `a ∩ b`, `None` when they do not overlap.
fn intersect(a: Rect, b: Rect) -> Option<Rect> {
    let x0 = a.x.max(b.x);
    let y0 = a.y.max(b.y);
    let x1 = (a.x + a.width).min(b.x + b.width);
    let y1 = (a.y + a.height).min(b.y + b.height);
    (x1 > x0 && y1 > y0).then(|| Rect::new(x0, y0, x1 - x0, y1 - y0))
}

/// Which checkerboard covers the visible part of a picture: one texel per square, drawn
/// stretched with hard edges, anchored to the picture's corner so the squares move with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CheckerKey {
    /// The first square's column and row from the picture's bottom-left corner.
    first_col: i64,
    first_row: i64,
    pub cols: u32,
    pub rows: u32,
    /// Whether the top-left texel is the darker square.
    top_left_dark: bool,
    dark_theme: bool,
}

impl CheckerKey {
    /// The squares covering `visible` for a picture whose bottom-left corner is at
    /// `(left, bottom)`.
    fn new(left: f64, bottom: f64, visible: Rect, dark_theme: bool) -> CheckerKey {
        let first_col = ((visible.x - left) / CHECKER).floor() as i64;
        let first_row = ((visible.y - bottom) / CHECKER).floor() as i64;
        let last_col = ((visible.x + visible.width - left) / CHECKER).ceil() as i64;
        let last_row = ((visible.y + visible.height - bottom) / CHECKER).ceil() as i64;
        let cols = (last_col - first_col).max(1) as u32;
        let rows = (last_row - first_row).max(1) as u32;
        let top_row = first_row + i64::from(rows) - 1;
        CheckerKey {
            first_col,
            first_row,
            cols,
            rows,
            top_left_dark: (first_col + top_row).rem_euclid(2) == 1,
            dark_theme,
        }
    }

    /// Where the board's bottom-left corner goes.
    fn origin(&self, left: f64, bottom: f64) -> (f64, f64) {
        (
            left + self.first_col as f64 * CHECKER,
            bottom + self.first_row as f64 * CHECKER,
        )
    }
}

/// The RGBA texels of the board `key` names, top row first.
pub fn checkerboard(key: CheckerKey) -> Vec<u8> {
    let (light, dark) = if key.dark_theme {
        ([0x4a, 0x4a, 0x4a, 0xff], [0x3a, 0x3a, 0x3a, 0xff])
    } else {
        ([0xff, 0xff, 0xff, 0xff], [0xe0, 0xe0, 0xe0, 0xff])
    };
    let mut texels = Vec::with_capacity(key.cols as usize * key.rows as usize * 4);
    for row in 0..key.rows {
        for col in 0..key.cols {
            let odd = (row + col) % 2 == 1;
            texels.extend_from_slice(if odd != key.top_left_dark {
                &dark
            } else {
                &light
            });
        }
    }
    texels
}
