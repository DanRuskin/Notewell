//! Wall-clock and memory check of what a picture's tab costs (ignored by default, since it
//! times rather than asserts): opening a large picture (read and fingerprint, no decode), the
//! decode the first time its tab is shown (agg-gui's `decode_image_bytes`, through
//! `Document::shown_picture`), and the process's working set before opening, after opening
//! and after the decode, so the one decoded copy a tab keeps (`picture.rs`) can be read off.
//!
//! By default a 6000×4000 PNG of photo-like noise is generated and opened from a
//! `MemoryPlatform`; `NOTEWELL_BENCH_IMAGE=path` opens a real file instead (a camera JPEG, say).
//! The file's own bytes sit in the platform before the first reading, so the deltas are the
//! tab's. The raw decode is then timed three more times.
//!
//! `cargo test -p notewell-core --release --test image_timing -- --ignored --nocapture`

use std::path::PathBuf;
use std::time::Instant;

use notewell_core::fingerprint::Fingerprint;
use notewell_core::{MemoryPlatform, Workspace};

/// Photo-like RGBA: smooth gradients with a little noise, so the PNG does not compress to
/// nothing as a flat picture would.
fn photo_like(width: u32, height: u32) -> Vec<u8> {
    let mut rgba = Vec::with_capacity(width as usize * height as usize * 4);
    let mut seed: u32 = 0x1234_5678;
    for y in 0..height {
        for x in 0..width {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let noise = seed & 0x0f;
            let r = (x * 255 / width + noise) as u8;
            let g = (y * 255 / height + noise) as u8;
            let b = ((x + y) * 255 / (width + height) + noise) as u8;
            rgba.extend_from_slice(&[r, g, b, 255]);
        }
    }
    rgba
}

/// The process's working set in MB, as the OS reports it.
fn working_set_mb() -> Option<f64> {
    let mb = |bytes: f64| bytes / (1024.0 * 1024.0);
    if cfg!(windows) {
        let script = format!("(Get-Process -Id {}).WorkingSet64", std::process::id());
        let out = std::process::Command::new("powershell")
            .args(["-NoProfile", "-Command", &script])
            .output()
            .ok()?;
        let text = String::from_utf8(out.stdout).ok()?;
        Some(mb(text.trim().parse::<f64>().ok()?))
    } else {
        let status = std::fs::read_to_string("/proc/self/status").ok()?;
        let rss = status
            .lines()
            .find(|l| l.starts_with("VmRSS:"))?
            .split_whitespace()
            .nth(1)?
            .parse::<f64>()
            .ok()?;
        Some(mb(rss * 1024.0))
    }
}

fn report_memory(label: &str) {
    match working_set_mb() {
        Some(mb) => println!("working set {label}: {mb:.0} MB"),
        None => println!("working set {label}: unknown"),
    }
}

#[test]
#[ignore = "timing report; run with --ignored --nocapture"]
fn image_tab_report() {
    let (name, bytes) = match std::env::var("NOTEWELL_BENCH_IMAGE") {
        Ok(path) => {
            let bytes = std::fs::read(&path).expect("reads NOTEWELL_BENCH_IMAGE");
            (path, bytes)
        }
        Err(_) => {
            let (w, h) = (6000, 4000);
            let started = Instant::now();
            let png =
                agg_gui::encode_png_rgba_at_density(&photo_like(w, h), w, h, 1).expect("encodes");
            println!("generated a {w}x{h} PNG in {:?}", started.elapsed());
            (format!("generated {w}x{h} PNG"), png)
        }
    };
    println!("{name}: {:.1} MB on disk", bytes.len() as f64 / 1e6);
    let started = Instant::now();
    let fingerprint = Fingerprint::of(&bytes);
    println!(
        "fingerprint: {:?} ({} bytes)",
        started.elapsed(),
        fingerprint.len
    );

    let platform = MemoryPlatform::new().with_file("/bench/picture", bytes.clone());
    report_memory("before opening");
    let mut ws = Workspace::new();
    let started = Instant::now();
    let failures = ws.open_paths(&platform, &[PathBuf::from("/bench/picture")]);
    assert!(failures.is_empty(), "{failures:?}");
    println!(
        "open (read, fingerprint, no decode): {:?}",
        started.elapsed()
    );
    report_memory("after opening");
    let started = Instant::now();
    let picture = {
        let doc = ws.active_document().expect("open");
        assert!(doc.is_image(), "opens as a picture");
        doc.shown_picture().expect("a picture").expect("decodes")
    };
    println!(
        "first show (decode): {:?} -> {}x{}, {:.1} MB of RGBA",
        started.elapsed(),
        picture.width,
        picture.height,
        picture.rgba.len() as f64 / (1024.0 * 1024.0)
    );
    drop(picture);
    report_memory("after the decode");

    for run in 0..3 {
        let started = Instant::now();
        let image = agg_gui::decode_image_bytes(&bytes).expect("decodes");
        println!(
            "decode {run}: {:?} -> {}x{}",
            started.elapsed(),
            image.width,
            image.height
        );
    }
}
