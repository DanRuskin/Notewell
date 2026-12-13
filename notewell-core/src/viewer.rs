//! Where a picture sits in an image viewer tab, as numbers: fit to the tab, zoom around a
//! point, pan, and the keyboard's zoom steps. No widgets and no pixels; the viewer widget
//! (`ui/image_viewer.rs`) lays a picture out with these and the session keeps an [`ImageView`]
//! per tab (`session.rs`), so a restored tab shows the same part of the picture.
//!
//! Coordinates:
//!
//! - **Picture pixels**: from the picture's top-left corner, x right, y down, as the file stores
//!   them (for an SVG, its own user units at its natural size).
//! - **The viewport**: the viewer's box in logical units, origin bottom-left, y up, as agg-gui
//!   lays widgets out. [`Viewport::scale`] is the device pixels per logical unit (2 on a Retina
//!   screen), so that the zoom can be in screen pixels.
//!
//! The zoom is screen (device) pixels per picture pixel: 100% shows each pixel of a photo on
//! one pixel of the screen, as photo viewers do, whatever the display's scaling. An
//! [`ImageView`] either follows the viewport (*fit*: the whole picture, centred, as large as
//! fits but never past 100%, so a small icon is not blown up) or holds a zoom and the picture
//! point at the viewport's centre. Zooming a fitted view makes it explicit, as does panning one
//! whose picture is too long to fit even at [`MIN_ZOOM`]; the `0` key and Ctrl+0 go back to
//! fit.
//!
//! The centre is kept where the picture covers the viewport: along an axis where the picture is
//! larger than the viewport it cannot be dragged past its edge, and along one where it is
//! smaller it is centred. A view restored for a picture that has changed size or a viewport
//! that has is clamped the same way when it is shown, so it never shows empty space by mistake.

use serde::{Deserialize, Serialize};

/// The smallest zoom (1%).
pub const MIN_ZOOM: f64 = 0.01;
/// The largest zoom (6400%).
pub const MAX_ZOOM: f64 = 64.0;
/// The zoom factor of one wheel notch (or one unit of a trackpad's scroll).
pub const WHEEL_FACTOR: f64 = 1.2;

/// The zooms the keyboard steps through (`+` and `-`), so stepping lands on round numbers and
/// passes through 100% exactly.
pub const ZOOM_LADDER: [f64; 22] = [
    0.01,
    0.02,
    0.03,
    0.05,
    0.08,
    0.125,
    0.1875,
    0.25,
    1.0 / 3.0,
    0.5,
    2.0 / 3.0,
    1.0,
    1.5,
    2.0,
    3.0,
    4.0,
    6.0,
    8.0,
    12.0,
    16.0,
    32.0,
    64.0,
];

/// The viewer's box: its logical size and the device pixels per logical unit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Viewport {
    pub width: f64,
    pub height: f64,
    /// Device pixels per logical unit (1.0 on a standard screen).
    pub scale: f64,
}

impl Viewport {
    pub fn new(width: f64, height: f64, scale: f64) -> Viewport {
        let scale = if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            1.0
        };
        Viewport {
            width: width.max(0.0),
            height: height.max(0.0),
            scale,
        }
    }
}

/// A picture's size in its own pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PictureSize {
    pub width: f64,
    pub height: f64,
}

impl PictureSize {
    pub fn new(width: f64, height: f64) -> PictureSize {
        PictureSize {
            width: width.max(1.0),
            height: height.max(1.0),
        }
    }
}

/// Where the picture is drawn in the viewport: logical units, origin bottom-left, y up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlacedRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// How a picture sits in its viewport (see the module header).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ImageView {
    /// Screen pixels per picture pixel; `None` fits the picture to the viewport.
    #[serde(default)]
    pub zoom: Option<f64>,
    /// The picture point (picture pixels) at the viewport's centre; ignored while fitting.
    #[serde(default)]
    pub center: [f64; 2],
}

impl ImageView {
    /// The whole picture, fitted (the default).
    pub fn fit() -> ImageView {
        ImageView::default()
    }

    /// Whether the view follows the viewport.
    pub fn is_fit(&self) -> bool {
        self.zoom.is_none()
    }

    /// The view with anything a corrupt session could hold made harmless: a zoom that is not
    /// a positive number fits, one out of range is clamped, a centre that is not finite is
    /// the origin (then clamped when shown).
    pub fn sanitized(self) -> ImageView {
        let zoom = self
            .zoom
            .filter(|z| z.is_finite() && *z > 0.0)
            .map(|z| z.clamp(MIN_ZOOM, MAX_ZOOM));
        let finite = |v: f64| if v.is_finite() { v } else { 0.0 };
        ImageView {
            zoom,
            center: [finite(self.center[0]), finite(self.center[1])],
        }
    }

    /// The zoom that shows the whole picture in the viewport, never above 100%.
    pub fn fit_zoom(picture: PictureSize, viewport: Viewport) -> f64 {
        let across = viewport.width * viewport.scale / picture.width;
        let down = viewport.height * viewport.scale / picture.height;
        across.min(down).clamp(MIN_ZOOM, 1.0)
    }

    /// The zoom in effect: the held one, or the fitting one.
    pub fn zoom(&self, picture: PictureSize, viewport: Viewport) -> f64 {
        self.zoom
            .unwrap_or_else(|| ImageView::fit_zoom(picture, viewport))
    }

    /// The picture point at the viewport's centre as shown: the picture's centre while
    /// fitting, else the held centre kept where the picture covers the viewport (see the
    /// module header).
    pub fn shown_center(&self, picture: PictureSize, viewport: Viewport) -> [f64; 2] {
        match self.zoom {
            None => [picture.width / 2.0, picture.height / 2.0],
            Some(zoom) => clamp_center(self.center, zoom, picture, viewport),
        }
    }

    /// Logical units per picture pixel at this view.
    fn units_per_pixel(&self, picture: PictureSize, viewport: Viewport) -> f64 {
        self.zoom(picture, viewport) / viewport.scale
    }

    /// Where the picture is drawn. Its corner lands on a whole device pixel, so at 100% and
    /// above each picture pixel covers whole screen pixels.
    pub fn placed(&self, picture: PictureSize, viewport: Viewport) -> PlacedRect {
        let s = self.units_per_pixel(picture, viewport);
        let [cx, cy] = self.shown_center(picture, viewport);
        let snap = |v: f64| (v * viewport.scale).round() / viewport.scale;
        let left = snap(viewport.width / 2.0 - cx * s);
        let top = snap(viewport.height / 2.0 + cy * s);
        let (width, height) = (picture.width * s, picture.height * s);
        PlacedRect {
            x: left,
            y: top - height,
            width,
            height,
        }
    }

    /// The view at `zoom` (clamped) that keeps the picture point under `at` (a viewport
    /// point) where it is.
    pub fn zoomed_to_at(
        &self,
        zoom: f64,
        at: [f64; 2],
        picture: PictureSize,
        viewport: Viewport,
    ) -> ImageView {
        let s0 = self.units_per_pixel(picture, viewport);
        let [c0x, c0y] = self.shown_center(picture, viewport);
        let zoom = if zoom.is_finite() {
            zoom.clamp(MIN_ZOOM, MAX_ZOOM)
        } else {
            self.zoom(picture, viewport)
        };
        let s1 = zoom / viewport.scale;
        let (dx, dy) = (at[0] - viewport.width / 2.0, at[1] - viewport.height / 2.0);
        // The picture point under `at`, then the centre that puts it there at the new zoom.
        let (qx, qy) = (c0x + dx / s0, c0y - dy / s0);
        let center = [qx - dx / s1, qy + dy / s1];
        ImageView {
            zoom: Some(zoom),
            center: clamp_center(center, zoom, picture, viewport),
        }
    }

    /// The view zoomed by `factor` around `at` (a wheel turn over the picture).
    pub fn zoomed_by_at(
        &self,
        factor: f64,
        at: [f64; 2],
        picture: PictureSize,
        viewport: Viewport,
    ) -> ImageView {
        let zoom = self.zoom(picture, viewport) * factor;
        self.zoomed_to_at(zoom, at, picture, viewport)
    }

    /// The view `steps` rungs up (or down, negative) [`ZOOM_LADDER`] from the zoom in effect,
    /// around the viewport's centre (the `+` and `-` keys).
    pub fn stepped(&self, steps: i32, picture: PictureSize, viewport: Viewport) -> ImageView {
        let mut zoom = self.zoom(picture, viewport);
        for _ in 0..steps.unsigned_abs() {
            zoom = if steps > 0 {
                ZOOM_LADDER
                    .iter()
                    .copied()
                    .find(|z| *z > zoom * (1.0 + 1e-9))
                    .unwrap_or(MAX_ZOOM)
            } else {
                ZOOM_LADDER
                    .iter()
                    .rev()
                    .copied()
                    .find(|z| *z < zoom * (1.0 - 1e-9))
                    .unwrap_or(MIN_ZOOM)
            };
        }
        let middle = [viewport.width / 2.0, viewport.height / 2.0];
        self.zoomed_to_at(zoom, middle, picture, viewport)
    }

    /// The view after the pointer dragged the picture by `(dx, dy)` logical units (x right,
    /// y up). A fitted view shows the whole picture, so it does not move, unless the picture
    /// is so long that even [`MIN_ZOOM`] shows it larger than the viewport: then the drag holds
    /// that zoom and pans, so its ends can be reached.
    pub fn panned(&self, dx: f64, dy: f64, picture: PictureSize, viewport: Viewport) -> ImageView {
        let zoom = match self.zoom {
            Some(zoom) => zoom,
            None => {
                let shown = self.placed(picture, viewport);
                let overflows =
                    shown.width > viewport.width + 1e-9 || shown.height > viewport.height + 1e-9;
                if !overflows {
                    return *self;
                }
                ImageView::fit_zoom(picture, viewport)
            }
        };
        let s = zoom / viewport.scale;
        let [cx, cy] = self.shown_center(picture, viewport);
        let center = [cx - dx / s, cy + dy / s];
        ImageView {
            zoom: Some(zoom),
            center: clamp_center(center, zoom, picture, viewport),
        }
    }
}

/// `center` kept where the picture at `zoom` covers the viewport (see the module header).
fn clamp_center(center: [f64; 2], zoom: f64, picture: PictureSize, viewport: Viewport) -> [f64; 2] {
    let s = zoom / viewport.scale;
    let axis = |c: f64, size: f64, room: f64| {
        let half = room / (2.0 * s);
        if size <= 2.0 * half {
            size / 2.0
        } else {
            c.clamp(half, size - half)
        }
    };
    [
        axis(center[0], picture.width, viewport.width),
        axis(center[1], picture.height, viewport.height),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    const EPS: f64 = 1e-9;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
    }

    fn photo() -> PictureSize {
        PictureSize::new(4000.0, 2000.0)
    }

    fn tab() -> Viewport {
        Viewport::new(800.0, 600.0, 1.0)
    }

    #[test]
    fn a_large_picture_fits_inside_the_tab() {
        let view = ImageView::fit();
        assert!(
            close(view.zoom(photo(), tab()), 0.2),
            "limited by the width"
        );
        let r = view.placed(photo(), tab());
        assert!(close(r.width, 800.0) && close(r.height, 400.0));
        assert!(close(r.x, 0.0) && close(r.y, 100.0), "centred: {r:?}");
    }

    #[test]
    fn a_small_picture_is_never_blown_up() {
        let icon = PictureSize::new(32.0, 16.0);
        let view = ImageView::fit();
        assert!(close(view.zoom(icon, tab()), 1.0));
        let r = view.placed(icon, tab());
        assert_eq!((r.x, r.y, r.width, r.height), (384.0, 292.0, 32.0, 16.0));
    }

    #[test]
    fn one_hundred_percent_is_one_screen_pixel_per_picture_pixel() {
        let retina = Viewport::new(800.0, 600.0, 2.0);
        let icon = PictureSize::new(32.0, 16.0);
        let r = ImageView::fit().placed(icon, retina);
        assert!(
            close(r.width, 16.0),
            "32 device pixels are 16 logical units"
        );
        // Fitting a photo on a Retina screen counts device pixels too.
        assert!(close(ImageView::fit_zoom(photo(), retina), 0.4));
    }

    #[test]
    fn zooming_keeps_the_point_under_the_pointer() {
        let view = ImageView::fit();
        // Near the middle, so the zoomed picture still covers the viewport around it.
        let at = [500.0, 350.0];
        let before = view.placed(photo(), tab());
        let picture_point =
            |r: PlacedRect, s: f64| ((at[0] - r.x) / s, (r.y + r.height - at[1]) / s);
        let (px, py) = picture_point(before, 0.2);
        let zoomed = view.zoomed_by_at(2.0, at, photo(), tab());
        assert_eq!(zoomed.zoom, Some(0.4));
        let after = zoomed.placed(photo(), tab());
        let (qx, qy) = picture_point(after, 0.4);
        assert!(close(px, qx) && close(py, qy), "{px},{py} vs {qx},{qy}");
    }

    #[test]
    fn zoom_is_clamped() {
        let at = [400.0, 300.0];
        let huge = ImageView::fit().zoomed_to_at(1e9, at, photo(), tab());
        assert_eq!(huge.zoom, Some(MAX_ZOOM));
        let tiny = ImageView::fit().zoomed_to_at(1e-9, at, photo(), tab());
        assert_eq!(tiny.zoom, Some(MIN_ZOOM));
        let nan = ImageView::fit().zoomed_to_at(f64::NAN, at, photo(), tab());
        assert!(close(nan.zoom.unwrap_or(0.0), 0.2), "NaN keeps the zoom");
    }

    #[test]
    fn panning_moves_with_the_pointer_and_stops_at_the_edges() {
        let view = ImageView::fit().zoomed_to_at(1.0, [400.0, 300.0], photo(), tab());
        assert_eq!(view.center, [2000.0, 1000.0]);
        // Drag right and up by 100: the picture follows, so the centre moves left and down
        // the picture (y down).
        let moved = view.panned(100.0, 100.0, photo(), tab());
        assert_eq!(moved.center, [1900.0, 1100.0]);
        // Far past the corner: the picture's corner stops at the viewport's.
        let far = view.panned(1e6, -1e6, photo(), tab());
        assert_eq!(far.center, [400.0, 300.0]);
        let r = far.placed(photo(), tab());
        assert!(close(r.x, 0.0) && close(r.y + r.height, 600.0), "{r:?}");
    }

    #[test]
    fn a_fitted_view_does_not_pan_and_a_smaller_picture_stays_centred() {
        let fitted = ImageView::fit();
        assert_eq!(fitted.panned(50.0, 50.0, photo(), tab()), fitted);
        let icon = PictureSize::new(32.0, 16.0);
        let held = ImageView::fit().zoomed_to_at(2.0, [0.0, 0.0], icon, tab());
        assert_eq!(
            held.center,
            [16.0, 8.0],
            "64x32 on screen still fits: centred"
        );
        assert_eq!(held.panned(100.0, 0.0, icon, tab()).center, [16.0, 8.0]);
    }

    /// A picture so long that even the smallest zoom shows it wider than the tab still "fits"
    /// at that zoom, and a drag or an arrow key pans it there, so both its ends can be seen.
    #[test]
    fn a_picture_too_long_to_fit_pans_from_its_fitted_view() {
        let strip = PictureSize::new(200_000.0, 50.0);
        let fitted = ImageView::fit();
        assert!(close(fitted.zoom(strip, tab()), MIN_ZOOM));
        let shown = fitted.placed(strip, tab());
        assert!(shown.width > tab().width, "wider than the tab even at 1%");
        let moved = fitted.panned(-500.0, 0.0, strip, tab());
        assert_eq!(moved.zoom, Some(MIN_ZOOM), "the zoom it was at, now held");
        assert!(
            close(moved.center[0], 100_000.0 + 50_000.0),
            "{:?}",
            moved.center
        );
        let right_end = fitted.panned(-1e9, 0.0, strip, tab()).placed(strip, tab());
        assert!(
            (right_end.x + right_end.width - tab().width).abs() <= 1.0,
            "{right_end:?}"
        );
        let left_end = fitted.panned(1e9, 0.0, strip, tab()).placed(strip, tab());
        assert!(left_end.x.abs() <= 1.0, "{left_end:?}");
        // Across the strip, where it fits, it stays centred.
        assert!(close(moved.center[1], 25.0));
    }

    #[test]
    fn the_keyboard_steps_through_round_zooms() {
        let view = ImageView::fit(); // 20%
        let up = view.stepped(1, photo(), tab());
        assert_eq!(up.zoom, Some(0.25));
        let down = view.stepped(-1, photo(), tab());
        assert_eq!(down.zoom, Some(0.1875));
        let at_one = ImageView::fit().zoomed_to_at(1.0, [0.0, 0.0], photo(), tab());
        assert_eq!(at_one.stepped(1, photo(), tab()).zoom, Some(1.5));
        assert_eq!(at_one.stepped(-1, photo(), tab()).zoom, Some(2.0 / 3.0));
        assert_eq!(at_one.stepped(100, photo(), tab()).zoom, Some(MAX_ZOOM));
        assert_eq!(at_one.stepped(-100, photo(), tab()).zoom, Some(MIN_ZOOM));
        // Stepping zooms around the middle of the viewport.
        assert_eq!(at_one.stepped(1, photo(), tab()).center, at_one.center);
    }

    #[test]
    fn placement_lands_on_whole_device_pixels() {
        let odd = Viewport::new(801.0, 601.0, 1.5);
        let view = ImageView::fit().zoomed_to_at(3.0, [123.4, 56.7], photo(), odd);
        let r = view.placed(photo(), odd);
        let on_pixel = |v: f64| ((v * 1.5) - (v * 1.5).round()).abs() < EPS;
        assert!(on_pixel(r.x) && on_pixel(r.y + r.height), "{r:?}");
    }

    #[test]
    fn a_corrupt_saved_view_is_made_harmless() {
        let bad = ImageView {
            zoom: Some(f64::NAN),
            center: [f64::INFINITY, -3.0],
        };
        assert_eq!(
            bad.sanitized(),
            ImageView {
                zoom: None,
                center: [0.0, -3.0]
            }
        );
        let negative = ImageView {
            zoom: Some(-2.0),
            center: [0.0, 0.0],
        };
        assert!(negative.sanitized().is_fit());
        let big = ImageView {
            zoom: Some(1e6),
            center: [0.0, 0.0],
        };
        assert_eq!(big.sanitized().zoom, Some(MAX_ZOOM));
        // A held view whose centre is off the picture shows clamped.
        let off = ImageView {
            zoom: Some(1.0),
            center: [-50.0, 9e9],
        };
        assert_eq!(off.shown_center(photo(), tab()), [400.0, 1700.0]);
    }
}
