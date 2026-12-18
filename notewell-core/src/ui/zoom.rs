//! The editor zoom: the `AppState` actions (Ctrl+= / Ctrl++ in, Ctrl+- out, Ctrl+0 reset,
//! the status bar's percentage resets) and [`ZoomWheel`], the wrapper around the editor area
//! that turns Ctrl+wheel into zoom steps.
//!
//! The zoom is one percentage for every tab, kept in the workspace and the session
//! (`Workspace::zoom`, [`ZOOM_MIN`](crate::workspace::ZOOM_MIN) to
//! [`ZOOM_MAX`](crate::workspace::ZOOM_MAX) in steps of
//! [`ZOOM_STEP`](crate::workspace::ZOOM_STEP)). It scales the document's text, not the app's
//! chrome: the code editor's font size (its line height follows) and the gutter's
//! (`editor.rs`), the split view's preview font size, and the rendered Markdown view as a
//! whole (`rendered.rs`). The editor area's rebuild key includes it.
//!
//! On a tab that shows a picture (`image_viewer.rs`) the same shortcuts zoom the picture
//! instead, which is what they mean there: Ctrl+= / Ctrl+- step its zoom, Ctrl+0 and the status
//! bar's percentage fit it to the tab, and [`ZoomWheel`] leaves the wheel to the viewer. The
//! text zoom is untouched, so the text tabs read as before.
//!
//! [`ZoomWheel`] catches the wheel in `preview_event`, before the editor below it sees it, so
//! a Ctrl+wheel zooms and never also scrolls. One wheel event zooms by at most one step: the
//! web shell maps Ctrl+wheel as a pinch (right for agg-gui's 3D views), so Chrome's one mouse
//! notch (deltaY 100 CSS px with ctrlKey) arrives as several notches in a single event, where
//! winit gives 1.0. Fractional notches (a precision touchpad, a pinch) add up until they make
//! a whole step.

use agg_gui::platform::command_modifier_pressed;
use agg_gui::{DrawCtx, Event, EventResult, HAnchor, Rect, Size, VAnchor, Widget, WidgetBase};

use super::state::{changed, AppState};
use crate::workspace::ZOOM_DEFAULT;

impl AppState {
    /// The editor zoom in percent.
    pub fn zoom(&self) -> u32 {
        self.workspace().borrow().zoom()
    }

    /// The zoom as a factor (1.0 at 100%).
    pub fn zoom_factor(&self) -> f64 {
        f64::from(self.zoom()) / 100.0
    }

    /// One step larger (Ctrl+=, Ctrl++, Ctrl+wheel forward); a picture's zoom on a picture.
    pub fn zoom_in(&self) {
        if self.active_model() {
            return self.zoom_model(1.);
        }
        if self.active_shows_picture() {
            return self.picture_zoom_steps(1);
        }
        self.zoom_steps(1);
    }

    /// One step smaller (Ctrl+-, Ctrl+wheel back); a picture's zoom on a picture.
    pub fn zoom_out(&self) {
        if self.active_model() {
            return self.zoom_model(-1.);
        }
        if self.active_shows_picture() {
            return self.picture_zoom_steps(-1);
        }
        self.zoom_steps(-1);
    }

    /// Back to 100% (Ctrl+0, a click on the status bar's percentage); a picture fits the tab.
    pub fn zoom_reset(&self) {
        if self.active_model() {
            return self.zoom_model(0.);
        }
        if self.active_shows_picture() {
            return self.picture_fit();
        }
        if self.workspace().borrow_mut().set_zoom(ZOOM_DEFAULT) {
            changed();
        }
    }

    /// Zoom by `steps` steps (negative: out).
    pub fn zoom_steps(&self, steps: i32) {
        if self.workspace().borrow_mut().zoom_by(steps) {
            changed();
        }
    }
}

/// Holds the editor area and zooms on Ctrl+wheel over it (see the module header).
pub struct ZoomWheel {
    bounds: Rect,
    children: Vec<Box<dyn Widget>>,
    base: WidgetBase,
    state: AppState,
    /// Wheel notches not yet turned into a step.
    pending: f64,
}

impl ZoomWheel {
    pub fn new(state: &AppState, child: Box<dyn Widget>) -> ZoomWheel {
        let mut base = WidgetBase::new();
        base.h_anchor = HAnchor::STRETCH;
        base.v_anchor = VAnchor::STRETCH;
        ZoomWheel {
            bounds: Rect::default(),
            children: vec![child],
            base,
            state: state.clone(),
            pending: 0.0,
        }
    }
}

impl Widget for ZoomWheel {
    crate::widget_common!("ZoomWheel");

    fn layout(&mut self, available: Size) -> Size {
        if let Some(child) = self.children.first_mut() {
            let size = child.layout(available);
            child.set_bounds(Rect::new(0.0, 0.0, size.width, size.height));
        }
        available
    }

    fn paint(&mut self, _ctx: &mut dyn DrawCtx) {}

    fn preview_event(&mut self, event: &Event) -> EventResult {
        let Event::MouseWheel {
            delta_y, modifiers, ..
        } = event
        else {
            return EventResult::Ignored;
        };
        if !(command_modifier_pressed(*modifiers) || modifiers.ctrl) {
            return EventResult::Ignored;
        }
        if self.state.active_shows_picture() || self.state.active_model() {
            // The image viewer zooms the picture under the pointer.
            return EventResult::Ignored;
        }
        // A wheel that turned the other way drops what was left over.
        if self.pending * delta_y < 0.0 {
            self.pending = 0.0;
        }
        // At most one step per event (see the module header).
        self.pending += delta_y.clamp(-1.0, 1.0);
        let steps = self.pending.trunc();
        if steps != 0.0 {
            self.pending -= steps;
            self.state.zoom_steps(steps as i32);
        }
        EventResult::Consumed
    }

    fn on_event(&mut self, _event: &Event) -> EventResult {
        EventResult::Ignored
    }
}
