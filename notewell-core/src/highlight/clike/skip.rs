//! The fast path of the state-only scan for code (`next_state_from`, which the editor runs over
//! every line it walks past without painting, such as the million lines above the view on a
//! jump to the end of a 100 MB file): a line that starts in code and holds nothing that could
//! open a construct running on to the next line ends in code, and is found so by one pass over
//! its bytes against a table instead of the tokenizer's checks at every byte.
//!
//! [`Triggers`] is a language's table: every byte that starts, or sits inside, something the
//! tokenizer (`scan` in `clike.rs`) treats as more than plain code. [`ends_in_code`] finds the
//! first such byte in the rest of the line. With none, every token before the line end is an
//! identifier, a number or a single char, none of which carries anything to the next line, so
//! the line ends in code. When the first one opens a line comment (`// note`, `# note`,
//! `-- note`), the tokenizer reaches it in code (nothing before it could have swallowed it,
//! as nothing before it was a trigger) and checks line comments first, so it comments out the
//! rest of the line, which ends in code too. Anything else (a quote, `/*`, `#[`, a heredoc's
//! `<<`) goes through the tokenizer.
//!
//! Every byte in a table is ASCII, and an ASCII byte is never part of a longer UTF-8 char, so
//! the byte found is the start of a char the tokenizer steps onto. A token the tokenizer starts
//! on a byte that is not a trigger takes no trigger into it: identifiers are letters, digits
//! and `_`; numbers add `.`, and `+` or `-` before a digit (so never the `--` of an SQL
//! comment); decorators (`@name.name`) and PowerShell's `-eq` take letters, digits, `_` and
//! `.`; prefixed strings (`r"`, `f'`, `r#"`, `R"x(`) begin with a quote or a `#`, which are
//! triggers where they matter. `tests/highlighting_ends_in_code.rs` holds the scan to
//! `highlight_line_from` for every language over real sources, random edits and random text.

use super::Spec;

/// The bytes of a language that stop the fast path (see the module header).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::highlight) struct Triggers([bool; 256]);

impl std::fmt::Debug for Triggers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let bytes: String = (0u8..=255)
            .filter(|b| self.0[usize::from(*b)])
            .map(|b| char::from(b).escape_default().to_string())
            .collect();
        write!(f, "Triggers({bytes:?})")
    }
}

impl Triggers {
    /// Every byte: the fast path never decides, and every line goes through the tokenizer. The
    /// table of a spec that has not been given its own ([`Spec::with_triggers`]), so a spec
    /// that misses its table is slower, never wrong.
    pub(in crate::highlight) const ALL: Triggers = Triggers([true; 256]);

    /// The table for `spec`: the first byte of each line-comment prefix, block-comment opener
    /// and triple quote; every quote, string sigil and the escape outside strings; and the
    /// bytes the language's own constructs start with.
    pub(in crate::highlight) const fn of(spec: &Spec) -> Triggers {
        let mut t = [false; 256];
        let mut k = 0;
        while k < spec.line_comments.len() {
            t[spec.line_comments[k].as_bytes()[0] as usize] = true;
            k += 1;
        }
        if let Some((open, _)) = spec.block_comment {
            t[open.as_bytes()[0] as usize] = true;
        }
        k = 0;
        while k < spec.triple_quotes.len() {
            t[spec.triple_quotes[k].as_bytes()[0] as usize] = true;
            k += 1;
        }
        let lists = [
            spec.quotes,
            spec.raw_quotes,
            spec.multiline_quotes,
            spec.string_sigils,
        ];
        k = 0;
        while k < lists.len() {
            let mut j = 0;
            while j < lists[k].len() {
                t[lists[k][j] as usize] = true;
                j += 1;
            }
            k += 1;
        }
        if let Some(escape) = spec.code_escape {
            t[escape as usize] = true;
        }
        // Heredocs `<<`, `$'…'` strings and `${…}` variables, which may hold a `#`.
        if spec.posix_shell {
            t[b'<' as usize] = true;
            t[b'$' as usize] = true;
        }
        if spec.variables {
            t[b'$' as usize] = true;
        }
        if spec.here_strings {
            t[b'@' as usize] = true;
        }
        // Attributes `#[…]` (raw strings `r#"` too) and lifetimes or char literals.
        if spec.rust {
            t[b'#' as usize] = true;
            t[b'\'' as usize] = true;
        }
        if spec.preprocessor {
            t[b'#' as usize] = true;
        }
        if spec.regex {
            t[b'/' as usize] = true;
        }
        Triggers(t)
    }

    /// The offset of the first byte of `bytes` in the table. Eight bytes at a time, each
    /// group asked whether it holds one without a branch per byte, and only the group that
    /// does searched byte by byte: about a third faster than the plain search over lines of
    /// code, where the first trigger, if any, is usually a line comment near the end.
    fn first_in(&self, bytes: &[u8]) -> Option<usize> {
        let hit = |b: &u8| self.0[usize::from(*b)];
        let (chunks, rest) = bytes.as_chunks::<8>();
        let mut offset = 0;
        for chunk in chunks {
            if chunk.iter().fold(false, |any, b| any | hit(b)) {
                return chunk.iter().position(hit).map(|p| offset + p);
            }
            offset += 8;
        }
        rest.iter().position(hit).map(|p| offset + p)
    }
}

/// Whether `line`, from byte `from` on in code, surely ends in code with no heredoc opened:
/// `true` decides the line's state without the tokenizer, `false` leaves it to the tokenizer
/// (see the module header).
pub(super) fn ends_in_code(spec: &Spec, line: &str, from: usize) -> bool {
    let Some(at) = line
        .as_bytes()
        .get(from..)
        .and_then(|rest| spec.triggers.first_in(rest))
    else {
        return true;
    };
    let at = from + at;
    let rest = &line[at..];
    spec.line_comments.iter().any(|p| rest.starts_with(p))
        && (!spec.comment_at_word_start || super::shell::comment_may_start(line, at))
}

#[cfg(test)]
mod tests {
    use super::super::{spec_for, specs};
    use super::*;
    use crate::language::Language;

    /// Every spec carries the table its fields give (`Spec::with_triggers`), not the one of
    /// the spec it was copied from.
    #[test]
    fn every_spec_has_its_own_table() {
        let mut checked = 0;
        for lang in Language::ALL {
            if let Some(spec) = spec_for(lang) {
                assert_eq!(spec.triggers, Triggers::of(spec), "{lang:?}");
                assert_ne!(spec.triggers, Triggers::ALL, "{lang:?}");
                checked += 1;
            }
        }
        assert_eq!(checked, 12);
    }

    #[test]
    fn plain_lines_and_trailing_comments_end_in_code_without_the_tokenizer() {
        let rust = &specs::RUST;
        assert!(ends_in_code(rust, "", 0));
        assert!(ends_in_code(
            rust,
            "    let value = compute(alpha, 3); // note \"",
            0
        ));
        assert!(ends_in_code(rust, "fn f(a: u32, b: &str) -> usize {", 0));
        assert!(ends_in_code(rust, "  ends here */ let x = 1;", 14));
        // A comment or string opener, a char literal or attribute: the tokenizer's call.
        for line in [
            "let s = \"a",
            "/* x",
            "x /* y */ z",
            "'a'",
            "#[derive(Debug)]",
        ] {
            assert!(!ends_in_code(rust, line, 0), "{line:?}");
        }
        // A shell `#` starts a comment only at a word start.
        assert!(ends_in_code(&specs::SHELL, "echo hi # it's", 0));
        assert!(!ends_in_code(&specs::SHELL, "echo a#b 'c", 0));
        assert!(ends_in_code(&specs::SQL, "SELECT a FROM t -- it's", 0));
        // A lone `-` is not a comment, but the fast path stops at it all the same.
        assert!(!ends_in_code(&specs::SQL, "SELECT a - 1 FROM t -- it's", 0));
        assert!(ends_in_code(&specs::PYTHON, "x = f(y)  # it's", 0));
        assert!(!ends_in_code(&specs::PYTHON, "x = f'y", 0));
    }
}
