//! Text set in cells: one block wrapped to a number of columns, where each position in it lands
//! and back again, and ([`scroll`]) the reading position over the lines. No fonts, pixels or
//! screen: a column is a cell, and what a cell measures is the caller's, so a terminal is a cell
//! of 1 by 1. Written here on 2026-12-14 (Warren: webber's approach to readable text made
//! shared), after webber's `src/layout.rs` at `368df5c` and `ui-paint`'s `Prose`, for webber,
//! grr and an EditML editor.
//!
//! A block is what wraps on its own: a paragraph, a heading, a cell of a table. It's given as
//! [`Span`]s, whose texts joined are its text, and **a position is a byte offset into that**.
//! What a span looks like is the caller's to keep, by its number: [`Run::span`] says which each
//! piece of a line is from. Laying one block out again, as it's typed in, touches no other.
//!
//! - `\n` always ends a line. A caller that wants source newlines to run together turns them
//!   into spaces first.
//! - A character is one cell, or [`Span::wide`] of them in a span whose letters are wider than
//!   the cell. Zero-width marks and control characters take none. A tab is as many cells as
//!   [`Tab`] says (one, where white space runs together).
//! - What boxes, tables and lists there are, and the space between blocks, are the caller's.
//!
//! Grapheme clusters and wide characters are not handled. They'd come in where the text is taken
//! apart: a cluster is one thing with a byte range and its own count of cells, as a character is
//! now. Cells are already what's counted, and positions are bytes, so neither would change.

pub mod scroll;

#[cfg(test)]
mod tests;

use std::ops::Range;

/// A stretch of a block's text that holds together one way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span<'a> {
    pub text: &'a str,
    pub hold: Hold,
    /// Cells each of its characters takes, but for a tab's: 1, or more for a face wider than
    /// the cell.
    pub wide: usize,
    /// Cells it takes beyond its characters, on each line it's on, counted after them: the room
    /// a key's cap needs.
    pub pad: usize,
}

impl<'a> Span<'a> {
    /// Words: broken at spaces.
    pub fn new(text: &'a str) -> Span<'a> {
        Span::held(text, Hold::Words)
    }

    pub fn held(text: &'a str, hold: Hold) -> Span<'a> {
        Span { text, hold, wide: 1, pad: 0 }
    }
}

/// Where a line may be broken in a span. Any of it wider than a whole line is cut.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Hold {
    /// At its spaces.
    #[default]
    Words,
    /// Nowhere in it, and it stays against what's beside it: a key and the comma after it.
    Glued,
    /// Nowhere in it, though either side of it: a form's control.
    Unit,
    /// It isn't set at all, and takes no cells. Its positions are still counted.
    Hidden,
}

/// What's done with white space. It only tells of [`Hold::Words`]: what's in a [`Hold::Glued`]
/// or [`Hold::Unit`] span is kept as it is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Space {
    /// Runs of it are one space, and there's none at a line's start or end: a paragraph. A
    /// no-break space isn't white space.
    #[default]
    Collapse,
    /// Every space kept, and no breaking at them: preformatted. A line too long is cut.
    Pre,
    /// Every space kept, and broken between words: an editor. Spaces at a break stay on the line
    /// before, past the width if need be.
    Keep,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    /// To the next stop, so many cells apart, counted along the line as written.
    Stops(usize),
    /// So many cells, wherever it is.
    Fixed(usize),
}

/// How a block is wrapped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Wrap {
    pub cols: usize,
    pub space: Space,
    /// A line that carries on a cut word is set in two cells, for a mark, and says so.
    pub mark: bool,
    pub tab: Tab,
}

impl Wrap {
    /// A paragraph `cols` wide, its cuts not marked.
    pub fn new(cols: usize) -> Wrap {
        Wrap { cols, space: Space::Collapse, mark: false, tab: Tab::Stops(8) }
    }
}

/// A piece of a line, all of one span.
///
/// Its text is `&spans[span].text[at]`, each character [`Span::wide`] cells, with any pad after.
/// But white space other than a space (a tab) is a run of its own, to draw nothing for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    pub span: usize,
    /// Its bytes in that span's text.
    pub at: Range<usize>,
    pub col: usize,
    pub cells: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    /// What of the block's text is on it, as positions. A space dropped at a break is between
    /// one line's end and the next's start.
    pub at: Range<usize>,
    /// It carries on a cut word, and has two cells at its left for the mark.
    pub marked: bool,
    pub runs: Vec<Run>,
    /// Each cell that has a character: its position and its column.
    cells: Vec<(usize, usize)>,
}

impl Line {
    /// The column after the last that's used.
    pub fn width(&self) -> usize {
        let marked = if self.marked { 2 } else { 0 };
        self.runs.last().map_or(marked, |r| r.col + r.cells)
    }
}

/// A block, wrapped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Set {
    /// Never none: an empty block is an empty line.
    pub lines: Vec<Line>,
}

impl Set {
    /// The line and column of a position. One where a line was broken is on the line after. One
    /// that isn't set (a hidden one, a space that was dropped) is where what follows it is.
    pub fn place(&self, at: usize) -> (usize, usize) {
        let line = self.lines.partition_point(|l| l.at.start <= at).saturating_sub(1);
        let Some(l) = self.lines.get(line) else { return (0, 0) };
        let cell = l.cells.iter().find(|c| c.0 >= at);
        (line, cell.map_or_else(|| l.width(), |c| c.1))
    }

    /// The position at a line and column, or nearest to it on that line. Up and down are this,
    /// one line on from where [`Set::place`] says, in the column the caller is holding to.
    pub fn at(&self, line: usize, col: usize) -> usize {
        let line = line.min(self.lines.len().saturating_sub(1));
        let Some(l) = self.lines.get(line) else { return 0 };
        let Some(&(last, _)) = l.cells.last() else { return l.at.start };
        if col >= l.width() {
            // Where the next line starts with what's after this one's end, the end is over there.
            let carried = self.lines.get(line + 1).is_some_and(|n| n.at.start <= l.at.end);
            return if carried { last } else { l.at.end };
        }
        let upto = l.cells.partition_point(|c| c.1 <= col);
        l.cells[upto.saturating_sub(1)].0
    }
}

/// `at` if the character there shows; else the next that does, else the one before. The end of
/// the text stays the end. For a cursor left on text that's been hidden.
pub fn visible(spans: &[Span], at: usize) -> usize {
    let total = spans.iter().map(|s| s.text.len()).sum();
    if at >= total {
        return total;
    }
    let (mut from, mut before) = (0, 0);
    for s in spans {
        let end = from + s.text.len();
        if s.hold != Hold::Hidden {
            if at < end {
                return at.max(from);
            }
            before = s.text.char_indices().next_back().map_or(before, |(i, _)| from + i);
        }
        from = end;
    }
    before
}

/// A measure in the middle of `width` pixels: `most` cells wide with at least `margin` of them
/// clear each side, the margins giving way first and then the measure, never under 4. Its left
/// edge in pixels, and its columns.
pub fn measure(width: i32, cell_w: i32, most: usize, margin: usize) -> (i32, usize) {
    let cell = cell_w.max(1);
    let across = (width / cell).max(0) as usize;
    let cols = across.saturating_sub(margin.saturating_mul(2)).min(most).max(4);
    let used = i32::try_from(cols).unwrap_or(i32::MAX).saturating_mul(cell);
    (((width.saturating_sub(used)) / 2).max(0), cols)
}

/// One character, or one cell of a tab.
#[derive(Clone, Copy)]
struct Atom {
    at: usize,
    len: usize,
    span: usize,
    cells: usize,
    /// White space that a line may be broken at.
    loose: bool,
    /// Gets a run of its own: white space that isn't a space.
    blank: bool,
}

/// What's between two newlines.
struct Hard {
    start: usize,
    atoms: Vec<Atom>,
    /// The cells they come to, for a tab's stop.
    cells: usize,
}

fn no_cell(c: char) -> bool {
    c.is_control() || matches!(c, '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{2060}' | '\u{feff}')
}

/// The block's text as hard lines of cells.
fn atoms(spans: &[Span], how: &Wrap) -> Vec<Hard> {
    let collapse = how.space == Space::Collapse;
    let mut out = vec![Hard { start: 0, atoms: Vec::new(), cells: 0 }];
    // Where each hard line ends, its trailing space goes.
    let trim = |hard: &mut Hard| {
        while collapse && hard.atoms.last().is_some_and(|a| a.loose) {
            hard.atoms.pop();
        }
    };
    let mut base = 0;
    for (span, s) in spans.iter().enumerate() {
        let from = base;
        base += s.text.len();
        if s.hold == Hold::Hidden {
            continue;
        }
        for (off, c) in s.text.char_indices() {
            let (at, len) = (from + off, c.len_utf8());
            let hard = out.last_mut().expect("never empty");
            if c == '\n' {
                trim(hard);
                out.push(Hard { start: at + len, atoms: Vec::new(), cells: 0 });
                continue;
            }
            let words = s.hold == Hold::Words;
            let white = c == ' ' || c == '\t' || (collapse && words && c.is_ascii_whitespace());
            if !white && no_cell(c) {
                continue;
            }
            let loose = words && white && how.space != Space::Pre;
            let tab = c == '\t' && !(loose && collapse);
            let cells = if tab { 1 } else { s.wide.max(1) };
            let atom = Atom { at, len, span, cells, loose, blank: white && c != ' ' };
            let times = if loose && collapse {
                usize::from(hard.atoms.last().is_some_and(|a| !a.loose))
            } else if tab {
                match how.tab {
                    Tab::Stops(n) => n.max(1) - hard.cells % n.max(1),
                    Tab::Fixed(n) => n,
                }
            } else {
                1
            };
            hard.atoms.extend(std::iter::repeat_n(atom, times));
            hard.cells = hard.cells.saturating_add(times.saturating_mul(cells));
        }
    }
    trim(out.last_mut().expect("never empty"));
    out
}

/// The furthest `to` up to the end for which `atoms[from..to]` go in `room` cells.
fn reach(spans: &[Span], atoms: &[Atom], from: usize, room: usize) -> usize {
    let (mut used, mut span) = (0usize, None);
    for (i, a) in atoms.iter().enumerate().skip(from) {
        if span != Some(a.span) {
            used = used.saturating_add(spans[a.span].pad);
            span = Some(a.span);
        }
        used = used.saturating_add(a.cells);
        if used > room {
            return i;
        }
    }
    atoms.len()
}

/// Whether a line may end before `atoms[i]`, `i` being past the line's first.
fn breaks(spans: &[Span], atoms: &[Atom], i: usize, space: Space) -> bool {
    let (before, here) = (atoms[i - 1], atoms[i]);
    let unit = |a: Atom| spans[a.span].hold == Hold::Unit;
    let beside = before.span != here.span && (unit(before) || unit(here));
    beside
        || match space {
            Space::Collapse => here.loose,
            Space::Pre => false,
            Space::Keep => before.loose && !here.loose,
        }
}

/// `atoms` as a line.
fn line(spans: &[Span], starts: &[usize], atoms: &[Atom], start: usize, marked: bool) -> Line {
    let mut runs: Vec<Run> = Vec::new();
    let mut cells = Vec::with_capacity(atoms.len());
    let mut col = if marked { 2 } else { 0 };
    let mut last: Option<Atom> = None;
    let pad = |runs: &mut Vec<Run>, col: &mut usize, of: usize| {
        if let Some(r) = runs.last_mut() {
            r.cells = r.cells.saturating_add(spans[of].pad);
            *col = col.saturating_add(spans[of].pad);
        }
    };
    for &a in atoms {
        if let Some(l) = last.filter(|l| l.span != a.span) {
            pad(&mut runs, &mut col, l.span);
        }
        let within = a.at - starts[a.span];
        match (runs.last_mut(), last) {
            // Another cell of the same tab.
            (Some(r), Some(l)) if l.span == a.span && l.at == a.at => r.cells += a.cells,
            (Some(r), Some(l)) if l.span == a.span && !l.blank && !a.blank && r.at.end == within => {
                r.at.end += a.len;
                r.cells += a.cells;
            }
            _ => runs.push(Run { span: a.span, at: within..within + a.len, col, cells: a.cells }),
        }
        cells.push((a.at, col));
        col = col.saturating_add(a.cells);
        last = Some(a);
    }
    if let Some(l) = last {
        pad(&mut runs, &mut col, l.span);
    }
    let end = atoms.last().map_or(start, |a| a.at + a.len);
    Line { at: start..end, marked, runs, cells }
}

/// The block `spans` make, wrapped as `how` says.
pub fn wrap(spans: &[Span], how: &Wrap) -> Set {
    let mut starts = Vec::with_capacity(spans.len());
    let mut total = 0;
    for s in spans {
        starts.push(total);
        total += s.text.len();
    }
    let mut lines = Vec::new();
    for hard in atoms(spans, how) {
        let atoms = &hard.atoms;
        let end = atoms.len();
        let (mut from, mut cut) = (0, false);
        loop {
            // After a cut in no room at all, the space isn't a line of its own.
            if how.space == Space::Collapse && from < end && atoms[from].loose {
                from += 1;
            }
            let marked = cut && how.mark && how.cols > 2;
            let room = if marked { how.cols - 2 } else { how.cols };
            let fits = reach(spans, atoms, from, room);
            let mut full = fits;
            while how.space == Space::Keep && full < end && atoms[full].loose {
                full += 1;
            }
            let start = match atoms.get(from) {
                Some(a) if from > 0 => a.at,
                _ => hard.start,
            };
            // One thing left is a line, whether or not it goes in.
            if full == end || from + 1 >= end {
                lines.push(line(spans, &starts, &atoms[from..], start, marked));
                break;
            }
            let found = (from + 1..=full.max(from + 1)).rev().find(|&i| breaks(spans, atoms, i, how.space));
            let collapse = how.space == Space::Collapse;
            let (to, next) = match found {
                // The space broken at isn't on either line.
                Some(i) if collapse && atoms[i].loose => (i, i + 1),
                // Nor is the one ahead of a unit that goes over.
                Some(i) if collapse && atoms[i - 1].loose => (i - 1, i),
                Some(i) => (i, i),
                None => (fits.max(from + 1), fits.max(from + 1)),
            };
            cut = found.is_none();
            lines.push(line(spans, &starts, &atoms[from..to], start, marked));
            if next >= end {
                break;
            }
            from = next;
        }
    }
    Set { lines }
}
