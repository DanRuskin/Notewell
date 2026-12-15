//! VS Code's snippet syntax read into a tree (`expand.rs` turns the tree into text).
//!
//! The grammar, as VS Code documents it:
//!
//! ```text
//! any         ::= tabstop | placeholder | choice | variable | text
//! tabstop     ::= '$' int | '${' int '}' | '${' int transform '}'
//! placeholder ::= '${' int ':' any '}'
//! choice      ::= '${' int '|' text (',' text)* '|}'
//! variable    ::= '$' var | '${' var '}' | '${' var ':' any '}' | '${' var transform '}'
//! transform   ::= '/' regex '/' (format | text)+ '/' options
//! var         ::= [_a-zA-Z] [_a-zA-Z0-9]*
//! int         ::= [0-9]+
//! ```
//!
//! In text, `\` escapes `$`, `}` and `\`; in a choice's options it escapes `,`, `|` and `\`; a
//! backslash before anything else is itself. Like VS Code's parser, anything that does not
//! fit the grammar is text as written: a `$` that starts no construct is a literal `$` and
//! reading goes on from the character after it (so `${1:${2:x}` reads as `${1:` then the
//! placeholder `x`). Transforms are read so they can be skipped, and a transformed variable or
//! tab stop stands for the plain one.
//!
//! Malformed input must not cost more than its length: each `$` position's result (the node
//! and where it ends, or a failure) is remembered the first time it is read and reused
//! whenever reading reaches that position again, so a failed attempt is never re-read; an
//! inner placeholder that reaches the end unclosed fails every placeholder around it at once
//! (they would reach the end too). A `$` inside [`MAX_NESTING`] enclosing constructs is text,
//! so the recursion stays shallow whatever the input.
//!
//! The memo is keyed by position alone, not by the depth the position was first read at, and
//! below the limit that makes no difference: a construct reads the same at any depth. At the
//! limit it does: a construct first read too deep is remembered as failed, and one read just
//! inside the limit is remembered with its too-deep inner constructs as text. If an enclosing
//! placeholder then fails and reading goes on from the character after its `$`, reaching those
//! positions at a shallower depth, they stay text there although they would fit. Only a body
//! nested past `MAX_NESTING` is affected, and keying by depth as well would re-read a position
//! once per depth it is reached at.

use std::collections::HashMap;

/// How deep placeholders may nest before the rest is read as text.
pub const MAX_NESTING: usize = 32;

/// One piece of a snippet body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Node {
    /// Literal text (escapes already resolved).
    Text(String),
    /// A tab stop (`$1`), placeholder (`${1:default}`, the default in `children`) or choice
    /// (`${1|a,b|}`, the first option as the only child). Index 0 is the final caret.
    TabStop { index: u32, children: Vec<Node> },
    /// A variable (`$NAME`, `${NAME}`, `${NAME:default}`).
    Variable {
        name: String,
        default: Option<Vec<Node>>,
    },
}

/// The tree of `body`. Never fails: what is not syntax is text.
pub fn parse(body: &str) -> Vec<Node> {
    let mut parser = Parser {
        text: body,
        bytes: body.as_bytes(),
        pos: 0,
        depth: 0,
        memo: HashMap::new(),
        unclosed: false,
    };
    match parser.sequence(false) {
        Some(nodes) => nodes,
        None => vec![Node::Text(body.to_owned())],
    }
}

/// How an attempt at a `$` construct ended, remembered by its starting position alone (see
/// the module header for what that means at the nesting limit).
#[derive(Clone)]
enum Attempt {
    Parsed(Node, usize),
    /// Not a construct; `true` when it failed by reaching the end inside a placeholder.
    Failed(bool),
}

struct Parser<'a> {
    text: &'a str,
    bytes: &'a [u8],
    pos: usize,
    depth: usize,
    memo: HashMap<usize, Attempt>,
    /// Set when a placeholder's contents reach the end of the body without their `}`.
    unclosed: bool,
}

impl Parser<'_> {
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    /// Nodes up to the end (`inside` false) or up to the unescaped `}` closing a placeholder
    /// (`inside` true, the `}` left for the caller). `None` when `inside` and the end comes
    /// first.
    fn sequence(&mut self, inside: bool) -> Option<Vec<Node>> {
        let mut nodes = Vec::new();
        let mut text = String::new();
        loop {
            let Some(byte) = self.peek() else {
                if inside {
                    self.unclosed = true;
                    return None;
                }
                break;
            };
            match byte {
                b'}' if inside => break,
                b'\\' => match self.bytes.get(self.pos + 1) {
                    Some(&escaped @ (b'$' | b'}' | b'\\')) => {
                        text.push(char::from(escaped));
                        self.pos += 2;
                    }
                    _ => {
                        text.push('\\');
                        self.pos += 1;
                    }
                },
                b'$' => {
                    if !inside {
                        // A fresh attempt from the top level: earlier unclosed ends are settled.
                        self.unclosed = false;
                    }
                    match self.dollar() {
                        Some(node) => {
                            if !text.is_empty() {
                                nodes.push(Node::Text(std::mem::take(&mut text)));
                            }
                            nodes.push(node);
                        }
                        None if inside && self.unclosed => return None,
                        None => {
                            text.push('$');
                            self.pos += 1;
                        }
                    }
                }
                _ => {
                    // A run of ordinary text up to the next byte with a meaning. Those are all
                    // ASCII, so the slice ends on a character boundary.
                    let start = self.pos;
                    let end = self.bytes[start + 1..]
                        .iter()
                        .position(|b| matches!(b, b'$' | b'\\' | b'}'))
                        .map_or(self.bytes.len(), |at| start + 1 + at);
                    text.push_str(&self.text[start..end]);
                    self.pos = end;
                }
            }
        }
        if !text.is_empty() {
            nodes.push(Node::Text(text));
        }
        Some(nodes)
    }

    /// The construct starting at the `$` under `pos`, moving past it; `None` (with `pos`
    /// unchanged) when there is none.
    fn dollar(&mut self) -> Option<Node> {
        let start = self.pos;
        if let Some(attempt) = self.memo.get(&start).cloned() {
            return match attempt {
                Attempt::Parsed(node, end) => {
                    self.pos = end;
                    Some(node)
                }
                Attempt::Failed(unclosed) => {
                    self.unclosed |= unclosed;
                    None
                }
            };
        }
        let result = if self.depth >= MAX_NESTING {
            None
        } else {
            self.depth += 1;
            let result = self.construct();
            self.depth -= 1;
            result
        };
        match result {
            Some(node) => {
                self.memo
                    .insert(start, Attempt::Parsed(node.clone(), self.pos));
                Some(node)
            }
            None => {
                self.pos = start;
                self.memo.insert(start, Attempt::Failed(self.unclosed));
                None
            }
        }
    }

    /// Everything after the `$`; may leave `pos` anywhere on failure.
    fn construct(&mut self) -> Option<Node> {
        self.pos += 1;
        match self.peek()? {
            b'0'..=b'9' => {
                let index = self.int()?;
                Some(Node::TabStop {
                    index,
                    children: Vec::new(),
                })
            }
            b if is_var_start(b) => Some(Node::Variable {
                name: self.var(),
                default: None,
            }),
            b'{' => {
                self.pos += 1;
                match self.peek()? {
                    b'0'..=b'9' => self.braced_tab_stop(),
                    b if is_var_start(b) => self.braced_variable(),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    fn braced_tab_stop(&mut self) -> Option<Node> {
        let index = self.int()?;
        let children = match self.peek()? {
            b'}' => Vec::new(),
            b':' => {
                self.pos += 1;
                self.sequence(true)?
            }
            b'|' => {
                self.pos += 1;
                let first = self.choice()?;
                return Some(Node::TabStop {
                    index,
                    children: vec![Node::Text(first)],
                });
            }
            b'/' => {
                self.transform()?;
                Vec::new()
            }
            _ => return None,
        };
        self.close()?;
        Some(Node::TabStop { index, children })
    }

    fn braced_variable(&mut self) -> Option<Node> {
        let name = self.var();
        let default = match self.peek()? {
            b'}' => None,
            b':' => {
                self.pos += 1;
                Some(self.sequence(true)?)
            }
            b'/' => {
                self.transform()?;
                None
            }
            _ => return None,
        };
        self.close()?;
        Some(Node::Variable { name, default })
    }

    /// Consume the `}` under `pos`.
    fn close(&mut self) -> Option<()> {
        (self.peek()? == b'}').then(|| self.pos += 1)
    }

    /// A choice's options after its first `|`, through the closing `|}`; returns the first.
    /// Every option must be non-empty, as in VS Code.
    fn choice(&mut self) -> Option<String> {
        let mut first: Option<String> = None;
        loop {
            let mut option = String::new();
            loop {
                match self.peek()? {
                    b',' | b'|' => break,
                    b'\\' => {
                        match self.bytes.get(self.pos + 1) {
                            Some(&escaped @ (b',' | b'|' | b'\\')) => {
                                option.push(char::from(escaped));
                                self.pos += 2;
                            }
                            _ => {
                                option.push('\\');
                                self.pos += 1;
                            }
                        };
                    }
                    _ => {
                        let c = self.text[self.pos..].chars().next()?;
                        option.push(c);
                        self.pos += c.len_utf8();
                    }
                }
            }
            if option.is_empty() {
                return None;
            }
            first.get_or_insert(option);
            let separator = self.peek()?;
            self.pos += 1;
            if separator == b'|' {
                self.close()?;
                return first;
            }
        }
    }

    /// Skip a transform, `/regex/format/options` followed by the `}` (left for the caller).
    fn transform(&mut self) -> Option<()> {
        self.pos += 1;
        for _ in 0..2 {
            loop {
                match self.peek()? {
                    b'/' => {
                        self.pos += 1;
                        break;
                    }
                    b'\\' => self.pos += 2,
                    _ => self.pos += 1,
                }
            }
        }
        while self.peek()?.is_ascii_alphabetic() {
            self.pos += 1;
        }
        (self.peek()? == b'}').then_some(())
    }

    /// The decimal number under `pos`; `None` when it does not fit a `u32`.
    fn int(&mut self) -> Option<u32> {
        let start = self.pos;
        while self.peek().is_some_and(|b| b.is_ascii_digit()) {
            self.pos += 1;
        }
        self.text[start..self.pos].parse().ok()
    }

    /// The variable name under `pos` (its first byte already checked).
    fn var(&mut self) -> String {
        let start = self.pos;
        while self
            .peek()
            .is_some_and(|b| b == b'_' || b.is_ascii_alphanumeric())
        {
            self.pos += 1;
        }
        self.text[start..self.pos].to_owned()
    }
}

fn is_var_start(byte: u8) -> bool {
    byte == b'_' || byte.is_ascii_alphabetic()
}
