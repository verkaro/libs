//! An SFZ file as it's written, with nothing left out (2026-12-21, for sfztidy and belinda;
//! sfztidy's `BRIEF-sfztidy.md`, step 1): every header, opcode, directive, comment and stretch of
//! space is a [`Node`] with its place, and [`Tree::print`] gives the file back byte for byte.
//!
//! It never refuses a file. What won't read is a [`Kind::Error`], one a fault, and reading goes
//! on at the next header, directive, comment or line. It says only how the text is cut up:
//! whether a header or an opcode is one anybody knows isn't asked here.
//!
//! # How the text is cut
//!
//! As sfizz's parser does it (read at `8f58bd9`, never copied), but where this says otherwise:
//!
//! - **A value** runs to the next `name=`, header, directive, comment or line's end, trimmed, so
//!   any value may hold spaces. `//` and `/*` end it wherever they fall; a lone `/` doesn't, nor a
//!   `#` that isn't a directive (`c#4`). It may be empty. `base64data` is the one that crosses
//!   lines: it runs to the next `<` or `#`, and `//` is part of it.
//! - **`#define $NAME value`**: each is one word, and what follows on the line is read as usual.
//! - **`$NAME` isn't expanded.** It may be in a value, an opcode's name or a header's, and a word
//!   with one that is none of those is a [`Kind::Variable`], since what it stands for could be
//!   anything. A value like `60 $MORE` is one value here, though `$MORE` may hold an opcode:
//!   whoever expands it cuts it again.
//! - **A header that won't read still starts a [`Block`]**, so what's under it isn't taken for
//!   the header before's. (sfizz drops the header and does take it so.)
//! - Lines end at `\n`, `\r\n` or a lone `\r`.

use std::borrow::Cow;
use std::fmt;
use std::ops::Range;

#[cfg(test)]
mod tests;

/// A stretch of the file, in bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub start: usize,
    /// The first byte after it.
    pub end: usize,
}

impl Span {
    pub fn len(self) -> usize {
        self.end - self.start
    }

    pub fn is_empty(self) -> bool {
        self.start == self.end
    }
}

/// A line and a column, both from 1, the column in characters.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Place {
    pub line: usize,
    pub column: usize,
}

/// A piece of the file. The nodes lie end to end, none empty, and cover it all.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Node {
    pub span: Span,
    pub kind: Kind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A byte order mark, at the file's start.
    Bom,
    /// Spaces and tabs.
    Space,
    /// One line's end.
    Newline,
    /// `// ...`, up to the line's end.
    LineComment,
    /// `/* ... */`.
    BlockComment,
    /// `<name>`.
    Header {
        name: Span,
    },
    /// `name=value`. The value is trimmed, and may be empty.
    Opcode {
        name: Span,
        value: Span,
    },
    /// `#define $name value`, the name without its `$`. The value may be empty.
    Define {
        name: Span,
        value: Span,
    },
    /// `#include "path"`, the path as written.
    Include {
        path: Span,
    },
    /// A word with a `$` in it, where a header, an opcode or a directive would be.
    Variable,
    Error(Problem),
}

/// Why a stretch won't read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    /// `<name` with no `>` on its line.
    HeaderNotClosed,
    /// `<...>` round what isn't a name.
    HeaderName,
    /// A word where an opcode would be, with no `=` right after it.
    NoEquals,
    /// What can't start anything: `=5`, `>`, `-3`.
    NotOpcode,
    /// `#` and a word that's neither `define` nor `include`.
    Directive,
    /// `#define` with no `$name`.
    DefineName,
    /// `#include` with no path in quotes.
    IncludePath,
    /// `/*` with no `*/`: the rest of the file.
    CommentNotClosed,
}

impl Problem {
    /// Whether it's a header that won't read, which starts a [`Block`] all the same.
    pub fn is_header(self) -> bool {
        matches!(self, Problem::HeaderNotClosed | Problem::HeaderName)
    }
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Problem::HeaderNotClosed => "a header isn't closed: no > on its line",
            Problem::HeaderName => "not a header: its name may have only letters, digits and _",
            Problem::NoEquals => "not an opcode: no = right after its name",
            Problem::NotOpcode => "not understood: an opcode starts with its name",
            Problem::Directive => "not a directive: only #define and #include are",
            Problem::DefineName => "#define needs a name that starts with $",
            Problem::IncludePath => "#include needs a path in \"quotes\"",
            Problem::CommentNotClosed => "a /* comment is never closed",
        })
    }
}

/// A header and what's under it, as places in [`Tree::nodes`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    /// The header, or the error where one should be; `None` for what's above the first.
    pub header: Option<usize>,
    /// What's under it, up to the next header.
    pub under: Range<usize>,
}

/// A file read. Any bytes will do, UTF-8 or not.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tree {
    source: Vec<u8>,
    nodes: Vec<Node>,
    /// Where each line starts.
    lines: Vec<usize>,
}

impl Tree {
    pub fn new(source: impl Into<Vec<u8>>) -> Tree {
        let source = source.into();
        let mut reader = Reader { s: &source, at: 0, nodes: Vec::new() };
        reader.run();
        let nodes = reader.nodes;
        // A line can end inside a node too, in a block comment.
        let ends = (0..source.len()).filter(|&i| match source[i] {
            b'\n' => true,
            b'\r' => source.get(i + 1) != Some(&b'\n'),
            _ => false,
        });
        let lines = [0].into_iter().chain(ends.map(|i| i + 1)).collect();
        Tree { source, nodes, lines }
    }

    pub fn nodes(&self) -> &[Node] {
        &self.nodes
    }

    /// The file again, put together from its nodes.
    pub fn print(&self) -> Vec<u8> {
        self.nodes.iter().flat_map(|n| self.bytes(n.span)).copied().collect()
    }

    /// What a span of this file holds. Panics on one that runs past its end.
    pub fn bytes(&self, span: Span) -> &[u8] {
        &self.source[span.start..span.end]
    }

    /// The same as text, what isn't UTF-8 shown as `\u{fffd}`. For a file's name, use
    /// [`Tree::bytes`].
    pub fn text(&self, span: Span) -> Cow<'_, str> {
        String::from_utf8_lossy(self.bytes(span))
    }

    /// The line and column of a byte. One past the end is the end's.
    pub fn place(&self, at: usize) -> Place {
        let at = at.min(self.source.len());
        // Never 0: the first line starts at 0.
        let line = self.lines.partition_point(|&l| l <= at);
        // Not counting the bytes that carry a character on.
        let before = &self.source[self.lines[line - 1]..at];
        Place { line, column: 1 + before.iter().filter(|&&b| b & 0xC0 != 0x80).count() }
    }

    /// The headers in order, each with what's under it. The first is what's above any header, and
    /// is always there, if empty: a file that's included may be all of that kind.
    pub fn blocks(&self) -> Vec<Block> {
        let heads = |n: &Node| match n.kind {
            Kind::Header { .. } => true,
            Kind::Error(p) => p.is_header(),
            _ => false,
        };
        let mut blocks = vec![Block { header: None, under: 0..0 }];
        for (i, n) in self.nodes.iter().enumerate() {
            if heads(n) {
                blocks.push(Block { header: Some(i), under: i + 1..i + 1 });
            } else {
                blocks.last_mut().expect("never empty").under.end = i + 1;
            }
        }
        blocks
    }

    /// What won't read, in order.
    pub fn problems(&self) -> impl Iterator<Item = (Span, Problem)> + '_ {
        self.nodes.iter().filter_map(|n| match n.kind {
            Kind::Error(p) => Some((n.span, p)),
            _ => None,
        })
    }
}

fn space(b: u8) -> bool {
    matches!(b, b' ' | b'\t')
}

fn line_end(b: u8) -> bool {
    matches!(b, b'\n' | b'\r')
}

/// What a name is made of, a variable's `$` among it.
fn word(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'$')
}

struct Reader<'a> {
    s: &'a [u8],
    at: usize,
    nodes: Vec<Node>,
}

impl Reader<'_> {
    fn peek(&self, i: usize) -> Option<u8> {
        self.s.get(i).copied()
    }

    /// Where the bytes that are `is` stop, from `i`.
    fn past(&self, i: usize, is: impl Fn(u8) -> bool) -> usize {
        self.s[i..].iter().position(|&b| !is(b)).map_or(self.s.len(), |n| i + n)
    }

    fn comment(&self, i: usize) -> bool {
        self.s[i..].starts_with(b"//") || self.s[i..].starts_with(b"/*")
    }

    /// `#define` or `#include`, and not the start of a longer word.
    fn directive(&self, i: usize) -> bool {
        self.peek(i) == Some(b'#')
            && matches!(&self.s[i + 1..self.past(i + 1, identifier)], b"define" | b"include")
    }

    /// Where a word that may hold anything stops, from `i`: at space, a line's end or a comment.
    fn any_word(&self, i: usize) -> usize {
        (i..self.s.len())
            .find(|&j| space(self.s[j]) || line_end(self.s[j]) || self.comment(j))
            .unwrap_or(self.s.len())
    }

    /// `i`, or as far back from it as there are spaces, but not past `from`.
    fn trimmed(&self, from: usize, i: usize) -> usize {
        i - self.s[from..i].iter().rev().take_while(|&&b| space(b)).count()
    }

    /// Where reading goes on after a fault: the next header, directive, comment or line, from `i`.
    fn recover(&self, i: usize) -> usize {
        (i..self.s.len())
            .find(|&j| {
                let b = self.s[j];
                line_end(b)
                    || b == b'<'
                    || self.comment(j)
                    || (j > 0 && space(self.s[j - 1]) && self.directive(j))
            })
            .unwrap_or(self.s.len())
    }

    fn push(&mut self, end: usize, kind: Kind) {
        self.nodes.push(Node { span: Span { start: self.at, end }, kind });
        self.at = end;
    }

    /// A fault from here to where reading goes on, looked for from `from`, which is past here.
    fn fault(&mut self, from: usize, problem: Problem) {
        let end = self.trimmed(self.at + 1, self.recover(from));
        self.push(end, Kind::Error(problem));
    }

    fn run(&mut self) {
        if self.s.starts_with(b"\xEF\xBB\xBF") {
            self.push(3, Kind::Bom);
        }
        while let Some(b) = self.peek(self.at) {
            match b {
                b' ' | b'\t' => self.push(self.past(self.at, space), Kind::Space),
                b'\r' if self.peek(self.at + 1) == Some(b'\n') => self.push(self.at + 2, Kind::Newline),
                b'\r' | b'\n' => self.push(self.at + 1, Kind::Newline),
                b'/' if self.comment(self.at) => self.read_comment(),
                b'<' => self.read_header(),
                b'#' => self.read_directive(),
                _ => self.read_opcode(),
            }
        }
    }

    fn read_comment(&mut self) {
        let inside = self.at + 2;
        if self.s[self.at + 1] == b'/' {
            return self.push(self.past(inside, |b| !line_end(b)), Kind::LineComment);
        }
        match self.s[inside..].windows(2).position(|w| w == b"*/") {
            Some(n) => self.push(inside + n + 2, Kind::BlockComment),
            None => self.push(self.s.len(), Kind::Error(Problem::CommentNotClosed)),
        }
    }

    fn read_header(&mut self) {
        let start = self.at + 1;
        let end = self.past(start, |b| !line_end(b) && !matches!(b, b'<' | b'>'));
        if self.peek(end) != Some(b'>') {
            return self.fault(start, Problem::HeaderNotClosed);
        }
        let name = Span { start, end };
        let good = !name.is_empty() && self.s[start..end].iter().all(|&b| word(b));
        self.push(end + 1, if good { Kind::Header { name } } else { Kind::Error(Problem::HeaderName) });
    }

    fn read_directive(&mut self) {
        let end = self.past(self.at + 1, identifier);
        let next = self.past(end, space);
        match &self.s[self.at + 1..end] {
            b"define" => {
                let start = next + 1;
                if self.peek(next) != Some(b'$') || self.any_word(start) == start {
                    return self.fault(self.any_word(next), Problem::DefineName);
                }
                let name = Span { start, end: self.any_word(start) };
                let start = self.past(name.end, space);
                let value = Span { start, end: self.any_word(start) };
                // With no value, the space after the name isn't the directive's.
                let value = if value.is_empty() { Span { start: name.end, end: name.end } } else { value };
                self.push(value.end, Kind::Define { name, value });
            }
            b"include" => {
                let start = next + 1;
                if self.peek(next) == Some(b'"') {
                    let end = self.past(start, |b| !line_end(b) && b != b'"');
                    if self.peek(end) == Some(b'"') {
                        return self.push(end + 1, Kind::Include { path: Span { start, end } });
                    }
                }
                // Past `<a.sfz>`, so a path in the wrong brackets is one fault and no header.
                self.fault(self.any_word(next), Problem::IncludePath);
            }
            _ => self.fault(end, Problem::Directive),
        }
    }

    fn read_opcode(&mut self) {
        let start = self.at;
        let end = self.past(start, word);
        if end == start {
            return self.fault(start + 1, Problem::NotOpcode);
        }
        let name = Span { start, end };
        if self.peek(end) == Some(b'=') {
            let value = self.value(end + 1, &self.s[start..end] == b"base64data");
            return self.push(value.end, Kind::Opcode { name, value });
        }
        // A variable's name may hold more than a name does, and may be the start of the word.
        let whole = (end..self.any_word(end)).find(|&i| self.s[i] == b'<').unwrap_or(self.any_word(end));
        if self.s[start..whole].contains(&b'$') {
            return self.push(whole, Kind::Variable);
        }
        self.fault(end, Problem::NoEquals);
    }

    /// A value from after its `=`, trimmed. One that's empty is where the `=` ends.
    fn value(&self, from: usize, base64: bool) -> Span {
        let blank = |b: u8| space(b) || base64 && line_end(b);
        let mut end = from;
        let mut i = from;
        while let Some(b) = self.peek(i) {
            if blank(b) {
                i = self.past(i, blank);
                if !base64 && self.starts(i) {
                    break;
                }
                continue;
            }
            let stop = b == b'<' || if base64 { b == b'#' } else { line_end(b) || self.comment(i) };
            if stop {
                break;
            }
            i += 1;
            end = i;
        }
        Span { start: self.past(from, blank).min(end), end }
    }

    /// Whether an opcode or a directive starts here, after a space in a value.
    fn starts(&self, i: usize) -> bool {
        let end = self.past(i, word);
        self.directive(i) || (end > i && self.peek(end) == Some(b'='))
    }
}

fn identifier(b: u8) -> bool {
    word(b) && b != b'$'
}
