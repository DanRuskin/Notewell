//! The keys Notewell's web build takes from the browser. `notewell-web` calls
//! [`claim_web_keys`] at start, before agg-gui's web keyboard bridge goes in; the bridge then
//! forwards each claimed keydown to Notewell and cancels the browser's own action for it with
//! `preventDefault()`. Without a claim both run: Ctrl+F opens Notewell's find bar and the
//! browser's, and the browser's takes the keyboard; F3 opens or steps the browser's page search.
//!
//! The lists follow `ui::handle_shortcut` (the module header of [`crate::ui`] lists the
//! shortcuts): `tests/web_keys.rs` drives every key through it and fails on a shortcut that
//! is neither claimed here nor in [`LEFT_TO_THE_BROWSER`]. A claim only cancels: a browser that
//! reserves a chord for itself never hands the page its keydown, so the claims of Ctrl+N,
//! Ctrl+W, Ctrl+Tab and Ctrl+PageUp / PageDown take effect only where the browser lets the page
//! have them (an installed app window, full screen, and the browsers that do not reserve them).
//! In a browser tab Ctrl+N still opens a browser window, Ctrl+W closes the browser tab and
//! Ctrl+Tab switches browser tabs; claiming them there costs nothing, and the toolbar and a
//! click on a tab do what they do. Native builds have no browser, so the claims change nothing
//! there.

use agg_gui::Key;

/// Ctrl/Cmd+key shortcuts (with or without Shift) Notewell handles whose browser action would
/// also run: S save (the browser's Save Page As; Shift+S save as), O open (Open File; Shift+O
/// open folder), N new tab, W close tab, B sidebar (bookmarks), F find (the browser's find
/// bar; Shift+F searches the sidebar's files), H replace (history; Cmd+Option+F on macOS, see [`LEFT_TO_THE_BROWSER`]), G go to line
/// (find next), `=` / `+` zoom in, `-` / `_` zoom out and 0 reset (the page zoom).
pub const WEB_CLAIMED_SHORTCUTS: [char; 13] = [
    's', 'o', 'n', 'w', 'b', 'f', 'h', 'g', '=', '+', '-', '_', '0',
];

/// Ctrl/Cmd chords of named keys (with or without Shift): PageDown / PageUp and Tab switch
/// Notewell's tabs (the browser's tab switching).
pub const WEB_CLAIMED_KEY_CHORDS: [Key; 3] = [Key::PageDown, Key::PageUp, Key::Tab];

/// Keys without Ctrl/Cmd (with or without Shift): F3 / Shift+F3 find the next / previous match
/// (the browser's page search).
pub const WEB_CLAIMED_KEYS: [Key; 1] = [Key::F(3)];

/// A Notewell shortcut the web build leaves with the browser, and why.
#[derive(Clone, Debug, PartialEq)]
pub struct LeftKey {
    pub key: Key,
    /// With Ctrl/Cmd.
    pub command: bool,
    pub shift: bool,
    pub why: &'static str,
}

/// The Notewell shortcuts the browser keeps. Besides these, no Alt combination is claimed
/// (agg-gui never cancels one): Ctrl+Alt is how AltGr types characters on Windows, and Alt
/// chords are the browser's menus and history. So Alt+Ctrl/Cmd+S (save all) and Cmd+Option+F
/// (replace, on macOS) also run any browser action bound to them.
pub const LEFT_TO_THE_BROWSER: [LeftKey; 3] = [
    LeftKey {
        key: Key::Char('t'),
        command: true,
        shift: true,
        why: "Ctrl+Shift+T (reopen the last closed tab) is reserved by browsers to reopen their \
              own tabs, and a claim of T would also cancel the browser's Ctrl+T new tab, which \
              Notewell does not use",
    },
    LeftKey {
        key: Key::F(6),
        command: false,
        shift: false,
        why: "F6 is the keyboard's way from the page to the browser's address bar; Notewell \
              moves its own focus too, and taking F6 would trap keyboard users in the page",
    },
    LeftKey {
        key: Key::F(6),
        command: false,
        shift: true,
        why: "Shift+F6, as F6, moves the browser's focus between the page and its toolbars",
    },
];

/// Claim [`WEB_CLAIMED_SHORTCUTS`], [`WEB_CLAIMED_KEY_CHORDS`] and [`WEB_CLAIMED_KEYS`] in
/// agg-gui's web key policy.
pub fn claim_web_keys() {
    for c in WEB_CLAIMED_SHORTCUTS {
        agg_gui::claim_web_shortcut(c);
    }
    for key in WEB_CLAIMED_KEY_CHORDS {
        agg_gui::claim_web_key_chord(key);
    }
    for key in WEB_CLAIMED_KEYS {
        agg_gui::claim_web_key(key);
    }
}
