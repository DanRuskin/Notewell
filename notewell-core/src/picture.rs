//! The pixels an image viewer tab shows, and the viewer's state, kept with the document
//! (`document/image.rs`) so they survive tab switches and the editor area's rebuilds. No
//! widgets: `ui/image_viewer.rs` draws a [`Picture`] where a [`ViewerState`] says.
//!
//! - [`RasterImage`]: a PNG, JPEG, GIF, WebP, BMP or ICO file (`image_format.rs`). Its bytes are
//!   kept as read until the tab is first shown, then decoded once with agg-gui's
//!   `decode_image_bytes` and dropped, so one decoded copy is all that stays. Decoding waits
//!   for the tab to be shown because it costs: a 6000×4000 PNG took 141–145 ms in a release
//!   build (`tests/image_timing.rs`), a 1920×1200 JPEG 15 ms, about 6 ms per megapixel. A
//!   session restoring several photos therefore decodes only the one in front, and a photo
//!   changing on disk under a tab in the background is decoded when the user looks at it, so
//!   typing in another tab never waits for a decode. The decoded copy is the picture's RGBA,
//!   4 bytes a pixel (96 MB for 6000×4000), in an `Arc` the GPU backend keys its texture on, so
//!   it is uploaded once however often it is painted. agg-gui's decode budget
//!   (`MAX_DECODED_IMAGE_BYTES`: 512 MiB natively, about 11 585 pixels square, and 256 MiB in
//!   the browser, 8192 square) is checked against the size the file's header declares, at
//!   four bytes a pixel whatever the file's colour type, before anything is decoded; a larger
//!   picture is refused with an error the tab shows. An animated GIF shows its first frame,
//!   and only that frame is decoded.
//! - [`SvgPicture`]: the rendering of an SVG document's text (the Rendered view). The text is
//!   parsed once per edit of it (`TextEditState::epoch`) and rasterised at the resolution the
//!   zoom needs: its natural size times the power of two at or above the zoom in screen pixels
//!   (1×, 2×, 4×...), at most [`MAX_SVG_SIDE`] pixels along its longer side, so it stays sharp
//!   when zoomed in without re-rendering at every wheel notch, and an SVG claiming to be a
//!   million pixels wide is drawn small rather than allocated. Files an SVG's `<image>`
//!   names are never read, and its `<text>` draws with Notewell's bundled fonts, the same
//!   natively and in the browser (`fonts::svg_parse_options`).

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use agg_gui::SvgTree;

use crate::image_format::ImageFormat;
use crate::viewer::{ImageView, PictureSize, Viewport};

/// The longest side, in pixels, an SVG is rasterised at (see the module header).
pub const MAX_SVG_SIDE: f64 = 4096.0;

/// Pixels ready to draw: straight-alpha RGBA, top row first, and the picture's own size, which
/// the viewer lays out by (an SVG's pixels may be a multiple of it).
#[derive(Clone, Debug)]
pub struct Picture {
    pub rgba: Arc<Vec<u8>>,
    /// The pixels' width.
    pub width: u32,
    /// The pixels' height.
    pub height: u32,
    /// The picture's size in its own units (a raster's pixels, an SVG's user units).
    pub size: PictureSize,
}

/// The viewer of one tab: how the picture sits, and the viewport it was last laid out in
/// (the keyboard's zoom steps and the status bar's percentage need it between frames).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ViewerState {
    pub view: ImageView,
    pub viewport: Option<Viewport>,
}

impl ViewerState {
    /// The zoom in effect for a picture of `size`, once the viewer has been laid out.
    pub fn zoom(&self, size: PictureSize) -> Option<f64> {
        self.viewport.map(|viewport| self.view.zoom(size, viewport))
    }
}

/// A raster file's pixels, as far as they have got.
enum Pixels {
    /// The file's bytes, not decoded yet.
    Undecoded(Vec<u8>),
    Decoded(Picture),
    /// What went wrong decoding them.
    Failed(String),
}

/// A raster picture file (see the module header).
pub struct RasterImage {
    format: ImageFormat,
    file_len: u64,
    pixels: RefCell<Pixels>,
    pub viewer: ViewerState,
}

impl RasterImage {
    /// The picture in `bytes` (a whole file of `format`), not decoded yet.
    pub fn new(format: ImageFormat, mut bytes: Vec<u8>) -> RasterImage {
        // Read with room for a text it turned out not to be.
        bytes.shrink_to_fit();
        RasterImage {
            format,
            file_len: bytes.len() as u64,
            pixels: RefCell::new(Pixels::Undecoded(bytes)),
            viewer: ViewerState::default(),
        }
    }

    pub fn format(&self) -> ImageFormat {
        self.format
    }

    /// The file's size in bytes.
    pub fn file_len(&self) -> u64 {
        self.file_len
    }

    /// Whether the pixels have been decoded (or failed to).
    pub fn is_decoded(&self) -> bool {
        !matches!(*self.pixels.borrow(), Pixels::Undecoded(_))
    }

    /// The pixels, decoded now if this is the first time they are asked for (the bytes are
    /// then dropped), or why they cannot be shown.
    pub fn picture(&self) -> Result<Picture, String> {
        let mut pixels = self.pixels.borrow_mut();
        if let Pixels::Undecoded(bytes) = &*pixels {
            *pixels = match agg_gui::decode_image_bytes(bytes) {
                Some(decoded) => Pixels::Decoded(Picture {
                    size: PictureSize::new(f64::from(decoded.width), f64::from(decoded.height)),
                    rgba: Arc::new(decoded.rgba),
                    width: decoded.width,
                    height: decoded.height,
                }),
                None => Pixels::Failed(format!(
                    "this {} file could not be decoded (damaged, unsupported, or too large)",
                    self.format.display_name()
                )),
            };
        }
        match &*pixels {
            Pixels::Decoded(picture) => Ok(picture.clone()),
            Pixels::Failed(reason) => Err(reason.clone()),
            Pixels::Undecoded(_) => Err("not decoded".to_owned()),
        }
    }

    /// The picture's size, once decoded.
    pub fn size(&self) -> Option<PictureSize> {
        match &*self.pixels.borrow() {
            Pixels::Decoded(picture) => Some(picture.size),
            _ => None,
        }
    }
}

/// A parsed SVG text: its tree, or why it did not parse.
type Parsed = Result<Rc<SvgTree>, String>;

/// The rendering of an SVG document's text (see the module header).
#[derive(Default)]
pub struct SvgPicture {
    /// The text's parse, with the text epoch it is of.
    parsed: RefCell<Option<(u64, Parsed)>>,
    /// The last raster, with the text epoch and the resolution it was made at.
    raster: RefCell<Option<(u64, u64, Picture)>>,
    pub viewer: ViewerState,
}

impl SvgPicture {
    pub fn new() -> SvgPicture {
        SvgPicture::default()
    }

    /// The tree of `text` (as of `epoch`), parsed when the epoch moved.
    fn tree(&self, text: &str, epoch: u64) -> Parsed {
        let mut parsed = self.parsed.borrow_mut();
        if let Some((at, tree)) = &*parsed {
            if *at == epoch {
                return tree.clone();
            }
        }
        let options = crate::fonts::svg_parse_options();
        let tree = agg_gui::parse_svg(text.as_bytes(), &options)
            .map(Rc::new)
            .map_err(|err| format!("the SVG could not be read: {err}"));
        *parsed = Some((epoch, tree.clone()));
        tree
    }

    /// The SVG's natural size, or why it cannot be shown.
    pub fn size(&self, text: &str, epoch: u64) -> Result<PictureSize, String> {
        let tree = self.tree(text, epoch)?;
        let size = tree.size();
        Ok(PictureSize::new(
            f64::from(size.width()),
            f64::from(size.height()),
        ))
    }

    /// `text` (as of `epoch`) rasterised for `zoom` screen pixels per SVG unit (see the
    /// module header), reusing the last raster when neither moved.
    pub fn picture(&self, text: &str, epoch: u64, zoom: f64) -> Result<Picture, String> {
        let tree = self.tree(text, epoch)?;
        let natural = tree.size();
        let size = PictureSize::new(f64::from(natural.width()), f64::from(natural.height()));
        let resolution = svg_resolution(size, zoom);
        if let Some((at, res, picture)) = &*self.raster.borrow() {
            if *at == epoch && *res == resolution.to_bits() {
                return Ok(picture.clone());
            }
        }
        let width = (size.width * resolution).round().max(1.0) as u32;
        let height = (size.height * resolution).round().max(1.0) as u32;
        let fb = agg_gui::render_svg_tree_to_framebuffer_at_size(&tree, width, height)
            .map_err(|err| format!("the SVG could not be drawn: {err}"))?;
        let mut rgba = fb.pixels_flipped();
        agg_gui::framebuffer::unpremultiply_rgba_inplace(&mut rgba);
        let picture = Picture {
            rgba: Arc::new(rgba),
            width,
            height,
            size,
        };
        *self.raster.borrow_mut() = Some((epoch, resolution.to_bits(), picture.clone()));
        Ok(picture)
    }
}

/// The pixels per SVG unit an SVG of `size` is rasterised at for `zoom` (see the module
/// header): the power of two at or above the zoom, capped so the longer side stays within
/// [`MAX_SVG_SIDE`].
pub fn svg_resolution(size: PictureSize, zoom: f64) -> f64 {
    let zoom = if zoom.is_finite() && zoom > 0.0 {
        zoom
    } else {
        1.0
    };
    let mut resolution = 1.0;
    while resolution < zoom && resolution < 64.0 {
        resolution *= 2.0;
    }
    resolution.min(MAX_SVG_SIDE / size.width.max(size.height))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(w: u32, h: u32) -> Vec<u8> {
        let rgba = [10u8, 20, 30, 128].repeat((w * h) as usize);
        agg_gui::encode_png_rgba_at_density(&rgba, w, h, 1).expect("encodes")
    }

    #[test]
    fn a_raster_decodes_once_when_first_asked() {
        let image = RasterImage::new(ImageFormat::Png, png(3, 2));
        assert!(!image.is_decoded());
        assert_eq!(image.size(), None);
        let picture = image.picture().expect("decodes");
        assert_eq!((picture.width, picture.height), (3, 2));
        assert_eq!(&picture.rgba[..4], &[10, 20, 30, 128]);
        assert!(image.is_decoded());
        let again = image.picture().expect("cached");
        assert!(Arc::ptr_eq(&picture.rgba, &again.rgba), "one decoded copy");
    }

    #[test]
    fn a_damaged_raster_says_so() {
        let mut bytes = png(3, 2);
        bytes.truncate(20);
        let image = RasterImage::new(ImageFormat::Png, bytes);
        let err = image.picture().expect_err("damaged");
        assert!(err.contains("PNG"), "{err}");
        assert!(image.is_decoded(), "not tried again");
    }

    #[test]
    fn an_svg_renders_at_the_zoom_it_needs() {
        let text = "<svg xmlns='http://www.w3.org/2000/svg' width='10' height='5'>\
                    <rect width='10' height='5' fill='#ff0000'/></svg>";
        let svg = SvgPicture::new();
        assert_eq!(svg.size(text, 1), Ok(PictureSize::new(10.0, 5.0)));
        let one = svg.picture(text, 1, 1.0).expect("renders");
        assert_eq!((one.width, one.height), (10, 5));
        assert_eq!(&one.rgba[..4], &[255, 0, 0, 255]);
        let three = svg.picture(text, 1, 3.0).expect("renders");
        assert_eq!(
            (three.width, three.height),
            (40, 20),
            "the next power of two"
        );
        assert_eq!(three.size, PictureSize::new(10.0, 5.0));
        let last = three.rgba.len() - 4;
        assert_eq!(&three.rgba[last..], &[255, 0, 0, 255], "scaled to fill");
        let same = svg.picture(text, 1, 2.5).expect("cached");
        assert!(
            Arc::ptr_eq(&three.rgba, &same.rgba),
            "the same resolution is reused"
        );
    }

    /// An SVG's `<text>` draws with Notewell's own fonts, so it looks the same natively and in
    /// the browser (which has no system fonts to offer), whatever family it asks for.
    #[test]
    fn svg_text_draws_with_the_bundled_fonts() {
        for family in ["sans-serif", "monospace", "A Font Nobody Has"] {
            let text = format!(
                "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"120\" height=\"40\">\
                 <text x=\"4\" y=\"30\" font-size=\"28\" font-family=\"{family}\">Hi</text></svg>"
            );
            let picture = SvgPicture::new().picture(&text, 1, 1.0).expect("renders");
            let inked = picture.rgba.chunks(4).filter(|p| p[3] > 0).count();
            assert!(inked > 50, "{family}: {inked} pixels drawn");
        }
    }

    #[test]
    fn broken_svg_text_says_why() {
        let svg = SvgPicture::new();
        let err = svg.picture("<svg", 1, 1.0).expect_err("not XML");
        assert!(err.contains("SVG"), "{err}");
    }

    #[test]
    fn a_huge_svg_is_rasterised_small() {
        let huge = PictureSize::new(1e6, 10.0);
        assert!(svg_resolution(huge, 1.0) * 1e6 <= MAX_SVG_SIDE);
        assert_eq!(svg_resolution(PictureSize::new(100.0, 100.0), 0.3), 1.0);
        assert_eq!(svg_resolution(PictureSize::new(100.0, 100.0), 4.0), 4.0);
        assert_eq!(
            svg_resolution(PictureSize::new(100.0, 100.0), 1000.0),
            40.96
        );
        assert_eq!(
            svg_resolution(PictureSize::new(100.0, 100.0), f64::NAN),
            1.0
        );
    }
}
