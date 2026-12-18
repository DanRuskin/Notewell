//! The model tab connects Notewell's focus and shortcuts to agg-view3d.
//! Navigation state belongs to the model and is released when the tab hides.
use super::editor::EDITOR_FOCUS_ID;
use super::kit::{editor_bg, fill_rect, text_centered};
use super::state::{changed, index_of, AppState, DocId};
use crate::document::Document;
use agg_gui::{DrawCtx, Event, EventResult, HAnchor, Key, Rect, Size, VAnchor, Widget, WidgetBase};
use agg_view3d::{MeshViewer, ViewAction};

impl AppState {
    pub fn active_is_viewer_only(&self) -> bool {
        self.workspace()
            .borrow()
            .active_document()
            .is_some_and(Document::is_viewer_only)
    }

    pub fn active_model(&self) -> bool {
        self.workspace()
            .borrow()
            .active_document()
            .and_then(Document::model)
            .is_some()
    }

    pub(super) fn model_action_active(&self, action: ViewAction) -> bool {
        self.workspace()
            .borrow()
            .active_document()
            .and_then(Document::model)
            .is_some_and(|model| action.active(&model.viewer))
    }

    fn update_model(&self, change: impl FnOnce(&mut MeshViewer)) {
        let mut ws = self.workspace().borrow_mut();
        if let Some(model) = ws.active_document_mut().and_then(Document::model_mut) {
            change(&mut model.viewer);
            changed();
        }
    }

    pub(super) fn model_action(&self, action: ViewAction) {
        self.update_model(|view| action.apply(view));
    }

    pub(super) fn zoom_model(&self, steps: f64) {
        self.update_model(|view| {
            if steps == 0. {
                view.home()
            } else {
                view.zoom(steps)
            }
        });
    }
}

pub(super) struct ModelViewer {
    bounds: Rect,
    base: WidgetBase,
    children: Vec<Box<dyn Widget>>,
    state: AppState,
    doc: DocId,
}

impl ModelViewer {
    pub fn new(state: &AppState, doc: DocId) -> Self {
        let mut base = WidgetBase::new();
        base.h_anchor = HAnchor::STRETCH;
        base.v_anchor = VAnchor::STRETCH;
        agg_gui::focus::request_focus(EDITOR_FOCUS_ID);
        Self {
            bounds: Rect::default(),
            base,
            children: Vec::new(),
            state: state.clone(),
            doc,
        }
    }
}

impl Drop for ModelViewer {
    fn drop(&mut self) {
        // A hidden tab can retain its geometry and camera without keeping
        // supersampled textures and vertex buffers resident on the GPU.
        if let Ok(mut ws) = self.state.workspace().try_borrow_mut() {
            if let Some(model) = index_of(&ws, self.doc)
                .and_then(|i| ws.document_mut(i))
                .and_then(Document::model_mut)
            {
                model.viewer.release_gpu();
            }
        }
    }
}

impl Widget for ModelViewer {
    crate::widget_common!("ModelViewer");

    fn layout(&mut self, available: Size) -> Size {
        available
    }
    fn is_focusable(&self) -> bool {
        true
    }
    fn focus_id(&self) -> Option<agg_gui::focus::FocusId> {
        Some(EDITOR_FOCUS_ID)
    }

    fn paint(&mut self, ctx: &mut dyn DrawCtx) {
        let (w, h) = (self.bounds.width, self.bounds.height);
        let rect = Rect::new(0., 0., w, h);
        let v = ctx.visuals();
        fill_rect(ctx, rect, editor_bg(&v));
        let mut ws = self.state.workspace().borrow_mut();
        let Some(model) = index_of(&ws, self.doc)
            .and_then(|i| ws.document_mut(i))
            .and_then(Document::model_mut)
        else {
            return;
        };
        let format = model.format;
        let reason = match model.load() {
            Err(reason) => format!(
                "Cannot show {} model ({reason})",
                format.to_ascii_uppercase()
            ),
            Ok(()) => {
                model.viewer.options.background = if v.is_dark() {
                    let bg = editor_bg(&v);
                    [bg.r, bg.g, bg.b]
                } else {
                    agg_view3d::RenderOptions::default().background
                };
                if model.viewer.paint(ctx, rect) {
                    return;
                }
                "3D preview requires GPU rendering".to_owned()
            }
        };
        ctx.set_fill_color(v.text_color);
        text_centered(ctx, &self.state.fonts().ui, 14., &reason, w / 2., h / 2.);
    }

    fn on_event(&mut self, event: &Event) -> EventResult {
        match event {
            Event::KeyDown {
                key: Key::Char(ch),
                modifiers,
            } if !(modifiers.ctrl || modifiers.meta || modifiers.alt) => match ch {
                '+' | '=' => self.state.zoom_model(1.),
                '-' | '_' => self.state.zoom_model(-1.),
                _ => match ViewAction::from_key(*ch) {
                    Some(action) => self.state.model_action(action),
                    None => return EventResult::Ignored,
                },
            },
            _ => {
                let mut ws = self.state.workspace().borrow_mut();
                let Some(model) = index_of(&ws, self.doc)
                    .and_then(|i| ws.document_mut(i))
                    .and_then(Document::model_mut)
                else {
                    return EventResult::Ignored;
                };
                let rect = Rect::new(0., 0., self.bounds.width, self.bounds.height);
                return model.viewer.on_navigation_event(rect, event);
            }
        }
        EventResult::Consumed
    }
}
