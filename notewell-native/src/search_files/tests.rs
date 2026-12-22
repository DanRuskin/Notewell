//! Tests of the search across a folder over real files (`search_files.rs`), and its timing
//! (ignored; run in release mode, see [`timing`]).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use notewell_core::folder_search::{
    FileMatches, FolderSearch, PlatformFiles, Running, SearchFiles, Summary, MAX_FILE_BYTES,
};
use notewell_core::search::Search;
use notewell_core::{Platform, SearchOptions};

use super::DiskSearchFiles;
use crate::platform::NativePlatform;

/// A fresh folder under the system temp folder, unique to this test, removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new(test: &str) -> Scratch {
        let dir =
            std::env::temp_dir().join(format!("notewell-search-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("make folder");
        Scratch(dir)
    }

    fn write(&self, name: &str, bytes: impl AsRef<[u8]>) -> PathBuf {
        let path = self.0.join(name);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("make folder");
        std::fs::write(&path, bytes).expect("write");
        path
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn search_for(root: &Path, query: &str, overrides: HashMap<PathBuf, String>) -> FolderSearch {
    let search = Search::new(query, SearchOptions::default())
        .expect("compiles")
        .expect("not empty");
    FolderSearch::new(root.to_path_buf(), search, false, overrides)
}

/// Poll to the end, as the UI does each frame.
fn finish(mut running: Running) -> (Vec<FileMatches>, Summary) {
    let start = Instant::now();
    let mut found = Vec::new();
    while !running.summary().done {
        found.extend(running.poll());
        assert!(start.elapsed() < Duration::from_secs(120), "hangs");
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(!running.failed());
    (found, running.summary())
}

fn names(found: &[FileMatches]) -> Vec<String> {
    found
        .iter()
        .map(|f| f.relative.to_string_lossy().replace('\\', "/"))
        .collect()
}

#[test]
fn the_thread_and_the_polled_search_give_the_same_results() {
    let dir = Scratch::new("modes");
    dir.write(".git/config", "needle");
    dir.write(".gitignore", "*.log\n!keep.log\n");
    dir.write("b.txt", "one\r\ntwo needle\r\n");
    dir.write("A.txt", "Needle needle");
    dir.write("x.log", "needle");
    dir.write("sub/keep.log", "needle");
    dir.write("sub/deep/c.md", "a needle here");
    dir.write("sub/data.bin", b"needle\0");
    let big = dir.write("big.txt", "needle");
    std::fs::File::options()
        .write(true)
        .open(&big)
        .expect("open")
        .set_len(MAX_FILE_BYTES + 1)
        .expect("grow");

    let platform: Rc<dyn Platform> = Rc::new(NativePlatform::new());
    assert!(platform.search_files().is_some());
    let search = || search_for(&dir.0, "needle", HashMap::new());
    let threaded = finish(Running::start(&platform, search()));
    let polled = finish(Running::polled(
        Box::new(PlatformFiles(Rc::clone(&platform))),
        search(),
    ));
    assert_eq!(threaded, polled);
    let (found, summary) = threaded;
    assert_eq!(
        names(&found),
        ["sub/deep/c.md", "sub/keep.log", "A.txt", "b.txt"]
    );
    assert_eq!(found[3].matches[0].line, 1);
    assert_eq!(found[3].matches[0].range, 8..14);
    assert_eq!(summary.matches, 5);
    assert_eq!(summary.skipped_too_large, 1);
    assert_eq!(summary.skipped_binary, 1);
    assert_eq!(summary.unreadable, 0);
}

#[test]
fn unsaved_text_is_found_by_the_files_real_path() {
    let dir = Scratch::new("overrides");
    let file = dir.write("Sub/Notes.txt", "on disk");
    let spelt = if cfg!(windows) {
        PathBuf::from(file.to_string_lossy().to_uppercase())
    } else {
        dir.0.join("Sub/../Sub/./Notes.txt")
    };
    let overrides = HashMap::from([(spelt, "unsaved needle".to_owned())]);
    let platform: Rc<dyn Platform> = Rc::new(NativePlatform::new());
    let (found, _) = finish(Running::start(
        &platform,
        search_for(&dir.0, "needle", overrides),
    ));
    assert_eq!(names(&found), ["Sub/Notes.txt"]);
    assert_eq!(found[0].path, file, "named as the tree names it");
}

/// The rules of the repository the search's root is inside, reached through a worktree's
/// `.git` file and its `commondir`.
#[test]
fn a_worktrees_excludes_come_from_the_main_repository() {
    let dir = Scratch::new("worktree");
    dir.write("main/.git/info/exclude", "secret.txt\n");
    dir.write("main/.git/worktrees/w/commondir", "../..\n");
    dir.write("w/.git", "gitdir: ../main/.git/worktrees/w\n");
    dir.write("w/.gitignore", "/src/gen/\n");
    dir.write("w/src/gen/a.txt", "needle");
    dir.write("w/src/secret.txt", "needle");
    dir.write("w/src/b.txt", "needle");
    for root in ["w", "w/src"] {
        let mut search = search_for(&dir.0.join(root), "needle", HashMap::new());
        let found = search.step(&DiskSearchFiles, Duration::MAX);
        assert_eq!(found.len(), 1, "{root}");
        assert!(found[0].path.ends_with("b.txt"), "{root}");
    }
}

/// A link to the folder `target` at `link`, or `None` where the OS refuses. On Windows a
/// junction, which needs no special right.
fn link_folder(target: &Path, link: &Path) -> Option<()> {
    #[cfg(unix)]
    return std::os::unix::fs::symlink(target, link).ok();
    #[cfg(windows)]
    return std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(link)
        .arg(target)
        .output()
        .ok()
        .filter(|out| out.status.success())
        .map(|_| ());
    #[cfg(not(any(unix, windows)))]
    return None;
}

#[test]
fn links_to_folders_are_not_followed() {
    let dir = Scratch::new("folder-links");
    dir.write("sub/a.txt", "needle");
    let link = dir.0.join("sub").join("round");
    if link_folder(&dir.0, &link).is_none() {
        eprintln!("skipping: this OS refused to make a link");
        return;
    }
    // On the thread's files, and on the UI thread's, which only have the platform to ask.
    let platform: Rc<dyn Platform> = Rc::new(NativePlatform::new());
    let sources: [Box<dyn SearchFiles>; 2] =
        [Box::new(DiskSearchFiles), Box::new(PlatformFiles(platform))];
    for files in &sources {
        let mut search = search_for(&dir.0, "needle", HashMap::new());
        let found = search.step(&**files, Duration::MAX);
        assert_eq!(names(&found), ["sub/a.txt"]);
        assert_eq!(search.summary().unreadable, 0);
        assert_eq!(search.summary().linked_folders, 1);
        // A link that is itself the folder to search is searched.
        let mut search = search_for(&link, "needle", HashMap::new());
        let found = search.step(&**files, Duration::MAX);
        assert_eq!(names(&found), ["sub/a.txt"]);
        assert_eq!(found[0].path, link.join("sub").join("a.txt"));
        // The unsaved text of a file in it, by its real path.
        let edited = HashMap::from([(dir.0.join("sub/a.txt"), "nothing".to_owned())]);
        let mut search = search_for(&link, "needle", edited);
        assert!(search.step(&**files, Duration::MAX).is_empty());
    }
    // The link goes first, so nothing removing the folder can go through it.
    let _ = std::fs::remove_dir(&link).or_else(|_| std::fs::remove_file(&link));
}

#[test]
fn links_to_files_are_searched() {
    let dir = Scratch::new("file-links");
    let outside = Scratch::new("file-links-target");
    let target = outside.write("real.txt", "needle");
    let link = dir.0.join("link.txt");
    #[cfg(unix)]
    let made = std::os::unix::fs::symlink(&target, &link);
    #[cfg(windows)]
    let made = std::os::windows::fs::symlink_file(&target, &link);
    if made.is_err() {
        eprintln!("skipping: this OS refused to make a link");
        return;
    }
    let step =
        |overrides| search_for(&dir.0, "needle", overrides).step(&DiskSearchFiles, Duration::MAX);
    assert_eq!(names(&step(HashMap::new())), ["link.txt"]);
    // The unsaved text of the file it leads to is this file's text too.
    let edited = HashMap::from([(target.clone(), "nothing".to_owned())]);
    assert!(step(edited).is_empty());
    // A link leading nowhere cannot be read.
    std::fs::remove_file(&target).expect("remove");
    let mut search = search_for(&dir.0, "needle", HashMap::new());
    search.step(&DiskSearchFiles, Duration::MAX);
    assert_eq!(search.summary().unreadable, 1);
}

#[test]
fn only_regular_files_are_read() {
    let dir = Scratch::new("regular");
    assert!(DiskSearchFiles.read_file(&dir.0, 100).is_err());
    assert!(DiskSearchFiles.read_file(&dir.0.join("none"), 100).is_err());
}

/// How long searches take, printed:
/// `cargo test --release -p notewell-native timing -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement, for release mode"]
fn timing() {
    let platform: Rc<dyn Platform> = Rc::new(NativePlatform::new());
    let measure = |label: &str, root: &Path, query: &str| {
        for run in 1..=3 {
            let search = search_for(root, query, HashMap::new());
            let start = Instant::now();
            let (_, summary) = finish(Running::start(&platform, search));
            println!(
                "{label} {query:?} run {run}: {:?} {summary:?}",
                start.elapsed()
            );
        }
    };
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let repo = repo.canonicalize().expect("exists");
    measure("this repository", &repo, "canonical_path");
    measure("this repository", &repo, "no such text anywhere?");

    let dir = Scratch::new("timing");
    for i in 0..20_000 {
        let mut text = String::new();
        for line in 0..60 {
            text.push_str(&format!("let value_{line} = compute({i}, {line});\n"));
        }
        if i % 100 == 0 {
            text.push_str("a needle\n");
        }
        dir.write(&format!("d{:02}/e{}/f{i}.rs", i % 40, i % 7), text);
    }
    measure("20,000 files", &dir.0, "needle");
    measure("20,000 files", &dir.0, "absent");

    // One file each, of queries that read much of it again and again (`folder_search/scan.rs`).
    let costly = Scratch::new("timing-costly");
    let mb = 1 << 20;
    let text =
        |name: &'static str, text: String| (costly.write(&format!("{name}/a.txt"), text), name);
    let line = text("line", format!("{}colors", "a ".repeat(mb / 2)));
    let xs = text("xs", "x".repeat(MAX_FILE_BYTES as usize));
    let short_lines = text(
        "lines",
        format!("{}colors\n", "a ".repeat(37)).repeat(mb / 80),
    );
    let whole_word = SearchOptions {
        whole_word: true,
        regex: true,
        ..SearchOptions::default()
    };
    for ((path, name), query) in [
        (&line, ".*color"),
        (&line, "a.*y|a"),
        (&xs, "x"),
        (&xs, "x.*y|x"),
        (&short_lines, ".*color"),
    ] {
        let search = Search::new(query, whole_word)
            .expect("compiles")
            .expect("not empty");
        let folder = path.parent().expect("in a folder").to_path_buf();
        let start = Instant::now();
        let search = FolderSearch::new(folder, search, false, HashMap::new());
        let (_, summary) = finish(Running::start(&platform, search));
        println!("costly {name} {query:?}: {:?} {summary:?}", start.elapsed());
    }
}
