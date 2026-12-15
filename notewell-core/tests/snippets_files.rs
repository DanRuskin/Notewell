//! User snippets, the file half (`notewell_core::snippets`): VS Code snippet files (JSON with
//! comments and trailing commas) load as they are, a broken file is reported by name and a
//! broken entry is skipped without losing the rest, `<language>.json` files apply to their
//! language and `*.code-snippets` files to every language (or their entries' `scope`),
//! matching by typed prefix, the VS Code language id of a document, and the snippet services
//! of `MemoryPlatform`.

use std::path::{Path, PathBuf};

use notewell_core::snippets::{
    expand, parse_snippet_file, strip_json_comments, vscode_language_id, LocalDateTime,
    SnippetContext, SnippetSet, MIN_TYPED_CHARS,
};
use notewell_core::{Language, MemoryPlatform, Platform};

/// The user's own `markdown.json`, exactly as VS Code keeps it (tabs, `//` comments).
const USER_FILE: &str = "{\n\t// Place your snippets for markdown here. Each snippet is defined under a snippet name and has a prefix, body and \n\t// description. The prefix is what is used to trigger the snippet and the body will be expanded and inserted.\n\t// Example:\n\t// \"Print to console\": {\n\t// \t\"prefix\": \"log\",\n\t// }\n\n\t\"Current Date\": {\n\t\t\"prefix\": \"curdate\",\n\t\t\"body\": [\n\t\t\t\"${CURRENT_MONTH}/${CURRENT_DATE}/${CURRENT_YEAR_SHORT}\"\n\t\t],\n\t\t\"description\": \"Inserts the current date in MM/DD/YYYY format\"\n\t}\n}\n";

fn files(list: &[(&str, &str)]) -> Vec<(String, String)> {
    list.iter()
        .map(|(n, c)| ((*n).to_owned(), (*c).to_owned()))
        .collect()
}

fn context(now: LocalDateTime) -> SnippetContext {
    SnippetContext {
        now,
        file_path: None,
        current_line: String::new(),
        current_word: String::new(),
        line_index: 0,
        clipboard: None,
        random_seed: 1,
    }
}

fn prefixes(set: &SnippetSet, language: &str, typed: &str) -> Vec<String> {
    set.matches(language, typed)
        .into_iter()
        .map(|m| m.prefix)
        .collect()
}

#[test]
fn the_users_file_loads_and_inserts_the_date() {
    let set = SnippetSet::from_files(&files(&[
        ("markdown.json", USER_FILE),
        ("plaintext.json", USER_FILE),
    ]));
    assert!(set.errors().is_empty(), "{:?}", set.errors());
    assert!(set.warnings().is_empty(), "{:?}", set.warnings());
    let found = set.matches("markdown", "curd");
    assert_eq!(found.len(), 1);
    let m = &found[0];
    assert_eq!(m.prefix, "curdate");
    assert_eq!(m.name, "Current Date");
    assert_eq!(
        m.description,
        "Inserts the current date in MM/DD/YYYY format"
    );
    assert_eq!(
        m.body,
        "${CURRENT_MONTH}/${CURRENT_DATE}/${CURRENT_YEAR_SHORT}"
    );
    let now = LocalDateTime::new(2026, 12, 14, 9, 30, 0, -480).expect("valid");
    let expansion = expand(&m.body, &context(now));
    assert_eq!(expansion.text, "12/14/26");
    assert_eq!(expansion.caret, expansion.text.len());
    assert_eq!(set.matches("plaintext", "curdate").len(), 1);
    assert!(set.matches("rust", "curdate").is_empty());
}

#[test]
fn comments_and_trailing_commas_are_stripped_outside_strings() {
    let text = "{ /* block\n comment */ \"a\": \"http://x // not a comment /* nor this */\", // end\n \"b\": [1, 2, ], \"c\": \"\\\"quoted, ]\\\"\", }";
    let stripped = strip_json_comments(text);
    let value: serde_json::Value = serde_json::from_str(&stripped).expect("valid JSON");
    assert_eq!(value["a"], "http://x // not a comment /* nor this */");
    assert_eq!(value["b"], serde_json::json!([1, 2]));
    assert_eq!(value["c"], "\"quoted, ]\"");
    // Lines are kept, so an error's line number still points into the user's file.
    assert_eq!(stripped.lines().count(), text.lines().count());
    // A comma with a comment between it and the closing bracket is trailing too.
    let commented = strip_json_comments("[1, // last\n]");
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&commented).expect("valid"),
        serde_json::json!([1])
    );
    // A byte order mark and an unterminated comment do not panic.
    let _ = strip_json_comments("\u{feff}{}");
    let _ = strip_json_comments("{} /* never closed");
    let _ = strip_json_comments("\"never closed \\");
}

#[test]
fn bodies_in_strings_with_urls_survive() {
    let file = r#"{
        "Link": { "prefix": "lnk", "body": "see http://x.example/a//b", },
    }"#;
    let set = SnippetSet::from_files(&files(&[("markdown.json", file)]));
    let found = set.matches("markdown", "lnk");
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].body, "see http://x.example/a//b");
}

#[test]
fn prefix_arrays_and_body_forms() {
    let file = r#"{
        "Two": { "prefix": ["alpha", "beta"], "body": ["line 1", "line 2"] },
        "One": { "prefix": "gamma", "body": "single", "description": ["a", "b"] }
    }"#;
    let parsed = parse_snippet_file("rust.json", file).expect("parses");
    assert!(parsed.warnings.is_empty());
    assert_eq!(parsed.snippets.len(), 2);
    let set = SnippetSet::from_files(&files(&[("rust.json", file)]));
    assert_eq!(set.matches("rust", "al")[0].body, "line 1\nline 2");
    assert_eq!(set.matches("rust", "be")[0].name, "Two");
    let gamma = &set.matches("rust", "ga")[0];
    assert_eq!(gamma.body, "single");
    assert_eq!(gamma.description, "a\nb");
}

#[test]
fn global_files_apply_everywhere_unless_scoped() {
    let global = r#"{
        "Everywhere": { "prefix": "evx", "body": "e" },
        "Scoped": { "prefix": "evy", "body": "s", "scope": "rust, markdown" },
        "Blank scope": { "prefix": "evz", "body": "b", "scope": "" }
    }"#;
    let set = SnippetSet::from_files(&files(&[("mine.code-snippets", global)]));
    assert_eq!(prefixes(&set, "python", "ev"), vec!["evx", "evz"]);
    assert_eq!(prefixes(&set, "rust", "ev"), vec!["evx", "evy", "evz"]);
    assert_eq!(prefixes(&set, "markdown", "ev"), vec!["evx", "evy", "evz"]);
    // `scope` means nothing in a language file: the file's language decides.
    let lang = r#"{ "Scoped": { "prefix": "sc", "body": "x", "scope": "rust" } }"#;
    let set = SnippetSet::from_files(&files(&[("python.json", lang)]));
    assert_eq!(prefixes(&set, "python", "sc"), vec!["sc"]);
    assert!(prefixes(&set, "rust", "sc").is_empty());
}

#[test]
fn a_malformed_file_is_an_error_naming_it_and_others_still_load() {
    let set = SnippetSet::from_files(&files(&[
        ("broken.json", "{ \"a\": { \"prefix\": \"x\", "),
        ("list.code-snippets", "[1, 2]"),
        ("markdown.json", USER_FILE),
    ]));
    let errors = set.errors();
    assert_eq!(errors.len(), 2, "{errors:?}");
    assert_eq!(errors[0].file_name, "broken.json");
    assert!(!errors[0].message.is_empty());
    assert!(errors[0].to_string().contains("broken.json"));
    assert_eq!(errors[1].file_name, "list.code-snippets");
    assert_eq!(set.matches("markdown", "curdate").len(), 1);
    let err = parse_snippet_file("bad.json", "nonsense").expect_err("not JSON");
    assert_eq!(err.file_name, "bad.json");
}

#[test]
fn a_malformed_entry_is_skipped_with_a_warning() {
    let file = r#"{
        "Good": { "prefix": "good", "body": "g" },
        "No body": { "prefix": "nob" },
        "Bad body": { "prefix": "bab", "body": [1, 2] },
        "Bad prefix": { "prefix": 7, "body": "x" },
        "Not an object": "text",
        "No prefix": { "body": "inserted from a menu in VS Code" }
    }"#;
    let parsed = parse_snippet_file("go.json", file).expect("the file parses");
    let names: Vec<&str> = parsed.snippets.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, vec!["Good"]);
    assert_eq!(parsed.warnings.len(), 4, "{:?}", parsed.warnings);
    assert!(parsed.warnings.iter().all(|w| w.contains("go.json")));
    let set = SnippetSet::from_files(&files(&[("go.json", file)]));
    assert_eq!(set.warnings().len(), 4);
    assert_eq!(prefixes(&set, "go", "go"), vec!["good"]);
}

#[test]
fn empty_files_and_other_names_load_nothing() {
    let set = SnippetSet::from_files(&files(&[
        ("markdown.json", "  \n// only a comment\n"),
        ("notes.txt", "{}"),
        (".json", "{}"),
    ]));
    assert!(set.errors().is_empty());
    assert!(set.snippets().is_empty());
    assert_eq!(set.warnings().len(), 2, "{:?}", set.warnings());
}

#[test]
fn matching_rules() {
    let file = r#"{
        "Date long": { "prefix": "date", "body": "1" },
        "Date": { "prefix": "Date", "body": "2" },
        "Dateline": { "prefix": "dateline", "body": "3" },
        "Data": { "prefix": "data", "body": "4" },
        "Other": { "prefix": "xyz", "body": "5" }
    }"#;
    let set = SnippetSet::from_files(&files(&[("plaintext.json", file)]));
    assert_eq!(MIN_TYPED_CHARS, 2);
    assert!(
        set.matches("plaintext", "d").is_empty(),
        "one letter shows nothing"
    );
    assert!(set.matches("plaintext", "").is_empty());
    // Shortest prefix first (an exact match leads), then by prefix, then by name.
    let found: Vec<(String, String)> = set
        .matches("plaintext", "DA")
        .into_iter()
        .map(|m| (m.prefix, m.name))
        .collect();
    assert_eq!(
        found,
        vec![
            ("data".to_owned(), "Data".to_owned()),
            ("Date".to_owned(), "Date".to_owned()),
            ("date".to_owned(), "Date long".to_owned()),
            ("dateline".to_owned(), "Dateline".to_owned()),
        ]
    );
    assert_eq!(prefixes(&set, "plaintext", "datel"), vec!["dateline"]);
    assert!(set.matches("plaintext", "datelines").is_empty());
    assert!(set.matches("markdown", "da").is_empty(), "other language");
    // A prefix is matched by characters, not bytes.
    let set = SnippetSet::from_files(&files(&[(
        "plaintext.json",
        r#"{ "E": { "prefix": "ééx", "body": "" } }"#,
    )]));
    assert!(set.matches("plaintext", "é").is_empty());
    assert_eq!(prefixes(&set, "plaintext", "ÉÉ"), vec!["ééx"]);
}

#[test]
fn language_and_global_files_combine() {
    let set = SnippetSet::from_files(&files(&[
        ("markdown.json", USER_FILE),
        (
            "all.code-snippets",
            r#"{ "Copyright": { "prefix": "cur", "body": "(c)" } }"#,
        ),
    ]));
    assert_eq!(prefixes(&set, "markdown", "cu"), vec!["cur", "curdate"]);
    assert_eq!(prefixes(&set, "rust", "cu"), vec!["cur"]);
}

#[test]
fn documents_map_to_vscode_language_ids() {
    let id = |name: &str| {
        let path = PathBuf::from(format!("/d/{name}"));
        vscode_language_id(Language::from_path(&path), Some(&path))
    };
    assert_eq!(id("notes.md"), "markdown");
    assert_eq!(id("notes.MARKDOWN"), "markdown");
    assert_eq!(id("notes.txt"), "plaintext");
    assert_eq!(id("LICENSE"), "plaintext");
    assert_eq!(id("noextension"), "plaintext");
    assert_eq!(id("main.rs"), "rust");
    assert_eq!(id("a.c"), "c");
    assert_eq!(id("a.cpp"), "cpp");
    assert_eq!(id("a.cs"), "csharp");
    assert_eq!(id("A.java"), "java");
    assert_eq!(id("a.kt"), "kotlin");
    assert_eq!(id("a.js"), "javascript");
    assert_eq!(id("a.jsx"), "javascriptreact");
    assert_eq!(id("a.ts"), "typescript");
    assert_eq!(id("a.tsx"), "typescriptreact");
    assert_eq!(id("a.py"), "python");
    assert_eq!(id("a.go"), "go");
    assert_eq!(id("Cargo.toml"), "toml");
    assert_eq!(id("a.json"), "json");
    assert_eq!(id("a.jsonc"), "jsonc");
    assert_eq!(id("a.yml"), "yaml");
    assert_eq!(id("a.sh"), "shellscript");
    assert_eq!(id("Makefile"), "makefile");
    assert_eq!(id("Dockerfile"), "dockerfile");
    assert_eq!(id("a.ps1"), "powershell");
    assert_eq!(id("a.html"), "html");
    assert_eq!(id("a.xml"), "xml");
    assert_eq!(id("a.css"), "css");
    assert_eq!(id("a.scss"), "scss");
    assert_eq!(id("a.sql"), "sql");
    // No path (a new tab) and a language picked by hand.
    assert_eq!(vscode_language_id(Language::Plain, None), "plaintext");
    assert_eq!(vscode_language_id(Language::Markdown, None), "markdown");
    let jsx = Path::new("/d/a.jsx");
    assert_eq!(vscode_language_id(Language::Python, Some(jsx)), "python");
    for language in Language::ALL {
        assert!(!vscode_language_id(language, None).is_empty());
    }
}

#[test]
fn the_memory_platform_serves_snippets_and_a_fixed_clock() {
    let p = MemoryPlatform::new();
    assert!(p.snippet_files().is_empty());
    assert_eq!(p.snippets_folder(), None);
    let fixed = LocalDateTime::new(2026, 12, 14, 23, 59, 58, 60).expect("valid");
    p.set_local_date_time(fixed);
    assert_eq!(p.local_date_time(), fixed);
    p.set_snippet_files(files(&[("markdown.json", USER_FILE)]));
    p.set_snippets_folder(Some(PathBuf::from("/config/snippets")));
    assert_eq!(p.snippet_files(), files(&[("markdown.json", USER_FILE)]));
    assert_eq!(p.snippets_folder(), Some(PathBuf::from("/config/snippets")));
    let set = SnippetSet::from_files(&p.snippet_files());
    assert_eq!(set.matches("markdown", "curdate").len(), 1);
}

#[test]
fn an_unset_clock_reads_the_time_in_utc() {
    let p = MemoryPlatform::new();
    let now = p.local_date_time();
    assert_eq!(now.utc_offset_minutes(), 0);
    assert!(now.year() >= 2024, "{now:?}");
}
