//! The web demo's built-in snippet files and its local clock, for `WebPlatform` (`lib.rs`).
//!
//! A browser has no snippets folder, so the demo carries a `markdown.json` and a
//! `plaintext.json` in VS Code's format, each with the "Current Date" snippet (type `curdate`)
//! that inserts today's date as MM/DD/YY, so the feature shows in the demo. The local time is
//! JavaScript's `Date`: the instant and the page's offset from UTC, from which
//! `LocalDateTime::from_unix_seconds` works out the calendar fields as the desktop does.

use notewell_core::snippets::LocalDateTime;

/// The text of both built-in files, as a user's VS Code snippet file reads (comments and all).
const CURRENT_DATE_SNIPPETS: &str = r#"{
	// Built-in snippets of the Notewell web demo. On the desktop, copy your VS Code snippet
	// files into Notewell's snippets folder.
	"Current Date": {
		"prefix": "curdate",
		"body": [
			"${CURRENT_MONTH}/${CURRENT_DATE}/${CURRENT_YEAR_SHORT}"
		],
		"description": "Inserts the current date in MM/DD/YY format"
	}
}
"#;

/// The built-in snippet files, name and text each.
pub fn demo_snippet_files() -> Vec<(String, String)> {
    ["markdown.json", "plaintext.json"]
        .into_iter()
        .map(|name| (name.to_owned(), CURRENT_DATE_SNIPPETS.to_owned()))
        .collect()
}

/// The page's local date and time now; UTC if `Date` reports something out of range.
pub fn local_date_time() -> LocalDateTime {
    let date = js_sys::Date::new_0();
    let unix_seconds = (date.get_time() / 1000.0).floor() as i64;
    // `getTimezoneOffset` is minutes *behind* UTC (480 for UTC-08:00).
    let offset_minutes = -(date.get_timezone_offset().round() as i32);
    LocalDateTime::from_unix_seconds(unix_seconds, offset_minutes)
        .unwrap_or_else(LocalDateTime::utc_now)
}
