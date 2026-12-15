//! The VS Code language id of a document, which picks its `<language id>.json` snippet file
//! and matches a global snippet's `scope`.
//!
//! Notewell's [`Language`] is coarser than VS Code's ids (it highlights `.jsx` as JavaScript
//! and `.kt` as Java), so a document whose language is still the one its file name gives is
//! refined by the name (`.jsx` is `javascriptreact`, `Makefile` is `makefile`); a language the
//! user picked by hand in the status bar is taken as it is.

use std::path::Path;

use crate::language::Language;

/// The VS Code language id for a document in `language` whose file is `path` (`None` for a
/// tab with no file). Unknown and plain text files are `plaintext`.
pub fn vscode_language_id(language: Language, path: Option<&Path>) -> &'static str {
    if let Some(path) = path {
        if Language::from_path(path) == language {
            if let Some(id) = refined_by_name(path) {
                return id;
            }
        }
    }
    match language {
        Language::Rust => "rust",
        Language::C => "c",
        Language::Cpp => "cpp",
        Language::CSharp => "csharp",
        Language::Java => "java",
        Language::JavaScript => "javascript",
        Language::TypeScript => "typescript",
        Language::Python => "python",
        Language::Go => "go",
        Language::Toml => "toml",
        Language::Json => "json",
        Language::Yaml => "yaml",
        Language::Shell => "shellscript",
        Language::PowerShell => "powershell",
        Language::Html => "html",
        Language::Xml => "xml",
        Language::Css => "css",
        Language::Sql => "sql",
        Language::Markdown => "markdown",
        Language::Plain => "plaintext",
    }
}

/// VS Code ids finer than Notewell's languages, from the file name.
fn refined_by_name(path: &Path) -> Option<&'static str> {
    let name = path.file_name()?.to_str()?.to_ascii_lowercase();
    match name.as_str() {
        "makefile" | "gnumakefile" => return Some("makefile"),
        "dockerfile" | "containerfile" => return Some("dockerfile"),
        _ => {}
    }
    if name.starts_with("dockerfile.") || name.ends_with(".dockerfile") {
        return Some("dockerfile");
    }
    let (_, extension) = name.rsplit_once('.')?;
    let id = match extension {
        "kt" | "kts" => "kotlin",
        "jsx" => "javascriptreact",
        "tsx" => "typescriptreact",
        "jsonc" => "jsonc",
        "scss" => "scss",
        "less" => "less",
        "ini" => "ini",
        "mk" | "mak" => "makefile",
        _ => return None,
    };
    Some(id)
}
