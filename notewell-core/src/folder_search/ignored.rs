//! Which files git ignores, for the search across a folder (`folder_search.rs`).
//!
//! The rules are a chain of [`Level`]s, one per ignore file, the deepest folder's first. The
//! first level with a pattern matching a path decides (its last matching pattern, which the
//! `ignore` crate's matcher finds), so a nested `.gitignore` overrides the ones above it and
//! `.git/info/exclude` comes last. An ignored folder is not walked, so nothing in it can be
//! taken back in, as in git.
//!
//! Rules end at a repository's top: a folder holding `.git` (a folder, or the file a submodule or
//! worktree has) starts a new chain, and the ones above the search's root reach up to the first
//! such folder ([`above`]). Outside a repository only the `.gitignore` files from the root down
//! apply. The root itself is searched even when the repository ignores it: the user opened it.
//! The user's global excludes file (`core.excludesFile`) is not read.
//!
//! Case is ignored on Windows and macOS, where git sets `core.ignorecase` for a new repository.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use ignore::gitignore::{Gitignore, GitignoreBuilder};
use ignore::Match;

use super::{FileRead, SearchEntry, SearchFiles, MAX_FILE_BYTES};
use crate::platform::HIDDEN_NAME;

const GITIGNORE: &str = ".gitignore";

/// One ignore file's rules.
pub(super) struct Level {
    matcher: Gitignore,
    /// The length of the part of a path (see [`above`]) up to the folder the rules are
    /// relative to, its `/` included.
    base: usize,
    /// The rules asked when these say nothing.
    parent: Rules,
}

/// A chain of ignore files; `None` ignores nothing.
pub(super) type Rules = Option<Arc<Level>>;

/// Whether `rules` ignore the file or folder at `path`.
pub(super) fn is_ignored(rules: &Rules, path: &str, is_dir: bool) -> bool {
    let mut next = rules;
    while let Some(level) = next {
        match level.matcher.matched(&path[level.base..], is_dir) {
            Match::Ignore(_) => return true,
            Match::Whitelist(_) => return false,
            Match::None => next = &level.parent,
        }
    }
    false
}

/// The rules of the repository around `root` from the folders above it, and `root`'s path from
/// the repository's top, `/`-separated: the paths the rules see all start from there. Both are
/// empty when `root` is a repository's top or in none.
pub(super) fn above(files: &dyn SearchFiles, root: &Path) -> (Rules, String) {
    if is_top(files, root) {
        return (None, String::new());
    }
    let top = root
        .ancestors()
        .skip(1)
        .filter(|dir| !dir.as_os_str().is_empty())
        .find(|dir| is_top(files, dir));
    let Some((top, below)) = top.and_then(|top| Some((top, root.strip_prefix(top).ok()?))) else {
        return (None, String::new());
    };
    let mut rules = excludes(files, top, 0);
    let mut dir = top.to_path_buf();
    let mut path = String::new();
    for name in below.components() {
        let base = if path.is_empty() { 0 } else { path.len() + 1 };
        rules = with_file(files, rules, &dir.join(GITIGNORE), base);
        if base > 0 {
            path.push('/');
        }
        path.push_str(&name.as_os_str().to_string_lossy());
        dir.push(name);
    }
    (rules, path)
}

/// The rules inside the folder `dir`, which holds `entries`, where `rules` apply to the folder
/// itself. `base` is the length of its path as the rules see it, with its `/`.
pub(super) fn inside(
    files: &dyn SearchFiles,
    rules: Rules,
    dir: &Path,
    base: usize,
    entries: &[SearchEntry],
) -> Rules {
    let has = |name: &str| entries.iter().any(|e| e.name == name);
    let rules = if has(HIDDEN_NAME) {
        excludes(files, dir, base)
    } else {
        rules
    };
    if has(GITIGNORE) {
        with_file(files, rules, &dir.join(GITIGNORE), base)
    } else {
        rules
    }
}

/// Whether `dir` is the top of a repository.
fn is_top(files: &dyn SearchFiles, dir: &Path) -> bool {
    let git = dir.join(HIDDEN_NAME);
    files.list_dir(&git).is_ok() || read_text(files, &git).is_some()
}

/// The rules of `info/exclude` for the repository whose top is `top`. In a submodule or a
/// worktree `.git` is a file naming the git folder, and a worktree's git folder names in turn
/// (`commondir`) the main one, which holds the excludes.
fn excludes(files: &dyn SearchFiles, top: &Path, base: usize) -> Rules {
    let mut git: PathBuf = top.join(HIDDEN_NAME);
    if let Some(text) = read_text(files, &git) {
        git = top.join(text.trim().strip_prefix("gitdir:")?.trim());
        if let Some(common) = read_text(files, &git.join("commondir")) {
            git = git.join(common.trim());
        }
    }
    with_file(files, None, &git.join("info").join("exclude"), base)
}

/// `rules` under those of the ignore file at `file`; unchanged when it cannot be read or holds
/// no rule. A line that is not a valid pattern is skipped.
fn with_file(files: &dyn SearchFiles, rules: Rules, file: &Path, base: usize) -> Rules {
    let Some(text) = read_text(files, file) else {
        return rules;
    };
    let mut builder = GitignoreBuilder::new("");
    let ignore_case = cfg!(any(windows, target_os = "macos"));
    if builder.case_insensitive(ignore_case).is_err() {
        return rules;
    }
    for line in text.trim_start_matches('\u{feff}').split('\n') {
        // An invalid pattern matches nothing in git either.
        let _ = builder.add_line(None, line.strip_suffix('\r').unwrap_or(line));
    }
    match builder.build() {
        Ok(matcher) if !matcher.is_empty() => Some(Arc::new(Level {
            matcher,
            base,
            parent: rules,
        })),
        _ => rules,
    }
}

fn read_text(files: &dyn SearchFiles, path: &Path) -> Option<String> {
    match files.read_file(path, MAX_FILE_BYTES) {
        Ok(FileRead::Bytes(bytes)) => Some(String::from_utf8_lossy(&bytes).into_owned()),
        _ => None,
    }
}
