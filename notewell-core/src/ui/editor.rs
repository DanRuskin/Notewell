//! The editor area: whatever shows the active document, rebuilt by a `Rebuilder` when what it
//! shows changes.
//!
//! - No document: a centred hint with the opening shortcuts.
//! - Code, plain text, or Markdown in the Source view: the line-number gutter (`gutter.rs`)
//!   beside a frameless `TextArea` in Cascadia Code, bound to the document's shared edit
//!   buffer through its history handle (`TextArea::with_history`), so the undo steps and the
//!   scroll position survive the rebuild a tab switch or view change makes, highlighted for its language, wrapped per the workspace. A read-only document
//!   (bytes that did not decode) gets a banner with the reason and a read-only editor: it
//!   takes the keyboard, so the text can be selected, copied and scrolled, but not changed
//!   (Find still searches it; Replace refuses it, `find_state.rs`).
//!   With nothing selected, Copy and Cut take the caret's whole line and Paste puts a line
//!   copied that way in above the caret's line, as VS Code does (agg-gui's line clipboard);
//!   the Split view's source side does the same, and the read-only editor copies the line.
//!   An editable code editor (the Split view's source side too) lists the user snippets whose
//!   prefix starts with the word being typed, Tab inserting one (`snippet_suggest.rs`); a
//!   read-only one offers none.
//! - Markdown, Rendered: the rich editor (`rendered.rs`), which offers the user snippets the
//!   same way (`snippet_suggest.rs`); for a read-only document the
//!   non-editing preview of the Split view instead, under the same banner, since the rich
//!   editor has no read-only mode and would write an edit back.
//! - Markdown, Split: the source editor and a read-only `MarkdownView` side by side; the
//!   preview is rebuilt whenever the buffer's content epoch moves.
//! - A 3D mesh opens in a read-only model viewer (`model_viewer.rs`).
//! - A picture's tab, and an SVG outside its Source view: the image viewer
//!   (`image_viewer.rs`), which reads the document live, so a reload or an edit shows without
//!   a rebuild. An SVG in its Source view is the code editor over its XML.
//!
//! Both Markdown views show the document's pictures through [`DocImages`]
//! (`doc_images.rs`): resolved against the document's folder, read through the `Platform`
//! into a cache that outlives the preview's rebuilds and handed to each view as its image
//! provider, never fetched from the web.
//!
//! The text is drawn at the workspace's zoom (`zoom.rs`): [`CODE_FONT_SIZE`] times the zoom
//! for the code editor and its gutter, the preview's size likewise, the rendered view scaled
//! as a whole. The area sits in a [`ZoomWheel`], which turns Ctrl+wheel into zoom steps.
//!
//! The rebuild key ([`editor_key`]) is what the area shows: the active document's identity,
//! its language, view and read-only state, whether it shows a picture, word wrap, the theme and the zoom (and, for the
//! rendered Markdown view, which copies the text, the document's count of writes made outside
//! that view: reloads, replacements; and, for the Rendered and Split views, the document's
//! path, which their pictures resolve against and Save As changes, and the picture epoch,
//! which the disk poll moves when a missing picture appears, `disk_state.rs`). It
//! deliberately is not
//! `Workspace::version`: saving or pinning a preview tab bumps the version without changing
//! the editor, and rebuilding then would drop the caret, the focus and the scroll position
//! while the user types.

use std::cell::RefCell;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use agg_gui::{
    DrawCtx, Event, EventResult, FlexColumn, FlexRow, HAnchor, HighlightSpan,
    MarkdownView as MarkdownPreview, Rebuilder, Rect, ScrollView, Size, Splitter,
    StatefulHighlighter, TextArea, TextAreaHistory, TextAreaScrollInfo, TextEditState, VAnchor,
    Widget, WidgetBase,
};

use super::doc_images::DocImages;
use super::gutter::LineGutter;
use super::image_viewer::ImageViewer;
use super::kit::{editor_bg, fill_rect, text_centered};
use super::rendered::RenderedMarkdown;
use super::snippet_suggest::snippet_suggestions;
use super::state::{doc_id, AppState, DocId};
use super::zoom::ZoomWheel;
use crate::document::MarkdownView;
use crate::fonts::fa;
use crate::highlight::SyntaxHighlighter;
use crate::language::Language;

/// The code editor's font size at 100% zoom.
pub const CODE_FONT_SIZE: f64 = 14.0;
/// The code editor's inner padding (the gutter matches it).
pub const CODE_PADDING: f64 = 8.0;
/// The focus id of the code editor, so a newly shown document takes the keyboard.
pub const EDITOR_FOCUS_ID: agg_gui::focus::FocusId = 0x4e57_0001;

/// What the editor area shows, read from the workspace in one borrow.
struct Shown {
    id: DocId,
    edit: Rc<RefCell<TextEditState>>,
    /// The document's undo steps and scroll position, bound to `edit`.
    history: TextAreaHistory,
    text: String,
    language: Language,
    view: MarkdownView,
    read_only: Option<String>,
    wrap: bool,
    /// The zoom factor (1.0 at 100%).
    zoom: f64,
    /// The document's outside-edit count as `text` was read.
    outside_edits: u64,
    /// The document's path (`None` while unsaved), which its pictures resolve against.
    path: Option<PathBuf>,
}

/// The split view's preview font size at 100% zoom (`MarkdownView`'s default).
const PREVIEW_FONT_SIZE: f64 = 14.0;

/// The editor area (see the module header).
pub fn build_editor_area(state: &AppState) -> Box<dyn Widget> {
    let (key_state, build_state) = (state.clone(), state.clone());
    let area = Rebuilder::new(
        move || editor_key(&key_state),
        move || build_editor(&build_state),
    )
    .with_h_anchor(HAnchor::STRETCH)
    .with_v_anchor(VAnchor::STRETCH);
    Box::new(ZoomWheel::new(state, Box::new(area)).with_name("editor-area"))
}

/// The rebuild key of the editor area (see the module header).
pub fn editor_key(state: &AppState) -> u64 {
    let ws = state.workspace().borrow();
    let mut h = DefaultHasher::new();
    ws.word_wrap().hash(&mut h);
    ws.is_dark().hash(&mut h);
    ws.zoom().hash(&mut h);
    if let Some(doc) = ws.active_document() {
        doc_id(doc).hash(&mut h);
        doc.language().hash(&mut h);
        doc.is_read_only().hash(&mut h);
        doc.shows_picture().hash(&mut h);
        doc.model().is_some().hash(&mut h);
        if doc.language().is_markdown() {
            doc.markdown_view.hash(&mut h);
            // The pictures of the Rendered and Split views resolve against its folder, which
            // Save As can move; the Source view shows none, so it keeps its caret and scroll.
            if doc.markdown_view != MarkdownView::Source {
                doc.path().hash(&mut h);
                state.pictures_epoch().hash(&mut h);
            }
            if doc.markdown_view == MarkdownView::Rendered {
                doc.outside_edit_count().hash(&mut h);
            }
        }
    }
    h.finish()
}

fn build_editor(state: &AppState) -> Box<dyn Widget> {
    let shown = {
        let ws = state.workspace().borrow();
        ws.active_document().map(|doc| Shown {
            id: doc_id(doc),
            edit: doc.edit_state(),
            history: doc.history(),
            text: if doc.language().is_markdown() {
                doc.text()
            } else {
                String::new()
            },
            language: doc.language(),
            view: doc.markdown_view,
            read_only: doc
                .is_read_only()
                .then(|| doc.read_only_reason().unwrap_or("read-only").to_owned()),
            wrap: ws.word_wrap(),
            zoom: f64::from(ws.zoom()) / 100.0,
            outside_edits: doc.outside_edit_count(),
            path: doc.path().map(Path::to_path_buf),
        })
    };
    let Some(shown) = shown else {
        return Box::new(EmptyHint::new(state.clone()));
    };
    if state.active_model() {
        return Box::new(
            super::model_viewer::ModelViewer::new(state, shown.id).with_name("model-viewer"),
        );
    }
    if state.active_shows_picture() {
        return Box::new(ImageViewer::new(state, shown.id).with_name("image-viewer"));
    }
    if !shown.language.is_markdown() {
        return code_editor(state, &shown);
    }
    match shown.view {
        MarkdownView::Source => code_editor(state, &shown),
        MarkdownView::Rendered if shown.read_only.is_some() => with_banner(
            state,
            &shown,
            live_preview(state, &shown.edit, shown.zoom, shown.path.clone()),
        ),
        MarkdownView::Rendered => {
            let visuals = agg_gui::current_visuals();
            let images = DocImages::new(shown.path.clone(), Rc::clone(state.platform()));
            state.watch_pictures(&images);
            let view =
                RenderedMarkdown::new(state, shown.id, &shown.text, shown.outside_edits, &visuals)
                    .with_zoom(shown.zoom)
                    .with_images(&images);
            Box::new(images.reads(Box::new(view)))
        }
        MarkdownView::Split => Box::new(
            Splitter::new(
                code_editor(state, &shown),
                live_preview(state, &shown.edit, shown.zoom, shown.path.clone()),
            )
            .with_ratio_handle(state.split_ratio())
            .with_h_anchor(HAnchor::STRETCH)
            .with_v_anchor(VAnchor::STRETCH),
        ),
    }
}

/// Gutter + highlighted `TextArea`, with the read-only banner when needed.
fn code_editor(state: &AppState, shown: &Shown) -> Box<dyn Widget> {
    let fonts = state.fonts();
    let watch = Rc::new(RefCell::new(TextAreaScrollInfo::default()));
    let font_size = CODE_FONT_SIZE * shown.zoom;
    let mut area = TextArea::new(Arc::clone(&fonts.mono))
        .with_font_size(font_size)
        .with_padding(CODE_PADDING)
        .with_history(shown.history.clone())
        .with_scroll_watch(Rc::clone(&watch))
        .with_stateful_highlighter(LanguageHighlighter::new(shown.language))
        .with_word_wrap(shown.wrap)
        .with_frame(false)
        .with_read_only(shown.read_only.is_some())
        .with_line_clipboard_when_empty(true)
        .with_autocorrect(false)
        .with_focus_id(EDITOR_FOCUS_ID)
        .with_h_anchor(HAnchor::STRETCH)
        .with_v_anchor(VAnchor::STRETCH);
    if shown.read_only.is_none() {
        area =
            area.with_text_suggestions(snippet_suggestions(state, shown.id, shown.history.clone()));
    }
    let gutter = LineGutter::new(
        shown.history.clone(),
        Arc::clone(&fonts.mono),
        font_size,
        CODE_PADDING,
        watch,
    );
    let row = FlexRow::new()
        .with_gap(0.0)
        .with_background(editor_bg(&agg_gui::current_visuals()))
        .with_h_anchor(HAnchor::STRETCH)
        .with_v_anchor(VAnchor::STRETCH)
        .add(Box::new(gutter))
        .add_flex(Box::new(area), 1.0);
    agg_gui::focus::request_focus(EDITOR_FOCUS_ID);
    with_banner(state, shown, Box::new(row))
}

/// The document's [`SyntaxHighlighter`] with its language in its revision. A `TextArea`
/// rebuilt on the same history keeps the highlighting of the one before it when the
/// highlighter has the same type and revision, so a document whose language changed must not
/// look the same to it.
struct LanguageHighlighter {
    inner: SyntaxHighlighter,
    revision: u64,
}

impl LanguageHighlighter {
    fn new(language: Language) -> Self {
        LanguageHighlighter {
            inner: SyntaxHighlighter::new(language),
            revision: language as u64,
        }
    }
}

impl StatefulHighlighter for LanguageHighlighter {
    type State = <SyntaxHighlighter as StatefulHighlighter>::State;

    fn highlight_line(
        &self,
        line: &str,
        state_in: &Self::State,
    ) -> (Vec<HighlightSpan>, Self::State) {
        self.inner.highlight_line(line, state_in)
    }

    /// The inner highlighter's state-only scan: without this the area would get the default,
    /// which highlights the line and drops its spans.
    fn next_state(&self, line: &str, state_in: &Self::State) -> Self::State {
        self.inner.next_state(line, state_in)
    }

    fn revision(&self) -> u64 {
        self.revision.wrapping_add(self.inner.revision())
    }
}

/// `content` under the read-only banner when the shown document is read-only, else as is.
fn with_banner(state: &AppState, shown: &Shown, content: Box<dyn Widget>) -> Box<dyn Widget> {
    let Some(reason) = &shown.read_only else {
        return content;
    };
    let mut column = FlexColumn::new()
        .with_gap(0.0)
        .with_h_anchor(HAnchor::STRETCH)
        .with_v_anchor(VAnchor::STRETCH);
    column.push(
        Box::new(Banner::new(state.clone(), format!("Read-only: {reason}"))),
        0.0,
    );
    column.push(content, 1.0);
    Box::new(column)
}

/// The split view's preview: a `MarkdownView` rebuilt when the buffer's epoch moves, in a
/// scroll view that keeps its offset across those rebuilds. Its pictures resolve against
/// `path`, the document's (see `doc_images.rs`).
fn live_preview(
    state: &AppState,
    edit: &Rc<RefCell<TextEditState>>,
    zoom: f64,
    path: Option<PathBuf>,
) -> Box<dyn Widget> {
    let (epoch_edit, text_edit) = (Rc::clone(edit), Rc::clone(edit));
    let fonts = state.fonts().clone();
    let images = DocImages::new(path, Rc::clone(state.platform()));
    state.watch_pictures(&images);
    let view_images = images.clone();
    let preview = Rebuilder::new(
        move || epoch_edit.borrow().epoch,
        move || {
            let text = text_edit.borrow().text.clone();
            Box::new(
                MarkdownPreview::new(text, Arc::clone(&fonts.ui))
                    .with_code_font(Arc::clone(&fonts.mono))
                    .with_font_size(PREVIEW_FONT_SIZE * zoom)
                    .with_padding(16.0)
                    .with_image_url_resolver(view_images.resolver())
                    .with_image_provider(view_images.provider())
                    .with_remote_image_loader(view_images.loader())
                    .with_h_anchor(HAnchor::STRETCH),
            )
        },
    )
    .with_h_anchor(HAnchor::STRETCH);
    let scroll = ScrollView::new(Box::new(preview))
        .horizontal(false)
        .with_h_anchor(HAnchor::STRETCH)
        .with_v_anchor(VAnchor::STRETCH);
    let column = FlexColumn::new()
        .with_gap(0.0)
        .with_background(editor_bg(&agg_gui::current_visuals()))
        .with_h_anchor(HAnchor::STRETCH)
        .with_v_anchor(VAnchor::STRETCH)
        .add_flex(Box::new(scroll), 1.0);
    Box::new(images.reads(Box::new(column)))
}

/// A one-line notice above the editor (the read-only reason).
struct Banner {
    bounds: Rect,
    children: Vec<Box<dyn Widget>>,
    base: WidgetBase,
    state: AppState,
    text: String,
}

impl Banner {
    fn new(state: AppState, text: String) -> Banner {
        let mut base = WidgetBase::new();
        base.h_anchor = HAnchor::STRETCH;
        Banner {
            bounds: Rect::default(),
            children: Vec::new(),
            base,
            state,
            text,
        }
    }
}

impl Widget for Banner {
    crate::widget_common!("Banner");

    fn layout(&mut self, available: Size) -> Size {
        Size::new(available.width, 28.0)
    }

    fn paint(&mut self, ctx: &mut dyn DrawCtx) {
        let v = ctx.visuals();
        let (w, h) = (self.bounds.width, self.bounds.height);
        let tint = if v.is_dark() {
            agg_gui::Color::rgb(0.33, 0.26, 0.10)
        } else {
            agg_gui::Color::rgb(1.0, 0.93, 0.75)
        };
        fill_rect(ctx, Rect::new(0.0, 0.0, w, h), tint);
        let font = Arc::clone(&self.state.fonts().ui);
        ctx.set_fill_color(v.text_color);
        let icon_w = super::kit::text_left(ctx, &font, 12.0, &fa::LOCK.to_string(), 10.0, h / 2.0);
        super::kit::text_left(ctx, &font, 13.0, &self.text, 10.0 + icon_w + 8.0, h / 2.0);
    }

    fn on_event(&mut self, _event: &Event) -> EventResult {
        EventResult::Ignored
    }
}

/// The empty workspace: "Open a file or folder" and the shortcuts, centred.
struct EmptyHint {
    bounds: Rect,
    children: Vec<Box<dyn Widget>>,
    base: WidgetBase,
    state: AppState,
}

impl EmptyHint {
    fn new(state: AppState) -> EmptyHint {
        let mut base = WidgetBase::new();
        base.h_anchor = HAnchor::STRETCH;
        base.v_anchor = VAnchor::STRETCH;
        EmptyHint {
            bounds: Rect::default(),
            children: Vec::new(),
            base,
            state,
        }
    }
}

impl Widget for EmptyHint {
    crate::widget_common!("EmptyHint");

    fn layout(&mut self, available: Size) -> Size {
        available
    }

    fn paint(&mut self, ctx: &mut dyn DrawCtx) {
        let v = ctx.visuals();
        let (w, h) = (self.bounds.width, self.bounds.height);
        fill_rect(ctx, Rect::new(0.0, 0.0, w, h), editor_bg(&v));
        let font = Arc::clone(&self.state.fonts().ui);
        let cmd = agg_gui::platform::primary_modifier_label();
        let lines = [
            format!("{cmd}+N   New file"),
            format!("{cmd}+O   Open files"),
            format!("{cmd}+Shift+O   Open folder"),
            format!("{cmd}+B   Show or hide the sidebar"),
        ];
        let top = h / 2.0 + 60.0;
        ctx.set_fill_color(v.text_dim);
        text_centered(
            ctx,
            &font,
            40.0,
            &fa::FILE_TEXT_O.to_string(),
            w / 2.0,
            top + 40.0,
        );
        ctx.set_fill_color(v.text_color);
        text_centered(ctx, &font, 20.0, "Open a file or folder", w / 2.0, top);
        ctx.set_fill_color(v.text_dim);
        for (i, line) in lines.iter().enumerate() {
            text_centered(
                ctx,
                &font,
                13.0,
                line,
                w / 2.0,
                top - 36.0 - i as f64 * 22.0,
            );
        }
    }

    fn on_event(&mut self, _event: &Event) -> EventResult {
        EventResult::Ignored
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An editor rebuilt for a document whose language changed must not take over the old
    /// language's highlighting: agg-gui keeps it only for the same highlighter type and revision.
    #[test]
    fn each_language_highlighter_has_its_own_revision() {
        let rust = LanguageHighlighter::new(Language::Rust).revision();
        assert_eq!(rust, LanguageHighlighter::new(Language::Rust).revision());
        assert_ne!(rust, LanguageHighlighter::new(Language::Python).revision());
        assert_ne!(rust, LanguageHighlighter::new(Language::Plain).revision());
    }
}
