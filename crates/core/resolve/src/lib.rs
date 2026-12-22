//! Names that resolve, so a tool needs fewer menu levels: given a table of names and the words
//! typed, *this one*, *one of these*, *did you mean this*, or *nothing by that name* (written
//! here 2026-12-21, for futz first; `RFC-resolve.md` is the why, and the family's
//! `BRIEF-core-resolve.md` the what). It does nothing itself: no I/O, no clock, nothing
//! remembered, and a slip is offered, never taken.
//!
//! # The table
//!
//! A [`Name`] is a path, one word a level, its own word last: `2`, `2 drive`, `2 drive bias`,
//! `2 drive voicing lopsided`. Every level above a name is in the table too ([`check`] says so).
//! A position is reached through its control, and by itself from its control's level if it's
//! `bare`: `lopsided` for `voicing lopsided`. A position that is another name there, or the start
//! of one, shouldn't be bare ([`clashes`] lists them), nor may one that's a number.
//!
//! # The order it looks in
//!
//! "Here" is the open level, or the stage last touched. The first of these with an answer wins:
//!
//! 1. A whole name or alias, here. Here's own name counts, after the names in it.
//! 2. A prefix of one name, here. More than one: [`Answer::Which`].
//! 3. A whole name or alias, anywhere. More than one: [`Answer::Which`].
//! 4. One slip from a name, here, then anywhere: [`Answer::Mean`].
//! 5. [`Answer::No`].
//!
//! **A prefix is never followed outside "here"**, or a control added to one unit would change
//! what a short word does in another.
//!
//! The words after the first go down from what it found, by the same order, and never out of it.
//! A level may be left out: `2 bias` is `2 drive bias`. A place that holds only another place
//! is looked through, so `2 bi` is too. Where a control's name is also a stage's, the reading
//! that the next word fits is taken: in Drive, `drive 14` is the control and `drive bias` the
//! stage's bias.
//!
//! What's left when the names run out is `rest`, a value for the tool to read. A word that
//! starts as a number does (`14`, `.3`, `-3`, `1.2k`) is only ever a whole name or a value.
//!
//! # Strict
//!
//! For a script, a chain file or an argument: whole names and aliases only, at the full path as
//! written. `here` isn't used. What's near is still given, as [`Answer::Mean`], for the error.

mod check;
mod say;
#[cfg(test)]
mod tests;
mod text;

pub use check::{check, clashes};
pub use text::one_slip;

/// A name, and where it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Name<'t> {
    /// From the top, one word a level, the name's own last: `["2", "drive", "bias"]`.
    pub path: &'t [&'t str],
    /// Other ways to write its own word: `["mu-law", "ulaw"]`.
    pub aliases: &'t [&'t str],
    pub kind: Kind,
}

/// What a name is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Something to do. All that follows it is `rest`.
    Verb,
    /// A level with names in it: a stage, by its number or by its name.
    Place,
    Control,
    /// A switch's position, in its control. `bare`: also a name by itself, at its control's level.
    Position {
        bare: bool,
    },
}

/// How a name was found: for several words, the loosest of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum By {
    Whole,
    Alias,
    Prefix,
    /// Whole, but not here.
    Elsewhere,
}

/// The word an answer stopped at, and the words before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct At<'w> {
    pub before: &'w str,
    pub word: &'w str,
}

/// Lists are in the table's order, never by use or by nearness.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer<'t, 'w> {
    /// This one. `rest` is the words after it, not read here.
    Is { name: &'t Name<'t>, by: By, rest: &'w str },
    /// Several fit.
    Which(At<'w>, Vec<&'t Name<'t>>),
    /// None fits, and these are near. To be offered, never taken.
    Mean(At<'w>, Vec<&'t Name<'t>>),
    /// Nothing by that name. The word is empty if nothing was typed.
    No(At<'w>),
}

impl<'t> Name<'t> {
    /// Its own word, the path's last.
    pub fn own(&self) -> &'t str {
        self.path.last().copied().unwrap_or("")
    }

    /// Its own word as it can be typed and shown in a terminal: the first alias in ASCII, for a
    /// name that isn't.
    pub fn typed(&self) -> &'t str {
        let own = self.own();
        if own.is_ascii() { own } else { self.aliases.iter().find(|a| a.is_ascii()).copied().unwrap_or(own) }
    }

    /// The path above it.
    fn above(&self) -> &'t [&'t str] {
        &self.path[..self.path.len().saturating_sub(1)]
    }

    /// The level a bare position is also a name at: its control's.
    fn bare_at(&self) -> Option<&'t [&'t str]> {
        match self.kind {
            Kind::Position { bare: true } => self.path.len().checked_sub(2).map(|n| &self.path[..n]),
            _ => None,
        }
    }

    fn is_at(&self, level: &[&str]) -> bool {
        !self.path.is_empty() && (self.above() == level || self.bare_at() == Some(level))
    }

    /// Whether it can be reached from `level` with the levels between left out.
    fn is_beneath(&self, level: &[&str]) -> bool {
        self.is_at(level)
            || (self.path.len() > level.len()
                && self.path.starts_with(level)
                && self.kind != Kind::Position { bare: false })
    }

    /// Whether a word is this name, whole, and which way it was written.
    fn whole(&self, word: &str) -> Option<By> {
        if text::same(self.own(), word) {
            Some(By::Whole)
        } else if self.aliases.iter().any(|a| text::same(a, word)) {
            Some(By::Alias)
        } else {
            None
        }
    }

    fn written(&self) -> impl Iterator<Item = &'t str> {
        std::iter::once(self.own()).chain(self.aliases.iter().copied())
    }
}

/// What the words name. `here` is the path of the open level, or of the stage last touched; empty
/// is the top. See the crate's own notes for the order, and for `strict`.
pub fn resolve<'t, 'w>(table: &'t [Name<'t>], here: &[&str], words: &'w str, strict: bool) -> Answer<'t, 'w> {
    let line = Line(words.trim());
    let (word, rest) = text::cut(line.0);
    if word.is_empty() {
        return Answer::No(line.at(word, rest));
    }
    let table = Table(table);
    if strict { table.strict(line) } else { table.loose(here, line, word, rest) }
}

/// All that was typed. Every `rest` is the end of it.
#[derive(Clone, Copy)]
struct Line<'w>(&'w str);

impl<'w> Line<'w> {
    /// Where `word` is, by what's left after it.
    fn at(self, word: &'w str, rest: &'w str) -> At<'w> {
        let upto = self.0[..self.0.len() - rest.len()].trim_end();
        At { before: upto[..upto.len() - word.len()].trim_end(), word }
    }
}

type Names<'t> = Vec<&'t Name<'t>>;

/// What the word after a name is to it.
enum Next<'t> {
    Took(&'t Name<'t>, By),
    Many(Names<'t>),
    Near(Names<'t>),
    /// Not a name in it: a value, or nothing it knows.
    Value,
    Unknown,
}

#[derive(Clone, Copy)]
struct Table<'t>(&'t [Name<'t>]);

impl<'t> Table<'t> {
    fn all(self, fits: impl Fn(&Name) -> bool) -> Names<'t> {
        self.0.iter().filter(|n| fits(n)).collect()
    }

    /// The level to look in for `level`: through a place that holds only another place.
    fn inner<'a>(self, level: &'a [&'a str]) -> Option<&'t [&'t str]> {
        match self.all(|n| n.is_at(level))[..] {
            [only] if only.kind == Kind::Place => Some(only.path),
            _ => None,
        }
    }

    fn at(self, level: &[&str], fits: impl Fn(&Name) -> bool) -> Names<'t> {
        let inner = self.inner(level);
        hide(self.all(|n| (n.is_at(level) || inner.is_some_and(|l| n.is_at(l))) && fits(n)))
    }

    fn beneath(self, level: &[&str], fits: impl Fn(&Name) -> bool) -> Names<'t> {
        hide(self.all(|n| n.is_beneath(level) && fits(n)))
    }

    /// Line 4: one slip from a name at `level`, then from one beneath `wide`.
    fn slips(self, level: &[&str], wide: &[&str], word: &str) -> Names<'t> {
        if text::like_a_value(word) {
            return Vec::new();
        }
        let slip = |n: &Name| n.written().any(|w| text::one_slip(w, word));
        let near = self.at(level, slip);
        if near.is_empty() { self.beneath(wide, slip) } else { near }
    }

    fn loose<'w>(self, here: &[&str], line: Line<'w>, word: &'w str, rest: &'w str) -> Answer<'t, 'w> {
        let whole = |n: &Name| n.whole(word).is_some();
        let itself = self.0.iter().find(|n| !here.is_empty() && n.path == here && whole(n));

        let mut found = self.at(here, whole);
        let mut by = None;
        if found.is_empty() {
            found.extend(itself);
        }
        if found.is_empty() && !text::like_a_value(word) {
            found = self.at(here, |n| n.written().any(|w| text::starts(w, word)));
            by = Some(By::Prefix);
        }
        if found.is_empty() {
            found = self.beneath(&[], whole);
            by = Some(By::Elsewhere);
        }
        if found.is_empty() {
            let near = self.slips(here, &[], word);
            let at = line.at(word, rest);
            return if near.is_empty() { Answer::No(at) } else { Answer::Mean(at, near) };
        }

        // Several, or a control with a word after it that's none of its values: the word may have
        // been a stage's name, here's own first, if the next word is a name in that stage.
        let next = text::cut(rest).0;
        let unsure = match found[..] {
            [one] => one.kind == Kind::Control && matches!(self.next(one, next), Next::Unknown),
            _ => true,
        };
        if unsure && !next.is_empty() && !text::like_a_value(next) {
            if let Some(place) = itself
                && !matches!(self.next(place, next), Next::Value | Next::Unknown)
            {
                return self.follow(place, place.whole(word).unwrap_or(By::Whole), line, rest);
            }
            let places = self
                .all(|n| n.kind == Kind::Place && whole(n) && matches!(self.next(n, next), Next::Took(..)));
            if !places.is_empty() {
                (found, by) = (places, Some(By::Elsewhere));
            }
        }
        let [name] = found[..] else { return Answer::Which(line.at(word, rest), found) };
        self.follow(name, by.or(name.whole(word)).unwrap_or(By::Whole), line, rest)
    }

    /// What `word` is, typed after `from`.
    fn next(self, from: &Name, word: &str) -> Next<'t> {
        if matches!(from.kind, Kind::Verb | Kind::Position { .. }) {
            return Next::Value;
        }
        let whole = |n: &Name| n.whole(word).is_some();
        let took = |found: Names<'t>, by: Option<By>| match found[..] {
            [] => None,
            [one] => Some(Next::Took(one, by.or(one.whole(word)).unwrap_or(By::Whole))),
            _ => Some(Next::Many(found)),
        };
        if let Some(n) = took(self.at(from.path, whole), None) {
            return n;
        }
        let value = text::like_a_value(word);
        if !value
            && let Some(n) =
                took(self.at(from.path, |n| n.written().any(|w| text::starts(w, word))), Some(By::Prefix))
        {
            return n;
        }
        if let Some(n) = took(self.beneath(from.path, whole), None) {
            return n;
        }
        if value {
            return Next::Value;
        }
        let near = self.slips(from.path, from.path, word);
        if near.is_empty() { Next::Unknown } else { Next::Near(near) }
    }

    /// Down from a name found, as far as the words go.
    fn follow<'w>(
        self,
        mut name: &'t Name<'t>,
        mut by: By,
        line: Line<'w>,
        mut rest: &'w str,
    ) -> Answer<'t, 'w> {
        loop {
            let (word, after) = text::cut(rest);
            if word.is_empty() {
                return Answer::Is { name, by, rest };
            }
            match self.next(name, word) {
                Next::Took(n, b) => (name, by, rest) = (n, by.max(b), after),
                Next::Many(names) => return Answer::Which(line.at(word, after), names),
                Next::Near(names) => return Answer::Mean(line.at(word, after), names),
                Next::Unknown if name.kind == Kind::Place => return Answer::No(line.at(word, after)),
                Next::Value | Next::Unknown => return Answer::Is { name, by, rest },
            }
        }
    }

    fn strict<'w>(self, line: Line<'w>) -> Answer<'t, 'w> {
        let mut found: Option<(&'t Name<'t>, By)> = None;
        let mut rest = line.0;
        loop {
            let (word, after) = text::cut(rest);
            let level = found.map_or(&[][..], |(n, _)| n.path);
            if let Some((name, by)) = found
                && (word.is_empty() || matches!(name.kind, Kind::Verb | Kind::Position { .. }))
            {
                return Answer::Is { name, by, rest };
            }
            let hits = self.all(|n| !n.path.is_empty() && n.above() == level && n.whole(word).is_some());
            match hits[..] {
                [] => {}
                [one] => {
                    let by = one.whole(word).unwrap_or(By::Whole);
                    found = Some((one, found.map_or(by, |(_, b)| b.max(by))));
                    rest = after;
                    continue;
                }
                _ => return Answer::Which(line.at(word, after), hits),
            }
            let near = self.near(level, word);
            let at = line.at(word, after);
            return match found {
                _ if !near.is_empty() => Answer::Mean(at, near),
                Some((name, by)) if name.kind == Kind::Control || text::like_a_value(word) => {
                    Answer::Is { name, by, rest }
                }
                _ => Answer::No(at),
            };
        }
    }

    /// What a strict error can suggest: what the word starts at this level, then what it's a
    /// slip from; then the name itself further down, and what it's a slip from there.
    fn near(self, level: &[&str], word: &str) -> Names<'t> {
        if text::like_a_value(word) {
            return Vec::new();
        }
        let slip = |n: &Name| n.written().any(|w| text::one_slip(w, word));
        let at =
            |fits: &dyn Fn(&Name) -> bool| self.all(|n| !n.path.is_empty() && n.above() == level && fits(n));
        let mut near = at(&|n| n.written().any(|w| text::starts(w, word)));
        if near.is_empty() {
            near = at(&slip);
        }
        if near.is_empty() {
            near = self.beneath(level, |n| n.whole(word).is_some());
        }
        if near.is_empty() {
            near = self.beneath(level, slip);
        }
        near
    }
}

/// A name hides the same word further down its own path: `drive` is the stage, and its control
/// of that name is `drive drive`.
fn hide<'t>(names: Names<'t>) -> Names<'t> {
    let hidden = |n: &Name| {
        names.iter().any(|m| {
            m.path.len() < n.path.len() && n.path.starts_with(m.path) && text::same(m.own(), n.own())
        })
    };
    names.iter().copied().filter(|n| !hidden(n)).collect()
}
