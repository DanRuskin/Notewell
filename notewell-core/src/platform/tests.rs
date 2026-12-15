//! Unit tests of `platform.rs`: path keys and normalisation, the case rule of
//! `same_file_path`, and the in-memory [`MemoryPlatform`]'s reads, writes, stamps, links,
//! listings and create-only-when-absent (`Platform::create_new_file`). Its snippet services
//! are tested through the app (`tests/ui_snippets.rs`, `tests/ui_snippet_menu.rs`).

use super::*;

#[test]
fn keys_accept_either_separator() {
    assert_eq!(memory_key(Path::new("/a/b.txt")), "/a/b.txt");
    assert_eq!(memory_key(Path::new("/a\\b.txt")), "/a/b.txt");
    assert_eq!(memory_key(Path::new("/a/./c/../b.txt")), "/a/b.txt");
    assert_eq!(memory_key(Path::new("/")), "/");
}

#[test]
fn lexical_normalize_resolves_dots() {
    assert_eq!(
        lexical_normalize(Path::new("/a/./b/../c.txt")),
        Path::new("/a/c.txt")
    );
    assert_eq!(lexical_normalize(Path::new("/../a")), Path::new("/a"));
    assert_eq!(lexical_normalize(Path::new("../x/../y")), Path::new("../y"));
    assert_eq!(lexical_normalize(Path::new("./a/")), Path::new("a"));
}

#[test]
fn same_file_path_folds_case_only_on_windows() {
    assert!(same_file_path(Path::new("/a/b.txt"), Path::new("/a/b.txt")));
    assert!(!same_file_path(
        Path::new("/a/b.txt"),
        Path::new("/a/c.txt")
    ));
    assert!(!same_file_path(Path::new("/a/b"), Path::new("/a/b/c")));
    assert_eq!(
        same_file_path(Path::new("/A/B.txt"), Path::new("/a/b.TXT")),
        cfg!(windows)
    );
}

#[test]
fn reads_can_be_told_to_fail() {
    let p = MemoryPlatform::new().with_file("/r/a.txt", "x");
    p.fail_reads("/r/./a.txt", io::ErrorKind::PermissionDenied);
    let err = p.read_file(Path::new("/r/a.txt")).expect_err("fails");
    assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
    p.clear_read_failure("/r/a.txt");
    assert_eq!(p.read_file(Path::new("/r/a.txt")).expect("reads"), b"x");
    assert_eq!(p.read_calls("/r/./a.txt"), 2, "failed reads count too");
    assert_eq!(
        p.canonical_path(Path::new("/r/sub/../a.txt")),
        Path::new("/r/a.txt")
    );
}

#[test]
fn every_write_changes_the_stamp() {
    let p = MemoryPlatform::new().with_file("/s/a.txt", "x");
    let first = p.file_stamp(Path::new("/s/a.txt")).expect("exists");
    assert_eq!(first.len, 1);
    assert_eq!(p.file_stamp(Path::new("/s/./a.txt")), Some(first));
    p.write_file(Path::new("/s/a.txt"), b"x").expect("write");
    let second = p.file_stamp(Path::new("/s/a.txt")).expect("exists");
    assert_ne!(
        first, second,
        "a write moves the mark even with the same bytes"
    );
    assert!(p.touch("/s/a.txt"));
    assert_ne!(p.file_stamp(Path::new("/s/a.txt")), Some(second));
    assert_eq!(p.file("/s/a.txt").expect("file"), b"x");
    assert!(p.remove_file("/s/a.txt"));
    assert_eq!(p.file_stamp(Path::new("/s/a.txt")), None);
    assert!(!p.touch("/s/a.txt"));
    assert_eq!(p.file_stamp(Path::new("/s")), None, "a folder has no stamp");
}

#[test]
fn links_are_followed_but_never_read_as_pictures() {
    let p = MemoryPlatform::new().with_file("/r/a.png", "pixels");
    p.insert_link("/r/link.png", "/r/a.png");
    assert_eq!(
        p.read_file(Path::new("/r/link.png")).expect("reads"),
        b"pixels"
    );
    assert_eq!(
        p.file_stamp(Path::new("/r/link.png")).map(|s| s.len),
        Some(6)
    );
    let err = p
        .read_picture(Path::new("/r/link.png"), 100)
        .expect_err("a link is refused");
    assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
    assert_eq!(
        p.read_picture(Path::new("/r/a.png"), 100).expect("reads"),
        b"pixels"
    );
    let err = p
        .read_picture(Path::new("/r/a.png"), 5)
        .expect_err("over the cap");
    assert_eq!(err.kind(), io::ErrorKind::InvalidData);
    assert!(p.read_picture(Path::new("/r"), 100).is_err(), "a folder");
    assert!(p.read_picture(Path::new("/r/none.png"), 100).is_err());
}

#[test]
fn writes_need_an_existing_folder() {
    let p = MemoryPlatform::new().with_file("/root/a.txt", "x");
    assert!(p.write_file(Path::new("/root/b.txt"), b"y").is_ok());
    assert!(p.write_file(Path::new("/nowhere/b.txt"), b"y").is_err());
    assert!(p.write_file(Path::new("/root"), b"y").is_err());
}

#[test]
fn listing_puts_folders_first() {
    let p = MemoryPlatform::new()
        .with_file("/r/b.txt", "")
        .with_file("/r/A.txt", "")
        .with_file("/r/z/inner.txt", "");
    p.insert_dir("/r/empty");
    let names: Vec<_> = p
        .list_dir(Path::new("/r"))
        .expect("folder")
        .into_iter()
        .map(|e| (e.name, e.is_dir))
        .collect();
    assert_eq!(
        names,
        vec![
            ("empty".to_owned(), true),
            ("z".to_owned(), true),
            ("A.txt".to_owned(), false),
            ("b.txt".to_owned(), false),
        ]
    );
    assert!(p.list_dir(Path::new("/r/b.txt")).is_err());
}

#[test]
fn creating_a_new_file_makes_its_folders() {
    let p = MemoryPlatform::new();
    p.create_new_file(Path::new("/config/Notewell/snippets/markdown.json"), b"{}")
        .expect("creates");
    assert_eq!(
        p.file("/config/Notewell/snippets/markdown.json"),
        Some(b"{}".to_vec())
    );
    assert!(p.is_dir("/config/Notewell/snippets"));
    assert!(p
        .file_stamp(Path::new("/config/Notewell/snippets/markdown.json"))
        .is_some());
    let names: Vec<_> = p
        .list_dir(Path::new("/config/Notewell"))
        .expect("folder")
        .into_iter()
        .map(|e| (e.name, e.is_dir))
        .collect();
    assert_eq!(names, vec![("snippets".to_owned(), true)]);
}

#[test]
fn creating_never_replaces_what_is_there() {
    let p = MemoryPlatform::new().with_file("/s/a.json", "mine");
    p.insert_dir("/s/folder.json");
    p.insert_link("/s/link.json", "/s/a.json");
    for path in ["/s/a.json", "/s/./a.json", "/s/folder.json", "/s/link.json"] {
        let err = p
            .create_new_file(Path::new(path), b"template")
            .expect_err("something is there");
        assert_eq!(err.kind(), io::ErrorKind::AlreadyExists, "{path}");
    }
    assert_eq!(p.file("/s/a.json"), Some(b"mine".to_vec()));
    assert_eq!(p.file("/s/folder.json"), None);
    assert_eq!(p.file("/s/link.json"), None);
}

#[test]
fn creating_under_a_file_fails_and_leaves_it() {
    let p = MemoryPlatform::new().with_file("/config", "a file, not a folder");
    let err = p
        .create_new_file(Path::new("/config/snippets/markdown.json"), b"{}")
        .expect_err("a file is in the way");
    assert_eq!(err.kind(), io::ErrorKind::NotADirectory);
    assert_eq!(p.file_paths(), vec!["/config".to_owned()]);
    assert!(!p.is_dir("/config/snippets"));
}
