//! Which language a file is written in, from its name: picks the highlighter (`highlight`) and
//! the name in the status bar, and tells the UI whether a document is Markdown (rendered view).
//!
//! Detection is by well-known file name first (`Cargo.lock`, `Makefile`, `Dockerfile`, …), then
//! by extension, case-insensitively. Anything unknown is [`Language::Plain`].

use std::path::Path;

/// A language Notewell highlights (or [`Language::Plain`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Language {
    Rust,
    C,
    Cpp,
    CSharp,
    Java,
    JavaScript,
    TypeScript,
    Python,
    Go,
    Toml,
    Json,
    Yaml,
    /// sh, bash, zsh, Makefiles and Dockerfiles (close enough: `#` comments, `$VAR`s).
    Shell,
    PowerShell,
    Html,
    Xml,
    Css,
    Sql,
    Markdown,
    #[default]
    Plain,
}

impl Language {
    /// Every language, in the order a status-bar menu lists them.
    pub const ALL: [Language; 20] = [
        Language::Plain,
        Language::C,
        Language::Cpp,
        Language::CSharp,
        Language::Css,
        Language::Go,
        Language::Html,
        Language::Java,
        Language::JavaScript,
        Language::Json,
        Language::Markdown,
        Language::PowerShell,
        Language::Python,
        Language::Rust,
        Language::Shell,
        Language::Sql,
        Language::Toml,
        Language::TypeScript,
        Language::Xml,
        Language::Yaml,
    ];

    /// The language of the file at `path` (only its final component is looked at).
    pub fn from_path(path: &Path) -> Language {
        path.file_name()
            .and_then(|n| n.to_str())
            .map(Language::from_file_name)
            .unwrap_or(Language::Plain)
    }

    /// The language of a file called `name` (no directories).
    pub fn from_file_name(name: &str) -> Language {
        let lower = name.to_ascii_lowercase();
        if let Some(lang) = by_well_known_name(&lower) {
            return lang;
        }
        match lower.rsplit_once('.') {
            Some((stem, ext)) if !stem.is_empty() => by_extension(ext),
            _ => Language::Plain,
        }
    }

    /// The name the status bar shows.
    pub fn display_name(self) -> &'static str {
        match self {
            Language::Rust => "Rust",
            Language::C => "C",
            Language::Cpp => "C++",
            Language::CSharp => "C#",
            Language::Java => "Java",
            Language::JavaScript => "JavaScript",
            Language::TypeScript => "TypeScript",
            Language::Python => "Python",
            Language::Go => "Go",
            Language::Toml => "TOML",
            Language::Json => "JSON",
            Language::Yaml => "YAML",
            Language::Shell => "Shell",
            Language::PowerShell => "PowerShell",
            Language::Html => "HTML",
            Language::Xml => "XML",
            Language::Css => "CSS",
            Language::Sql => "SQL",
            Language::Markdown => "Markdown",
            Language::Plain => "Plain Text",
        }
    }

    /// True for Markdown, which gets the rendered / source / split views.
    pub fn is_markdown(self) -> bool {
        self == Language::Markdown
    }
}

/// Files recognised by their whole (lower-cased) name.
fn by_well_known_name(lower: &str) -> Option<Language> {
    let lang = match lower {
        "cargo.lock" | "pipfile" | "poetry.lock" | ".editorconfig" => Language::Toml,
        "makefile" | "gnumakefile" | "dockerfile" | "containerfile" | ".bashrc" | ".zshrc"
        | ".profile" | ".bash_profile" | ".env" | "pkgbuild" => Language::Shell,
        ".gitignore" | ".gitattributes" | ".dockerignore" | "license" | "licence" => {
            Language::Plain
        }
        ".babelrc" | ".eslintrc" | ".prettierrc" | "composer.lock" => Language::Json,
        "readme" => Language::Markdown,
        _ => {
            if lower.starts_with("dockerfile.") || lower.ends_with(".dockerfile") {
                Language::Shell
            } else {
                return None;
            }
        }
    };
    Some(lang)
}

/// Files recognised by their (lower-cased) extension.
fn by_extension(ext: &str) -> Language {
    match ext {
        "rs" => Language::Rust,
        "c" | "h" => Language::C,
        "cpp" | "cc" | "cxx" | "c++" | "hpp" | "hh" | "hxx" | "inl" | "ino" => Language::Cpp,
        "cs" | "csx" => Language::CSharp,
        "java" | "kt" | "kts" => Language::Java,
        "js" | "mjs" | "cjs" | "jsx" => Language::JavaScript,
        "ts" | "mts" | "cts" | "tsx" => Language::TypeScript,
        "py" | "pyw" | "pyi" => Language::Python,
        "go" => Language::Go,
        "toml" | "ini" | "cfg" => Language::Toml,
        // VS Code's global snippet files are JSON with comments.
        "json" | "jsonc" | "json5" | "geojson" | "webmanifest" | "code-snippets" => Language::Json,
        "yaml" | "yml" => Language::Yaml,
        "sh" | "bash" | "zsh" | "ksh" | "fish" | "mk" | "mak" => Language::Shell,
        "ps1" | "psm1" | "psd1" => Language::PowerShell,
        "html" | "htm" | "xhtml" | "vue" | "svelte" => Language::Html,
        "xml" | "svg" | "xaml" | "csproj" | "vcxproj" | "props" | "targets" | "plist" | "resx"
        | "xsd" | "xsl" | "xslt" | "rss" | "atom" => Language::Xml,
        "css" | "scss" | "less" => Language::Css,
        "sql" => Language::Sql,
        "md" | "markdown" | "mdx" | "mkd" | "mdown" => Language::Markdown,
        _ => Language::Plain,
    }
}
