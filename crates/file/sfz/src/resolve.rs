//! An SFZ instrument with its files put together (2026-12-21, for sfztidy, belinda and pianola;
//! sfztidy's `BRIEF-sfztidy.md`, step 3): `#include` and `#define` followed, and each region with
//! the headers that hold over it. Every opcode is kept, known or not, and each says where it was
//! written and what it came through.
//!
//! It refuses nothing but a first file that can't be read: what's wrong is a [`Fault`], with its
//! place, and the rest is resolved. It judges no value, and [`crate::instrument`] is the player's
//! view of the same thing.
//!
//! # How it's read
//!
//! As sfizz's parser does it (read at `8f58bd9`, never copied), but where this says otherwise:
//!
//! - **`#include` pastes.** Its path is from the first file's folder, whichever file it's in, and a
//!   file named twice is pasted twice. One that would paste itself is a [`Problem::Cycle`] (sfizz
//!   goes on to a depth of 32).
//! - **`#define` holds from where it is,** in every file after. **`$` takes the shortest name that's
//!   defined:** with `$KEY` and `$KEYSW`, `$KEYSW` is `$KEY` and then `SW`. A name defined again
//!   has its old value where its new one names it, so `#define $X $X-b` adds to it; any other name in
//!   a value is looked up when it's used.
//! - **A `$` with no name defined is left out,** and is a fault. What's either side of it is kept.
//! - **What a `$` stands for is cut again,** so it may be a header or a whole opcode.
//! - **A header that won't read keeps its opcodes to itself** (`syntax`'s rule), and no region is
//!   under it.
//! - **A new `<global>` ends the `<master>` and `<group>` before it, and a new `<master>` the
//!   `<group>`.** What isn't one of those, `<region>` or `<control>` holds over nothing, and is in
//!   [`Resolved::heads`] with the rest.
//!
//! # Which opcode wins
//!
//! [`Resolved::opcodes`] gives a region's in the order they apply: `<global>`'s first, its own last,
//! each header's as written. The order matters (`key=72 lokey=70` isn't `lokey=70 key=72`), so a player
//! applies them in turn. [`Resolved::said`] is for one opcode: the last that says it, under any of
//! its names (`opcodes`' `of`).
//!
//! # Paths that aren't UTF-8
//!
//! A file's name on disk is bytes, and an old SFZ may have it in Latin-1. As text it's shown with
//! `\u{fffd}` for what won't read, and that names no file: [`Opcode::bytes`], [`Resolved::sample_bytes`]
//! and [`Source::read_bytes`] have it as it's written. What encoding it was isn't guessed.

use std::collections::HashMap;
use std::fmt;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use crate::opcodes;
use crate::syntax::{self, Kind, Node, Place, Span, Tree};

#[cfg(test)]
mod tests;

/// sfizz's own limits, of files in files and of variables in variables.
const DEEP: usize = 32;
/// What variables may come to in all, in bytes: sfizz's too.
const MOST: usize = 16 << 20;
/// Files pasted in all. Files that each name the next twice would go on for ever.
const PASTES: usize = 1 << 16;

/// Where files come from. A path is as an `#include` has it, `\` read as `/`: from the first file's
/// folder.
pub trait Source {
    fn read(&self, path: &str) -> io::Result<Vec<u8>>;

    /// The same of a path that isn't UTF-8, as an `#include` has it. A source whose names are all
    /// text has no such file.
    fn read_bytes(&self, _path: &[u8]) -> io::Result<Vec<u8>> {
        Err(io::ErrorKind::NotFound.into())
    }
}

/// A path from its bytes, UTF-8 or not.
pub(crate) fn as_path(bytes: &[u8]) -> &Path {
    Path::new(std::ffi::OsStr::from_bytes(bytes))
}

/// Files on disk, from the folder the first is in.
#[derive(Clone, Debug)]
pub struct Folder(pub PathBuf);

impl Source for Folder {
    fn read(&self, path: &str) -> io::Result<Vec<u8>> {
        std::fs::read(self.0.join(path))
    }

    fn read_bytes(&self, path: &[u8]) -> io::Result<Vec<u8>> {
        std::fs::read(self.0.join(as_path(path)))
    }
}

/// Files from anywhere else, such as memory.
impl<F: Fn(&str) -> io::Result<Vec<u8>>> Source for F {
    fn read(&self, path: &str) -> io::Result<Vec<u8>> {
        self(path)
    }
}

/// Where players differ.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    /// Whether a new `<control>` forgets the `default_path` of the one before. ARIA does; Cakewalk
    /// doesn't.
    pub control_resets_path: bool,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings { control_resets_path: true }
    }
}

/// A file, read once however often it's pasted.
#[derive(Clone, Debug)]
pub struct File {
    pub path: String,
    pub tree: Tree,
}

/// One pasting of a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Paste {
    /// In [`Resolved::files`].
    pub file: usize,
    /// The `#include` that did it; `None` for the first file.
    pub from: Option<At>,
}

/// A stretch of a file as it's pasted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct At {
    /// In [`Resolved::pastes`].
    pub paste: usize,
    pub span: Span,
}

/// A `#define`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Define {
    /// With no `$`.
    pub name: String,
    /// What it stands for from here on: with the old value in it, where it names itself.
    pub value: String,
    /// The one this takes the place of, in [`Resolved::defines`].
    pub before: Option<usize>,
    pub at: At,
    /// How often it's used, by a later one of the same name too.
    pub uses: usize,
}

/// A header and what's under it.
#[derive(Clone, Debug, PartialEq)]
pub struct Head {
    /// With no `<` or `>`; `None` for the first, which is what's above any header, and for a
    /// header that won't read.
    pub name: Option<String>,
    /// The header alone. For what's above any, the start of the first file.
    pub at: At,
    /// The variables it came through, in [`Resolved::defines`].
    pub through: Vec<usize>,
    pub opcodes: Vec<Opcode>,
}

/// An opcode as it comes out, variables and all.
#[derive(Clone, Debug, PartialEq)]
pub struct Opcode {
    pub name: String,
    /// What isn't UTF-8 is shown as `\u{fffd}`: for a file's name, use [`Opcode::bytes`].
    pub value: String,
    /// The value, if it isn't UTF-8.
    raw: Option<Vec<u8>>,
    /// The whole of it as written, `$` and all.
    pub at: At,
    /// Its name and its value as written. Where one `$` holds several opcodes, each is the whole.
    pub name_at: Span,
    pub value_at: Span,
    /// The variables it came through, in [`Resolved::defines`].
    pub through: Vec<usize>,
    /// The table's opcode and the numbers in the name, the same for every name of one opcode;
    /// `None` for a name it doesn't know, or knows only by its start.
    known: Option<(&'static str, [Option<u32>; 3])>,
}

impl Opcode {
    /// The value's bytes, UTF-8 or not.
    pub fn bytes(&self) -> &[u8] {
        self.raw.as_deref().unwrap_or(self.value.as_bytes())
    }

    /// The documentation's name for it and the numbers in it, the same for every name of one opcode;
    /// `None` for one that isn't documented, or that's known only by its start. It's worked out as
    /// the file is read, so asking costs nothing.
    pub fn known(&self) -> Option<(&'static str, [Option<u32>; 3])> {
        self.known
    }
}

/// A region, as the headers that hold over it. [`Resolved`] gives what they say.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Region {
    /// Its own, in [`Resolved::heads`].
    pub head: usize,
    pub global: Option<usize>,
    pub master: Option<usize>,
    pub group: Option<usize>,
    /// The `default_path` in force: a head and an opcode of it.
    pub path: Option<(usize, usize)>,
}

impl Region {
    /// The headers that hold over it, the farthest first, its own last.
    pub fn heads(&self) -> impl Iterator<Item = usize> + use<> {
        [self.global, self.master, self.group, Some(self.head)].into_iter().flatten()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fault {
    pub at: At,
    pub problem: Problem,
}

/// What can't be resolved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    /// What won't read, in a file or in what a `$` stands for.
    Syntax(syntax::Problem),
    /// A file that can't be read, and why.
    Include { path: String, why: String },
    /// A file that would paste itself: the files between, that one at both ends.
    Cycle(Vec<String>),
    /// Files in files, too deep or too many.
    TooManyFiles,
    /// A `$` and what follows it, with nothing defined by that name. May be empty.
    Undefined(String),
    /// A variable whose value comes back to it.
    Circular(String),
    /// Variables in variables, too deep or too long.
    TooLong(String),
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Problem::Syntax(p) => p.fmt(f),
            Problem::Include { path, why } => write!(f, "can't include {path}: {why}"),
            Problem::Cycle(files) => write!(f, "a file includes itself: {}", files.join(", then ")),
            Problem::TooManyFiles => write!(f, "too many files include files"),
            Problem::Undefined(name) if name.is_empty() => write!(f, "a $ with no name after it"),
            Problem::Undefined(name) => write!(f, "${name} isn't defined here"),
            Problem::Circular(name) => write!(f, "${name} is defined by itself"),
            Problem::TooLong(name) => write!(f, "what ${name} stands for goes on too long"),
        }
    }
}

/// An instrument, all its files read.
#[derive(Clone, Debug)]
pub struct Resolved {
    files: Vec<File>,
    pastes: Vec<Paste>,
    defines: Vec<Define>,
    heads: Vec<Head>,
    regions: Vec<Region>,
    faults: Vec<Fault>,
}

/// Reads the file called `path` in `source`, and all it includes. An error is that file's alone.
pub fn resolve(path: &str, source: &impl Source, settings: Settings) -> io::Result<Resolved> {
    let tree = Tree::new(source.read(path)?);
    let at = At { paste: 0, span: Span { start: 0, end: 0 } };
    let mut r = Resolver {
        source,
        settings,
        out: Resolved {
            files: vec![File { path: path.into(), tree }],
            pastes: vec![Paste { file: 0, from: None }],
            defines: Vec::new(),
            heads: vec![Head { name: None, at, through: Vec::new(), opcodes: Vec::new() }],
            regions: Vec::new(),
            faults: Vec::new(),
        },
        by_path: HashMap::from([(plain(path.as_bytes()), 0)]),
        defined: HashMap::new(),
        longest: 0,
        spent: 0,
        over: [None; 3],
        path: None,
    };
    r.paste(0, 1);
    Ok(r.out)
}

impl Resolved {
    /// The files read, the first first.
    pub fn files(&self) -> &[File] {
        &self.files
    }

    pub fn pastes(&self) -> &[Paste] {
        &self.pastes
    }

    /// In the order they're read.
    pub fn defines(&self) -> &[Define] {
        &self.defines
    }

    /// Every header in order, whatever it's called, `<control>` and `<curve>` with the rest. The
    /// first is what's above any, and is always there.
    pub fn heads(&self) -> &[Head] {
        &self.heads
    }

    pub fn regions(&self) -> &[Region] {
        &self.regions
    }

    pub fn faults(&self) -> &[Fault] {
        &self.faults
    }

    /// The file a stretch is in.
    pub fn file(&self, at: At) -> &File {
        &self.files[self.pastes[at.paste].file]
    }

    /// The line and column a stretch starts at, in its own file.
    pub fn place(&self, at: At) -> Place {
        self.file(at).tree.place(at.span.start)
    }

    /// The `#include`s a stretch came through, the nearest first. None for the first file's.
    pub fn includes(&self, at: At) -> impl Iterator<Item = At> + '_ {
        std::iter::successors(self.pastes[at.paste].from, |a| self.pastes[a.paste].from)
    }

    /// All that's said of a region, in the order it applies: its own opcodes last.
    pub fn opcodes(&self, region: &Region) -> impl Iterator<Item = &Opcode> + '_ {
        region.heads().flat_map(|h| &self.heads[h].opcodes)
    }

    /// What's said last of one opcode, under any of its names, nearest header first. That another
    /// opcode sets the same thing (`key`, for `lokey`) isn't looked at.
    pub fn said(&self, region: &Region, name: &str) -> Option<&Opcode> {
        let known = known(name);
        let mut heads: Vec<usize> = region.heads().collect();
        heads.reverse();
        heads.iter().find_map(|&h| {
            self.heads[h].opcodes.iter().rev().find(|o| match known {
                Some(_) => o.known == known,
                None => o.name == name,
            })
        })
    }

    /// A region's sample, as a path from the first file's folder: `default_path` first, just as it's
    /// written, and `\` read as `/`. A `*sine` or `*silence` is no file, and is given as it is.
    pub fn sample(&self, region: &Region) -> Option<String> {
        self.sample_bytes(region).map(|b| text(&b))
    }

    /// The same in bytes, to open a file by: its name may not be UTF-8.
    pub fn sample_bytes(&self, region: &Region) -> Option<Vec<u8>> {
        let sample = self.said(region, "sample")?.bytes();
        let before = match region.path {
            Some((head, opcode)) if !sample.starts_with(b"*") => self.heads[head].opcodes[opcode].bytes(),
            _ => &[],
        };
        Some(slashed(&[before, sample].concat()))
    }
}

fn known(name: &str) -> Option<(&'static str, [Option<u32>; 3])> {
    // One known by its start alone isn't told from another with the same start.
    opcodes::find(name).filter(|f| !f.opcode.name.ends_with('*')).map(|f| (f.opcode.main().name, f.numbers))
}

/// A path with its `.`, `..` and doubled `/` worked out, to know a file by.
fn plain(path: &[u8]) -> Vec<u8> {
    let mut parts: Vec<&[u8]> = Vec::new();
    for part in path.split(|&b| b == b'/') {
        match part {
            b"" | b"." => {}
            b".." if parts.last().is_some_and(|p| *p != b"..") => {
                parts.pop();
            }
            _ => parts.push(part),
        }
    }
    let start: &[u8] = if path.starts_with(b"/") { b"/" } else { b"" };
    [start, &parts.join(&b'/')].concat()
}

/// A path with `\` read as `/`.
fn slashed(path: &[u8]) -> Vec<u8> {
    path.iter().map(|&b| if b == b'\\' { b'/' } else { b }).collect()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// A byte still to be read, and the use of a variable it's from: 0 for none.
type Byte = (u8, usize);

struct Resolver<'a, S> {
    source: &'a S,
    settings: Settings,
    out: Resolved,
    /// By bytes, since two names that aren't UTF-8 may look the same as text.
    by_path: HashMap<Vec<u8>, usize>,
    /// Each name in force, its place in `defines`, and its value's bytes.
    defined: HashMap<Vec<u8>, (usize, Vec<u8>)>,
    /// The longest name defined, in bytes.
    longest: usize,
    /// What variables have come to.
    spent: usize,
    /// The `<global>`, `<master>` and `<group>` in force.
    over: [Option<usize>; 3],
    path: Option<(usize, usize)>,
}

/// Where a piece was written, and what it came through.
struct Origin {
    at: At,
    /// An opcode's own parts, when it's as written but for the variables in it.
    parts: Option<(Span, Span)>,
    through: Vec<usize>,
}

impl<S: Source> Resolver<'_, S> {
    fn fault(&mut self, at: At, problem: Problem) {
        self.out.faults.push(Fault { at, problem });
    }

    /// Reads a file already in `pastes`, `deep` files in.
    fn paste(&mut self, paste: usize, deep: usize) {
        let file = self.out.pastes[paste].file;
        // Taken for as long as it's read, since what it includes may add to the files. One that
        // includes it again is a cycle, stopped before it's looked at.
        let empty = Tree::new(Vec::new());
        let tree = std::mem::replace(&mut self.out.files[file].tree, empty);
        let nodes = tree.nodes();
        let mut i = 0;
        while let Some(&n) = nodes.get(i) {
            i += 1;
            let mut span = n.span;
            if n.kind == Kind::Variable {
                // It may be a name or a value's start, so the rest of its line goes with it.
                while let Some(next) = nodes.get(i).filter(|n| on_with(n)) {
                    if next.kind != Kind::Space {
                        span.end = next.span.end;
                    }
                    i += 1;
                }
            }
            let at = At { paste, span };
            // A directive's words aren't expanded, but for a path.
            let variable = match n.kind {
                Kind::Header { .. } | Kind::Opcode { .. } | Kind::Include { .. } | Kind::Variable => {
                    tree.bytes(span).contains(&b'$') && !base64(&tree, n.kind)
                }
                _ => false,
            };
            if !variable {
                self.node(&tree, n, Origin { at, parts: None, through: Vec::new() }, deep);
                continue;
            }
            let (bytes, through) = self.expand(tree.bytes(span), at);
            let cut = Tree::new(bytes);
            let mut said = cut.nodes().iter().filter(|n| !matches!(n.kind, Kind::Space));
            let parts = match (n.kind, said.next(), said.next()) {
                (Kind::Opcode { name, value }, Some(Node { kind: Kind::Opcode { .. }, .. }), None) => {
                    Some((name, value))
                }
                _ => Some((span, span)),
            };
            for &n in cut.nodes() {
                self.node(&cut, n, Origin { at, parts, through: through.clone() }, deep);
            }
        }
        self.out.files[file].tree = tree;
    }

    /// Takes one node, its variables expanded.
    fn node(&mut self, tree: &Tree, n: Node, from: Origin, deep: usize) {
        let Origin { at, parts, through } = from;
        match n.kind {
            Kind::Bom | Kind::Space | Kind::Newline | Kind::LineComment | Kind::BlockComment => {}
            // Expanded, there's nothing left in it.
            Kind::Variable => {}
            Kind::Header { name } => self.head(Some(text(tree.bytes(name))), at, through),
            Kind::Error(p) => {
                self.fault(at, Problem::Syntax(p));
                if p.is_header() {
                    self.head(None, at, through);
                }
            }
            Kind::Opcode { name, value } => {
                let (name_at, value_at) = parts.unwrap_or((name, value));
                let (name, value) = (text(tree.bytes(name)), tree.bytes(value));
                let raw = std::str::from_utf8(value).is_err().then(|| value.to_vec());
                let value = text(value);
                let known = known(&name);
                let head = self.out.heads.len() - 1;
                let head_name = self.out.heads[head].name.as_deref();
                if head_name == Some("control") && name == "default_path" {
                    self.path = Some((head, self.out.heads[head].opcodes.len()));
                }
                let opcode = Opcode { name, value, raw, at, name_at, value_at, through, known };
                self.out.heads[head].opcodes.push(opcode);
            }
            Kind::Define { name, value } => self.define(tree.bytes(name), tree.bytes(value), at),
            Kind::Include { path } => self.include(&slashed(tree.bytes(path)), at, deep),
        }
    }

    fn head(&mut self, name: Option<String>, at: At, through: Vec<usize>) {
        let i = self.out.heads.len();
        match name.as_deref() {
            Some("control") if self.settings.control_resets_path => self.path = None,
            Some("global") => self.over = [Some(i), None, None],
            Some("master") => (self.over[1], self.over[2]) = (Some(i), None),
            Some("group") => self.over[2] = Some(i),
            Some("region") => {
                let [global, master, group] = self.over;
                self.out.regions.push(Region { head: i, global, master, group, path: self.path });
            }
            _ => {}
        }
        self.out.heads.push(Head { name, at, through, opcodes: Vec::new() });
    }

    fn include(&mut self, path: &[u8], at: At, deep: usize) {
        let key = plain(path);
        let mut between = vec![at.paste];
        between.extend(self.out.includes(at).map(|a| a.paste));
        let name = |paste: usize| self.out.files[self.out.pastes[paste].file].path.clone();
        if let Some(&file) = self.by_path.get(&key)
            && let Some(n) = between.iter().position(|&p| self.out.pastes[p].file == file)
        {
            let mut files: Vec<String> = between[..=n].iter().rev().map(|&p| name(p)).collect();
            files.push(name(between[n]));
            return self.fault(at, Problem::Cycle(files));
        }
        if deep >= DEEP || self.out.pastes.len() >= PASTES {
            return self.fault(at, Problem::TooManyFiles);
        }
        let file = match self.by_path.get(&key) {
            Some(&file) => file,
            None => match std::str::from_utf8(path)
                .map_or_else(|_| self.source.read_bytes(path), |p| self.source.read(p))
            {
                Ok(bytes) => {
                    self.out.files.push(File { path: text(path), tree: Tree::new(bytes) });
                    self.by_path.insert(key, self.out.files.len() - 1);
                    self.out.files.len() - 1
                }
                Err(e) => {
                    let why = match e.kind() {
                        io::ErrorKind::NotFound => "there's no such file".into(),
                        _ => e.to_string(),
                    };
                    return self.fault(at, Problem::Include { path: text(path), why });
                }
            },
        };
        self.out.pastes.push(Paste { file, from: Some(at) });
        self.paste(self.out.pastes.len() - 1, deep + 1);
    }

    fn define(&mut self, name: &[u8], value: &[u8], at: At) {
        let old = self.defined.get(name).cloned();
        let value = match &old {
            None => value.to_vec(),
            Some((before, was)) => {
                let mut new = Vec::new();
                let mut rest = value;
                while let Some((&b, after)) = rest.split_first() {
                    new.push(b);
                    rest = after;
                    // The name a `$` takes is the shortest here too.
                    if b == b'$'
                        && let Some(n) = self.shortest(after)
                    {
                        if &after[..n] == name {
                            new.pop();
                            new.extend(was);
                            self.out.defines[*before].uses += 1;
                        } else {
                            new.extend(&after[..n]);
                        }
                        rest = &after[n..];
                    }
                }
                new
            }
        };
        let i = self.out.defines.len();
        self.out.defines.push(Define {
            name: text(name),
            value: text(&value),
            before: old.map(|o| o.0),
            at,
            uses: 0,
        });
        self.longest = self.longest.max(name.len());
        self.defined.insert(name.to_vec(), (i, value));
    }

    /// The length of the shortest name defined that `s` starts with.
    fn shortest(&self, s: &[u8]) -> Option<usize> {
        let most = self.longest.min(s.len());
        let most = s[..most].iter().position(u8::is_ascii_whitespace).unwrap_or(most);
        (1..=most).find(|&n| self.defined.contains_key(&s[..n]))
    }

    /// What's written with its variables put in, and those it used. What a variable stands for is
    /// read again from its start, with what follows it.
    fn expand(&mut self, s: &[u8], at: At) -> (Vec<u8>, Vec<usize>) {
        let (mut out, mut through) = (Vec::new(), Vec::new());
        // Each use of a variable: which, the use it's in, and how deep.
        let mut uses: Vec<(usize, usize, usize)> = vec![(usize::MAX, 0, 0)];
        // The next byte last.
        let mut left: Vec<Byte> = s.iter().rev().map(|&b| (b, 0)).collect();
        while let Some((b, within)) = left.pop() {
            if b != b'$' {
                out.push(b);
                continue;
            }
            let ahead: Vec<u8> = left.iter().rev().take(self.longest).map(|b| b.0).collect();
            let Some(n) = self.shortest(&ahead) else {
                let name = left.iter().rev().take_while(|b| b.0.is_ascii_alphanumeric() || b.0 == b'_');
                let name: Vec<u8> = name.map(|b| b.0).collect();
                left.truncate(left.len() - name.len());
                self.fault(at, Problem::Undefined(text(&name)));
                continue;
            };
            left.truncate(left.len() - n);
            let (i, value) = &self.defined[&ahead[..n]];
            let (i, deep) = (*i, uses[within].2 + 1);
            self.out.defines[i].uses += 1;
            if !through.contains(&i) {
                through.push(i);
            }
            let inside = std::iter::successors(Some(within), |&u| Some(uses[u].1)).take(deep);
            let circular = inside.into_iter().any(|u| uses[u].0 == i);
            let too_long = deep > DEEP || self.spent + value.len() > MOST;
            if circular || too_long {
                let name = text(&ahead[..n]);
                let problem = if circular { Problem::Circular(name) } else { Problem::TooLong(name) };
                self.fault(at, problem);
                // The whole of it is given up, or `$A` as `$A$A` would be a fault at every turn.
                left.retain(|b| b.1 == 0);
                continue;
            }
            self.spent += value.len();
            uses.push((i, within, deep));
            left.extend(value.iter().rev().map(|&b| (b, uses.len() - 1)));
        }
        (out, through)
    }
}

fn base64(tree: &Tree, kind: Kind) -> bool {
    matches!(kind, Kind::Opcode { name, .. } if tree.bytes(name) == b"base64data")
}

/// Whether a node goes on from a variable before it on its line.
fn on_with(n: &Node) -> bool {
    match n.kind {
        Kind::Space | Kind::Opcode { .. } | Kind::Variable => true,
        Kind::Error(p) => !p.is_header() && p != syntax::Problem::CommentNotClosed,
        _ => false,
    }
}
