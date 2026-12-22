//! Fonts and the Font Awesome code points, installed once at start-up by both shells and the
//! headless tests so all three render identically.
//!
//! UI text is agg-gui's bundled Noto Sans with the standard fallback chain behind it
//! (`agg_gui::fonts::standard_ui_font`: Font Awesome 4.7, then the shortcut symbols), so an
//! icon is its code point drawn as ordinary text ([`fa`]). Code is Cascadia Code (SIL OFL 1.1,
//! `assets/fonts/`) with the same fallbacks. The rich Markdown editor's toolbar takes the bare
//! Font Awesome face ([`Fonts::icons`]).
//!
//! An SVG's `<text>` is drawn with the same two faces ([`svg_parse_options`]), not the
//! system's: the browser offers none, and a picture should look the same everywhere.

use std::sync::{Arc, OnceLock};

use agg_gui::fonts::{
    standard_ui_font, with_standard_fallbacks, FONT_AWESOME_4_7, NOTO_SANS_REGULAR,
};
use agg_gui::text::Font;
use agg_gui::{font_settings, set_device_scale, SvgParseOptions};

static CASCADIA_CODE: &[u8] = include_bytes!("../assets/fonts/CascadiaCode.ttf");

/// Font Awesome 4.7 code points the app uses (checked against the bundled face in the tests).
pub mod fa {
    /// New document (`file-o`).
    pub const FILE_O: char = '\u{f016}';
    /// Open files (`folder-open`).
    pub const FOLDER_OPEN: char = '\u{f07c}';
    /// Open a folder in the sidebar (`sitemap`).
    pub const SITEMAP: char = '\u{f0e8}';
    /// Save (`floppy-o`).
    pub const FLOPPY_O: char = '\u{f0c7}';
    /// Save all (`files-o`).
    pub const FILES_O: char = '\u{f0c5}';
    /// Word wrap (`level-down`, a wrapping arrow).
    pub const LEVEL_DOWN: char = '\u{f149}';
    /// The light theme (`sun-o`): the theme button while light, the menu's Light row.
    pub const SUN_O: char = '\u{f185}';
    /// The dark theme (`moon-o`): the theme button while dark, the menu's Dark row.
    pub const MOON_O: char = '\u{f186}';
    /// Follow the OS theme (`desktop`): the theme menu's System row.
    pub const DESKTOP: char = '\u{f108}';
    /// Close a tab (`times`).
    pub const TIMES: char = '\u{f00d}';
    /// A tab's unsaved mark (`circle`).
    pub const CIRCLE: char = '\u{f111}';
    /// New tab (`plus`).
    pub const PLUS: char = '\u{f067}';
    /// A collapsed folder's chevron (`chevron-right`).
    pub const CHEVRON_RIGHT: char = '\u{f054}';
    /// An expanded folder's chevron (`chevron-down`).
    pub const CHEVRON_DOWN: char = '\u{f078}';
    /// A closed folder in the tree (`folder`).
    pub const FOLDER: char = '\u{f07b}';
    /// An expanded folder in the tree (`folder-open-o`).
    pub const FOLDER_OPEN_O: char = '\u{f115}';
    /// A plain file in the tree (`file-text-o`).
    pub const FILE_TEXT_O: char = '\u{f0f6}';
    /// A source file in the tree (`file-code-o`).
    pub const FILE_CODE_O: char = '\u{f1c9}';
    /// The read-only banner (`lock`).
    pub const LOCK: char = '\u{f023}';
    /// Find (`search`).
    pub const SEARCH: char = '\u{f002}';
    /// The previous match (`arrow-up`).
    pub const ARROW_UP: char = '\u{f062}';
    /// The next match (`arrow-down`).
    pub const ARROW_DOWN: char = '\u{f063}';
    /// The changed-on-disk and deleted-on-disk banners (`exclamation-triangle`).
    pub const EXCLAMATION_TRIANGLE: char = '\u{f071}';
    /// A recent file in the Recent menu (`history`).
    pub const HISTORY: char = '\u{f1da}';
    /// Clear the recent files (`trash-o`).
    pub const TRASH_O: char = '\u{f014}';
    /// A picture file in the sidebar (`file-image-o`).
    pub const FILE_IMAGE_O: char = '\u{f1c5}';
    /// A picture that cannot be shown (`picture-o`).
    pub const PICTURE_O: char = '\u{f03e}';
    /// The toolbar's Snippets menu (`code`, the `</>` sign).
    pub const CODE: char = '\u{f121}';
    /// The Snippets menu's global file, for every language (`globe`).
    pub const GLOBE: char = '\u{f0ac}';

    /// 3D models in the file tree.
    pub const CUBE: char = '\u{f1b2}';

    /// Search the files .gitignore lists too (`eye`).
    pub const EYE: char = '\u{f06e}';

    /// Every code point above, for the coverage test.
    pub const ALL: [char; 31] = [
        EYE,
        CUBE,
        FILE_O,
        FOLDER_OPEN,
        SITEMAP,
        FLOPPY_O,
        FILES_O,
        LEVEL_DOWN,
        SUN_O,
        MOON_O,
        DESKTOP,
        TIMES,
        CIRCLE,
        PLUS,
        CHEVRON_RIGHT,
        CHEVRON_DOWN,
        FOLDER,
        FOLDER_OPEN_O,
        FILE_TEXT_O,
        FILE_CODE_O,
        LOCK,
        SEARCH,
        ARROW_UP,
        ARROW_DOWN,
        EXCLAMATION_TRIANGLE,
        HISTORY,
        TRASH_O,
        FILE_IMAGE_O,
        PICTURE_O,
        CODE,
        GLOBE,
    ];
}

/// The faces the widgets draw with.
#[derive(Clone)]
pub struct Fonts {
    /// Noto Sans with Font Awesome and the shortcut symbols behind it.
    pub ui: Arc<Font>,
    /// Cascadia Code with the same fallbacks, for code and the line numbers.
    pub mono: Arc<Font>,
    /// Font Awesome 4.7 alone (the rich Markdown editor's toolbar icons).
    pub icons: Arc<Font>,
}

/// Install the device scale and the system font, and load the faces. The theme (System, Light
/// or Dark, resolved against the OS) follows the workspace and is installed by
/// `ui::AppState::new`.
pub fn install_theme_and_fonts(device_scale: f64) -> Result<Fonts, &'static str> {
    set_device_scale(device_scale);
    let ui = Arc::new(standard_ui_font());
    let mono = Arc::new(with_standard_fallbacks(Font::from_slice(CASCADIA_CODE)?));
    let icons = Arc::new(Font::from_slice(FONT_AWESOME_4_7)?);
    font_settings::set_system_font(Some(Arc::clone(&ui)));
    Ok(Fonts { ui, mono, icons })
}

/// How Notewell parses an SVG document (`picture.rs`): its `<text>` with Noto Sans and
/// Cascadia Code, Noto Sans standing in for every generic family and for any family the SVG
/// names that is not one of those two, and no file its `<image>` names is read
/// (`SvgParseOptions::without_external_files`: an SVG can come from anywhere, and a path in it
/// could reach a network share). The font database is built once, on the first SVG shown.
pub fn svg_parse_options() -> SvgParseOptions {
    static OPTIONS: OnceLock<SvgParseOptions> = OnceLock::new();
    OPTIONS
        .get_or_init(|| {
            let faces = [NOTO_SANS_REGULAR.to_vec(), CASCADIA_CODE.to_vec()];
            let fontdb = agg_gui::svg_fontdb_from_font_data(faces, Some("Noto Sans"));
            SvgParseOptions::new()
                .with_fontdb(fontdb)
                .without_external_files()
        })
        .clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fonts_cover_the_text_and_icons_the_app_draws() {
        let fonts = install_theme_and_fonts(1.0).expect("bundled fonts load");
        for ch in "Notewell Ln 12, Col 4 UTF-8 CRLF Read-only — … fn main() {}".chars() {
            assert!(fonts.ui.has_glyph(ch), "UI font is missing {ch:?}");
            assert!(fonts.mono.has_glyph(ch), "code font is missing {ch:?}");
        }
        for icon in fa::ALL {
            assert!(
                fonts.ui.has_glyph(icon),
                "icon U+{:04X} missing from the UI chain",
                icon as u32
            );
            assert!(
                fonts.icons.has_glyph(icon),
                "icon U+{:04X} missing from Font Awesome",
                icon as u32
            );
        }
    }

    #[test]
    fn icon_code_points_are_distinct() {
        for (i, a) in fa::ALL.iter().enumerate() {
            for b in &fa::ALL[i + 1..] {
                assert_ne!(a, b);
            }
        }
    }
}
