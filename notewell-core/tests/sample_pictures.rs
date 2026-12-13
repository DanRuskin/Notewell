//! The web demo's sample pictures (`samples.rs`, under `assets/samples/`): Notewell draws them
//! itself, so they are as freely licensed as its sources. `sunset.png` is made by
//! [`sunset_pixels`] (run the ignored `regenerate_sunset_png` to write it again after changing
//! it); `notewell.svg` is written by hand. The tests check that both open in the image viewer
//! from the demo's folder and stay small, since they are compiled into the web demo.

use std::path::PathBuf;

use notewell_core::samples::{demo_path, demo_platform, SAMPLE_PICTURES};
use notewell_core::Workspace;

const SUNSET: (u32, u32) = (160, 120);

/// A sky fading from orange to violet, a sun, and the sea, in a frame with rounded corners;
/// the corners and a round hole in the sky are transparent, so the checkerboard shows.
fn sunset_pixels() -> Vec<u8> {
    let (w, h) = SUNSET;
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    let lerp = |a: f64, b: f64, t: f64| a + (b - a) * t;
    for y in 0..h {
        for x in 0..w {
            let (fx, fy) = (f64::from(x) + 0.5, f64::from(y) + 0.5);
            let t = fy / f64::from(h);
            let horizon = 0.68;
            let mut px = if t < horizon {
                let s = t / horizon;
                [
                    lerp(110.0, 255.0, s),
                    lerp(60.0, 150.0, s),
                    lerp(160.0, 70.0, s),
                ]
            } else {
                let s = (t - horizon) / (1.0 - horizon);
                let ripple = if (y / 3) % 2 == 0 { 12.0 } else { 0.0 };
                [
                    lerp(40.0, 10.0, s) + ripple,
                    lerp(70.0, 30.0, s) + ripple,
                    lerp(120.0, 70.0, s),
                ]
            };
            let sun = ((fx - 80.0).powi(2) + (fy - 72.0).powi(2)).sqrt();
            if sun < 22.0 && t < horizon {
                px = [255.0, 230.0, 120.0];
            }
            // Rounded corners (radius 14) and a hole in the sky: transparent.
            let corner_dx = (14.0 - fx).max(fx - (f64::from(w) - 14.0)).max(0.0);
            let corner_dy = (14.0 - fy).max(fy - (f64::from(h) - 14.0)).max(0.0);
            let outside = corner_dx.hypot(corner_dy) > 14.0;
            let hole = ((fx - 128.0).powi(2) + (fy - 26.0).powi(2)).sqrt() < 12.0;
            let alpha = if outside || hole { 0 } else { 255 };
            rgba.extend_from_slice(&[
                px[0].clamp(0.0, 255.0) as u8,
                px[1].clamp(0.0, 255.0) as u8,
                px[2].clamp(0.0, 255.0) as u8,
                alpha,
            ]);
        }
    }
    rgba
}

fn repo_path(relative: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join(relative)
}

#[test]
#[ignore = "writes assets/samples/sunset.png; run when sunset_pixels changes"]
fn regenerate_sunset_png() {
    let (w, h) = SUNSET;
    let png = agg_gui::encode_png_rgba_at_density(&sunset_pixels(), w, h, 1).expect("encodes");
    std::fs::write(repo_path("assets/samples/sunset.png"), png).expect("writes");
}

#[test]
fn the_committed_sunset_is_what_the_code_draws() {
    let bytes = std::fs::read(repo_path("assets/samples/sunset.png")).expect("committed");
    let decoded = agg_gui::decode_image_bytes(&bytes).expect("decodes");
    assert_eq!((decoded.width, decoded.height), SUNSET);
    assert_eq!(decoded.rgba, sunset_pixels(), "run regenerate_sunset_png");
}

#[test]
fn the_sample_pictures_open_in_the_viewer_and_stay_small() {
    let platform = demo_platform();
    let mut ws = Workspace::new();
    let mut pictures: Vec<&str> = SAMPLE_PICTURES.iter().map(|(path, _)| *path).collect();
    pictures.push("assets/samples/notewell.svg");
    for relative in pictures {
        let failures = ws.open_paths(&platform, &[demo_path(relative)]);
        assert!(failures.is_empty(), "{relative}: {failures:?}");
        let doc = ws.active_document().expect("open");
        assert!(doc.shows_picture(), "{relative}");
        let picture = doc.shown_picture().expect("a picture").expect("shows");
        assert!(picture.width > 0, "{relative}");
    }
    for (path, bytes) in SAMPLE_PICTURES {
        assert!(bytes.len() < 64 * 1024, "{path} is {} bytes", bytes.len());
    }
}
