//! The text of a new snippet file, and the names of the files the Snippets menu offers
//! (`ui/snippet_menu.rs`).
//!
//! As in VS Code's "Configure Snippets", the snippet file itself is the editor: choosing a file
//! that does not exist yet creates it with [`new_snippet_file_text`] and opens it. The text is
//! all comments around one commented-out example, so the new file holds no snippets and reads
//! without a problem (`SnippetSet::from_files`) until the user uncomments or writes one. The
//! comments describe what Notewell's expansion does (`expand.rs`, `variables.rs`): tab stops
//! give the caret its place but are not yet stepped through with Tab, so they say just that.

use super::{GLOBAL_EXTENSION, LANGUAGE_EXTENSION};

/// The global snippet file the menu offers: VS Code's global kind (`*.code-snippets`), whose
/// snippets apply to every language or to their `scope`.
pub const GLOBAL_SNIPPET_FILE: &str = "global.code-snippets";

/// True for a file name a snippets folder holds: `*.json` or `*.code-snippets`, compared
/// without regard to case.
pub fn is_snippet_file_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(LANGUAGE_EXTENSION) || lower.ends_with(GLOBAL_EXTENSION)
}

/// The snippet file for the VS Code language id `language_id`: `<id>.json`.
pub fn language_snippet_file(language_id: &str) -> String {
    format!("{language_id}{LANGUAGE_EXTENSION}")
}

/// The starting text of the new snippet file `file_name`. A global file (`*.code-snippets`)
/// also explains `scope`; a language file names its language as `language_name` gives it
/// ("Markdown"), else by the id in its name.
pub fn new_snippet_file_text(file_name: &str, language_name: Option<&str>) -> String {
    let global = file_name.to_ascii_lowercase().ends_with(GLOBAL_EXTENSION);
    let title = if global {
        "Snippets for all languages.".to_owned()
    } else {
        let id = file_name
            .get(..file_name.len().saturating_sub(LANGUAGE_EXTENSION.len()))
            .unwrap_or(file_name);
        format!("Snippets for {}.", language_name.unwrap_or(id))
    };
    let mut lines = vec![
        "{".to_owned(),
        format!("\t// {title} Each snippet has a name, a \"prefix\" (what you type), a \"body\""),
        "\t// (what is inserted: a string or a list of lines) and an optional \"description\"."
            .to_owned(),
    ];
    if global {
        lines.push(
            "\t// A snippet here applies to every language, or only to the language ids its"
                .to_owned(),
        );
        lines.push(
            "\t// optional \"scope\" lists, such as \"scope\": \"markdown,plaintext\".".to_owned(),
        );
    }
    lines.extend(
        [
            "\t// Type a prefix and press Tab to insert the snippet it lists.",
            "\t// In a body: $0 is where the caret ends up (else after $1), ${1:label} inserts",
            "\t// label, and variables such as $CURRENT_YEAR, $CURRENT_MONTH, $CURRENT_DATE,",
            "\t// $CURRENT_HOUR, $CURRENT_MINUTE, $TM_FILENAME and $CLIPBOARD are filled in.",
            "\t// Tab stops ($1, $2) are not yet stepped through with Tab.",
            "\t// Save this file and the snippets work at once.",
            "\t//",
            "\t// \"Current date\": {",
            "\t// \t\"prefix\": \"curdate\",",
            "\t// \t\"body\": [\"${CURRENT_MONTH}/${CURRENT_DATE}/${CURRENT_YEAR_SHORT}\"],",
            "\t// \t\"description\": \"Today's date\"",
            "\t// }",
            "}",
            "",
        ]
        .map(str::to_owned),
    );
    lines.join("\n")
}
