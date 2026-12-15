//! The rendered (WYSIWYG) Markdown view: agg-gui's `RichMarkdownEditor` over the active
//! document, wrapped so it never rewrites a file the user did not edit there.
//!
//! The rich editor parses Markdown into blocks and writes it back out in its own canonical
//! form, which is not byte-for-byte the source (list markers, emphasis characters, blank
//! lines). CLAUDE.md's rule is that opening a Markdown file in this view and closing it must
//! not change it. So after `set_markdown(text)` the wrapper snapshots the editor's own
//! `markdown()` as the *baseline*: the canonical form of the unedited document. Only when the
//! editor's `markdown()` later differs from that baseline has the user changed something here,
//! and only then is it written to the document (`Document::set_text`), which makes the tab
//! dirty. The comparison runs after input events (keys, text, clicks — toolbar buttons
//! included, since their queued edits run in the editor's layout), never on idle frames.
//!
//! The view holds its own copy of the text, so anything else that writes the document (a
//! reload from disk, Replace) bumps the document's outside-edit count, which is in the editor
//! area's rebuild key (`editor.rs`): the view is rebuilt over the new text. As a second guard,
//! a view whose count no longer matches the document's never writes back: its text is stale,
//! and writing it would undo the outside write.
//!
//! The editor zoom (`zoom.rs`) scales the whole view through `child_transform`: the rich
//! editor lays out in a box `1 / zoom` the size and is drawn, hit-tested and fed events
//! `zoom` times larger, so its text (and its format toolbar) grow while the app around it
//! does not. The rich editor has no font size of its own to set; its sizes follow agg-gui's
//! global text-size setting, which would scale the whole app.
//!
//! With nothing selected, Copy and Cut take the caret's whole block (its paragraph, heading,
//! list item, table; in a code block its code line) and Paste puts a block copied that way in
//! above the caret's block, as the code editor does with lines (agg-gui's
//! `RichEditorState::line_clipboard_when_empty`). A cut or paste is an edit like any other and
//! is written back.
//!
//! Typing a prefix lists the user's `markdown` snippets under the caret, as in the code editor,
//! and Tab puts the chosen one in place of the word as one undo step (agg-gui's
//! `RichMarkdownEditor::with_text_suggestions`, the provider in `snippet_suggest.rs`); Enter
//! never accepts. The accept is an edit of the caret's block only, so the other blocks keep
//! their bytes when it is written back. The view is only built for an editable document
//! (`editor.rs`), so a read-only one never offers snippets.
//!
//! The document's pictures load through [`DocImages`] (`doc_images.rs`): relative paths
//! against the document's folder, read through the `Platform` into its cache and handed to
//! the editor as its image provider (the `ImageReads` widget the editor area wraps this view
//! in serves what the provider leaves to the loader); web pictures stay placeholders.

use agg_gui::widgets::markdown_editing::{RichLayoutFonts, RichMarkdownEditor, RichThemeColors};
use agg_gui::{
    DrawCtx, Event, EventResult, HAnchor, Rect, Size, VAnchor, Visuals, Widget, WidgetBase,
};

use super::doc_images::DocImages;
use super::kit::{editor_bg, fill_rect};
use super::snippet_suggest::rendered_snippet_suggestions;

/// Space left and right of the editor.
const SIDE_MARGIN: f64 = 12.0;
use super::state::{doc_id, AppState, DocId};

/// The rich editor over one document (see the module header).
pub struct RenderedMarkdown {
    bounds: Rect,
    children: Vec<Box<dyn Widget>>,
    base: WidgetBase,
    state: AppState,
    doc: DocId,
    baseline: String,
    input_seen: bool,
    /// The zoom factor (1.0 at 100%).
    zoom: f64,
    /// The document's outside-edit count the view's text is from.
    outside_edits: u64,
}

impl RenderedMarkdown {
    /// The editor over document `doc` holding `text` (as of the document's outside-edit count
    /// `outside_edits`), coloured for `visuals`.
    pub fn new(
        state: &AppState,
        doc: DocId,
        text: &str,
        outside_edits: u64,
        visuals: &Visuals,
    ) -> RenderedMarkdown {
        let fonts = state.fonts();
        let layout_fonts = RichLayoutFonts {
            regular: fonts.ui.clone(),
            bold: None,
            mono: Some(fonts.mono.clone()),
        };
        let theme = RichThemeColors {
            text: visuals.text_color,
            accent: visuals.text_link,
            background: editor_bg(visuals),
        };
        let mut editor = RichMarkdownEditor::new(layout_fonts, fonts.icons.clone(), Some(theme))
            .with_text_suggestions(rendered_snippet_suggestions(state, doc));
        editor.editor_mut().state_mut().line_clipboard_when_empty = true;
        if let Err(err) = editor.set_markdown(text) {
            state.set_message(format!("Could not render the Markdown: {err:?}"));
        }
        let baseline = editor.markdown();
        let mut base = WidgetBase::new();
        base.h_anchor = HAnchor::STRETCH;
        base.v_anchor = VAnchor::STRETCH;
        RenderedMarkdown {
            bounds: Rect::default(),
            children: vec![Box::new(editor)],
            base,
            state: state.clone(),
            doc,
            baseline,
            input_seen: false,
            zoom: 1.0,
            outside_edits,
        }
    }

    /// Draw the view at `zoom` (1.0 is the normal size).
    pub fn with_zoom(mut self, zoom: f64) -> RenderedMarkdown {
        if zoom.is_finite() && zoom > 0.0 {
            self.zoom = zoom;
        }
        self
    }

    /// Load the document's pictures as `images` says (see `doc_images.rs`).
    pub fn with_images(mut self, images: &DocImages) -> RenderedMarkdown {
        let editor = self
            .children
            .first_mut()
            .and_then(|w| w.as_any_mut())
            .and_then(|a| a.downcast_mut::<RichMarkdownEditor>());
        debug_assert!(editor.is_some(), "the view's child is the rich editor");
        if let Some(editor) = editor {
            let editor = editor.editor_mut();
            editor.set_resolve_image_url(Some(Box::new(images.resolver())));
            editor.set_image_provider(Some(Box::new(images.provider())));
            editor.set_remote_image_loader(Some(images.loader()));
        }
        self
    }

    fn editor(&self) -> Option<&RichMarkdownEditor> {
        self.children
            .first()
            .and_then(|w| w.as_any())
            .and_then(|a| a.downcast_ref::<RichMarkdownEditor>())
    }

    /// The editor's Markdown when it differs from the baseline (the user edited it).
    pub fn edited_markdown(&self) -> Option<String> {
        let markdown = self.editor()?.markdown();
        (markdown != self.baseline).then_some(markdown)
    }

    /// Write an edit made here back to the document, unless the document was written from
    /// outside since the view read it (the view is stale and about to be rebuilt).
    fn write_back(&mut self) {
        let Some(markdown) = self.edited_markdown() else {
            return;
        };
        let mut ws = self.state.workspace().borrow_mut();
        let index = ws.documents().iter().position(|d| doc_id(d) == self.doc);
        if let Some(doc) = index.and_then(|i| ws.document_mut(i)) {
            if doc.outside_edit_count() != self.outside_edits {
                return;
            }
            doc.set_text_from_rendered_view(markdown.clone());
        }
        drop(ws);
        self.baseline = markdown;
    }
}

impl Widget for RenderedMarkdown {
    crate::widget_common!("RenderedMarkdown");

    fn layout(&mut self, available: Size) -> Size {
        let zoom = self.zoom;
        if let Some(child) = self.children.first_mut() {
            // A margin each side, so text does not run into the splitter bar; sizes in the
            // child's (unzoomed) space.
            let inner = Size::new(
                (available.width - 2.0 * SIDE_MARGIN).max(0.0) / zoom,
                available.height / zoom,
            );
            let size = child.layout(inner);
            child.set_bounds(Rect::new(SIDE_MARGIN / zoom, 0.0, size.width, size.height));
        }
        // After the child's layout: a toolbar click's queued edit has run by now.
        if std::mem::take(&mut self.input_seen) {
            self.write_back();
        }
        available
    }

    fn paint(&mut self, ctx: &mut dyn DrawCtx) {
        let v = ctx.visuals();
        fill_rect(
            ctx,
            Rect::new(0.0, 0.0, self.bounds.width, self.bounds.height),
            editor_bg(&v),
        );
    }

    fn child_transform(&self) -> Option<agg_gui::TransAffine> {
        (self.zoom != 1.0).then(|| agg_gui::TransAffine::new_scaling_uniform(self.zoom))
    }

    fn preview_event(&mut self, event: &Event) -> EventResult {
        if !matches!(
            event,
            Event::MouseMove { .. }
                | Event::MouseWheel { .. }
                | Event::MouseEnter
                | Event::MouseLeave
                | Event::MouseOver
                | Event::MouseOut
                | Event::ModifiersChanged { .. }
        ) {
            self.input_seen = true;
        }
        EventResult::Ignored
    }

    fn on_event(&mut self, _event: &Event) -> EventResult {
        EventResult::Ignored
    }
}
