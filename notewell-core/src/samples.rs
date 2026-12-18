//! The sample folder of the web demo: Notewell's own sources, compiled in.
//!
//! The browser has no disk, so `notewell-web` shows a [`MemoryPlatform`] seeded with a
//! snapshot of this repository (via `include_str!`, so it is always the sources the demo was
//! built from). The sidebar browses it under [`DEMO_ROOT`] and edits stay in memory. The tests
//! use it too, as a realistic tree.
//!
//! Two small pictures are compiled in for the image viewer: `assets/samples/notewell.svg` (an
//! SVG is text, so it is a sample file like the sources) and `assets/samples/sunset.png`
//! ([`SAMPLE_PICTURES`], a few kilobytes; `tests/sample_pictures.rs` draws it and keeps it
//! small). Other pictures are not compiled in (they would swell the wasm download). The web
//! build publishes
//! every picture the repository tracks beside the page instead, under [`PUBLISHED_SAMPLES`]
//! with the same relative path (`web/vite.config.ts` copies them into `web/public/` for both
//! `bun run dev` and `bun run build`), and [`published_sample_url`] maps a sample path to that
//! url, which `notewell-web` fetches when a Markdown file shows the picture.

use std::path::{Component, Path, PathBuf};

use crate::platform::MemoryPlatform;

/// Where the sample folder sits in the memory tree.
pub const DEMO_ROOT: &str = "/notewell";

/// The folder, relative to the web page, its sample pictures are published in. Keep it in
/// step with `SAMPLES_DIR` in `web/vite.config.ts`.
pub const PUBLISHED_SAMPLES: &str = "samples/";

/// The extensions of the files published as pictures (compared case-insensitively). Keep it
/// in step with `PICTURE_EXTENSIONS` in `web/vite.config.ts`.
pub const PICTURE_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "gif", "svg", "webp", "bmp", "ico"];

/// The sample pictures compiled in as bytes (see the module header): path below [`DEMO_ROOT`]
/// and contents.
pub const SAMPLE_PICTURES: &[(&str, &[u8])] = &[(
    "assets/samples/sunset.png",
    include_bytes!("../../assets/samples/sunset.png"),
)];

/// Every sample file: its path below [`DEMO_ROOT`] and its contents. Add new sources here.
pub const SAMPLE_FILES: &[(&str, &str)] = &[
    (
        "assets/samples/crystal.obj",
        include_str!("../../assets/samples/crystal.obj"),
    ),
    (
        "notewell-core/src/document/preview.rs",
        include_str!("document/preview.rs"),
    ),
    (
        "notewell-core/src/ui/model_viewer.rs",
        include_str!("ui/model_viewer.rs"),
    ),
    ("README.md", include_str!("../../README.md")),
    ("CLAUDE.md", include_str!("../../CLAUDE.md")),
    ("Cargo.toml", include_str!("../../Cargo.toml")),
    (
        ".github/workflows/ci.yml",
        include_str!("../../.github/workflows/ci.yml"),
    ),
    ("web/index.html", include_str!("../../web/index.html")),
    ("web/src/main.ts", include_str!("../../web/src/main.ts")),
    ("notewell-core/Cargo.toml", include_str!("../Cargo.toml")),
    ("notewell-core/src/lib.rs", include_str!("lib.rs")),
    ("notewell-core/src/encoding.rs", include_str!("encoding.rs")),
    (
        "notewell-core/src/fingerprint.rs",
        include_str!("fingerprint.rs"),
    ),
    ("notewell-core/src/language.rs", include_str!("language.rs")),
    ("notewell-core/src/platform.rs", include_str!("platform.rs")),
    (
        "notewell-core/src/platform/dropped.rs",
        include_str!("platform/dropped.rs"),
    ),
    ("notewell-core/src/document.rs", include_str!("document.rs")),
    (
        "notewell-core/src/document/disk.rs",
        include_str!("document/disk.rs"),
    ),
    (
        "notewell-core/src/workspace.rs",
        include_str!("workspace.rs"),
    ),
    ("notewell-core/src/session.rs", include_str!("session.rs")),
    ("notewell-core/src/samples.rs", include_str!("samples.rs")),
    ("notewell-core/src/fonts.rs", include_str!("fonts.rs")),
    ("notewell-core/src/search.rs", include_str!("search.rs")),
    (
        "notewell-core/src/search/anchor.rs",
        include_str!("search/anchor.rs"),
    ),
    ("notewell-core/src/recent.rs", include_str!("recent.rs")),
    (
        "notewell-core/src/disk_watch.rs",
        include_str!("disk_watch.rs"),
    ),
    ("notewell-core/src/web_keys.rs", include_str!("web_keys.rs")),
    ("notewell-core/src/ui/mod.rs", include_str!("ui/mod.rs")),
    ("notewell-core/src/ui/state.rs", include_str!("ui/state.rs")),
    ("notewell-core/src/ui/kit.rs", include_str!("ui/kit.rs")),
    (
        "notewell-core/src/ui/toolbar.rs",
        include_str!("ui/toolbar.rs"),
    ),
    (
        "notewell-core/src/ui/doc_tabs.rs",
        include_str!("ui/doc_tabs.rs"),
    ),
    (
        "notewell-core/src/ui/doc_tabs_menu.rs",
        include_str!("ui/doc_tabs_menu.rs"),
    ),
    (
        "notewell-core/src/ui/folder_tree.rs",
        include_str!("ui/folder_tree.rs"),
    ),
    (
        "notewell-core/src/ui/editor.rs",
        include_str!("ui/editor.rs"),
    ),
    (
        "notewell-core/src/ui/gutter.rs",
        include_str!("ui/gutter.rs"),
    ),
    (
        "notewell-core/src/ui/rendered.rs",
        include_str!("ui/rendered.rs"),
    ),
    (
        "notewell-core/src/ui/status_bar.rs",
        include_str!("ui/status_bar.rs"),
    ),
    (
        "notewell-core/src/ui/confirm.rs",
        include_str!("ui/confirm.rs"),
    ),
    (
        "notewell-core/src/ui/find_bar.rs",
        include_str!("ui/find_bar.rs"),
    ),
    (
        "notewell-core/src/ui/find_state.rs",
        include_str!("ui/find_state.rs"),
    ),
    (
        "notewell-core/src/ui/goto_line.rs",
        include_str!("ui/goto_line.rs"),
    ),
    (
        "notewell-core/src/ui/theme_menu.rs",
        include_str!("ui/theme_menu.rs"),
    ),
    (
        "notewell-core/src/ui/theme_state.rs",
        include_str!("ui/theme_state.rs"),
    ),
    (
        "notewell-core/src/ui/disk_state.rs",
        include_str!("ui/disk_state.rs"),
    ),
    (
        "notewell-core/src/ui/disk_banner.rs",
        include_str!("ui/disk_banner.rs"),
    ),
    (
        "notewell-core/src/ui/disk_sheet.rs",
        include_str!("ui/disk_sheet.rs"),
    ),
    (
        "notewell-core/src/ui/recent_menu.rs",
        include_str!("ui/recent_menu.rs"),
    ),
    ("notewell-core/src/ui/zoom.rs", include_str!("ui/zoom.rs")),
    (
        "notewell-core/src/ui/image_viewer.rs",
        include_str!("ui/image_viewer.rs"),
    ),
    (
        "notewell-core/src/ui/file_drop.rs",
        include_str!("ui/file_drop.rs"),
    ),
    (
        "notewell-core/src/image_format.rs",
        include_str!("image_format.rs"),
    ),
    ("notewell-core/src/viewer.rs", include_str!("viewer.rs")),
    ("notewell-core/src/picture.rs", include_str!("picture.rs")),
    (
        "notewell-core/src/document/image.rs",
        include_str!("document/image.rs"),
    ),
    (
        "assets/samples/notewell.svg",
        include_str!("../../assets/samples/notewell.svg"),
    ),
    (
        "notewell-core/src/ui/doc_images.rs",
        include_str!("ui/doc_images.rs"),
    ),
    (
        "notewell-core/src/ui/image_paths.rs",
        include_str!("ui/image_paths.rs"),
    ),
    (
        "notewell-core/src/highlight/mod.rs",
        include_str!("highlight/mod.rs"),
    ),
    (
        "notewell-core/src/highlight/clike.rs",
        include_str!("highlight/clike.rs"),
    ),
    (
        "notewell-core/src/highlight/clike/specs.rs",
        include_str!("highlight/clike/specs.rs"),
    ),
    (
        "notewell-core/src/highlight/clike/literals.rs",
        include_str!("highlight/clike/literals.rs"),
    ),
    (
        "notewell-core/src/highlight/clike/shell.rs",
        include_str!("highlight/clike/shell.rs"),
    ),
    (
        "notewell-core/src/highlight/keywords.rs",
        include_str!("highlight/keywords.rs"),
    ),
    (
        "notewell-core/src/highlight/markup.rs",
        include_str!("highlight/markup.rs"),
    ),
    (
        "notewell-core/src/highlight/data.rs",
        include_str!("highlight/data.rs"),
    ),
    (
        "notewell-core/src/highlight/state.rs",
        include_str!("highlight/state.rs"),
    ),
];

/// A memory platform holding the sample folder at [`DEMO_ROOT`].
pub fn demo_platform() -> MemoryPlatform {
    let platform = MemoryPlatform::new();
    for (relative, contents) in SAMPLE_FILES {
        platform.insert_file(demo_path(relative), contents.as_bytes());
    }
    for (relative, bytes) in SAMPLE_PICTURES {
        platform.insert_file(demo_path(relative), *bytes);
    }
    platform
}

/// The full memory-tree path of a sample file given its path below [`DEMO_ROOT`].
pub fn demo_path(relative: &str) -> PathBuf {
    PathBuf::from(format!("{DEMO_ROOT}/{relative}"))
}

/// The url, relative to the web page, the sample picture at `path` (a memory-tree path below
/// [`DEMO_ROOT`]) is published at; `None` for a path outside the sample folder, one that
/// climbs out of it, or a file that is not a picture by its extension. Each path segment is
/// percent-encoded except for the characters a url keeps as they are.
pub fn published_sample_url(path: &Path) -> Option<String> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    if !PICTURE_EXTENSIONS.contains(&extension.as_str()) {
        return None;
    }
    let mut components = path.components();
    let root_ok = matches!(components.next(), Some(Component::RootDir))
        && matches!(
            components.next(),
            Some(Component::Normal(first)) if Some(first) == Path::new(DEMO_ROOT).file_name()
        );
    if !root_ok {
        return None;
    }
    let mut segments = Vec::new();
    for component in components {
        match component {
            Component::Normal(part) => segments.push(encode_segment(part.to_str()?)),
            _ => return None,
        }
    }
    (!segments.is_empty()).then(|| format!("{PUBLISHED_SAMPLES}{}", segments.join("/")))
}

/// `segment` with every byte outside the url's unreserved characters as `%XX`.
fn encode_segment(segment: &str) -> String {
    let mut out = String::with_capacity(segment.len());
    for byte in segment.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_pictures_map_to_their_published_url() {
        let url = |p: &str| published_sample_url(Path::new(p));
        assert_eq!(
            url("/notewell/readme_hero.png").as_deref(),
            Some("samples/readme_hero.png")
        );
        assert_eq!(
            url("/notewell/docs/A Pic.PNG").as_deref(),
            Some("samples/docs/A%20Pic.PNG")
        );
        assert_eq!(
            url("/notewell/img/logo.svg").as_deref(),
            Some("samples/img/logo.svg")
        );
    }

    #[test]
    fn other_paths_are_not_published() {
        let url = |p: &str| published_sample_url(Path::new(p));
        assert_eq!(url("/notewell/README.md"), None, "not a picture");
        assert_eq!(url("/elsewhere/a.png"), None, "outside the sample folder");
        assert_eq!(url("/notewell/../a.png"), None, "climbs out");
        assert_eq!(url("notewell/a.png"), None, "not rooted");
        assert_eq!(url("/notewell"), None);
        assert_eq!(url("/notewell/noext"), None);
    }
}
