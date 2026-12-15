//! User snippets, the expansion half (`notewell_core::snippets::expand`): VS Code's snippet
//! syntax (variables, tab stops, placeholders, choices, escapes) turned into the text to insert
//! and the caret's place in it, the indentation of following lines, malformed syntax left as
//! it is written, and the local date and time the date variables read (`LocalDateTime`).

use std::path::PathBuf;

use notewell_core::snippets::{expand, random_seed, LocalDateTime, SnippetContext};

fn monday() -> LocalDateTime {
    // Monday 14 December 2026, 09:05:07 at UTC-08:00.
    LocalDateTime::new(2026, 12, 14, 9, 5, 7, -480).expect("valid")
}

fn context() -> SnippetContext {
    SnippetContext {
        now: monday(),
        file_path: Some(PathBuf::from("/home/me/notes/today.draft.md")),
        current_line: "    word here".to_owned(),
        current_word: "word".to_owned(),
        line_index: 4,
        clipboard: Some("copied".to_owned()),
        random_seed: 42,
    }
}

fn text(body: &str) -> String {
    expand(body, &context()).text
}

/// The expansion with the caret marked as `|`.
fn marked(body: &str) -> String {
    let e = expand(body, &context());
    format!("{}|{}", &e.text[..e.caret], &e.text[e.caret..])
}

#[test]
fn date_and_time_variables() {
    assert_eq!(text("$CURRENT_YEAR"), "2026");
    assert_eq!(text("${CURRENT_YEAR_SHORT}"), "26");
    assert_eq!(text("$CURRENT_MONTH"), "12");
    assert_eq!(text("$CURRENT_MONTH_NAME"), "December");
    assert_eq!(text("$CURRENT_MONTH_NAME_SHORT"), "Dec");
    assert_eq!(text("$CURRENT_DATE"), "14");
    assert_eq!(text("$CURRENT_DAY_NAME"), "Monday");
    assert_eq!(text("$CURRENT_DAY_NAME_SHORT"), "Mon");
    assert_eq!(text("$CURRENT_HOUR"), "09");
    assert_eq!(text("$CURRENT_MINUTE"), "05");
    assert_eq!(text("$CURRENT_SECOND"), "07");
    // 2026-12-14 17:05:07 UTC.
    assert_eq!(text("$CURRENT_SECONDS_UNIX"), "1797267907");
    assert_eq!(text("$CURRENT_TIMEZONE_OFFSET"), "-08:00");
    let mut ctx = context();
    ctx.now = LocalDateTime::new(2026, 3, 1, 0, 0, 0, 330).expect("valid");
    assert_eq!(expand("$CURRENT_TIMEZONE_OFFSET", &ctx).text, "+05:30");
    assert_eq!(
        expand("$CURRENT_MONTH/$CURRENT_DATE $CURRENT_DAY_NAME", &ctx).text,
        "03/01 Sunday"
    );
    ctx.now = LocalDateTime::new(2026, 3, 1, 0, 0, 0, 0).expect("valid");
    assert_eq!(expand("$CURRENT_TIMEZONE_OFFSET", &ctx).text, "+00:00");
}

#[test]
fn file_line_and_clipboard_variables() {
    assert_eq!(text("$TM_FILENAME"), "today.draft.md");
    assert_eq!(text("$TM_FILENAME_BASE"), "today.draft");
    let dir = PathBuf::from("/home/me/notes");
    assert_eq!(text("$TM_DIRECTORY"), dir.display().to_string());
    let file = PathBuf::from("/home/me/notes/today.draft.md");
    assert_eq!(text("$TM_FILEPATH"), file.display().to_string());
    assert_eq!(text("[$TM_SELECTED_TEXT]"), "[]");
    assert_eq!(text("${TM_SELECTED_TEXT:none}"), "none");
    assert_eq!(text("$TM_CURRENT_LINE"), "    word here");
    assert_eq!(text("$TM_CURRENT_WORD"), "word");
    assert_eq!(text("$TM_LINE_INDEX"), "4");
    assert_eq!(text("$TM_LINE_NUMBER"), "5");
    assert_eq!(text("$CLIPBOARD"), "copied");
    // Known variables with no value: the default, else nothing.
    let mut ctx = context();
    ctx.file_path = None;
    ctx.clipboard = None;
    ctx.current_word = String::new();
    assert_eq!(expand("[$TM_FILENAME$CLIPBOARD]", &ctx).text, "[]");
    assert_eq!(expand("${TM_FILENAME:Untitled}", &ctx).text, "Untitled");
    assert_eq!(expand("${CLIPBOARD:empty}", &ctx).text, "empty");
    assert_eq!(expand("${TM_CURRENT_WORD:w}", &ctx).text, "w");
}

#[test]
fn random_variables_follow_the_seed() {
    let random = text("$RANDOM");
    assert_eq!(random.len(), 6);
    assert!(random.bytes().all(|b| b.is_ascii_digit()), "{random}");
    let hex = text("$RANDOM_HEX");
    assert_eq!(hex.len(), 6);
    assert!(hex.bytes().all(|b| b.is_ascii_hexdigit()), "{hex}");
    let uuid = text("$UUID");
    let groups: Vec<usize> = uuid.split('-').map(str::len).collect();
    assert_eq!(groups, vec![8, 4, 4, 4, 12], "{uuid}");
    assert_eq!(&uuid[14..15], "4", "version 4: {uuid}");
    assert!(matches!(&uuid[19..20], "8" | "9" | "a" | "b"), "{uuid}");
    // The same seed gives the same text; two uses in one body differ.
    assert_eq!(text("$UUID $RANDOM"), text("$UUID $RANDOM"));
    let twice = text("$RANDOM_HEX $RANDOM_HEX");
    let (a, b) = twice.split_once(' ').expect("two");
    assert_ne!(a, b);
    let mut other = context();
    other.random_seed = 43;
    assert_ne!(expand("$UUID", &other).text, text("$UUID"));
    let _ = random_seed();
}

#[test]
fn unknown_variables_insert_their_name_or_default() {
    assert_eq!(text("a $NOT_A_VARIABLE b"), "a NOT_A_VARIABLE b");
    assert_eq!(text("${nope}"), "nope");
    assert_eq!(text("${nope:fallback}"), "fallback");
    assert_eq!(text("${nope:$CURRENT_YEAR}"), "2026");
    // It becomes a placeholder, so with no tab stops the caret follows it.
    assert_eq!(marked("x ${nope} y"), "x nope| y");
    assert_eq!(marked("x ${nope} $1y"), "x nope |y");
}

#[test]
fn transforms_are_read_as_the_plain_variable() {
    assert_eq!(text("${TM_FILENAME/(.*)\\..+$/$1/}"), "today.draft.md");
    assert_eq!(text("${CURRENT_YEAR/2/X/g}!"), "2026!");
    assert_eq!(marked("a${1/x/y/}b"), "a|b");
}

#[test]
fn tab_stops_placeholders_and_choices() {
    assert_eq!(marked("fn $1() {}"), "fn |() {}");
    assert_eq!(marked("fn ${1}() {}"), "fn |() {}");
    assert_eq!(marked("fn ${1:name}() {}"), "fn name|() {}");
    assert_eq!(marked("${1|one,two,three|} end"), "one| end");
    assert_eq!(marked("a $2 b $1 c"), "a  b | c");
    assert_eq!(marked("a $1 b $0 c"), "a  b | c");
    assert_eq!(marked("${0:done} $1"), "done| ");
    assert_eq!(marked("plain"), "plain|");
    assert_eq!(marked(""), "|");
    // Nested placeholders: the defaults expand recursively.
    assert_eq!(
        marked("${1:outer ${2:inner} $CURRENT_YEAR}!"),
        "outer inner 2026|!"
    );
    assert_eq!(marked("${2:b} ${1:a}"), "b a|");
    // Choice escapes.
    assert_eq!(text("${1|a\\,b,c|}"), "a,b");
    assert_eq!(text("${1|\\|x|}"), "|x");
}

#[test]
fn escapes() {
    assert_eq!(text("\\$CURRENT_YEAR"), "$CURRENT_YEAR");
    assert_eq!(text("${1:a\\}b}"), "a}b");
    assert_eq!(text("back\\\\slash"), "back\\slash");
    assert_eq!(text("\\n stays"), "\\n stays");
    assert_eq!(text("cost: 5$"), "cost: 5$");
    assert_eq!(text("}"), "}");
}

#[test]
fn following_lines_take_the_lines_indentation() {
    let mut ctx = context();
    ctx.current_line = "\t  - item".to_owned();
    let e = expand("first\nsecond\n\tthird $0", &ctx);
    assert_eq!(e.text, "first\n\t  second\n\t  \tthird ");
    assert_eq!(e.caret, e.text.len());
    // Inside placeholders too, but not inside variable values.
    ctx.clipboard = Some("c1\nc2".to_owned());
    let e = expand("${1:a\nb} $CLIPBOARD", &ctx);
    assert_eq!(e.text, "a\n\t  b c1\nc2");
    assert_eq!(&e.text[..e.caret], "a\n\t  b");
}

#[test]
fn malformed_syntax_is_left_literal() {
    assert_eq!(text("$"), "$");
    assert_eq!(text("${"), "${");
    assert_eq!(text("${}"), "${}");
    assert_eq!(text("${1:"), "${1:");
    assert_eq!(text("${1:abc"), "${1:abc");
    assert_eq!(text("${1|a"), "${1|a");
    assert_eq!(text("${1|a,b|"), "${1|a,b|");
    assert_eq!(text("${1||}"), "${1||}");
    assert_eq!(text("${1x}"), "${1x}");
    assert_eq!(text("${-1}"), "${-1}");
    assert_eq!(text("$ 1"), "$ 1");
    assert_eq!(text("\\"), "\\");
    assert_eq!(text("${1:${2:x}"), "${1:x");
    assert_eq!(text("${1:${2:x}}"), "x");
    assert_eq!(text("${TM_FILENAME/a/b"), "${TM_FILENAME/a/b");
    assert_eq!(text("${99999999999999999999}"), "${99999999999999999999}");
}

#[test]
fn nasty_inputs_never_panic() {
    let table = [
        "$",
        "${",
        "${1:",
        "${1|a",
        "${1:${2:x}}",
        "\\",
        "${1:\\",
        "${1|\\",
        "$$$$",
        "${{{",
        "}}}",
        "${1|,|}",
        "${1|a,|}",
        "${A/",
        "${A//",
        "${A///",
        "${A///g",
        "${A///g}",
        "${0}",
        "$0$0$0",
        "${1:${1:${1}}}",
        "é$é${é}",
        "${1:é",
        "\\é",
        "$\u{0}",
        "${1|é,ü|}",
    ];
    for body in table {
        let e = expand(body, &context());
        assert!(e.caret <= e.text.len(), "{body:?}");
        assert!(e.text.is_char_boundary(e.caret), "{body:?}");
    }
    // A pseudo-random sweep over the characters the syntax gives meaning to.
    let alphabet: Vec<char> = "${}:|,/\\01aZ_é\n ".chars().collect();
    let mut state: u64 = 0x9e37_79b9_7f4a_7c15;
    for _ in 0..3000 {
        let mut body = String::new();
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let len = (state % 24) as usize;
        for _ in 0..len {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            body.push(alphabet[(state % alphabet.len() as u64) as usize]);
        }
        let e = expand(&body, &context());
        assert!(e.text.is_char_boundary(e.caret), "{body:?}");
    }
    // Deep nesting, closed and unclosed, finishes without exhausting the stack.
    let open = "${1:".repeat(20_000);
    let e = expand(&open, &context());
    assert_eq!(e.text, open);
    let closed = format!("{}x{}", "${1:".repeat(5_000), "}".repeat(5_000));
    let e = expand(&closed, &context());
    assert!(e.text.contains('x'));
}

#[test]
fn local_date_times_are_validated() {
    let t = monday();
    assert_eq!(
        (t.year(), t.month(), t.day(), t.weekday()),
        (2026, 12, 14, 1)
    );
    assert_eq!((t.hour(), t.minute(), t.second()), (9, 5, 7));
    assert_eq!(t.unix_seconds(), 1_797_267_907);
    assert_eq!(t.utc_offset_minutes(), -480);
    assert_eq!((t.month_name(), t.month_name_short()), ("December", "Dec"));
    assert_eq!((t.day_name(), t.day_name_short()), ("Monday", "Mon"));
    assert_eq!(
        LocalDateTime::from_unix_seconds(1_797_267_907, -480),
        Some(t)
    );
    let epoch = LocalDateTime::from_unix_seconds(0, 0).expect("valid");
    assert_eq!((epoch.year(), epoch.month(), epoch.day()), (1970, 1, 1));
    assert_eq!(epoch.day_name(), "Thursday");
    let leap = LocalDateTime::new(2024, 2, 29, 23, 59, 59, 0).expect("leap day");
    assert_eq!(leap.day_name(), "Thursday");
    assert!(LocalDateTime::new(2026, 2, 29, 0, 0, 0, 0).is_none());
    assert!(LocalDateTime::new(2026, 13, 1, 0, 0, 0, 0).is_none());
    assert!(LocalDateTime::new(2026, 0, 1, 0, 0, 0, 0).is_none());
    assert!(LocalDateTime::new(2026, 4, 31, 0, 0, 0, 0).is_none());
    assert!(LocalDateTime::new(2026, 1, 1, 24, 0, 0, 0).is_none());
    assert!(LocalDateTime::new(2026, 1, 1, 0, 60, 0, 0).is_none());
    assert!(LocalDateTime::new(2026, 1, 1, 0, 0, 60, 0).is_none());
    assert!(LocalDateTime::new(2026, 1, 1, 0, 0, 0, 24 * 60).is_none());
    assert!(LocalDateTime::new(0, 1, 1, 0, 0, 0, 0).is_none());
    assert!(LocalDateTime::new(10_000, 1, 1, 0, 0, 0, 0).is_none());
    assert!(LocalDateTime::from_unix_seconds(i64::MAX, 0).is_none());
    assert!(LocalDateTime::from_unix_seconds(i64::MIN, 0).is_none());
    assert!(LocalDateTime::from_unix_seconds(0, i32::MAX).is_none());
    // Crossing midnight with the offset.
    let late = LocalDateTime::from_unix_seconds(1_797_292_800, -60).expect("valid");
    assert_eq!((late.day(), late.hour()), (14, 23));
    let year_five = LocalDateTime::new(5, 6, 7, 0, 0, 0, 0).expect("valid");
    let mut ctx = context();
    ctx.now = year_five;
    assert_eq!(
        expand("$CURRENT_YEAR $CURRENT_YEAR_SHORT", &ctx).text,
        "5 5"
    );
    assert!(LocalDateTime::utc_now().year() >= 2024);
}
