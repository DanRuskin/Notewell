//! Handing a path to the desktop, for the sidebar's right-click menu
//! (`notewell_core::ui::folder_tree_menu`, through `platform.rs`): [`show_in_file_manager`]
//! opens the system's file manager on it, [`open_in_default_app`] the app the system opens
//! such files with.
//!
//! Each starts the system's own program directly, never through a shell, so nothing in a file
//! name (`&`, `%`, `^`, `;`, a space) means anything to a command interpreter:
//!
//! - Windows: `explorer.exe /select,"<path>"` and `explorer.exe "<path>"`. Explorer reads its
//!   command line itself rather than by the usual quoting rules, so the arguments are written
//!   raw ([`explorer_select`], [`explorer_open`]); a Windows file name cannot hold a quote, so
//!   the quotes always close where they should. Its exit code means nothing (1 on success), so
//!   only a failure to start it is an error.
//! - macOS: `open -R <path>` and `open <path>`.
//! - Linux: `xdg-open` on the folder holding the path (there is no common way to select a file
//!   in it) and on the file.
//!
//! The path is made absolute first, so it starts with a separator or a drive and is never read
//! as an option, whatever the file is called. One that is no longer there is an error: given a
//! missing path Explorer opens the Documents folder instead of saying so.
//!
//! The argument builders are pure and compiled for the tests on every platform.

use std::io;
use std::path::Path;
use std::process::{Child, Command, Stdio};

/// Open the system's file manager with `path` selected (on Linux, on its folder).
pub fn show_in_file_manager(path: &Path) -> io::Result<()> {
    // A link is itself the thing to show, so its target need not exist.
    std::fs::symlink_metadata(path)?;
    start(show_command(&std::path::absolute(path)?)?)
}

/// Open the file at `path` in the app the system opens such files with.
pub fn open_in_default_app(path: &Path) -> io::Result<()> {
    std::fs::metadata(path)?;
    start(open_command(&std::path::absolute(path)?)?)
}

#[cfg(windows)]
fn show_command(path: &Path) -> io::Result<Command> {
    Ok(explorer(&explorer_select(unicode(path)?)))
}

#[cfg(windows)]
fn open_command(path: &Path) -> io::Result<Command> {
    Ok(explorer(&explorer_open(unicode(path)?)))
}

/// Explorer with `raw_args` as the rest of its command line, exactly as written.
#[cfg(windows)]
fn explorer(raw_args: &str) -> Command {
    use std::os::windows::process::CommandExt;
    let mut command = Command::new("explorer.exe");
    command.raw_arg(raw_args);
    command
}

/// `path` as text. A name that is not valid Unicode (Windows allows lone surrogates) is
/// refused rather than changed into the name of something else.
#[cfg(windows)]
fn unicode(path: &Path) -> io::Result<&str> {
    path.to_str().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "its name is not valid Unicode text",
        )
    })
}

#[cfg(target_os = "macos")]
fn show_command(path: &Path) -> io::Result<Command> {
    Ok(program("open", &open_reveal_args(path)))
}

#[cfg(all(unix, not(target_os = "macos")))]
fn show_command(path: &Path) -> io::Result<Command> {
    Ok(program("xdg-open", &[containing_folder(path).as_os_str()]))
}

#[cfg(unix)]
fn open_command(path: &Path) -> io::Result<Command> {
    let name = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    Ok(program(name, &[path.as_os_str()]))
}

#[cfg(unix)]
fn program(name: &str, args: &[&std::ffi::OsStr]) -> Command {
    let mut command = Command::new(name);
    command.args(args);
    command
}

/// Explorer's command line for its window with `path` selected.
#[cfg(any(windows, test))]
fn explorer_select(path: &str) -> String {
    format!("/select,{}", explorer_path(path))
}

/// Explorer's command line for opening `path` as a double click on it would.
#[cfg(any(windows, test))]
fn explorer_open(path: &str) -> String {
    explorer_path(path)
}

/// `path` as Explorer wants it: backslashes only, in quotes so that spaces and commas (which
/// separate its arguments) stay part of the name. A trailing backslash would sit against the
/// closing quote, where it can read as escaping it, so it is dropped; a drive's root needs its
/// own (`C:` alone is the drive's current folder) and has nothing to quote.
#[cfg(any(windows, test))]
fn explorer_path(path: &str) -> String {
    let path = path.replace('/', "\\");
    let trimmed = path.trim_end_matches('\\');
    if trimmed.ends_with(':') {
        format!("{trimmed}\\")
    } else {
        format!("\"{trimmed}\"")
    }
}

/// The arguments of macOS' `open` that show `path` in the Finder.
#[cfg(any(target_os = "macos", test))]
fn open_reveal_args(path: &Path) -> [&std::ffi::OsStr; 2] {
    [std::ffi::OsStr::new("-R"), path.as_os_str()]
}

/// The folder holding `path` (the root for the root itself).
#[cfg(any(all(unix, not(target_os = "macos")), test))]
fn containing_folder(path: &Path) -> &Path {
    path.parent().unwrap_or(path)
}

/// Start `command` without waiting for it: only a failure to start is an error. It shares none
/// of Notewell's standard streams.
fn start(mut command: Command) -> io::Result<()> {
    let child = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    reap(child);
    Ok(())
}

/// Dropping the handle is all Windows needs.
#[cfg(windows)]
fn reap(child: Child) {
    drop(child);
}

/// An ended child stays a zombie until it is waited for. `xdg-open` can run as long as the app
/// it started, so a thread of its own waits.
#[cfg(unix)]
fn reap(mut child: Child) {
    let waiter = std::thread::Builder::new()
        .name("notewell-desktop".to_owned())
        .spawn(move || {
            let _ = child.wait();
        });
    if let Err(err) = waiter {
        eprintln!("notewell: cannot wait for the desktop's opener: {err}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explorer_gets_the_path_quoted_after_select() {
        for (path, want) in [
            (r"C:\dir\a.txt", r#"/select,"C:\dir\a.txt""#),
            (
                r"C:\My Files\a, b & 100%^.txt",
                r#"/select,"C:\My Files\a, b & 100%^.txt""#,
            ),
            (
                r"\\server\my share\a.txt",
                r#"/select,"\\server\my share\a.txt""#,
            ),
            ("C:/dir/sub/a.txt", r#"/select,"C:\dir\sub\a.txt""#),
            ("//server/share/a.txt", r#"/select,"\\server\share\a.txt""#),
        ] {
            assert_eq!(explorer_select(path), want);
        }
    }

    #[test]
    fn no_backslash_sits_against_the_closing_quote() {
        assert_eq!(explorer_select(r"C:\dir\"), r#"/select,"C:\dir""#);
        assert_eq!(
            explorer_select(r"\\server\my share\"),
            r#"/select,"\\server\my share""#
        );
        assert_eq!(explorer_select(r"C:\"), r"/select,C:\");
        assert_eq!(explorer_select("C:/"), r"/select,C:\");
    }

    #[test]
    fn explorer_opens_a_file_by_its_quoted_path() {
        assert_eq!(
            explorer_open("C:/My Files/a, b & 100%.txt"),
            r#""C:\My Files\a, b & 100%.txt""#
        );
        assert_eq!(explorer_open(r"\\server\s\a.txt"), r#""\\server\s\a.txt""#);
    }

    #[test]
    fn finder_and_xdg_get_the_path_as_one_argument() {
        let path = Path::new("/home/me/my notes/-a, b & 100%.txt");
        assert_eq!(
            open_reveal_args(path),
            [std::ffi::OsStr::new("-R"), path.as_os_str()]
        );
        assert_eq!(containing_folder(path), Path::new("/home/me/my notes"));
        assert_eq!(containing_folder(Path::new("/")), Path::new("/"));
    }

    /// The command as built for this platform (never run: it would open a window).
    #[test]
    fn the_command_names_the_absolute_path() {
        let path = std::path::absolute("-rf, x & y.txt").expect("absolute");
        assert!(path.is_absolute());
        for command in [show_command(&path), open_command(&path)] {
            let command = command.expect("builds");
            let args: Vec<String> = command
                .get_args()
                .map(|a| a.to_string_lossy().into_owned())
                .collect();
            assert!(!args.is_empty());
            assert!(
                args.iter().all(|a| a == "-R" || !a.starts_with('-')),
                "{args:?}"
            );
        }
    }

    #[test]
    fn a_path_that_is_gone_is_not_found() {
        let gone = std::env::temp_dir().join(format!(
            "notewell-desktop-no-such-file-{}.txt",
            std::process::id()
        ));
        for result in [show_in_file_manager(&gone), open_in_default_app(&gone)] {
            let err = result.expect_err("nothing is there");
            assert_eq!(err.kind(), io::ErrorKind::NotFound);
        }
    }
}
