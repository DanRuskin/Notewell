//! The half of [`Document`] for pictures: a document whose file is a raster picture is an
//! image viewer tab, and a text document that is an SVG has a rendering beside its text.
//! Split out of `document.rs` (800-line cap); the fields it reads live there.
//!
//! **A raster picture** (`image_format::sniff` recognises the file's bytes, whatever its name)
//! opens as a document with no text and a [`RasterImage`]. It is read-only, with a reason that
//! says why, so every path that would write it refuses: a plain save (`Document::save`), Save
//! As (`Document::save_as`, refused before its dialog by `Workspace::save_at`), a
//! replacement or the rendered Markdown view writing back. Its text never changes, so it is
//! never dirty and closing it never asks; following its file on disk is a reload of the new
//! bytes, which may turn it into a text document (a file overwritten with text) or a text
//! document into a picture. A reload keeps the viewer's zoom and pan.
//!
//! **An SVG** (`image_format::looks_like_svg` of the text as loaded or reloaded) is an ordinary
//! text document, edited and saved as text: an unedited save writes its bytes back exactly,
//! and an edited one is saved as any edited text file is, so a file mixing LF and CRLF comes
//! back with the document's one line ending (`document/saved.rs`). It also has an [`SvgPicture`], which the Rendered view shows; the document's view
//! switch (`markdown_view`, shared with Markdown) picks Rendered or Source. A Markdown file
//! is never an SVG: it has its own Rendered view.

use super::{Document, Preview};
use crate::image_format;
use crate::picture::{Picture, RasterImage, SvgPicture, ViewerState};
use crate::viewer::PictureSize;

/// Why a picture's tab is read-only (the status bar and a refused save say it).
pub const PICTURE_READ_ONLY_REASON: &str =
    "this is a picture: Notewell shows pictures and never writes them";

impl Document {
    /// Give a text document its SVG rendering when its text is an SVG, and take it away when
    /// not (after loading or reloading the text). A rendering kept keeps its viewer.
    pub(super) fn detect_svg(&mut self) {
        // A Markdown file keeps its own Rendered view, even one that starts with an `<svg>`.
        let is_svg =
            !self.language.is_markdown() && image_format::looks_like_svg(&self.edit.borrow().text);
        match (is_svg, self.svg.is_some()) {
            (true, false) => self.svg = Some(Box::new(SvgPicture::new())),
            (false, true) => self.svg = None,
            _ => {}
        }
    }

    /// True for a raster picture's tab (an image viewer, no text).
    pub fn is_image(&self) -> bool {
        self.image().is_some()
    }

    /// The raster picture, for a picture's tab.
    pub fn image(&self) -> Option<&RasterImage> {
        match self.media.as_ref()? {
            Preview::Image(image) => Some(image),
            _ => None,
        }
    }

    /// True for a text document that is an SVG (it has a Rendered view).
    pub fn is_svg(&self) -> bool {
        self.svg.is_some()
    }

    /// The SVG rendering, for an SVG document.
    pub fn svg(&self) -> Option<&SvgPicture> {
        self.svg.as_deref()
    }

    /// Whether the tab shows a picture: a raster's, or an SVG's outside its Source view.
    pub fn shows_picture(&self) -> bool {
        self.image().is_some()
            || (self.svg.is_some() && self.markdown_view != super::MarkdownView::Source)
    }

    /// The picture's size in its own units: a raster's once decoded, an SVG's once its text
    /// parses.
    pub fn picture_size(&self) -> Option<PictureSize> {
        if let Some(image) = self.image() {
            return image.size();
        }
        let svg = self.svg.as_ref()?;
        let st = self.edit.borrow();
        svg.size(&st.text, st.epoch).ok()
    }

    /// The pixels the viewer shows now, decoded or rendered if they are not yet (`picture.rs`),
    /// or why there are none; `None` for a document that is not a picture.
    pub fn shown_picture(&self) -> Option<Result<Picture, String>> {
        if let Some(image) = self.image() {
            return Some(image.picture());
        }
        let svg = self.svg.as_ref()?;
        let st = self.edit.borrow();
        let zoom = match (svg.size(&st.text, st.epoch), svg.viewer.viewport) {
            (Ok(size), Some(viewport)) => svg.viewer.view.zoom(size, viewport),
            _ => 1.0,
        };
        Some(svg.picture(&st.text, st.epoch, zoom))
    }

    /// The viewer's state, for a picture or an SVG.
    pub fn viewer(&self) -> Option<&ViewerState> {
        match (self.image(), &self.svg) {
            (Some(image), _) => Some(&image.viewer),
            (None, Some(svg)) => Some(&svg.viewer),
            (None, None) => None,
        }
    }

    /// The viewer's state to change, for a picture or an SVG.
    pub fn viewer_mut(&mut self) -> Option<&mut ViewerState> {
        match &mut self.media {
            Some(Preview::Image(image)) => Some(&mut image.viewer),
            _ => self.svg.as_mut().map(|svg| &mut svg.viewer),
        }
    }
}
