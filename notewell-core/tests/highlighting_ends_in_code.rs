//! A broad regression net for highlighting that carries state between lines: ordinary, valid
//! source in every language must end in `LineState::Code`. A construct the tokenizer
//! misreads (an escape it does not know, a regex taken for a comment, a heredoc it does not
//! track) tends to open a string or comment that never closes, colouring the rest of the
//! file; this catches that. It runs Notewell's own sources (`samples.rs`, which the web demo
//! shows) and a small realistic snippet per language. The construct-by-construct cases live in
//! `highlighting_state.rs`.
//!
//! The same texts, random edits of them and random text check the state-only scan the editor
//! runs over the lines it does not paint (`next_state_from`, the highlighter's `next_state`):
//! for every language, line by line, it must find the state `highlight_line_from` ends in.
//!
//! The snippets, repeated into documents of a few hundred lines, check the editor's colours
//! after a jump to the end (Ctrl+End), which walks every line above the view through the
//! state-only scan: in a `TextArea` with Notewell's highlighter they must paint exactly as in
//! one whose walk highlights each line in full (agg-gui's default `next_state`), as a
//! from-scratch highlight from the top would. So again after an edit at the top that opens a
//! comment or string, and after the edit is taken out, for every language.

use std::path::Path;
use std::sync::Arc;

use agg_gui::widget::paint_subtree;
use agg_gui::{
    Color, Event, Font, Framebuffer, GfxCtx, Key, Modifiers, Size, StatefulHighlighter, TextArea,
    Widget,
};
use notewell_core::highlight::{
    highlight_line_from, next_state_from, LineState, SyntaxHighlighter,
};
use notewell_core::samples::SAMPLE_FILES;
use notewell_core::Language;

/// The state each line of `text` ends in, threading it from the top.
fn states(lang: Language, text: &str) -> Vec<LineState> {
    let mut state = LineState::Code;
    text.lines()
        .map(|line| {
            state = highlight_line_from(lang, line, state).1;
            state
        })
        .collect()
}

/// `text` ends in `Code`; the message names the first line of the construct left open.
fn assert_ends_in_code(lang: Language, name: &str, text: &str) {
    let states = states(lang, text);
    if states.last().is_some_and(|s| *s != LineState::Code) {
        let open_from = states
            .iter()
            .rposition(|s| *s == LineState::Code)
            .map_or(0, |i| i + 1);
        let line = text.lines().nth(open_from).unwrap_or("");
        panic!(
            "{name} ({lang:?}) ends in {:?}, left open at line {}: {line:?}",
            states.last(),
            open_from + 1
        );
    }
}

#[test]
fn notewell_sources_end_in_code() {
    let mut checked = 0;
    for (path, text) in SAMPLE_FILES {
        let lang = Language::from_path(Path::new(path));
        if lang == Language::Plain {
            continue;
        }
        assert_ends_in_code(lang, path, text);
        checked += 1;
    }
    assert!(checked > 20, "only {checked} sample files highlighted");
}

const RUST: &str = r##"
//! Module docs with a quote: "it's
#![allow(dead_code)]
/* block /* nested */ still */
#[deprecated(note = "use `bar`
    instead")]
#[derive(Debug, Clone)]
struct S<'a> { name: &'a str, c: char }
fn f<'a>(s: &'a str) -> &'a str {
    let raw = r#"a "quoted" # thing"#;
    let multi = "one
two";
    let b = b'\'';
    let c = '"';
    'outer: loop { break 'outer; }
    let _ = (raw, multi, b, c);
    s
}
"##;

const C: &str = r#"
#include <stdio.h>
#define QUOTE '"'
/* a block
 * comment */
int main(void) {
    char c = '\'';
    const char *s = "a \"b\" // not a comment";
    printf("%s %c\n", s, c); // done
    return 0;
}
"#;

const CPP: &str = r#"
#include <string>
// It's C++
auto json = R"json({"a": "b /* c"})json";
auto lines = R"(
first */ "
)";
std::string s = u8"text";
int n = 1'000'000;
template <typename T> T id(T t) { return t; }
"#;

const CSHARP: &str = r#####"
using System;
// It's C#
var path = @"C:\temp\";
var quoted = @"say ""hi""
and more";
var name = $"x {y} \"z\"";
var raw = """
    { "a": "/* b" }
    """;
var raw4 = $$""""
    """ inside {{x}}
    """";
char c = '\'';
"#####;

const JAVA: &str = r#"
package demo;
// It's Java
@Override
public String toString() {
    String block = """
        <p>"/* not a comment"</p>
        """;
    char c = '\'';
    return "a \"b\"" + block + c;
}
"#;

const JAVASCRIPT: &str = r#"
// It's JavaScript
const trimmed = p.replace(/\/*$/, '');
const ticks = p.replace(/`/g, '');
const slash = /[/"'`]+/gi.test(s) ? a / b / c : `t ${x} '`;
const html = `<!-- ${a} -->
multi`;
if (/\/\*/.test(s)) { x = y / 2; }
function f() { return /"/.source; }
/* block
 * comment */
"#;

const TYPESCRIPT: &str = r#"
// It's TypeScript
interface P { name: string; }
const re: RegExp = /^'(.*)'$/;
const n = (a as number) / 2 / 3;
@Component({ selector: 'app' })
class A { f(): string { return s.replace(/"/g, "'"); } }
"#;

const PYTHON: &str = r##"
# It's Python
def f(x):
    """Doc "string"
    more"""
    s = 'it\'s'
    r = r"C:\temp\"" if x else rb'\d'
    t = f'''{x}
    '''
    return "#not a comment"  # a comment
"##;

const GO: &str = r#"
package main
// It's Go
import "fmt"
func main() {
    raw := `C:\temp\
multi`
    r := '\''
    fmt.Println("a \"b\"", raw, r) /* done */
}
"#;

const SHELL: &str = r#"
#!/usr/bin/env bash
# It's a script
set -euo pipefail
name="it's \"quoted\""
echo it\'s fine;# don't
echo $'a \'b\''
cat <<EOF > out.txt
it's $name "unclosed
EOF
cat <<-'END'
	literal $x '
	END
case "$1" in
  a) echo "a" ;;
esac
echo $(( 1 << 2 )) ${#arr[@]} $# a#b
"#;

const MAKEFILE: &str = "# It's a Makefile\n\
CC ?= cc\n\
SRC := $(wildcard src/*.c) # don't\n\
all: app\n\
\t@echo \"building $@\" ;# quiet\n\
\t$(CC) -o $@ $^ -DNAME='\"app\"'\n\
\tfor f in $$(ls); do echo $$f; done\n\
.PHONY: all\n";

const DOCKERFILE: &str = "# syntax=docker/dockerfile:1\n\
FROM rust:1.88 AS build\n\
# It's a Dockerfile\n\
RUN apt-get update && \\\n\
    apt-get install -y git # don't cache\n\
RUN <<EOF\n\
echo \"it's a heredoc\n\
EOF\n\
COPY --from=build /app/target/release/app /usr/local/bin/\n\
CMD [\"app\", \"--port\", \"80\"]\n";

const POWERSHELL: &str = r#"
# It's PowerShell
$dir = "C:\temp\"
$q = "say `"hi`" now"
$s = @"
"quoted" and 'single' $dir
"@
$t = @'
literal "@ not yet
'@ | Out-File x.txt
<# help
#>
if ($dir -eq 'it''s') { Write-Host "ok" }
"#;

const SQL: &str = r#"
-- It's SQL
SELECT 'it''s', "col" FROM t /* block
comment */ WHERE a = 'multi
line';
"#;

const HTML: &str = r#"
<!DOCTYPE html>
<!-- It's HTML -->
<html>
<head>
<style>
  a::before { content: "<!--"; }
</style>
<script>
  const s = "<!--";
  if (a <!--b) {}
</script>
<script src="x.js"></script>
</head>
<body><p class="a">It's &amp; done</p></body>
</html>
"#;

const XML: &str = r#"
<?xml version="1.0"?>
<!-- It's XML -->
<root a="it's">
  <![CDATA[ <not> "a tag"
  ]]>
</root>
"#;

const CSS: &str = r#"
/* It's CSS */
a::before { content: "it's"; color: #fff; }
.b { background: url('x.png'); }
"#;

const JSON: &str = r#"
{
  "a": "it's \"quoted\"",
  "b": [1, 2.5, true, null]
}
"#;

const YAML: &str = r#"
# It's YAML
a: "it's"
b: 'it''s'
c: |
  it's "text
"#;

const TOML: &str = r#"
# It's TOML
a = "it's \"q\""
b = '''
multi "line'''
c = """
x"""
[table]
"#;

const MARKDOWN: &str = r#"
# It's Markdown

- item
   ```rust
   let s = "unclosed
   ```
    ```
# Heading

~~~
code
~~~
"#;

/// Every snippet above: `(language, name, text)`.
const SNIPPETS: [(Language, &str, &str); 21] = [
    (Language::Rust, "Rust", RUST),
    (Language::C, "C", C),
    (Language::Cpp, "C++", CPP),
    (Language::CSharp, "C#", CSHARP),
    (Language::Java, "Java", JAVA),
    (Language::JavaScript, "JavaScript", JAVASCRIPT),
    (Language::TypeScript, "TypeScript", TYPESCRIPT),
    (Language::Python, "Python", PYTHON),
    (Language::Go, "Go", GO),
    (Language::Shell, "Shell", SHELL),
    (Language::Shell, "Makefile", MAKEFILE),
    (Language::Shell, "Dockerfile", DOCKERFILE),
    (Language::PowerShell, "PowerShell", POWERSHELL),
    (Language::Sql, "SQL", SQL),
    (Language::Html, "HTML", HTML),
    (Language::Xml, "XML", XML),
    (Language::Css, "CSS", CSS),
    (Language::Json, "JSON", JSON),
    (Language::Yaml, "YAML", YAML),
    (Language::Toml, "TOML", TOML),
    (Language::Markdown, "Markdown", MARKDOWN),
];

#[test]
fn realistic_snippets_end_in_code() {
    let snippets = SNIPPETS;
    for (lang, name, text) in snippets {
        assert_ends_in_code(lang, name, text);
    }
    // Every highlighted language is covered.
    for lang in Language::ALL {
        assert!(
            lang == Language::Plain || snippets.iter().any(|(l, _, _)| *l == lang),
            "no snippet for {lang:?}"
        );
    }
}

/// Thread `text` through `lang` line by line, checking at each line that the state-only scan
/// finds the state highlighting ends in, from the same state.
fn assert_next_state_matches(lang: Language, name: &str, text: &str) {
    let mut state = LineState::Code;
    for (n, line) in text.split('\n').enumerate() {
        let after = highlight_line_from(lang, line, state).1;
        assert_eq!(
            next_state_from(lang, line, state),
            after,
            "{name} as {lang:?}, line {n} {line:?} entered in {state:?}"
        );
        state = after;
    }
}

/// A small deterministic generator (xorshift), so a failure replays.
struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n.max(1) as u64) as usize
    }
}

#[test]
fn the_state_only_scan_ends_where_highlighting_ends() {
    // Every snippet and sample file in every language (a text in another language's
    // tokenizer reaches states its own never does).
    let texts = SNIPPETS
        .iter()
        .map(|(_, name, text)| (*name, *text))
        .chain(SAMPLE_FILES.iter().map(|(path, text)| (*path, *text)));
    for (name, text) in texts {
        for lang in Language::ALL {
            assert_next_state_matches(lang, name, text);
        }
    }
    // The adapter the editor installs answers with the same scan.
    for (lang, name, text) in SNIPPETS {
        let highlighter = SyntaxHighlighter::new(lang);
        let mut state = LineState::Code;
        for line in text.split('\n') {
            let (_, after) = highlighter.highlight_line(line, &state);
            assert_eq!(
                highlighter.next_state(line, &state),
                after,
                "{name}: {line:?}"
            );
            state = after;
        }
    }
    // Random edits of the snippets: delimiters, quotes, escapes and line breaks put in or
    // taken out, every language checked after each.
    let pieces = [
        "/*",
        "*/",
        "\"",
        "'",
        "`",
        "\\",
        "\n",
        "\"\"\"",
        "'''",
        "#",
        "//",
        "<!--",
        "-->",
        "<<EOF\n",
        "\nEOF\n",
        "@\"",
        "\"@",
        "r#\"",
        "\"#",
        "R\"x(",
        ")x\"",
        "${",
        "}",
        "```\n",
        "<script>",
        "</script>",
        "<![CDATA[",
        "]]>",
        "$'",
        "é",
        "漢",
        " ",
        "x",
    ];
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    for (_, name, snippet) in SNIPPETS {
        let mut text = snippet.to_owned();
        for round in 0..40 {
            let bounds: Vec<usize> = (0..=text.len())
                .filter(|&i| text.is_char_boundary(i))
                .collect();
            let at = bounds[rng.below(bounds.len())];
            if rng.below(3) == 0 {
                let end = bounds
                    [(bounds.partition_point(|&b| b <= at) + rng.below(6)).min(bounds.len() - 1)];
                text.replace_range(at..end.max(at), "");
            } else {
                text.insert_str(at, pieces[rng.below(pieces.len())]);
            }
            for lang in Language::ALL {
                assert_next_state_matches(lang, &format!("{name} edit {round}"), &text);
            }
        }
    }
    // Random text from an alphabet of delimiters.
    let alphabet: Vec<char> = concat!(
        "abc_09 \t.\"'`\\/*#<>!?-[](){}:;=,$@&~r\n\n",
        "\"\"\"''''//**##<!--->]]>```~~~",
        "é漢字🙂",
    )
    .chars()
    .collect();
    for n in 0..300 {
        let len = rng.below(400);
        let text: String = (0..len)
            .map(|_| alphabet[rng.below(alphabet.len())])
            .collect();
        for lang in Language::ALL {
            assert_next_state_matches(lang, &format!("random text {n}"), &text);
        }
    }
    // Random code-like lines: mostly words, numbers and operators, with a comment, quote or
    // other opener now and then and a line comment at the end of many, so the scan's fast
    // path (`clike/skip.rs`) settles many lines and the tokenizer the rest.
    let words = [
        "let", "x_1", "value", "3.5e-2", "0x1F", "1..2", "-", "+", "--", "-1", "=", "==", "(", ")",
        "{", "}", "[", "]", ";", ",", ".", ":", "&", "|", "!", "?", "%", "^", "~", "*", "/", "<",
        ">", "<<", "@a.b", "-eq", "é", "漢字", "\t", " ", " ", " ",
    ];
    let rare = [
        "\"", "'", "`", "/*", "*/", "#", "#[", "r#\"", "$", "${#", "$'", "@\"", "\\", "<<EOF",
        "\"\"\"", "'''", "R\"x(", "<#", "#>",
    ];
    let tails = [
        "", "", " // note", " # note", " -- note", "// it's", "#it's", "--'",
    ];
    for n in 0..300 {
        let mut text = String::new();
        for _ in 0..rng.below(30) {
            for _ in 0..rng.below(12) {
                let piece = if rng.below(8) == 0 {
                    rare[rng.below(rare.len())]
                } else {
                    words[rng.below(words.len())]
                };
                text.push_str(piece);
                if rng.below(2) == 0 {
                    text.push(' ');
                }
            }
            text.push_str(tails[rng.below(tails.len())]);
            text.push('\n');
        }
        for lang in Language::ALL {
            assert_next_state_matches(lang, &format!("random code {n}"), &text);
        }
    }
}

/// The reference for the editor's jump: Notewell's highlighter with agg-gui's default
/// `next_state`, which highlights the line in full and drops its spans, so every line the
/// area walks past is carried as a highlight from the top carries it.
struct FullScan(SyntaxHighlighter);

impl StatefulHighlighter for FullScan {
    type State = LineState;

    fn highlight_line(
        &self,
        line: &str,
        state_in: &LineState,
    ) -> (Vec<(usize, usize, Color)>, LineState) {
        self.0.highlight_line(line, state_in)
    }
}

const JUMP_FONT: &[u8] = include_bytes!("../assets/fonts/CascadiaCode.ttf");
const JUMP_SIZE: Size = Size {
    width: 360.0,
    height: 200.0,
};

/// A frameless, unwrapped editor area over `text` with the caret at the start, as the editor
/// opens a file, highlighted by `highlighter`.
fn jump_area(font: &Arc<Font>, text: &str, highlighter: impl StatefulHighlighter) -> TextArea {
    let history = TextArea::new(Arc::clone(font))
        .with_text(text.to_owned())
        .history();
    let area = TextArea::new(Arc::clone(font))
        .with_history(history)
        .with_font_size(10.0)
        .with_word_wrap(false)
        .with_frame(false)
        .with_autocorrect(false)
        .with_stateful_highlighter(highlighter);
    {
        let state = area.edit_state();
        let mut st = state.borrow_mut();
        st.cursor = 0;
        st.anchor = 0;
    }
    area
}

/// The same document in an area with Notewell's highlighter and in one with the full-scan
/// reference, driven by the same keys.
struct JumpPair {
    fast: TextArea,
    full: TextArea,
    fb: Framebuffer,
    name: String,
}

impl JumpPair {
    fn new(lang: Language, name: &str, text: &str) -> JumpPair {
        JumpPair::with(SyntaxHighlighter::new(lang), lang, name, text)
    }

    /// The pair with `fast` in place of Notewell's highlighter.
    fn with(fast: impl StatefulHighlighter, lang: Language, name: &str, text: &str) -> JumpPair {
        let font = Arc::new(Font::from_slice(JUMP_FONT).expect("bundled font"));
        let mut pair = JumpPair {
            fast: jump_area(&font, text, fast),
            full: jump_area(&font, text, FullScan(SyntaxHighlighter::new(lang))),
            fb: Framebuffer::new(JUMP_SIZE.width as u32, JUMP_SIZE.height as u32),
            name: format!("{name} as {lang:?}"),
        };
        pair.frame("opening");
        pair
    }

    /// `key` to both areas, with the platform's command modifier when `command`.
    fn key(&mut self, key: Key, command: bool) {
        let mac = agg_gui::current_platform() == agg_gui::Platform::MacOS;
        let modifiers = Modifiers {
            ctrl: command && !mac,
            meta: command && mac,
            ..Modifiers::default()
        };
        for area in [&mut self.fast, &mut self.full] {
            area.on_event(&Event::KeyDown {
                key: key.clone(),
                modifiers,
            });
        }
    }

    /// A frame of `area` on a cleared framebuffer (the frameless area paints no background).
    fn paint(area: &mut TextArea, fb: &mut Framebuffer) -> Vec<u8> {
        fb.pixels_mut().fill(0);
        area.layout(JUMP_SIZE);
        let mut ctx = GfxCtx::new(fb);
        paint_subtree(area, &mut ctx);
        fb.pixels().to_vec()
    }

    /// A frame of each area: `(fast, full)` pixels.
    fn frames(&mut self) -> (Vec<u8>, Vec<u8>) {
        let fast = Self::paint(&mut self.fast, &mut self.fb);
        let full = Self::paint(&mut self.full, &mut self.fb);
        (fast, full)
    }

    /// A frame of both areas, which must hold the same text and paint the same pixels; returns
    /// the reference's pixels.
    fn frame(&mut self, after: &str) -> Vec<u8> {
        let (fast, full) = self.frames();
        let text = |a: &TextArea| a.edit_state().borrow().text.clone();
        assert_eq!(text(&self.fast), text(&self.full), "{}", self.name);
        assert!(
            fast == full,
            "{}: after {after}, the editor's colours differ from a full highlight",
            self.name
        );
        full
    }
}

#[test]
fn colours_after_a_jump_to_the_end_equal_a_full_highlight() {
    agg_gui::ui_thread::mark_current_thread_as_ui_thread_with_own_queue();
    // Openers typed at the top, one at a time, each taken out again before the next.
    let edits = [
        "/*",
        "\"",
        "'",
        "`",
        "\"\"\"",
        "'''",
        "<!--",
        "<#",
        "@\"",
        "r#\"",
        "R\"x(",
        "<<EOF",
        "```",
        "<script>",
        "<![CDATA[",
        "$'",
        "{\"a\": \"",
    ];
    for (lang, name, snippet) in SNIPPETS {
        let mut text = String::new();
        while text.lines().count() < 400 {
            text.push_str(snippet);
        }
        let mut pair = JumpPair::new(lang, name, &text);
        pair.key(Key::End, true);
        let end = pair.frame("Ctrl+End");
        for edit in edits {
            pair.key(Key::Home, true);
            for c in edit.chars() {
                pair.key(Key::Char(c), false);
            }
            pair.frame(&format!("typing {edit:?} at the top"));
            pair.key(Key::End, true);
            pair.frame(&format!("{edit:?} at the top, Ctrl+End"));
            pair.key(Key::Home, true);
            for _ in edit.chars() {
                pair.key(Key::Delete, false);
            }
            pair.key(Key::End, true);
            let back = pair.frame(&format!("{edit:?} taken out, Ctrl+End"));
            assert!(
                back == end,
                "{name}: {edit:?} taken out leaves other colours"
            );
        }
    }
}

/// A state-only scan that forgets every construct a line leaves open.
struct ForgetsState(SyntaxHighlighter);

impl StatefulHighlighter for ForgetsState {
    type State = LineState;

    fn highlight_line(
        &self,
        line: &str,
        state_in: &LineState,
    ) -> (Vec<(usize, usize, Color)>, LineState) {
        self.0.highlight_line(line, state_in)
    }

    fn next_state(&self, _: &str, _: &LineState) -> LineState {
        LineState::Code
    }
}

/// The comparison above sees a wrong walk: a scan that loses the state of a Rust comment
/// opened at the top, and left open to the end, paints the end in other colours.
#[test]
fn a_walk_that_loses_the_state_paints_other_colours_at_the_end() {
    agg_gui::ui_thread::mark_current_thread_as_ui_thread_with_own_queue();
    let mut text = String::from("/* opened at the top, never closed\n");
    while text.lines().count() < 400 {
        text.push_str(RUST);
    }
    let lang = Language::Rust;
    let mut pair = JumpPair::with(ForgetsState(SyntaxHighlighter::new(lang)), lang, "", &text);
    pair.key(Key::End, true);
    let (fast, full) = pair.frames();
    assert!(fast != full, "the comparison misses a lost state");
}

/// Lines built so that a byte the scan's fast path (`clike/skip.rs`) failed to stop at would
/// hide an opener behind what looks like a line comment: a `//` or `#` that the tokenizer
/// takes as part of an escape, a variable, an attribute, a char literal or an include, with a
/// comment or string opened after it.
#[test]
fn the_state_only_scan_agrees_on_lines_built_to_trip_its_fast_path() {
    let lines = [
        "echo \\# 'open",
        "echo \\#x 'open",
        "Write-Host `# 'open",
        "echo ${#arr[@]} 'open",
        "echo $# 'open",
        "$x = ${#} 'open",
        "#include <a//b> /* open",
        "#include <a#b> 'open",
        "#[a(b//c)] /* open",
        "#![a(b//c)] /* open",
        "let c = '//' /* open",
        "let c = '#' /* open",
        "let s = r#\"a//b\"# /* open",
        "x = a / b // c /* d",
        "x = /a//b/ + 1 /* open",
        "@a//b /* open",
        "@'// open",
        "-x // c -- d /* open",
        "SELECT 1e-5--3 'open",
        "a-- 'open",
    ];
    for line in lines {
        for lang in Language::ALL {
            assert_next_state_matches(lang, line, line);
            assert_next_state_matches(lang, line, &format!("{line}\nnext"));
        }
    }
}
