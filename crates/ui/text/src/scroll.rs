//! Lines down a page, scrolled by line: the reading position, how far it's worth scrolling and a
//! screenful on and back. The lines are the caller's, in order down the page, each saying where
//! it is ([`Placed`]) and, for the reading position, what text begins it ([`Anchored`]).
//!
//! `top` is the first line shown, `height` the whole's and `view` the height it's seen through,
//! all in the unit the lines' `y` is in: pixels, or rows.

/// A place in a document that means the same at every width: a block, and a position in its
/// text. Blocks are numbered in the order they're read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Anchor {
    pub block: usize,
    pub at: usize,
}

pub trait Placed {
    /// From the top of the whole.
    fn y(&self) -> i32;
    fn h(&self) -> i32;
}

pub trait Anchored: Placed {
    /// The text it begins with. They never go back down the page.
    fn anchor(&self) -> Anchor;
}

/// The line a position is on.
pub fn line_of<L: Anchored>(lines: &[L], a: Anchor) -> usize {
    lines.partition_point(|l| l.anchor() <= a).saturating_sub(1)
}

/// The position a line begins at: what to hold on to while the text is laid out again.
pub fn anchor_of<L: Anchored>(lines: &[L], line: usize) -> Anchor {
    lines.get(line.min(lines.len().saturating_sub(1))).map_or_else(Anchor::default, L::anchor)
}

/// How many whole lines show from `top`.
pub fn shown<L: Placed>(lines: &[L], view: i32, top: usize) -> usize {
    let Some(first) = lines.get(top) else { return 0 };
    let end = first.y().saturating_add(view);
    lines[top..].iter().take_while(|l| l.y() + l.h() <= end).count()
}

/// The furthest it's worth scrolling: the first line from which all the rest shows.
pub fn last_top<L: Placed>(lines: &[L], height: i32, view: i32) -> usize {
    let from = height.saturating_sub(view);
    lines.partition_point(|l| l.y() < from).min(lines.len().saturating_sub(1))
}

/// `top` held inside what there is.
pub fn clamp<L: Placed>(lines: &[L], height: i32, view: i32, top: usize) -> usize {
    top.min(last_top(lines, height, view))
}

/// Whether there's more under what shows from `top`.
pub fn more_below<L: Placed>(lines: &[L], height: i32, view: i32, top: usize) -> bool {
    let top = clamp(lines, height, view, top);
    top + shown(lines, view, top) < lines.len()
}

/// A screenful on, its last line kept as the next one's first.
pub fn page_down<L: Placed>(lines: &[L], height: i32, view: i32, top: usize) -> usize {
    let on = shown(lines, view, top).saturating_sub(1).max(1);
    clamp(lines, height, view, top.saturating_add(on))
}

/// A screenful back, its first line kept as the one before's last.
pub fn page_up<L: Placed>(lines: &[L], height: i32, view: i32, top: usize) -> usize {
    let Some(first) = lines.get(clamp(lines, height, view, top)) else { return 0 };
    let from = (first.y() + first.h()).saturating_sub(view);
    let at = lines.partition_point(|l| l.y() < from);
    at.min(top.saturating_sub(1))
}

/// Scrolls from `top` as little as shows the lines `of` picks, their beginning first if they
/// won't all fit. `top` if it picks none.
pub fn reveal<L: Placed>(lines: &[L], height: i32, view: i32, top: usize, of: impl Fn(&L) -> bool) -> usize {
    let top = clamp(lines, height, view, top);
    let (Some(first), Some(last)) = (lines.iter().position(&of), lines.iter().rposition(&of)) else {
        return top;
    };
    if first < top {
        return first;
    }
    let mut at = top;
    while at < first && at + shown(lines, view, at) <= last {
        at += 1;
    }
    clamp(lines, height, view, at)
}
