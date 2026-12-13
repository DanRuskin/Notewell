//! What kind of picture a file's bytes are, by their content: which files open in an image
//! viewer tab (`document/image.rs`, `ui/image_viewer.rs`) instead of the text editor, and which
//! text documents are SVG pictures with a Rendered / Source switch. No I/O and no decoding.
//!
//! A file is a raster picture when its first bytes are a format's signature ([`sniff`]), whatever
//! its name says: a photo saved as `notes.txt` opens as the photo, and a text file named
//! `logo.png` opens as text (the editor says the name and the content disagree, from
//! [`picture_extension`]). The extension is only a hint, used where content cannot decide:
//!
//! - the signatures of the formats agg-gui's decoder reads (PNG, JPEG, GIF, WebP, BMP, ICO;
//!   `agg_gui::decode_image_bytes`, so every format here costs nothing more to show). PNG, JPEG,
//!   GIF and WebP have signatures no text starts with. BMP's `BM` and ICO's `00 00 01 00` are
//!   short, so their headers must also be plausible (a known DIB header size; an icon count and
//!   a directory that fits in the file): text never has the NUL bytes those fields hold;
//! - SVG is text (XML), so an SVG file is a text document, editable as such, and whether it is
//!   one is decided by its text: an `<svg` root after any XML declaration, comments and
//!   doctype ([`looks_like_svg`]). Its extension does not matter, so an SVG saved as `.xml` gets
//!   the Rendered view too, and a `.svg` that holds something else is plain text.
//!
//! TGA, TIFF and the other formats agg-gui leaves to its `image-extra-formats` feature are not
//! recognised, so they open as before: as text, read-only when their bytes do not decode.

use std::path::Path;

/// A raster picture format Notewell shows in an image viewer tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ImageFormat {
    Png,
    Jpeg,
    Gif,
    WebP,
    Bmp,
    Ico,
}

impl ImageFormat {
    /// The format's name, for the status bar.
    pub fn display_name(self) -> &'static str {
        match self {
            ImageFormat::Png => "PNG",
            ImageFormat::Jpeg => "JPEG",
            ImageFormat::Gif => "GIF",
            ImageFormat::WebP => "WebP",
            ImageFormat::Bmp => "BMP",
            ImageFormat::Ico => "ICO",
        }
    }
}

/// The extensions of the raster formats (lower case), which [`picture_extension`] reads.
const RASTER_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "jpe", "gif", "webp", "bmp", "ico"];

/// The DIB header sizes a BMP file can have (BITMAPCOREHEADER through BITMAPV5HEADER).
const BMP_DIB_SIZES: &[u32] = &[12, 16, 40, 52, 56, 64, 108, 124];

/// The raster format `bytes` are, by their signature (see the module header); `None` for
/// anything else, text and SVG included.
pub fn sniff(bytes: &[u8]) -> Option<ImageFormat> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some(ImageFormat::Png);
    }
    if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        return Some(ImageFormat::Jpeg);
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return Some(ImageFormat::Gif);
    }
    if bytes.len() >= 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
        return Some(ImageFormat::WebP);
    }
    if is_bmp(bytes) {
        return Some(ImageFormat::Bmp);
    }
    if is_ico(bytes) {
        return Some(ImageFormat::Ico);
    }
    None
}

/// `BM`, then a DIB header of a known size at byte 14.
fn is_bmp(bytes: &[u8]) -> bool {
    bytes.len() >= 26 && bytes.starts_with(b"BM") && BMP_DIB_SIZES.contains(&le_u32(bytes, 14))
}

/// `00 00 01 00`, a count of 1 to 256 images, and the 16-byte directory entries fitting in the
/// file, each with a zero reserved byte.
fn is_ico(bytes: &[u8]) -> bool {
    if bytes.len() < 22 || !bytes.starts_with(&[0, 0, 1, 0]) {
        return false;
    }
    let count = usize::from(u16::from_le_bytes([bytes[4], bytes[5]]));
    (1..=256).contains(&count)
        && bytes.len() >= 6 + 16 * count
        && (0..count).all(|i| bytes[6 + 16 * i + 3] == 0)
}

fn le_u32(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

/// The format `path`'s extension names, when it is a raster picture's (case-insensitive):
/// what the editor compares with [`sniff`]'s answer to say that a `.png` is really text.
pub fn picture_extension(path: &Path) -> Option<&'static str> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    RASTER_EXTENSIONS.iter().copied().find(|e| *e == ext)
}

/// How far into a text [`looks_like_svg`] looks for the root element: past an XML
/// declaration, a licence comment and a doctype, but not through a whole large file.
const SVG_SNIFF_LIMIT: usize = 8 * 1024;

/// Whether `text` is an SVG picture: its first element is `<svg` (or a namespaced `<x:svg`),
/// after an optional BOM, whitespace, XML declaration, processing instructions, comments and
/// doctype (see the module header).
pub fn looks_like_svg(text: &str) -> bool {
    let mut end = text.len().min(SVG_SNIFF_LIMIT);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let mut rest = text[..end].trim_start_matches('\u{feff}');
    loop {
        rest = rest.trim_start();
        if let Some(after) = rest.strip_prefix("<?") {
            let Some(close) = after.find("?>") else {
                return false;
            };
            rest = &after[close + 2..];
        } else if let Some(after) = rest.strip_prefix("<!--") {
            let Some(close) = after.find("-->") else {
                return false;
            };
            rest = &after[close + 3..];
        } else if let Some(after) = rest.strip_prefix("<!") {
            // A doctype, maybe with an internal subset in brackets.
            let Some(close) = doctype_end(after) else {
                return false;
            };
            rest = &after[close..];
        } else {
            return is_svg_start_tag(rest);
        }
    }
}

/// The offset just past the `>` that ends a doctype whose text (after `<!`) is `after`,
/// skipping a bracketed internal subset.
fn doctype_end(after: &str) -> Option<usize> {
    let mut depth = 0usize;
    for (i, c) in after.char_indices() {
        match c {
            '[' => depth += 1,
            ']' => depth = depth.saturating_sub(1),
            '>' if depth == 0 => return Some(i + 1),
            _ => {}
        }
    }
    None
}

/// Whether `rest` starts with an `svg` start tag, `<svg` or `<prefix:svg`, followed by
/// whitespace, `>` or `/`.
fn is_svg_start_tag(rest: &str) -> bool {
    let Some(tag) = rest.strip_prefix('<') else {
        return false;
    };
    let name_end = tag
        .find(|c: char| c.is_whitespace() || c == '>' || c == '/')
        .unwrap_or(tag.len());
    if name_end == tag.len() {
        return false;
    }
    let name = &tag[..name_end];
    let local = name.rsplit_once(':').map_or(name, |(_, local)| local);
    local == "svg"
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png() -> Vec<u8> {
        agg_gui::encode_png_rgba_at_density(&[1, 2, 3, 255], 1, 1, 1).expect("encodes")
    }

    #[test]
    fn signatures_name_the_format() {
        assert_eq!(sniff(&png()), Some(ImageFormat::Png));
        assert_eq!(
            sniff(&[0xff, 0xd8, 0xff, 0xe0, 0, 0x10]),
            Some(ImageFormat::Jpeg)
        );
        assert_eq!(sniff(b"GIF89a\x01\x00\x01\x00"), Some(ImageFormat::Gif));
        assert_eq!(sniff(b"GIF87a\x01\x00\x01\x00"), Some(ImageFormat::Gif));
        assert_eq!(
            sniff(b"RIFF\x24\x00\x00\x00WEBPVP8 "),
            Some(ImageFormat::WebP)
        );
        let mut bmp = b"BM".to_vec();
        bmp.extend_from_slice(&[0; 12]);
        bmp.extend_from_slice(&40u32.to_le_bytes());
        bmp.extend_from_slice(&[0; 8]);
        assert_eq!(sniff(&bmp), Some(ImageFormat::Bmp));
        let mut ico = vec![0, 0, 1, 0, 1, 0];
        ico.extend_from_slice(&[16, 16, 0, 0, 1, 0, 32, 0, 0, 0, 0, 0, 22, 0, 0, 0]);
        assert_eq!(sniff(&ico), Some(ImageFormat::Ico));
    }

    #[test]
    fn text_is_never_a_picture() {
        for text in [
            "",
            "hello",
            "BMW service notes\nBM 40 is the part number\n",
            "GIF is pronounced with a hard g",
            "RIFF and WEBP",
            "<svg xmlns='http://www.w3.org/2000/svg'/>",
            "\u{feff}PNG",
        ] {
            assert_eq!(sniff(text.as_bytes()), None, "{text:?}");
        }
        // A BMP signature with an implausible header, and an ICO count of zero.
        let mut bmp = b"BM".to_vec();
        bmp.extend_from_slice(&[b'x'; 24]);
        assert_eq!(sniff(&bmp), None);
        assert_eq!(sniff(&[0, 0, 1, 0, 0, 0, 0, 0]), None);
    }

    #[test]
    fn the_extension_is_only_a_hint() {
        assert_eq!(picture_extension(Path::new("/a/Photo.JPG")), Some("jpg"));
        assert_eq!(picture_extension(Path::new("/a/logo.png")), Some("png"));
        assert_eq!(
            picture_extension(Path::new("/a/logo.svg")),
            None,
            "SVG is text"
        );
        assert_eq!(picture_extension(Path::new("/a/notes.txt")), None);
        assert_eq!(picture_extension(Path::new("/a/png")), None);
    }

    #[test]
    fn svg_is_known_by_its_root_element() {
        let yes = [
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"4\" height=\"4\"/>",
            "\u{feff}  <svg>\n</svg>",
            "<?xml version=\"1.0\"?>\n<!-- made by hand -->\n<svg width='1'/>",
            "<?xml version='1.0'?><!DOCTYPE svg PUBLIC \"-//W3C//DTD SVG 1.1//EN\" \
             \"http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd\" [ <!ENTITY a \"b\"> ]><svg/>",
            "<svg:svg xmlns:svg=\"http://www.w3.org/2000/svg\"/>",
        ];
        for text in yes {
            assert!(looks_like_svg(text), "{text:?}");
        }
        let no = [
            "",
            "svg",
            "<svgx/>",
            "<html><svg/></html>",
            "<?xml version=\"1.0\"?><project/>",
            "<!-- unclosed comment <svg/>",
            "# Notes about <svg> elements",
            "<svg",
        ];
        for text in no {
            assert!(!looks_like_svg(text), "{text:?}");
        }
    }

    #[test]
    fn svg_sniffing_stops_early_and_on_a_char_boundary() {
        let mut text = "<!-- ".to_owned();
        text.push_str(&"é".repeat(SVG_SNIFF_LIMIT));
        text.push_str(" --><svg/>");
        assert!(!looks_like_svg(&text), "the root is past the limit");
    }
}
