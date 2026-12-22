//! What the line under the sidebar's search field says (`folder_search_state.rs`), and its
//! tooltip.
//!
//! The sidebar is narrow and the line is cut at its end, so what matters most comes first: what
//! was found, then whether that is everything there is. When nothing was found and the ignore
//! rules left files out, that comes with it, as it is the likeliest reason and the button that
//! searches them is just above. What was not searched follows by name when it is one kind of
//! thing; otherwise the line has one count of it all and the tooltip the list.

use super::AppState;
use crate::folder_search::{Summary, MAX_MATCHES};

impl AppState {
    /// The line under the search field, and whether it is an error.
    pub fn folder_search_status(&self) -> (String, bool) {
        if !self.folder_search_active() {
            return (String::new(), false);
        }
        let cells = self.folder_search_cells();
        if let Some(error) = &*cells.error.borrow() {
            return (error.clone(), true);
        }
        if self.folder_search_busy() {
            let shown = cells.run.borrow().as_ref().is_some_and(|run| run.shown);
            let (matches, files) = self.found_so_far();
            let text = if shown && matches > 0 {
                format!("Searching... {}", found(matches, files))
            } else {
                "Searching...".to_owned()
            };
            return (text, false);
        }
        self.ended_status()
            .map_or((String::new(), false), |ended| (ended.line, ended.failed))
    }

    /// All there is to say of the search that ended, when the line does not say it all.
    pub fn folder_search_status_details(&self) -> Option<String> {
        if !self.folder_search_active() || self.folder_search_busy() {
            return None;
        }
        self.ended_status()?.details
    }

    fn ended_status(&self) -> Option<Ended> {
        let (summary, failed) = self.folder_search_cells().outcome.get()?;
        let (matches, files) = self.found_so_far();
        Some(ended(matches, files, &summary, failed))
    }

    /// The matches and files the list has.
    fn found_so_far(&self) -> (usize, usize) {
        self.with_search_results(|results| (results.matches, results.files().len()))
    }
}

/// What to say of a search that ended.
struct Ended {
    line: String,
    details: Option<String>,
    failed: bool,
}

fn ended(matches: usize, files: usize, summary: &Summary, failed: bool) -> Ended {
    let mut parts = vec![match (matches, summary.skipped_ignored) {
        (0, 0) => "No results".to_owned(),
        (0, _) => "No results (ignored files not searched)".to_owned(),
        _ => found(matches, files),
    }];
    if failed {
        parts.push("the search stopped before it finished".to_owned());
    }
    if summary.truncated {
        parts.push(format!("first {MAX_MATCHES} matches shown"));
    }
    let too_large = summary.skipped_too_large + summary.unreadable;
    let (partly, linked) = (summary.partly_searched, summary.linked_folders);
    let mut left_out = Vec::new();
    if too_large > 0 {
        let files = counted(too_large, "file", "files");
        left_out.push(format!("{files} too large or unreadable skipped"));
    }
    if partly > 0 {
        let files = counted(partly, "file", "files");
        left_out.push(format!("{files} only partly searched"));
    }
    if linked > 0 {
        let folders = counted(linked, "linked folder", "linked folders");
        left_out.push(format!("{folders} skipped"));
    }
    let whole = [&parts[..], &left_out[..]].concat().join(", ");
    if left_out.len() < 2 {
        return Ended {
            line: whole,
            details: None,
            failed,
        };
    }
    parts.push(format!(
        "{} not fully searched",
        too_large + partly + linked
    ));
    Ended {
        line: parts.join(", "),
        details: Some(whole),
        failed,
    }
}

fn found(matches: usize, files: usize) -> String {
    format!(
        "{} in {}",
        counted(matches, "match", "matches"),
        counted(files, "file", "files")
    )
}

/// `n` of something: "1 file", "3 files".
fn counted(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_kind_of_thing_not_searched_is_named_in_the_line() {
        let of = |summary: Summary| {
            let ended = ended(3, 2, &summary, false);
            assert_eq!(ended.details, None);
            ended.line
        };
        let none = Summary::default();
        assert_eq!(
            of(Summary {
                linked_folders: 1,
                ..none
            }),
            "3 matches in 2 files, 1 linked folder skipped"
        );
        assert_eq!(
            of(Summary {
                partly_searched: 2,
                ..none
            }),
            "3 matches in 2 files, 2 files only partly searched"
        );
        assert_eq!(
            of(Summary {
                skipped_ignored: 9,
                skipped_binary: 4,
                ..none
            }),
            "3 matches in 2 files",
            "no noise beside results"
        );
    }

    #[test]
    fn several_kinds_are_counted_in_the_line_and_listed_in_the_tooltip() {
        let summary = Summary {
            skipped_too_large: 1,
            unreadable: 1,
            partly_searched: 1,
            linked_folders: 2,
            skipped_ignored: 3,
            ..Summary::default()
        };
        let ended = ended(0, 0, &summary, false);
        assert_eq!(
            ended.line,
            "No results (ignored files not searched), 5 not fully searched"
        );
        assert_eq!(
            ended.details.as_deref(),
            Some(
                "No results (ignored files not searched), \
                 2 files too large or unreadable skipped, 1 file only partly searched, \
                 2 linked folders skipped"
            )
        );
    }
}
