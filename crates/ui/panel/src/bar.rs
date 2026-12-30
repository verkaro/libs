//! The command bar (`../STYLE.md`, "The command bar"): vi's command line along a panel's
//! footer, in place of a pop-up. The panel's half of `kitBar` in `ui-page`'s `bar.js`,
//! and it acts as that does.
//!
//! Five uses:
//!
//! - [`Bar::ask`]: a yes or no question. `y` does it, anything else lets it go.
//! - [`Bar::offer`]: something the very next key can take up, with no timer. Its letter takes
//!   it, Esc only closes it, and any other key goes on to do what it always does.
//! - [`Bar::type_in`]: a line typed. Enter keeps it, Esc drops it, and it never closes by
//!   itself.
//! - [`Bar::choose`]: a choice or a command. Type to narrow, Tab to the next match, Enter to
//!   do it. An option can open another level, and Esc goes back up one.
//! - [`Bar::line`]: a whole line of text, `patch ad 3 > 1`, that the options write themselves
//!   into. Enter hands it over as it stands, a short word never finished, and the bar waits, still
//!   open, for the tool's answer (Dexter's, 2026-12-28; held with the page's to
//!   `ui-page`'s `testdata/bar-line.txt`).
//!
//! Where the page's bar is given functions, this one gives back what was decided, as an
//! [`Act`] naming the id the tool gave. A panel hands every key to [`Bar::key`] first, a click
//! on a `bar:` hit to [`Bar::tap`] and a click anywhere else to [`Bar::let_go`], and draws it
//! last with [`Bar::draw`].

use std::time::{Duration, Instant};

use ui_keys::{Key, State, code};
use ui_paint::{Align, Hits, KeyLook, Pen, Rect, Rgb, skin};

use crate::line::Line;

/// One thing the bar can do, or a level of them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Opt {
    /// What's typed for it, lower case.
    pub name: String,
    /// What the tool is told when it's chosen.
    pub id: String,
    /// Not now: shown faint, and refused as a click on its key would be.
    pub faint: bool,
    /// Words to ask first, for something dangerous: `y` does it. Empty: not asked.
    pub ask: String,
    /// The next level's options. Empty: it's a thing to do.
    pub level: Vec<Opt>,
    /// In a [`line`](Bar::line), what goes in when it isn't the name: `ad 3 >` for `ad 3`.
    pub writes: String,
    /// In a [`line`](Bar::line), a hint for words to type after it that are in no list: `dB`.
    /// A click on it then waits for them.
    pub more: String,
}

impl Opt {
    /// Something to do.
    pub fn new(name: &str, id: &str) -> Opt {
        Opt { name: name.into(), id: id.into(), ..Opt::default() }
    }

    /// A level: its options come up in the same place.
    pub fn level(name: &str, level: Vec<Opt>) -> Opt {
        Opt { name: name.into(), level, ..Opt::default() }
    }

    /// Not now.
    pub fn faint(mut self, faint: bool) -> Opt {
        self.faint = faint;
        self
    }

    /// Asked first, in these words.
    pub fn ask(mut self, said: &str) -> Opt {
        self.ask = said.into();
        self
    }

    /// Written into a line as this.
    pub fn writes(mut self, what: &str) -> Opt {
        self.writes = what.into();
        self
    }

    /// Followed in a line by words of one's own.
    pub fn more(mut self, hint: &str) -> Opt {
        self.more = hint.into();
        self
    }

    /// What goes in a line for it.
    fn written(&self) -> &str {
        if self.writes.is_empty() { &self.name } else { &self.writes }
    }

    /// Whether a line goes on after it: not where it's faint, since the tool says why.
    fn goes_on(&self) -> bool {
        !self.faint && !(self.level.is_empty() && self.more.is_empty())
    }
}

/// What the bar decided, for the tool to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Act {
    /// The thing with this id: a question answered `y`, an offer taken up, an option chosen.
    Do(String),
    /// A line typed and kept. The bar has closed. If the line won't do, open it again with
    /// [`Bar::type_in`] and say why with [`Bar::refuse`]. From [`Bar::line`] the bar is still
    /// open, waiting to be told how it went.
    Typed { id: String, value: String },
}

/// What became of a key.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Took {
    /// The bar took the key: the panel does nothing else with it. Only an offer lets one go on.
    pub taken: bool,
    pub act: Option<Act>,
}

impl Took {
    fn taken() -> Took {
        Took { taken: true, act: None }
    }

    fn did(act: Act) -> Took {
        Took { taken: true, act: Some(act) }
    }
}

#[derive(Clone, Debug)]
enum Use {
    /// With the line it's about, when it answers one: `y` goes back to waiting with it.
    Ask {
        said: String,
        id: String,
        line: Option<Box<Lining>>,
    },
    Offer {
        said: String,
        letter: char,
        word: String,
        id: String,
    },
    Type {
        said: String,
        line: Line,
        id: String,
        wrong: Option<String>,
    },
    Choose(Choosing),
    Line(Box<Lining>),
}

#[derive(Clone, Debug)]
struct Choosing {
    /// The levels opened, the last the one shown.
    levels: Vec<Vec<Opt>>,
    path: Vec<String>,
    typed: String,
    /// Which match Tab is on.
    sel: Option<usize>,
    wrong: Option<String>,
    opened: Instant,
    /// What Enter on typed words that match no option is given to the tool as: an
    /// [`Act::Typed`] with this id (`choose_or`).
    other: Option<String>,
    /// Which of the bar's remembered lines is shown, counting back from the last.
    recall: Option<usize>,
}

impl Choosing {
    fn level(&self) -> &[Opt] {
        self.levels.last().map_or(&[], Vec::as_slice)
    }

    /// The options that start with what's typed: all of them when nothing is.
    fn matches(&self) -> Vec<&Opt> {
        let typed = self.typed.to_lowercase();
        self.level().iter().filter(|o| o.name.starts_with(&typed)).collect()
    }

    fn fresh(&mut self) {
        self.typed.clear();
        self.recall = None;
        self.sel = None;
        self.wrong = None;
        self.opened = Instant::now();
    }
}

/// A whole line being typed. Which options show is worked out from its text each time.
#[derive(Clone, Debug)]
struct Lining {
    options: Vec<Opt>,
    id: String,
    line: Line,
    /// Handed over, and not answered yet.
    waiting: bool,
    wrong: Option<String>,
    /// What the tool couldn't tell, and the whole lines to send in place of this one.
    said: String,
    which: Vec<String>,
    /// The line Tab began from, while it goes round.
    stem: Option<String>,
    /// Which one Tab is on.
    sel: Option<usize>,
    recall: Option<usize>,
    opened: Instant,
}

/// How far a line goes down the options.
struct Walk<'a> {
    /// Where each whole option begins, in characters.
    whole: Vec<usize>,
    /// Where what's after them begins, and what it is.
    at: usize,
    rest: Vec<char>,
    /// The options it falls among.
    level: &'a [Opt],
    /// The last whole one's hint.
    more: &'a str,
}

/// Whether `s` begins with `with`, capitals or not.
fn begins(s: &[char], with: &str) -> bool {
    let mut s = s.iter();
    with.chars().all(|w| s.next().is_some_and(|c| c.to_lowercase().eq(w.to_lowercase())))
}

impl<'a> Walk<'a> {
    /// An option is whole once what it writes is there with a space after: the longest, where
    /// there are two.
    fn down(options: &'a [Opt], text: &str) -> Walk<'a> {
        let text: Vec<char> = text.chars().collect();
        let mut w = Walk { whole: vec![], at: 0, rest: vec![], level: options, more: "" };
        loop {
            w.at += text[w.at..].iter().take_while(|c| c.is_whitespace()).count();
            let rest = &text[w.at..];
            let long = |o: &Opt| o.written().chars().count();
            let whole =
                |o: &&Opt| begins(rest, o.written()) && rest.get(long(o)).is_some_and(|c| c.is_whitespace());
            let Some(o) = w.level.iter().filter(whole).max_by_key(|o| long(o)) else {
                w.rest = rest.to_vec();
                return w;
            };
            w.whole.push(w.at);
            w.at += long(o);
            (w.level, w.more) = (&o.level, &o.more);
        }
    }

    /// The options what's typed is the start of, by what they write or by name: all of them
    /// when nothing is.
    fn fits(&self) -> Vec<&'a Opt> {
        let rest: String = self.rest.iter().collect();
        let starts = |s: &str| begins(&s.chars().collect::<Vec<_>>(), &rest);
        self.level.iter().filter(|o| starts(o.written()) || starts(&o.name)).collect()
    }

    /// The option that's typed to its end and no more, there being one.
    fn ended(&self) -> Option<&'a Opt> {
        let rest: String = self.rest.iter().collect::<String>().trim_end().to_lowercase();
        let is = |s: &str| s.to_lowercase() == rest;
        let by = |f: &dyn Fn(&Opt) -> bool| self.level.iter().find(|o| f(o));
        by(&|o| is(o.written())).or_else(|| by(&|o| is(&o.name)))
    }
}

impl Lining {
    fn walk(&self) -> Walk<'_> {
        Walk::down(&self.options, &self.line.text())
    }

    /// The next key: what was said, and what Tab was going round, are done with.
    fn fresh(&mut self) {
        self.wrong = None;
        self.said.clear();
        self.which.clear();
        self.stem = None;
        self.sel = None;
    }

    /// `text` up to `at` characters, then `more`, the caret at its end.
    fn put(&mut self, text: &str, at: usize, more: &str) {
        self.line = Line::new(&(text.chars().take(at).collect::<String>() + more));
    }

    /// An option written in with a space, and what's under it shown.
    fn open(&mut self, text: &str, at: usize, o: &Opt) {
        self.put(text, at, &format!("{} ", o.written()));
        self.fresh();
        self.opened = Instant::now();
    }

    /// The options shown to click, and where one goes in the line it goes in: those at the end
    /// of it, or the ones Tab is going round.
    fn offered(&self) -> (String, usize, Vec<&Opt>) {
        let text = self.stem.clone().unwrap_or_else(|| self.line.text());
        let w = Walk::down(&self.options, &text);
        let shown = !self.waiting && self.which.is_empty() && (self.stem.is_some() || w.rest.is_empty());
        let all = if shown { w.fits() } else { vec![] };
        (text, w.at, all)
    }

    /// The hint for what's typed next in words of one's own, or nothing.
    fn hint(&self) -> &str {
        let w = self.walk();
        let shown = !self.waiting && self.which.is_empty() && self.stem.is_none() && w.rest.is_empty();
        if shown { w.more } else { "" }
    }

    /// The rest of the one option that fits, shown dim after the caret. With several, nothing.
    fn ending(&self) -> String {
        let quiet = self.waiting || self.wrong.is_some() || !self.which.is_empty() || self.stem.is_some();
        let w = self.walk();
        let fits = w.fits();
        if quiet
            || w.rest.is_empty()
            || fits.len() != 1
            || self.line.caret() < self.line.text().chars().count()
        {
            return String::new();
        }
        let typed: String = w.rest.iter().collect();
        let of = [fits[0].written(), &fits[0].name];
        let from = of.into_iter().find(|s| begins(&s.chars().collect::<Vec<_>>(), &typed));
        from.unwrap_or("").chars().skip(w.rest.len()).collect()
    }

    fn tab(&mut self, back: bool) {
        let next = |sel: Option<usize>, n: usize| match (sel, back) {
            (None, false) => 0,
            (None, true) => n - 1,
            (Some(i), false) => (i + 1) % n,
            (Some(i), true) => (i + n - 1) % n,
        };
        if !self.which.is_empty() {
            let i = next(self.sel, self.which.len());
            self.line = Line::new(&self.which[i]);
            self.sel = Some(i);
            return;
        }
        let from = self.stem.clone().unwrap_or_else(|| self.line.text());
        let w = Walk::down(&self.options, &from);
        let (at, fits): (usize, Vec<Opt>) = (w.at, w.fits().into_iter().cloned().collect());
        match fits.as_slice() {
            [] => {}
            [o] if o.goes_on() => self.open(&from, at, o),
            _ => {
                let i = next(self.sel, fits.len());
                self.put(&from, at, fits[i].written());
                (self.wrong, self.stem, self.sel) = (None, Some(from), Some(i));
            }
        }
    }

    /// Takes back the letters begun, or the last option. False when there was nothing to.
    fn back(&mut self) -> bool {
        let w = self.walk();
        let at = if w.rest.is_empty() { w.whole.last().copied() } else { Some(w.at) };
        let Some(at) = at else { return false };
        let text = self.line.text();
        self.put(&text, at, "");
        self.fresh();
        self.opened = Instant::now();
        true
    }
}

/// The line before (`up`) or after the one shown, among those remembered, and which it is,
/// counting back from the last. Past the newest it's empty again.
fn recalled(all: &[String], shown: Option<usize>, up: bool) -> Option<(Option<usize>, String)> {
    match (up, shown) {
        (true, r) => {
            let i = r.map_or(0, |i| i + 1);
            (i < all.len()).then(|| (Some(i), all[all.len() - 1 - i].clone()))
        }
        (false, Some(0)) => Some((None, String::new())),
        (false, Some(i)) => Some((Some(i - 1), all[all.len() - i].clone())),
        (false, None) => None,
    }
}

/// How long after a level opens a click on an option is ignored, so the second half of a
/// double-click doesn't land on what's appeared under the pointer.
const SETTLE: Duration = Duration::from_millis(300);

/// The bar. Closed until one of its uses opens it.
#[derive(Clone, Debug, Default)]
pub struct Bar {
    s: Option<Use>,
    /// Lines typed as they are (`choose_or`, `line`), the oldest first.
    history: Vec<String>,
}

/// How many typed lines the bar remembers.
const REMEMBERED: usize = 200;

impl Bar {
    pub fn new() -> Bar {
        Bar::default()
    }

    pub fn is_open(&self) -> bool {
        self.s.is_some()
    }

    /// The lines typed as they are and gone through, the oldest first: ↑ and ↓ bring them back
    /// in a bar opened with [`choose_or`](Bar::choose_or) or [`line`](Bar::line). A tool that
    /// keeps them between runs saves these and gives them back by [`remember`](Bar::remember).
    pub fn history(&self) -> &[String] {
        &self.history
    }

    /// The lines of an earlier run, the oldest first.
    pub fn remember(&mut self, lines: Vec<String>) {
        let skip = lines.len().saturating_sub(REMEMBERED);
        self.history = lines.into_iter().skip(skip).filter(|l| !l.trim().is_empty()).collect();
    }

    /// Whether a line is being typed: the one use that a click elsewhere, or anything else,
    /// mustn't close.
    pub fn is_typing(&self) -> bool {
        matches!(self.s, Some(Use::Type { .. } | Use::Line(_)))
    }

    /// The line being typed as it stands, with its id: for one that acts as it's typed, as a find
    /// does. Not [`line`](Bar::line)'s.
    pub fn typing(&self) -> Option<(&str, String)> {
        match &self.s {
            Some(Use::Type { id, line, .. }) => Some((id, line.text())),
            _ => None,
        }
    }

    /// Whether a [`line`](Bar::line) handed over is still waiting to be told how it went: not
    /// once Esc has left it, when an answer that comes late is to open nothing.
    pub fn is_waiting(&self) -> bool {
        matches!(&self.s, Some(Use::Line(l)) if l.waiting)
    }

    pub fn close(&mut self) {
        self.s = None;
    }

    /// A question: `y` gives [`Act::Do`] with `id`, anything else lets it go. Asked of a
    /// [`line`](Bar::line) that's waiting, `y` goes back to waiting with the line kept, since
    /// the tool may yet refuse it or ask again.
    pub fn ask(&mut self, said: &str, id: &str) {
        let line = match self.s.take() {
            Some(Use::Line(l)) if l.waiting => Some(l),
            Some(Use::Ask { line, .. }) => line,
            _ => None,
        };
        self.s = Some(Use::Ask { said: said.into(), id: id.into(), line });
    }

    /// A question answered `y`.
    fn yes(&mut self) -> Option<Act> {
        let Some(Use::Ask { id, line, .. }) = self.s.take() else { return None };
        self.s = line.map(Use::Line);
        Some(Act::Do(id))
    }

    /// An offer the very next key decides: `letter` takes it up ([`Act::Do`] with `id`), Esc
    /// only closes it, and any other key closes it and goes on. `word` says what the letter
    /// is for: `mark 7  i note`.
    pub fn offer(&mut self, said: &str, letter: char, word: &str, id: &str) {
        self.s = Some(Use::Offer { said: said.into(), letter, word: word.into(), id: id.into() });
    }

    /// A line to type, starting from `value`, of at most `most` characters (0: any number).
    /// Enter gives [`Act::Typed`].
    pub fn type_in(&mut self, said: &str, value: &str, most: usize, id: &str) {
        let line = Line::at_most(value, most);
        self.s = Some(Use::Type { said: said.into(), line, id: id.into(), wrong: None });
    }

    /// What's wrong with the line being typed, said in red beside it until the next key. A
    /// [`line`](Bar::line) that was waiting is there to mend.
    pub fn refuse(&mut self, why: &str) {
        match &mut self.s {
            Some(Use::Type { wrong, .. }) => *wrong = Some(why.into()),
            Some(Use::Line(l)) => {
                l.fresh();
                l.waiting = false;
                l.wrong = Some(why.into());
            }
            _ => {}
        }
    }

    /// What an open question, offer or line says, changed: for words that are still coming,
    /// such as a mark's number.
    pub fn resay(&mut self, now: &str) {
        if let Some(Use::Ask { said, .. } | Use::Offer { said, .. } | Use::Type { said, .. }) = &mut self.s {
            *said = now.into();
        }
    }

    /// A choice or a command, from these options.
    pub fn choose(&mut self, options: Vec<Opt>) {
        self.s = Some(Use::Choose(Choosing {
            levels: vec![options],
            path: vec![],
            typed: String::new(),
            sel: None,
            wrong: None,
            opened: Instant::now(),
            other: None,
            recall: None,
        }));
    }

    /// As [`choose`](Bar::choose), but Enter on words that match no option gives the tool
    /// [`Act::Typed`] with `id` and the words, closing the bar, for a command that takes what's
    /// typed as it is (a spreadsheet's `:B12` going to a cell). The tool says what's wrong with
    /// them, if anything.
    pub fn choose_or(&mut self, options: Vec<Opt>, id: &str) {
        self.choose(options);
        if let Some(Use::Choose(c)) = &mut self.s {
            c.other = Some(id.to_string());
        }
    }

    /// A whole line of text, `patch ad 3 > 1`, which the options write themselves into: a click
    /// or Tab writes one in, and one clicked with nothing to follow it sends the line. Enter
    /// after a level's whole name opens it; otherwise it gives [`Act::Typed`] with `id` and the
    /// line as it stands, without the spaces at its ends. A short word is never finished by it.
    ///
    /// Then the bar waits, open and taking every key, so none reaches the tool before its answer
    /// does: [`close`](Bar::close), [`refuse`](Bar::refuse), [`ask`](Bar::ask) or
    /// [`which`](Bar::which). How long to wait is the tool's. An option's `ask` isn't used here.
    pub fn line(&mut self, options: Vec<Opt>, id: &str) {
        self.s = Some(Use::Line(Box::new(Lining {
            options,
            id: id.into(),
            line: Line::default(),
            waiting: false,
            wrong: None,
            said: String::new(),
            which: vec![],
            stem: None,
            sel: None,
            recall: None,
            opened: Instant::now(),
        })));
    }

    /// Other options for an open [`line`](Bar::line), what's typed kept: for a tool that has to
    /// ask for them, and opens the bar meanwhile.
    pub fn options(&mut self, options: Vec<Opt>) {
        if let Some(Use::Line(l) | Use::Ask { line: Some(l), .. }) = &mut self.s {
            l.options = options;
            l.opened = Instant::now();
            if l.which.is_empty() {
                (l.stem, l.sel) = (None, None);
            }
        }
    }

    /// The answer to a [`line`](Bar::line) that could be more than one: `said`, and the whole
    /// lines to send in place of it, by Tab and Enter or a click. Typing lets them go.
    pub fn which(&mut self, said: &str, lines: Vec<String>) {
        if let Some(Use::Line(l)) = &mut self.s {
            l.fresh();
            l.waiting = false;
            (l.said, l.which) = (said.into(), lines);
            l.opened = Instant::now();
        }
    }

    /// The line handed over, and waited on.
    fn send(&mut self) -> Option<Act> {
        let Some(Use::Line(l)) = &mut self.s else { return None };
        let value = l.line.text().trim().to_string();
        if value.is_empty() {
            return None;
        }
        l.fresh();
        l.recall = None;
        l.waiting = true;
        let id = l.id.clone();
        self.keep(&value);
        Some(Act::Typed { id, value })
    }

    /// A line remembered. Said again, it isn't another line: it's the last one.
    fn keep(&mut self, value: &str) {
        self.history.retain(|l| l != value);
        self.history.push(value.into());
        let over = self.history.len().saturating_sub(REMEMBERED);
        self.history.drain(..over);
    }

    /// The screen's levels, from the keys drawn last: a section is a level and its keys the
    /// options in it, a key in no section an option at the top. Each option's id is its key's,
    /// so choosing it is a click on the key. `extra` are the tool's own, after: what has no
    /// place on the screen.
    pub fn screen(hits: &Hits, extra: Vec<Opt>) -> Vec<Opt> {
        let mut top: Vec<Opt> = Vec::new();
        for h in hits.iter().filter(|h| !h.name.is_empty()) {
            let o = Opt::new(&h.name, &h.id).faint(h.faint);
            if h.section.is_empty() {
                top.push(o);
                continue;
            }
            let name = h.section.to_lowercase();
            match top.iter_mut().find(|l| l.name == name && !l.level.is_empty()) {
                Some(level) => level.level.push(o),
                None => top.push(Opt::level(&name, vec![o])),
            }
        }
        top.extend(extra);
        top
    }

    /// An option taken: refused, opened as a level, asked about, or done.
    fn take(&mut self, o: Opt) -> Option<Act> {
        let Some(Use::Choose(c)) = &mut self.s else { return None };
        if o.faint {
            c.wrong = Some(format!("{}: not now", o.name));
            return None;
        }
        if !o.level.is_empty() {
            c.levels.push(o.level);
            c.path.push(o.name);
            c.fresh();
            return None;
        }
        if !o.ask.is_empty() {
            self.ask(&o.ask, &o.id);
            return None;
        }
        self.s = None;
        Some(Act::Do(o.id))
    }

    fn enter(&mut self) -> Option<Act> {
        match &mut self.s {
            Some(Use::Type { line, id, .. }) => {
                let act = Act::Typed { id: id.clone(), value: line.text() };
                self.s = None;
                Some(act)
            }
            Some(Use::Choose(c)) => {
                let found = c.matches();
                if !c.typed.is_empty()
                    && found.is_empty()
                    && let Some(id) = c.other.clone()
                {
                    let value = c.typed.clone();
                    self.s = None;
                    self.keep(&value);
                    return Some(Act::Typed { id, value });
                }
                if !c.typed.is_empty() && found.is_empty() {
                    c.wrong = Some(format!("no {} here", c.typed));
                    return None;
                }
                if c.typed.is_empty() && c.sel.is_none() {
                    return None;
                }
                let o = found.get(c.sel.unwrap_or(0)).copied().cloned()?;
                self.take(o)
            }
            Some(Use::Line(l)) if !l.waiting => {
                let text = l.line.text();
                let w = l.walk();
                let level = w.ended().filter(|o| !o.faint && !o.level.is_empty()).cloned();
                // One of the lines `which` gave is whole, and goes as it is.
                if let (Some(o), true) = (level, l.sel.is_none() || l.which.is_empty()) {
                    let at = w.at;
                    l.open(&text, at, &o);
                    return None;
                }
                self.send()
            }
            _ => None,
        }
    }

    /// Esc: up a level, and closed from the top. In a line, the letters begun or the last option
    /// taken back; one that's waiting is left.
    fn escape(&mut self) {
        if let Some(Use::Line(l)) = &mut self.s
            && !l.waiting
            && l.back()
        {
            return;
        }
        if let Some(Use::Choose(c)) = &mut self.s
            && !c.path.is_empty()
        {
            c.levels.pop();
            c.path.pop();
            c.fresh();
            return;
        }
        self.s = None;
    }

    /// A key. Closed, the bar takes nothing. Open, it takes every key but the one an offer
    /// lets go on.
    pub fn key(&mut self, k: &Key) -> Took {
        let Some(s) = &mut self.s else { return Took::default() };
        if k.state == State::Release {
            // A key let go isn't the next key. An offer mustn't swallow the release of
            // whatever key made it.
            return Took { taken: !matches!(s, Use::Offer { .. }), act: None };
        }
        let Some(name) = k.name() else {
            // A modifier alone, or a chord: not a key to the bar, and not the tool's either
            // while it's open.
            return Took::taken();
        };
        match s {
            Use::Ask { .. } => {
                // A held key's repeat isn't the next key: it would close what it just opened.
                if k.state == State::Repeat {
                    return Took::taken();
                }
                if name == "y" {
                    return Took { taken: true, act: self.yes() };
                }
                self.s = None;
                Took::taken()
            }
            Use::Offer { letter, id, .. } => {
                if k.state == State::Repeat {
                    return Took::taken();
                }
                let (letter, id) = (*letter, id.clone());
                self.s = None;
                if k.ch == Some(letter) {
                    Took::did(Act::Do(id))
                } else {
                    Took { taken: k.code == code::ESC, act: None }
                }
            }
            Use::Type { line, wrong, .. } => {
                match name.as_str() {
                    "Escape" => self.s = None,
                    "Enter" => return Took { taken: true, act: self.enter() },
                    _ => {
                        line.key(k);
                        *wrong = None;
                    }
                }
                Took::taken()
            }
            Use::Choose(c) => {
                match name.as_str() {
                    "Escape" => self.escape(),
                    "Enter" => return Took { taken: true, act: self.enter() },
                    "Tab" => {
                        let n = c.matches().len();
                        if n > 0 {
                            c.sel = Some(match (c.sel, k.mods.shift) {
                                (None, false) => 0,
                                (None, true) => n - 1,
                                (Some(i), false) => (i + 1) % n,
                                (Some(i), true) => (i + n - 1) % n,
                            });
                        }
                    }
                    // The lines typed before, where the bar takes a line as it's typed.
                    "ArrowUp" | "ArrowDown" if c.other.is_some() => {
                        if let Some(r) = recalled(&self.history, c.recall, name == "ArrowUp") {
                            (c.recall, c.typed) = r;
                        }
                        c.sel = None;
                        c.wrong = None;
                    }
                    // On an empty bar it does nothing, so a held one can't run on into the
                    // tool's own Backspace.
                    "Backspace" => {
                        c.typed.pop();
                        c.sel = None;
                        c.wrong = None;
                    }
                    _ => {
                        if let Some(ch) = k.ch {
                            c.typed.push(ch);
                            c.sel = None;
                            c.wrong = None;
                        }
                    }
                }
                Took::taken()
            }
            Use::Line(l) => {
                match name.as_str() {
                    "Escape" => self.escape(),
                    _ if l.waiting => {}
                    // A held Enter would open a level and then send it.
                    "Enter" if k.state == State::Repeat => {}
                    "Enter" => return Took { taken: true, act: self.enter() },
                    "Tab" => l.tab(k.mods.shift),
                    "ArrowUp" | "ArrowDown" => {
                        if let Some((at, text)) = recalled(&self.history, l.recall, name == "ArrowUp") {
                            l.recall = at;
                            l.line = Line::new(&text);
                        }
                        l.fresh();
                    }
                    _ => {
                        l.line.key(k);
                        l.fresh();
                    }
                }
                Took::taken()
            }
        }
    }

    /// A click on the bar, by its hit's id: `bar:yes`, `bar:offer`, `bar:done`, `bar:esc`,
    /// `bar:opt:N`.
    pub fn tap(&mut self, id: &str) -> Option<Act> {
        let what = id.strip_prefix("bar:")?;
        match (what, &self.s) {
            ("yes", Some(Use::Ask { .. })) => self.yes(),
            ("offer", Some(Use::Offer { id, .. })) => {
                let id = id.clone();
                self.s = None;
                Some(Act::Do(id))
            }
            ("done", Some(Use::Type { .. })) => self.enter(),
            ("esc", Some(_)) => {
                self.escape();
                None
            }
            (opt, Some(Use::Choose(c))) => {
                let i: usize = opt.strip_prefix("opt:")?.parse().ok()?;
                if c.opened.elapsed() < SETTLE {
                    return None;
                }
                let o = c.level().get(i)?.clone();
                self.take(o)
            }
            (opt, Some(Use::Line(l))) => {
                let i: usize = opt.strip_prefix("opt:")?.parse().ok()?;
                if l.waiting || l.opened.elapsed() < SETTLE {
                    return None;
                }
                self.pick(i)
            }
            _ => None,
        }
    }

    /// A click on what a line offers: written in, and sent if nothing is to follow it.
    fn pick(&mut self, i: usize) -> Option<Act> {
        let Some(Use::Line(l)) = &mut self.s else { return None };
        if !l.which.is_empty() {
            l.line = Line::new(l.which.get(i)?);
            return self.send();
        }
        let (text, at, all) = l.offered();
        let o = (*all.get(i)?).clone();
        if o.goes_on() {
            l.open(&text, at, &o);
            return None;
        }
        l.put(&text, at, o.written());
        self.send()
    }

    /// A click anywhere else: a line being typed stays, anything else is let go.
    pub fn let_go(&mut self) {
        if !self.is_typing() {
            self.s = None;
        }
    }

    /// Lets a click on an option through at once: for a test, which doesn't double-click.
    pub fn settled(&mut self) {
        if let Some(Use::Choose(Choosing { opened, .. })) = &mut self.s {
            *opened = Instant::now().checked_sub(SETTLE).unwrap_or(*opened);
        }
        if let Some(Use::Line(l)) = &mut self.s {
            l.opened = Instant::now().checked_sub(SETTLE).unwrap_or(l.opened);
        }
    }

    /// The bar along `r`, the footer. Closed, it says `idle`, faint: a hint, or nothing. Open,
    /// its edge is amber, and what can be clicked is put in `hits` as `bar:…`. Typing on a narrow
    /// bar, the line has all of it: DONE and CANCEL, which Enter and Esc do, give way.
    pub fn draw(&self, pen: &mut Pen, hits: &mut Hits, r: Rect, idle: &str) {
        pen.rrect(r, 3.0, skin().well, if self.s.is_some() { skin().amber } else { skin().rule });
        let Some(s) = &self.s else {
            pen.text(Rect::new(r.x + 10, r.y, r.w - 20, r.h), idle, 11.0, false, skin().faint, Align::Left);
            return;
        };
        let mut row = Row { r, x: (r.x + 10) as f32, end: (r.right() - 10) as f32 };
        match s {
            Use::Ask { said, .. } => {
                row.say(pen, hits, &format!("{said}  "), skin().text, "");
                row.say(pen, hits, "y", skin().amber, "bar:yes");
                row.say(pen, hits, "  anything else lets it go", skin().faint, "");
            }
            Use::Offer { said, letter, word, .. } => {
                row.say(pen, hits, &format!("{said}  "), skin().text, "");
                row.say(pen, hits, &format!("{letter} {word}"), skin().dim, "bar:offer");
            }
            Use::Type { said, line, wrong, .. } => {
                row.say(pen, hits, &format!("{said}  "), skin().dim, "");
                // DONE and CANCEL, for a pointer, take the end of the bar, unless that would
                // leave too little of it to type in.
                const KEYS: f32 = 146.0;
                let room = row.end - row.x;
                let keys = room - KEYS >= row.least(pen);
                row.line(pen, hits, line, if keys { room - KEYS } else { room });
                if let Some(why) = wrong {
                    row.say(pen, hits, &format!("   {why}"), skin().red, "");
                } else if line.full() {
                    row.say(pen, hits, "   no longer than this", skin().faint, "");
                } else if let Some(left) = line.left() {
                    row.say(pen, hits, &format!("   {left} left"), skin().faint, "");
                }
                if keys {
                    let done = Rect::new(r.right() - 142, r.y + 2, 70, r.h - 4);
                    let cancel = Rect::new(r.right() - 68, r.y + 2, 64, r.h - 4);
                    let off = KeyLook { off_bar: true, ..KeyLook::default() };
                    pen.key(hits, done, "DONE", "bar:done", off);
                    pen.key(hits, cancel, "CANCEL", "bar:esc", off);
                }
            }
            Use::Choose(c) => {
                let path =
                    if c.path.is_empty() { ":".to_string() } else { format!(":{} ", c.path.join(" ")) };
                row.say(pen, hits, &path, skin().amber, "");
                if !c.typed.is_empty() {
                    let found = c.matches();
                    row.say(pen, hits, &c.typed, skin().readout, "");
                    row.caret(pen, row.x);
                    // The first match, or the one Tab is on, finished after the caret: from the caret's own
                    // place, so the next letter typed lands where its ghost was.
                    if let Some(o) = found.get(c.sel.unwrap_or(0)) {
                        let rest: String = o.name.chars().skip(c.typed.chars().count()).collect();
                        row.say(pen, hits, &rest, skin().dim, "");
                    }
                    if let Some(why) = &c.wrong {
                        row.say(pen, hits, &format!("   {why}"), skin().red, "");
                    }
                    return;
                }
                // The options, greyed and clickable.
                if c.path.is_empty() {
                    row.x += 8.0;
                }
                let all: Vec<(&str, bool)> = c.level().iter().map(|o| (o.name.as_str(), o.faint)).collect();
                row.list(pen, hits, &all, c.sel);
                if let Some(why) = &c.wrong {
                    row.x += 4.0;
                    row.say(pen, hits, why, skin().red, "");
                }
            }
            Use::Line(l) => {
                row.say(pen, hits, ":", skin().amber, "");
                let (what, color) = match &l.wrong {
                    Some(why) => (why.as_str(), skin().red),
                    None if l.waiting => ("…", skin().faint),
                    None => (l.said.as_str(), skin().text),
                };
                let what = if what.is_empty() { String::new() } else { format!("   {what}") };
                // What's said of the line has its room first, so a long line can't hide it.
                let room = row.end - row.x;
                let least = row.least(pen).min(room);
                row.line(pen, hits, &l.line, (room - pen.width(&what, SIZE, true)).max(least));
                row.say(pen, hits, &l.ending(), skin().dim, "");
                let what = row.cut(pen, &what);
                row.say(pen, hits, &what, color, "");
                row.x += if what.is_empty() { 8.0 } else { GAP };
                if !l.hint().is_empty() {
                    let hint = row.cut(pen, l.hint());
                    row.say(pen, hits, &hint, skin().faint, "");
                    row.x += GAP;
                }
                let (_, _, options) = l.offered();
                let mut all: Vec<(&str, bool)> = options.iter().map(|o| (o.name.as_str(), o.faint)).collect();
                all.extend(l.which.iter().map(|w| (w.as_str(), false)));
                if row.x < row.end - 20.0 {
                    row.list(pen, hits, &all, l.sel);
                }
            }
        }
    }
}

/// The size of the bar's words, and between its options.
const SIZE: f32 = 13.0;
const GAP: f32 = 18.0;

/// The bar as it's drawn, a piece at a time, each from where the last ended.
struct Row {
    r: Rect,
    x: f32,
    end: f32,
}

impl Row {
    /// A piece of the line; with an id, somewhere to click.
    fn say(&mut self, pen: &mut Pen, hits: &mut Hits, s: &str, c: Rgb, id: &str) {
        let from = self.x;
        self.x = pen.run(from, self.r, s, SIZE, true, c);
        if !id.is_empty() {
            hits.add(Rect::new(from as i32 - 5, self.r.y, (self.x - from) as i32 + 10, self.r.h), id);
        }
    }

    /// The least of the bar worth typing in: 20 characters.
    fn least(&self, pen: &Pen) -> f32 {
        20.0 * pen.width("M", SIZE, true).max(1.0)
    }

    /// `s`, cut short with … to fit what's left.
    fn cut(&self, pen: &Pen, s: &str) -> String {
        let fit = ((self.end - self.x) / pen.width("M", SIZE, true).max(1.0)).max(0.0) as usize;
        if s.chars().count() <= fit {
            return s.into();
        }
        s.chars().take(fit.saturating_sub(1)).chain((fit > 0).then_some('…')).collect()
    }

    fn caret(&self, pen: &mut Pen, at: f32) {
        let (y, h) = (self.r.y as f32, self.r.h as f32);
        let caret = Rect::new(pen.v.x(at), pen.v.y(y + 4.0), pen.v.len(1.5), pen.v.len(h - 8.0));
        pen.sf.fill(caret, skin().amber);
    }

    /// A line being typed, as much of it as fits in `room` around the caret.
    fn line(&mut self, pen: &mut Pen, hits: &mut Hits, line: &Line, room: f32) {
        let each = pen.width("M", SIZE, true).max(1.0);
        let text: Vec<char> = line.text().chars().collect();
        let fit = ((room / each) as usize).max(2);
        let from = if line.caret() >= fit { line.caret() + 1 - fit } else { 0 };
        let shown: String = text[from..].iter().take(fit).collect();
        let start = self.x;
        self.say(pen, hits, &shown, skin().readout, "");
        self.caret(pen, start + (line.caret() - from) as f32 * each);
    }

    /// Names to click, greyed, a faint one fainter, scrolled so the one Tab is on shows.
    fn list(&mut self, pen: &mut Pen, hits: &mut Hits, all: &[(&str, bool)], on: Option<usize>) {
        let wide = |pen: &Pen, s: &str| pen.width(s, SIZE, true);
        let sel = on.unwrap_or(0).min(all.len().saturating_sub(1));
        let mut first = 0;
        while first < sel
            && self.x + all[first..=sel].iter().map(|(s, _)| wide(pen, s) + GAP).sum::<f32>()
                > self.end - 20.0
        {
            first += 1;
        }
        for (i, &(name, faint)) in all.iter().enumerate().skip(first) {
            if self.x + wide(pen, name) > self.end - 20.0 {
                self.say(pen, hits, "…", skin().faint, "");
                break;
            }
            let color = if on == Some(i) {
                skin().text
            } else if faint {
                skin().faint
            } else {
                skin().dim
            };
            self.say(pen, hits, name, color, &format!("bar:opt:{i}"));
            self.x += GAP;
        }
    }
}

#[cfg(test)]
mod line_table;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::snapshot::keys_of;
    use ui_keys::Mods;
    use ui_paint::dark;
    use ui_paint::{Fonts, Image, View};

    /// Types `keys` at the bar: what it did, and whether every key was taken.
    fn typed(b: &mut Bar, keys: &str) -> (Vec<Act>, bool) {
        let mut acts = vec![];
        let mut all = true;
        for k in keys_of(keys).unwrap() {
            let t = b.key(&k);
            all &= t.taken;
            acts.extend(t.act);
        }
        (acts, all)
    }

    fn does(id: &str) -> Vec<Act> {
        vec![Act::Do(id.into())]
    }

    fn options() -> Vec<Opt> {
        vec![
            Opt::new("play", "play"),
            Opt::new("export", "export").faint(true),
            Opt::level(
                "takes",
                vec![
                    Opt::new("trash", "trash").ask("trash take 3?"),
                    Opt::new("tag", "tag"),
                    Opt::new("take", "take"),
                ],
            ),
            Opt::new("plain", "plain"),
        ]
    }

    #[test]
    fn lines_typed_as_they_are_come_back_with_up_and_down() {
        let said = |v: &str| vec![Act::Typed { id: "words".into(), value: v.into() }];
        let mut b = Bar::new();
        for line in ["zz 4", "zz 5", "yy 1"] {
            b.choose_or(options(), "words");
            assert_eq!(typed(&mut b, &format!("{line}{{enter}}")).0, said(line));
        }
        assert_eq!(b.history(), ["zz 4", "zz 5", "yy 1"]);
        // Up goes back, Down forward, and past the newest it's empty again.
        b.choose_or(options(), "words");
        typed(&mut b, "{up}");
        assert!(matches!(&b.s, Some(Use::Choose(c)) if c.typed == "yy 1"));
        typed(&mut b, "{up}{up}{up}");
        assert!(matches!(&b.s, Some(Use::Choose(c)) if c.typed == "zz 4"), "it stops at the oldest");
        typed(&mut b, "{down}");
        assert!(matches!(&b.s, Some(Use::Choose(c)) if c.typed == "zz 5"));
        typed(&mut b, "{down}{down}");
        assert!(matches!(&b.s, Some(Use::Choose(c)) if c.typed.is_empty()));
        // A recalled line is edited and sent as the newest; the same said again isn't twice.
        typed(&mut b, "{up}{up}{backspace}9");
        assert_eq!(typed(&mut b, "{enter}").0, said("zz 9"));
        b.choose_or(options(), "words");
        typed(&mut b, "{up}{up}{enter}");
        assert_eq!(b.history(), ["zz 4", "zz 5", "zz 9", "yy 1"]);
        // A bar that takes only its options has none to bring back, and kept lines are given back.
        b.choose(options());
        typed(&mut b, "{up}");
        assert!(matches!(&b.s, Some(Use::Choose(c)) if c.typed.is_empty()));
        let mut c = Bar::new();
        c.remember(b.history().to_vec());
        assert_eq!(c.history(), b.history());
    }

    #[test]
    fn closed_it_takes_nothing() {
        let mut b = Bar::new();
        assert_eq!(typed(&mut b, "y{esc}{enter}"), (vec![], false));
        assert!(!b.is_open());
        assert_eq!(b.tap("bar:yes"), None);
    }

    #[test]
    fn a_question_is_answered_with_y_and_anything_else_lets_it_go() {
        let mut b = Bar::new();
        b.ask("revert the last recording?", "revert");
        assert_eq!(typed(&mut b, "y"), (does("revert"), true));
        assert!(!b.is_open());
        b.ask("revert?", "revert");
        assert_eq!(typed(&mut b, "n"), (vec![], true), "the key is taken, so it does nothing else");
        assert!(!b.is_open());
        // Shift alone, a key held from before, and a key let go aren't an answer.
        b.ask("revert?", "revert");
        let mut k = keys_of("y").unwrap()[0];
        k.state = State::Repeat;
        assert_eq!(b.key(&k), Took::taken());
        k.state = State::Release;
        assert_eq!(b.key(&k), Took::taken());
        let shift = Key { code: code::LEFTSHIFT, state: State::Press, mods: Mods::default(), ch: None };
        assert_eq!(b.key(&shift), Took::taken());
        assert!(b.is_open());
        assert_eq!(b.tap("bar:yes"), Some(Act::Do("revert".into())), "a click on y is a y");
    }

    #[test]
    fn an_offer_is_decided_by_the_very_next_key() {
        let mut b = Bar::new();
        b.offer("mark 7", 'i', "note", "note");
        b.resay("mark 8");
        assert_eq!(typed(&mut b, "i"), (does("note"), true));
        // Any other key goes on to do what it always does, and the offer is gone.
        b.offer("mark 7", 'i', "note", "note");
        assert_eq!(typed(&mut b, "s"), (vec![], false));
        assert!(!b.is_open());
        // Esc only closes it.
        b.offer("mark 7", 'i', "note", "note");
        assert_eq!(typed(&mut b, "{esc}"), (vec![], true));
        assert!(!b.is_open());
        // The key that made the offer, let go, isn't the next key.
        b.offer("mark 7", 'i', "note", "note");
        let mut m = keys_of("m").unwrap()[0];
        m.state = State::Release;
        assert_eq!(b.key(&m), Took::default());
        m.state = State::Repeat;
        assert_eq!(b.key(&m), Took::taken());
        assert!(b.is_open());
        assert_eq!(b.tap("bar:offer"), Some(Act::Do("note".into())));
    }

    #[test]
    fn a_line_is_typed_and_never_closes_by_itself() {
        let mut b = Bar::new();
        b.type_in("name", "m1", 0, "name");
        assert!(b.is_typing());
        b.let_go();
        assert!(b.is_open(), "a click elsewhere leaves a line being typed");
        let (acts, all) = typed(&mut b, "{backspace}2 s{left}{left}!{tab}{enter}");
        assert!(all, "every key is the bar's: an s stops nothing");
        assert_eq!(acts, [Act::Typed { id: "name".into(), value: "m2! s".into() }]);
        assert!(!b.is_open());
        // Refused: opened again with why, which the next key clears.
        b.type_in("name", "m2", 4, "name");
        b.refuse("m2 is used already");
        assert!(matches!(&b.s, Some(Use::Type { wrong: Some(w), .. }) if w == "m2 is used already"));
        assert_eq!(typed(&mut b, "345"), (vec![], true));
        assert!(matches!(&b.s, Some(Use::Type { wrong: None, line, .. }) if line.text() == "m234"));
        assert_eq!(b.tap("bar:done"), Some(Act::Typed { id: "name".into(), value: "m234".into() }));
        b.type_in("name", "m1", 0, "name");
        assert_eq!(typed(&mut b, "x{esc}"), (vec![], true));
        assert!(!b.is_open(), "Esc drops it");
    }

    #[test]
    fn a_command_is_narrowed_by_typing_and_done_with_enter() {
        let mut b = Bar::new();
        b.choose(options());
        // Enter on nothing typed and nothing chosen does nothing.
        assert_eq!(typed(&mut b, "{enter}"), (vec![], true));
        assert!(b.is_open());
        assert_eq!(typed(&mut b, "pla{enter}"), (does("play"), true), "the first match");
        assert!(!b.is_open());
        b.choose(options());
        assert_eq!(typed(&mut b, "pl{tab}{tab}{enter}"), (does("plain"), true), "Tab to the next match");
        b.choose(options());
        assert_eq!(typed(&mut b, "zz{enter}"), (vec![], true));
        assert!(matches!(&b.s, Some(Use::Choose(c)) if c.wrong.as_deref() == Some("no zz here")));
        // A bar that takes other words as they are gives them to the tool.
        b.choose_or(options(), "words");
        assert_eq!(
            typed(&mut b, "zz 4{enter}"),
            (vec![Act::Typed { id: "words".into(), value: "zz 4".into() }], true)
        );
        assert!(!b.is_open());
        b.choose_or(options(), "words");
        assert_eq!(typed(&mut b, "pla{enter}"), (does("play"), true), "a match is still a match");
        b.choose(options());
        // Backspace clears what's typed, and on an empty bar does nothing.
        assert_eq!(typed(&mut b, "{backspace}{backspace}{backspace}{backspace}"), (vec![], true));
        assert!(matches!(&b.s, Some(Use::Choose(c)) if c.typed.is_empty() && c.wrong.is_none()));
        // What's faint is refused, as a click on its key would be.
        assert_eq!(typed(&mut b, "ex{enter}"), (vec![], true));
        assert!(matches!(&b.s, Some(Use::Choose(c)) if c.wrong.as_deref() == Some("export: not now")));
        // Tab with nothing typed walks the options, and back with Shift.
        b.choose(options());
        let mut back = keys_of("{tab}").unwrap()[0];
        back.mods.shift = true;
        b.key(&back);
        assert_eq!(typed(&mut b, "{enter}"), (does("plain"), true));
        b.let_go();
        b.choose(options());
        b.let_go();
        assert!(!b.is_open(), "a click elsewhere lets a choice go");
    }

    #[test]
    fn a_level_opens_in_the_same_place_and_esc_goes_up_one() {
        let mut b = Bar::new();
        b.choose(options());
        assert_eq!(typed(&mut b, "tak{enter}"), (vec![], true));
        assert!(matches!(&b.s, Some(Use::Choose(c)) if c.path == ["takes"] && c.typed.is_empty()));
        // Names can be reused from level to level: "ta" is tag here.
        assert_eq!(typed(&mut b, "ta{enter}"), (does("tag"), true));
        b.choose(options());
        typed(&mut b, "takes{enter}");
        assert_eq!(typed(&mut b, "{esc}"), (vec![], true));
        assert!(matches!(&b.s, Some(Use::Choose(c)) if c.path.is_empty()), "up a level");
        typed(&mut b, "{esc}");
        assert!(!b.is_open(), "and closed from the top");
        // Something dangerous asks, in words, and y does it.
        b.choose(options());
        assert_eq!(typed(&mut b, "takes{enter}tr{enter}"), (vec![], true));
        assert!(matches!(&b.s, Some(Use::Ask { said, .. }) if said == "trash take 3?"));
        assert_eq!(typed(&mut b, "y"), (does("trash"), true));
        b.choose(options());
        typed(&mut b, "takes{enter}tr{enter}n");
        assert!(!b.is_open());
    }

    #[test]
    fn a_click_just_after_a_level_opens_is_ignored() {
        let mut b = Bar::new();
        b.choose(options());
        assert_eq!(b.tap("bar:opt:0"), None, "the second half of a double-click");
        assert!(b.is_open());
        b.settled();
        assert_eq!(b.tap("bar:opt:2"), None, "a level");
        assert_eq!(b.tap("bar:opt:1"), None, "and again, just opened");
        b.settled();
        assert_eq!(b.tap("bar:opt:9"), None);
        assert_eq!(b.tap("bar:opt:1"), Some(Act::Do("tag".into())));
        b.choose(options());
        typed(&mut b, "takes{enter}");
        assert_eq!(b.tap("bar:esc"), None);
        assert!(matches!(&b.s, Some(Use::Choose(c)) if c.path.is_empty()));
        assert_eq!(b.tap("row:3"), None, "not the bar's");
    }

    #[test]
    fn the_screens_levels_come_from_its_keys() {
        let mut hits = Hits::new();
        hits.add(Rect::new(0, 0, 10, 10), "row:0");
        hits.key(Rect::new(0, 0, 10, 10), "keys", "keys", false);
        hits.section("ROOM");
        hits.key(Rect::new(0, 0, 10, 10), "keep", "keep", false);
        hits.key(Rect::new(0, 0, 10, 10), "export", "export", true);
        hits.section("LINE");
        hits.key(Rect::new(0, 0, 10, 10), "play", "play", false);
        let got = Bar::screen(&hits, vec![Opt::new("quit", "quit")]);
        let names: Vec<&str> = got.iter().map(|o| o.name.as_str()).collect();
        assert_eq!(names, ["keys", "room", "line", "quit"], "a row isn't a command");
        assert_eq!(got[1].level, [Opt::new("keep", "keep"), Opt::new("export", "export").faint(true)]);
        let mut b = Bar::new();
        b.choose(got);
        assert_eq!(
            typed(&mut b, "r{enter}k{enter}"),
            (does("keep"), true),
            "choosing it is a click on its key"
        );
    }

    fn drawn(b: &Bar, hits: &mut Hits) -> Option<Image> {
        let fs = Fonts::terminus(None).ok()?;
        let mut img = Image::new(900, 26);
        let mut sf = img.surface();
        let mut p = Pen { sf: &mut sf, fonts: &fs, v: View::fit(900, 26, 900, 26) };
        b.draw(&mut p, hits, Rect::new(0, 0, 900, 26), "? the keys   : what this screen does");
        Some(img)
    }

    fn has(img: &Image, c: u32) -> bool {
        img.px.contains(&c)
    }

    #[test]
    fn on_a_narrow_bar_the_line_typed_has_the_keys_room() {
        let Ok(fs) = Fonts::terminus(None) else { return };
        // What a bar `w` wide offers to click, and how far along it the line typed reaches.
        let at = |w: i32, said: &str| {
            let mut b = Bar::new();
            b.type_in(said, &"m".repeat(200), 0, "name");
            let mut hits = Hits::new();
            let mut img = Image::new(w as usize, 26);
            let mut sf = img.surface();
            let mut p = Pen { sf: &mut sf, fonts: &fs, v: View::fit(w, 26, w as usize, 26) };
            b.draw(&mut p, &mut hits, Rect::new(0, 0, w, 26), "");
            // Inside the bar's edge, which is amber as the line typed is.
            let inside = img.px.chunks(w as usize).skip(4).take(18).map(|row| &row[..w as usize - 4]);
            let typed = inside.filter_map(|row| row.iter().rposition(|&c| c == dark::READOUT));
            let reach = typed.max().unwrap() as i32;
            (hits.find("bar:done").is_some() && hits.find("bar:esc").is_some(), reach)
        };
        let (keys, reach) = at(900, "go to");
        assert!(keys && reach < 900 - 146, "{reach}");
        let (keys, reach) = at(240, "go to");
        assert!(!keys && reach > 240 - 30, "{reach}");
        // What's said ahead of the line counts too.
        assert!(at(400, "go to").0);
        assert!(!at(400, "no page here, go to").0);
    }

    #[test]
    fn drawn_along_the_footer_with_what_can_be_clicked() {
        let mut b = Bar::new();
        let mut hits = Hits::new();
        let Some(idle) = drawn(&b, &mut hits) else { return };
        assert!(has(&idle, dark::FAINT) && !has(&idle, dark::AMBER) && hits.iter().count() == 0);

        b.ask("trash take 3?", "trash");
        let img = drawn(&b, &mut hits).unwrap();
        assert!(has(&img, dark::AMBER) && has(&img, dark::TEXT));
        let yes = hits.find("bar:yes").unwrap().r;
        assert_eq!(hits.at(yes.x as f32 + 6.0, 10.0), Some("bar:yes"));

        hits.clear();
        b.choose(options());
        let img = drawn(&b, &mut hits).unwrap();
        assert!(has(&img, dark::DIM) && has(&img, dark::FAINT), "greyed, and what's not for now fainter");
        let ids: Vec<&str> = hits.iter().map(|h| h.id.as_str()).collect();
        assert_eq!(ids, ["bar:opt:0", "bar:opt:1", "bar:opt:2", "bar:opt:3"]);
        // In order along the bar, none over another.
        let xs: Vec<(i32, i32)> = hits.iter().map(|h| (h.r.x, h.r.right())).collect();
        assert!(xs.windows(2).all(|w| w[0].1 <= w[1].0), "{xs:?}");

        hits.clear();
        typed(&mut b, "pl");
        let img = drawn(&b, &mut hits).unwrap();
        assert!(has(&img, dark::READOUT) && has(&img, dark::DIM), "what's typed, and the match finished");
        assert_eq!(hits.iter().count(), 0, "typing: the options are gone");
        typed(&mut b, "zz{enter}");
        assert!(has(&drawn(&b, &mut hits).unwrap(), dark::RED));

        hits.clear();
        b.type_in("name", "m1", 0, "name");
        let img = drawn(&b, &mut hits).unwrap();
        assert!(has(&img, dark::READOUT) && has(&img, dark::BTN));
        assert!(hits.find("bar:done").is_some() && hits.find("bar:esc").is_some());

        // More options than fit: cut with …, and Tab scrolls to the one it's on.
        hits.clear();
        let many: Vec<Opt> = (0..40).map(|i| Opt::new(&format!("option{i}"), &format!("o{i}"))).collect();
        b.choose(many);
        drawn(&b, &mut hits).unwrap();
        let shown = hits.iter().count();
        assert!(shown > 3 && shown < 40, "{shown}");
        assert!(hits.iter().all(|h| h.r.right() <= 900));
        for _ in 0..30 {
            typed(&mut b, "{tab}");
        }
        hits.clear();
        drawn(&b, &mut hits).unwrap();
        assert!(hits.find("bar:opt:29").is_some() && hits.find("bar:opt:0").is_none());
    }
}
