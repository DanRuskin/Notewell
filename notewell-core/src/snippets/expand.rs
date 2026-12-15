//! A snippet body turned into the text to insert and where the caret goes in it.
//!
//! The body is read with VS Code's grammar (`syntax.rs`) and written out with its variables
//! resolved (`variables.rs`). Tab stops are not interactive yet, so they are written as VS
//! Code would show them before the user tabs on: `$1` is nothing, `${1:default}` its default
//! (itself expanded), `${1|a,b|}` its first choice. VS Code fills every copy of a tab stop with
//! the first one's default (mirrors); here a bare `$1` stays empty. The caret goes where the
//! user would type first: at `$0` when the body has one, else after the default of the
//! lowest-numbered tab stop (its first occurrence), else after the first unknown variable
//! (VS Code makes those placeholders), else at the end.
//!
//! Variable transforms (`${TM_FILENAME/(.*)/$1/}`) are read but not applied: the variable's
//! plain value is inserted. Each line of the body after the first gets the indentation of the
//! line the snippet goes into, as VS Code does; text a variable inserts (a multi-line
//! clipboard) is left as it is. VS Code also converts the body's own tabs to the editor's
//! indentation setting; Notewell inserts them as written.

use std::collections::BTreeMap;
use std::path::PathBuf;

use super::clock::LocalDateTime;
use super::syntax::{parse, Node};
use super::variables::{resolve, Random, Resolved};

/// Everything a snippet's variables may read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SnippetContext {
    /// The local date and time (`Platform::local_date_time`).
    pub now: LocalDateTime,
    /// The document's file; `None` for a tab that has none yet.
    pub file_path: Option<PathBuf>,
    /// The whole line the snippet goes into, before insertion (`TM_CURRENT_LINE`); its leading
    /// spaces and tabs indent the body's following lines.
    pub current_line: String,
    /// The word under the caret (`TM_CURRENT_WORD`); empty when there is none.
    pub current_word: String,
    /// The line's zero-based index (`TM_LINE_INDEX`; `TM_LINE_NUMBER` is one more).
    pub line_index: usize,
    /// The clipboard's text (`CLIPBOARD`), `None` when it holds none.
    pub clipboard: Option<String>,
    /// Seeds `RANDOM`, `RANDOM_HEX` and `UUID`: the same seed gives the same text. The editor
    /// passes [`random_seed`](super::random_seed)'s.
    pub random_seed: u64,
}

/// A snippet ready to insert.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Expansion {
    /// The text to insert.
    pub text: String,
    /// Where the caret belongs, a byte offset into `text` (always on a character boundary).
    pub caret: usize,
}

/// `body` (VS Code snippet syntax) expanded in `context`. Never fails: syntax that does not
/// parse is inserted as written.
pub fn expand(body: &str, context: &SnippetContext) -> Expansion {
    let nodes = parse(body);
    let indent: String = context
        .current_line
        .chars()
        .take_while(|c| *c == ' ' || *c == '\t')
        .collect();
    let mut writer = Writer {
        context,
        random: Random::new(context.random_seed),
        indent: &indent,
        text: String::with_capacity(body.len()),
        final_stop: None,
        stops: BTreeMap::new(),
        first_unknown: None,
    };
    writer.write(&nodes);
    let caret = writer
        .final_stop
        .or_else(|| writer.stops.values().next().copied())
        .or(writer.first_unknown)
        .unwrap_or(writer.text.len());
    Expansion {
        text: writer.text,
        caret,
    }
}

struct Writer<'a> {
    context: &'a SnippetContext,
    random: Random,
    indent: &'a str,
    text: String,
    /// Where `$0` ended up.
    final_stop: Option<usize>,
    /// Where each numbered tab stop's first occurrence ended (after its default).
    stops: BTreeMap<u32, usize>,
    /// Where the first unknown variable ended.
    first_unknown: Option<usize>,
}

impl Writer<'_> {
    fn write(&mut self, nodes: &[Node]) {
        for node in nodes {
            match node {
                Node::Text(literal) => self.write_literal(literal),
                Node::TabStop { index, children } => {
                    self.write(children);
                    let at = self.text.len();
                    if *index == 0 {
                        self.final_stop.get_or_insert(at);
                    } else {
                        self.stops.entry(*index).or_insert(at);
                    }
                }
                Node::Variable { name, default } => {
                    match resolve(name, self.context, &mut self.random) {
                        Resolved::Value(value) => self.text.push_str(&value),
                        Resolved::Unavailable => {
                            if let Some(default) = default {
                                self.write(default);
                            }
                        }
                        Resolved::Unknown => {
                            match default {
                                Some(default) => self.write(default),
                                None => self.text.push_str(name),
                            }
                            self.first_unknown.get_or_insert(self.text.len());
                        }
                    }
                }
            }
        }
    }

    /// Body text, each line break followed by the insertion line's indentation.
    fn write_literal(&mut self, literal: &str) {
        let mut lines = literal.split('\n');
        if let Some(first) = lines.next() {
            self.text.push_str(first);
        }
        for line in lines {
            self.text.push('\n');
            self.text.push_str(self.indent);
            self.text.push_str(line);
        }
    }
}
