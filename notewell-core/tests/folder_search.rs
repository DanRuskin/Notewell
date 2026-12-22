//! Searching across a folder (`folder_search.rs`): which files are searched and in what order,
//! git's ignore rules, unsaved text, positions that agree with an opened document's buffer,
//! previews, limits, and the two ways a search runs.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use notewell_core::folder_search::{
    EntryKind, FileMatches, FileRead, FolderSearch, PlatformFiles, Running, SearchEntry,
    SearchFiles, Summary, MAX_FILE_BYTES, MAX_MATCHES, PREVIEW_CHARS,
};
use notewell_core::search::Search;
use notewell_core::{Document, MemoryPlatform, Platform, SearchOptions};

const PLAIN: SearchOptions = SearchOptions {
    match_case: false,
    whole_word: false,
    regex: false,
};
const REGEX: SearchOptions = SearchOptions {
    regex: true,
    ..PLAIN
};

fn compiled(query: &str, options: SearchOptions) -> Search {
    Search::new(query, options)
        .expect("compiles")
        .expect("not empty")
}

fn engine(root: &str, query: &str, options: SearchOptions) -> FolderSearch {
    FolderSearch::new(
        PathBuf::from(root),
        compiled(query, options),
        false,
        HashMap::new(),
    )
}

/// Run to the end, a piece at a time, so every pause between pieces is exercised.
fn run(platform: &Rc<MemoryPlatform>, mut search: FolderSearch) -> (Vec<FileMatches>, Summary) {
    let files = PlatformFiles(Rc::clone(platform) as Rc<dyn Platform>);
    let mut found = Vec::new();
    while !search.summary().done {
        found.extend(search.step(&files, Duration::ZERO));
    }
    (found, search.summary())
}

fn tree(files: &[(&str, &str)]) -> Rc<MemoryPlatform> {
    let platform = MemoryPlatform::new();
    for (path, text) in files {
        platform.insert_file(path, *text);
    }
    Rc::new(platform)
}

/// The relative paths found, `/`-separated.
fn names(found: &[FileMatches]) -> Vec<String> {
    found
        .iter()
        .map(|f| f.relative.to_string_lossy().replace('\\', "/"))
        .collect()
}

/// The files under `root` that a search with the ignore rules reads.
fn searched(files: &[(&str, &str)], root: &str) -> Vec<String> {
    names(&run(&tree(files), engine(root, "needle", PLAIN)).0)
}

#[test]
fn files_come_in_the_trees_order_and_git_is_skipped() {
    let files = [
        ("/r/b.txt", "needle"),
        ("/r/A.txt", "needle"),
        ("/r/zoo/2.txt", "needle"),
        ("/r/zoo/Inner/x.txt", "needle"),
        ("/r/Bar/1.txt", "needle"),
        ("/r/.git/config", "needle"),
        ("/r/.github/ci.yml", "needle"),
        ("/r/none.txt", "nothing"),
        ("/elsewhere/a.txt", "needle"),
    ];
    let platform = tree(&files);
    let (found, summary) = run(&platform, engine("/r", "needle", PLAIN));
    assert_eq!(
        names(&found),
        [
            ".github/ci.yml",
            "Bar/1.txt",
            "zoo/Inner/x.txt",
            "zoo/2.txt",
            "A.txt",
            "b.txt"
        ]
    );
    assert_eq!(found[1].path, Path::new("/r").join("Bar").join("1.txt"));
    assert_eq!(
        summary,
        Summary {
            files_searched: 7,
            files_with_matches: 6,
            matches: 6,
            done: true,
            ..Summary::default()
        }
    );
    // Even with ignored files, and nothing happens after the end.
    let all = FolderSearch::new("/r".into(), compiled("needle", PLAIN), true, HashMap::new());
    assert!(!names(&run(&platform, all).0).contains(&".git/config".to_owned()));
}

#[test]
fn ignore_files_nest_negate_and_anchor() {
    let files = [
        ("/r/.git/HEAD", ""),
        (
            "/r/.gitignore",
            "\u{feff}# a comment\r\n*.log\r\n/top.txt\r\nbuild/\r\ndocs/*.tmp\r\n\r\n[\r\n",
        ),
        ("/r/a.log", "needle"),
        ("/r/top.txt", "needle"),
        ("/r/sub/top.txt", "needle"),
        ("/r/build/x.txt", "needle"),
        ("/r/sub/build/x.txt", "needle"),
        ("/r/other/build", "needle"),
        ("/r/docs/a.tmp", "needle"),
        ("/r/docs/deep/a.tmp", "needle"),
        // Taken back in below, and out again below that.
        ("/r/sub/.gitignore", "!keep.log\n!build/\n"),
        ("/r/sub/keep.log", "needle"),
        ("/r/sub/other.log", "needle"),
        ("/r/sub/deep/keep.log", "needle"),
        ("/r/sub/deeper/.gitignore", "keep.log\n"),
        ("/r/sub/deeper/keep.log", "needle"),
        // An ignored folder is not entered, so nothing in it comes back.
        ("/r/build/.gitignore", "!*\n"),
    ];
    assert_eq!(
        searched(&files, "/r"),
        [
            "docs/deep/a.tmp",
            "other/build",
            "sub/build/x.txt",
            "sub/deep/keep.log",
            "sub/keep.log",
            "sub/top.txt",
        ]
    );
    let all = FolderSearch::new("/r".into(), compiled("needle", PLAIN), true, HashMap::new());
    assert_eq!(run(&tree(&files), all).1.files_with_matches, 12);
}

#[test]
fn rules_above_the_root_reach_to_the_repositorys_top() {
    let files = [
        // Above the repository: not part of it.
        ("/w/.gitignore", "*.md\n"),
        ("/w/r/.git/info/exclude", "excluded.txt\n*.dat\n"),
        ("/w/r/.gitignore", "*.log\n/a/b/anchored.txt\n!wanted.dat\n"),
        ("/w/r/a/.gitignore", "!special.log\n/b/gen/\n"),
        ("/w/r/a/b/x.md", "needle"),
        ("/w/r/a/b/x.log", "needle"),
        ("/w/r/a/b/special.log", "needle"),
        ("/w/r/a/b/anchored.txt", "needle"),
        ("/w/r/a/b/c/anchored.txt", "needle"),
        ("/w/r/a/b/excluded.txt", "needle"),
        ("/w/r/a/b/other.dat", "needle"),
        ("/w/r/a/b/wanted.dat", "needle"),
        ("/w/r/a/b/gen/x.txt", "needle"),
    ];
    let expected = ["c/anchored.txt", "special.log", "wanted.dat", "x.md"];
    assert_eq!(searched(&files, "/w/r/a/b"), expected);
    // The same files from the top.
    let from_top: Vec<String> = expected.iter().map(|n| format!("a/b/{n}")).collect();
    assert_eq!(searched(&files, "/w/r"), from_top);
    // An ignored folder opened as the root is searched.
    assert_eq!(searched(&files, "/w/r/a/b/gen"), ["x.txt"]);
}

#[test]
fn a_repository_inside_another_has_its_own_rules() {
    let files = [
        ("/r/.git/HEAD", ""),
        ("/r/.gitignore", "*.log\n"),
        ("/r/a.log", "needle"),
        // A submodule: `.git` is a file.
        ("/r/module/.git", "gitdir: ../.git/modules/module\n"),
        ("/r/.git/modules/module/info/exclude", "private.txt\n"),
        ("/r/module/.gitignore", "*.tmp\n"),
        ("/r/module/a.log", "needle"),
        ("/r/module/a.tmp", "needle"),
        ("/r/module/private.txt", "needle"),
    ];
    assert_eq!(searched(&files, "/r"), ["module/a.log"]);
    assert_eq!(searched(&files, "/r/module"), ["a.log"]);
}

#[test]
fn outside_a_repository_ignore_files_count_from_the_root_down() {
    let files = [
        ("/w/.gitignore", "*.txt\n"),
        ("/w/r/.gitignore", "*.log\n"),
        ("/w/r/a.txt", "needle"),
        ("/w/r/a.log", "needle"),
    ];
    assert_eq!(searched(&files, "/w/r"), ["a.txt"]);
}

#[test]
fn unsaved_text_is_searched_in_place_of_the_disk() {
    let platform = tree(&[
        ("/r/Notes.txt", "needle on disk"),
        ("/r/b.txt", "needle"),
        ("/r/c.txt", "nothing"),
    ]);
    // The tab's path as another program spelt it.
    let notes = if cfg!(windows) {
        "/R/x/../NOTES.TXT"
    } else {
        "/r/x/../Notes.txt"
    };
    let overrides = HashMap::from([
        (PathBuf::from(notes), "edited".to_owned()),
        (PathBuf::from("/r/c.txt"), "a\nneedle now".to_owned()),
    ]);
    let search = FolderSearch::new("/r".into(), compiled("needle", PLAIN), false, overrides);
    let (found, summary) = run(&platform, search);
    assert_eq!(names(&found), ["b.txt", "c.txt"]);
    assert_eq!(found[1].matches[0].line, 1);
    assert_eq!(found[1].matches[0].range, 2..8);
    assert_eq!(summary.files_searched, 3);
    assert_eq!(platform.read_calls("/r/Notes.txt"), 0);
}

#[test]
fn positions_agree_with_an_opened_documents_buffer() {
    let text = "first\r\n\r\nzwölf Needle 🙂 needle\r\nlast needle\rmac needle\n";
    let mut le = vec![0xFF, 0xFE];
    let mut be = vec![0xFE, 0xFF];
    for unit in text.encode_utf16() {
        le.extend(unit.to_le_bytes());
        be.extend(unit.to_be_bytes());
    }
    let mut latin1 = b"caf\xe9 \r\n needle".to_vec();
    latin1.push(0xff);
    let cases: [(&str, Vec<u8>, usize); 6] = [
        ("/r/crlf.txt", text.as_bytes().to_vec(), 4),
        ("/r/bom.txt", format!("\u{feff}{text}").into_bytes(), 4),
        ("/r/utf16le.txt", le, 4),
        ("/r/utf16be.txt", be, 4),
        ("/r/invalid.txt", latin1, 1),
        ("/r/plain.svg", b"<svg>\r\nneedle</svg>".to_vec(), 1),
    ];
    let platform = Rc::new(MemoryPlatform::new());
    for (path, bytes, _) in &cases {
        platform.insert_file(path, bytes.clone());
    }
    let (found, _) = run(&platform, engine("/r", "needle", PLAIN));
    assert_eq!(found.len(), cases.len());
    for (path, _, count) in &cases {
        let file = found
            .iter()
            .find(|f| f.path == Path::new("/r").join(&path[3..]))
            .expect("found");
        assert_eq!(file.matches.len(), *count, "{path}");
        let buffer = Document::open(&*platform, Path::new(path))
            .expect("opens")
            .text();
        for m in &file.matches {
            assert_eq!(buffer[m.range.clone()].to_lowercase(), "needle", "{path}");
            let line = buffer.split('\n').nth(m.line).expect("a line");
            assert_eq!(line[m.columns.clone()], buffer[m.range.clone()], "{path}");
            assert_eq!(m.preview.text, line.trim_start());
            assert_eq!(
                m.preview.text[m.preview.range.clone()],
                buffer[m.range.clone()]
            );
        }
    }
}

#[test]
fn files_without_text_are_skipped_and_counted() {
    let platform = tree(&[
        ("/r/a.txt", "needle"),
        ("/r/cube.obj", "# needle\nv 0 0 0\n"),
        ("/r/words.obj", "needle, but no mesh"),
        ("/r/gone.txt", "needle"),
    ]);
    platform.fail_reads("/r/gone.txt", io::ErrorKind::PermissionDenied);
    platform.insert_file("/r/early.bin", b"needle\0".to_vec());
    let mut late = b"needle".to_vec();
    late.resize(9000, b' ');
    late.push(0);
    platform.insert_file("/r/late.txt", late);
    platform.insert_file("/r/photo.txt", b"GIF89a needle".to_vec());
    let mut at_cap = b"needle ".to_vec();
    at_cap.resize(MAX_FILE_BYTES as usize, b'\n');
    platform.insert_file("/r/at_cap.txt", at_cap.clone());
    at_cap.push(b'\n');
    platform.insert_file("/r/over.txt", at_cap);
    let (found, summary) = run(&platform, engine("/r", "needle", PLAIN));
    assert_eq!(
        names(&found),
        ["a.txt", "at_cap.txt", "late.txt", "words.obj"]
    );
    assert_eq!(summary.skipped_binary, 3);
    assert_eq!(summary.skipped_too_large, 1);
    assert_eq!(summary.unreadable, 1);
    assert_eq!(summary.files_searched, 4);
    assert_eq!(platform.read_calls("/r/over.txt"), 0, "not read whole");
}

#[test]
fn a_root_that_cannot_be_listed_ends_the_search() {
    let (found, summary) = run(&tree(&[]), engine("/nowhere", "needle", PLAIN));
    assert!(found.is_empty());
    assert!(summary.done);
    assert_eq!(summary.unreadable, 1);
}

#[test]
fn the_search_stops_at_the_cap() {
    let many = "x\n".repeat(MAX_MATCHES - 10);
    let platform = tree(&[("/r/a.txt", &many), ("/r/b.txt", &many), ("/r/c.txt", "x")]);
    let (found, summary) = run(&platform, engine("/r", "x", PLAIN));
    assert_eq!(names(&found), ["a.txt", "b.txt"]);
    assert_eq!(found[1].matches.len(), 10);
    assert_eq!(summary.matches, MAX_MATCHES);
    assert!(summary.truncated && summary.done);
    assert_eq!(platform.read_calls("/r/c.txt"), 0);

    let platform = tree(&[("/r/a.txt", &many)]);
    let (_, summary) = run(&platform, engine("/r", "x", PLAIN));
    assert!(!summary.truncated && summary.done);
}

#[test]
fn a_huge_line_costs_no_rescans() {
    // Every match is on one 16 MB line, as far along it as the cap allows; and a query that
    // turns down every place pauses between pieces.
    let mut text = "é".repeat((MAX_FILE_BYTES as usize - 20_000) / 2);
    text.push_str(&"x ".repeat(MAX_MATCHES + 1));
    let platform = tree(&[("/r/a.txt", &text)]);
    let start = Instant::now();
    let (found, summary) = run(&platform, engine("/r", "x", PLAIN));
    assert!(summary.truncated);
    let last = &found[0].matches[MAX_MATCHES - 1];
    assert_eq!((last.line, last.columns.clone()), (0, last.range.clone()));
    assert!(
        start.elapsed() < Duration::from_secs(20),
        "{:?}",
        start.elapsed()
    );

    let platform = tree(&[("/r/a.txt", &"x".repeat(100_000))]);
    let whole_word = SearchOptions {
        whole_word: true,
        ..PLAIN
    };
    let mut search = engine("/r", "x", whole_word);
    let files = PlatformFiles(platform);
    let mut steps = 0;
    while !search.summary().done {
        assert!(search.step(&files, Duration::ZERO).is_empty());
        steps += 1;
    }
    assert!(steps > 40, "{steps} steps");
}

const WORD_REGEX: SearchOptions = SearchOptions {
    whole_word: true,
    ..REGEX
};

/// A whole word search whose every try reads a 1 MB line to its end to be turned down there.
#[test]
fn a_costly_query_pauses_between_tries_and_leaves_the_file_for_the_next() {
    let line = "a ".repeat(500_000);
    let platform = tree(&[
        ("/r/a.txt", &format!("a color\n{line}colors\na color\n")),
        ("/r/b.txt", "one color"),
    ]);
    let files = PlatformFiles(Rc::clone(&platform) as Rc<dyn Platform>);
    let mut results = Vec::new();
    for budget in [Duration::from_millis(5), Duration::from_millis(40)] {
        let mut search = engine("/r", ".*color", WORD_REGEX);
        let mut found = Vec::new();
        while !search.summary().done {
            let start = Instant::now();
            found.extend(search.step(&files, budget));
            let took = start.elapsed();
            assert!(took < budget + Duration::from_secs(1), "{took:?}");
        }
        results.push((found, search.summary()));
    }
    assert_eq!(results[0], results[1], "wherever it pauses");
    let (found, summary) = &results[0];
    assert_eq!(names(found), ["a.txt", "b.txt"]);
    assert_eq!(found[0].matches.len(), 1, "what it had found is kept");
    assert_eq!((summary.partly_searched, summary.files_searched), (1, 2));
}

#[test]
fn an_ordinary_whole_word_search_of_the_largest_file_is_complete() {
    let mut text = "other ".repeat((MAX_FILE_BYTES as usize - 4) / 6);
    text.push_str(" the");
    let platform = tree(&[("/r/a.txt", &text)]);
    for options in [
        WORD_REGEX,
        SearchOptions {
            regex: false,
            ..WORD_REGEX
        },
    ] {
        let mut search = engine("/r", "the", options);
        let files = PlatformFiles(Rc::clone(&platform) as Rc<dyn Platform>);
        let found = search.step(&files, Duration::MAX);
        assert_eq!(found[0].matches.len(), 1);
        assert_eq!(search.summary().partly_searched, 0);
    }
}

#[test]
fn an_unsaved_text_over_the_cap_is_skipped_as_too_large() {
    let platform = tree(&[("/r/a.txt", "needle"), ("/r/b.txt", "needle")]);
    let huge = "needle ".repeat(MAX_FILE_BYTES as usize / 7 + 1);
    let new =
        |overrides| FolderSearch::new("/r".into(), compiled("needle", PLAIN), false, overrides);
    for search in [
        new(HashMap::from([(PathBuf::from("/r/a.txt"), huge)])),
        new(HashMap::new()).with_too_large(vec!["/r/a.txt".into()]),
    ] {
        let (found, summary) = run(&platform, search);
        assert_eq!(names(&found), ["b.txt"], "not the stale text on disk");
        assert_eq!((summary.skipped_too_large, summary.files_searched), (1, 1));
    }
    assert_eq!(platform.read_calls("/r/a.txt"), 0);
}

#[test]
fn what_the_ignore_rules_leave_out_is_counted_without_a_walk() {
    let files = [
        ("/r/.gitignore", "out/\n*.log\n"),
        ("/r/out/a.txt", "needle"),
        ("/r/out/deep/b.txt", "needle"),
        ("/r/a.log", "needle"),
        ("/r/sub/b.log", "needle"),
        ("/r/c.txt", "needle"),
    ];
    let (_, summary) = run(&tree(&files), engine("/r", "needle", PLAIN));
    assert_eq!(summary.skipped_ignored, 3, "the folder once, and two files");
    let all = FolderSearch::new("/r".into(), compiled("needle", PLAIN), true, HashMap::new());
    assert_eq!(run(&tree(&files), all).1.skipped_ignored, 0);
}

/// The preview of the only match of `query` in `text`.
fn preview_of(text: &str, query: &str, options: SearchOptions) -> (String, String, bool, bool) {
    let (found, _) = run(&tree(&[("/r/a.txt", text)]), engine("/r", query, options));
    assert_eq!(found[0].matches.len(), 1);
    let preview = &found[0].matches[0].preview;
    (
        preview.text.clone(),
        preview.text[preview.range.clone()].to_owned(),
        preview.cut_start,
        preview.cut_end,
    )
}

#[test]
fn previews_are_a_window_of_the_line() {
    let whole = |text: &str, shown: &str| (text.to_owned(), shown.to_owned(), false, false);
    assert_eq!(
        preview_of("one\n \t two needle three \nfour", "needle", PLAIN),
        whole("two needle three ", "needle")
    );
    // A match that is itself leading whitespace is kept.
    assert_eq!(preview_of("\t  a", "  ", PLAIN), whole("  a", "  "));

    // Long lines of multi-byte text: cut at both ends, then at one.
    let (e, smile) = ("é".repeat(5000), "🙂".repeat(5000));
    let (text, shown, start, end) = preview_of(&format!("{e}needle{smile}"), "needle", PLAIN);
    assert_eq!(text.chars().count(), PREVIEW_CHARS);
    assert_eq!(
        text,
        format!("{}needle{}", "é".repeat(50), "🙂".repeat(144))
    );
    assert_eq!((shown.as_str(), start, end), ("needle", true, true));
    let (text, _, start, end) = preview_of(&format!("{e}needle"), "needle", PLAIN);
    assert_eq!(text, format!("{}needle", "é".repeat(194)));
    assert_eq!((start, end), (true, false));
    let (text, _, start, end) = preview_of(&format!("needle{smile}"), "needle", PLAIN);
    assert_eq!(text, format!("needle{}", "🙂".repeat(194)));
    assert_eq!((start, end), (false, true));

    // A match longer than the window, and one over several lines.
    let (text, shown, _, end) = preview_of(&format!("a{e}"), "é+", REGEX);
    assert_eq!(text.chars().count(), PREVIEW_CHARS);
    assert_eq!(shown.chars().count(), PREVIEW_CHARS - 1);
    assert!(end);
    assert_eq!(
        preview_of("  one two\nthree\nfour", r"two\nthree\n", REGEX),
        whole("one two", "two")
    );
    assert_eq!(preview_of("one\ntwo", r"\ntwo", REGEX), whole("one", ""));
}

#[test]
fn a_match_over_lines_is_placed_on_its_first() {
    let platform = tree(&[("/r/a.txt", "x\n  one two\nthree\nthree")]);
    let (found, _) = run(&platform, engine("/r", r"two\nthree|three", REGEX));
    let m = &found[0].matches[0];
    assert_eq!(
        (m.line, m.columns.clone(), m.range.clone()),
        (1, 6..9, 8..17)
    );
    assert_eq!(found[0].matches[1].line, 3);
}

#[test]
fn the_options_apply() {
    let platform = tree(&[("/r/a.txt", "Cat cat concat cat5")]);
    let count = |query: &str, options| {
        let (found, _) = run(&platform, engine("/r", query, options));
        found.first().map_or(0, |f| f.matches.len())
    };
    assert_eq!(count("cat", PLAIN), 4);
    let case = SearchOptions {
        match_case: true,
        ..PLAIN
    };
    assert_eq!(count("cat", case), 3);
    let word = SearchOptions {
        whole_word: true,
        ..PLAIN
    };
    assert_eq!(count("cat", word), 2);
    assert_eq!(count(r"cat\d", REGEX), 1);
    assert_eq!(count(r"cat\d", PLAIN), 0);
}

/// Files a thread can read, made up as they are asked for: a root of `files` files.
struct MadeUp {
    files: usize,
    reads: AtomicUsize,
    /// Reading this one panics.
    panics_at: Option<usize>,
}

impl MadeUp {
    fn new(files: usize, panics_at: Option<usize>) -> MadeUp {
        MadeUp {
            files,
            reads: AtomicUsize::new(0),
            panics_at,
        }
    }
}

impl SearchFiles for MadeUp {
    fn list_dir(&self, path: &Path) -> io::Result<Vec<SearchEntry>> {
        if path != Path::new("/r") {
            return Err(io::ErrorKind::NotFound.into());
        }
        let entry = |i| SearchEntry {
            name: format!("{i:07}.txt"),
            kind: EntryKind::File,
        };
        Ok((0..self.files).map(entry).collect())
    }

    fn read_file(&self, path: &Path, _cap: u64) -> io::Result<FileRead> {
        if path.extension().is_none() {
            return Err(io::ErrorKind::NotFound.into());
        }
        let read = self.reads.fetch_add(1, Ordering::SeqCst);
        assert!(Some(read) != self.panics_at, "a panic this test asks for");
        Ok(FileRead::Bytes(b"a needle\n".to_vec()))
    }

    fn canonical_path(&self, path: &Path) -> PathBuf {
        path.to_path_buf()
    }
}

fn finish(running: &mut Running) -> Vec<FileMatches> {
    let start = Instant::now();
    let mut found = Vec::new();
    while !running.summary().done {
        found.extend(running.poll());
        assert!(start.elapsed() < Duration::from_secs(60), "hangs");
        std::thread::yield_now();
    }
    found
}

#[test]
fn a_thread_and_polling_give_the_same_results() {
    let search = || engine("/r", "needle", PLAIN);
    let mut threaded = Running::on_thread(Arc::new(MadeUp::new(2000, None)), search());
    let mut polled = Running::polled(Box::new(MadeUp::new(2000, None)), search());
    let found = finish(&mut threaded);
    assert_eq!(found.len(), 2000);
    assert_eq!(found, finish(&mut polled));
    assert_eq!(threaded.summary(), polled.summary());
    assert!(!threaded.failed() && !polled.failed());
    assert!(threaded.poll().is_empty() && polled.poll().is_empty());

    // A platform without files for a thread is polled.
    let platform: Rc<dyn Platform> = tree(&[("/r/a.txt", "needle")]);
    assert!(platform.search_files().is_none());
    let mut running = Running::start(&platform, search());
    assert_eq!(names(&finish(&mut running)), ["a.txt"]);
}

#[test]
fn dropping_a_search_stops_its_thread() {
    let files = Arc::new(MadeUp::new(2_000_000, None));
    let source: Arc<dyn SearchFiles + Send + Sync> = Arc::clone(&files) as _;
    let running = Running::on_thread(source, engine("/r", "absent", PLAIN));
    let start = Instant::now();
    while files.reads.load(Ordering::SeqCst) == 0 {
        assert!(start.elapsed() < Duration::from_secs(60), "never starts");
        std::thread::yield_now();
    }
    drop(running);
    // The thread lets go of the files when it ends.
    while Arc::strong_count(&files) > 1 {
        assert!(start.elapsed() < Duration::from_secs(60), "never stops");
        std::thread::yield_now();
    }
    assert!(files.reads.load(Ordering::SeqCst) < 2_000_000);
}

#[test]
fn a_panic_on_the_thread_ends_the_search_as_failed() {
    let files = Arc::new(MadeUp::new(100, Some(50)));
    let mut running = Running::on_thread(files, engine("/r", "needle", PLAIN));
    finish(&mut running);
    assert!(running.failed());
    assert!(running.summary().done);
}
