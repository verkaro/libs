//! Prose on a panel: paragraphs, headings, items under a hanging indent, terms, code, quotes and
//! rules, wrapped to a width in the console's fonts and scrolled by line. The words are the tool's
//! and so is where it's scrolled to; this wraps them, measures them and draws them, with the
//! position mark a long list has. Asked by grr, the family's first screen of prose (2026-12-02).
//!
//! It's set once ([`Prose::set`]) for a width and a screen's scale, since the console's fonts
//! come in a few sizes and a word's width on the logical canvas changes with the screen. What's
//! set can be measured, scrolled and drawn.
//!
//! A line is never shrunk or cut short, as [`Pen::text`] would: prose that doesn't fit goes on
//! to the next line, and a word longer than a whole line is cut where the line ends.

use crate::list::{MARK, scroll_mark};
use crate::{Fonts, Hits, Pen, Rect, Rgb, skin};

/// What a run of words is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ProseInk {
    #[default]
    Plain,
    /// Something typed: on a `well`, its spaces kept, never broken at one.
    Code,
    /// A key to press: drawn as a key, never broken at a space inside it.
    Key,
}

/// A run of words in one style.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProseSpan {
    pub text: String,
    pub ink: ProseInk,
    pub strong: bool,
}

impl ProseSpan {
    pub fn plain(text: impl Into<String>) -> ProseSpan {
        ProseSpan { text: text.into(), ..ProseSpan::default() }
    }

    pub fn code(text: impl Into<String>) -> ProseSpan {
        ProseSpan { text: text.into(), ink: ProseInk::Code, strong: false }
    }

    pub fn key(text: impl Into<String>) -> ProseSpan {
        ProseSpan { text: text.into(), ink: ProseInk::Key, strong: false }
    }

    pub fn strong(mut self) -> ProseSpan {
        self.strong = true;
        self
    }
}

/// What a block of prose is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProseBody {
    Para(Vec<ProseSpan>),
    /// Bold, and a step larger where a face allows.
    Heading(Vec<ProseSpan>),
    /// A mark ("•", "2.", "a") and its words, which wrap under themselves.
    Item {
        mark: String,
        text: Vec<ProseSpan>,
    },
    /// Keys or words and what each means beside it. A term too wide for its column has its
    /// meaning under it.
    Terms(Vec<(Vec<ProseSpan>, Vec<ProseSpan>)>),
    /// Lines as written, every space kept. A line too long goes on under itself, marked.
    Code(String),
    /// Paragraphs set off together: a bar at the left, a ground behind, their words indented.
    Quote(Vec<Vec<ProseSpan>>),
    /// A short line across the middle: a division in a page.
    Rule,
}

/// A block, and how it sits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProseBlock {
    pub body: ProseBody,
    /// From the left, in logical pixels.
    pub indent: i32,
    /// Right under the block before, with no gap.
    pub tight: bool,
    /// Its plain words' colour, and an item's mark's, when they aren't the skin's.
    pub color: Option<Rgb>,
    /// Somewhere to click, and a name to find it by ([`Prose::reveal`]). Empty for neither.
    pub id: String,
}

impl ProseBlock {
    pub fn new(body: ProseBody) -> ProseBlock {
        ProseBlock { body, indent: 0, tight: false, color: None, id: String::new() }
    }

    pub fn para(text: Vec<ProseSpan>) -> ProseBlock {
        ProseBlock::new(ProseBody::Para(text))
    }

    pub fn heading(text: Vec<ProseSpan>) -> ProseBlock {
        ProseBlock::new(ProseBody::Heading(text))
    }

    pub fn item(mark: impl Into<String>, text: Vec<ProseSpan>) -> ProseBlock {
        ProseBlock::new(ProseBody::Item { mark: mark.into(), text })
    }

    pub fn terms(pairs: Vec<(Vec<ProseSpan>, Vec<ProseSpan>)>) -> ProseBlock {
        ProseBlock::new(ProseBody::Terms(pairs))
    }

    pub fn code(text: impl Into<String>) -> ProseBlock {
        ProseBlock::new(ProseBody::Code(text.into()))
    }

    pub fn quote(paragraphs: Vec<Vec<ProseSpan>>) -> ProseBlock {
        ProseBlock::new(ProseBody::Quote(paragraphs))
    }

    pub fn rule() -> ProseBlock {
        ProseBlock::new(ProseBody::Rule)
    }

    pub fn indent(mut self, by: i32) -> ProseBlock {
        self.indent = by;
        self
    }

    pub fn tight(mut self) -> ProseBlock {
        self.tight = true;
        self
    }

    pub fn colored(mut self, color: Rgb) -> ProseBlock {
        self.color = Some(color);
        self
    }

    pub fn id(mut self, id: impl Into<String>) -> ProseBlock {
        self.id = id.into();
        self
    }
}

/// How prose is set, in logical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ProseLook {
    /// The text's height.
    pub size: f32,
    /// A line's height.
    pub line_h: i32,
}

/// The room kept at the right for the position mark.
pub(crate) const GUTTER: i32 = MARK + 5;

/// A piece of a line, placed.
#[derive(Clone, Debug)]
pub(crate) struct Seg {
    /// From the left, and how wide, in the screen's pixels.
    pub(crate) x: i32,
    pub(crate) w: i32,
    pub(crate) text: String,
    pub(crate) px: f32,
    pub(crate) bold: bool,
    pub(crate) ink: ProseInk,
    pub(crate) tone: Tone,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tone {
    Text,
    Dim,
    Faint,
    Given(Rgb),
}

#[derive(Clone, Debug)]
pub(crate) struct Line {
    /// From the top of the whole, and how tall, in the screen's pixels.
    pub(crate) y: i32,
    pub(crate) h: i32,
    pub(crate) segs: Vec<Seg>,
    /// Where a block of code's ground begins, on its lines.
    pub(crate) ground: Option<i32>,
    /// Where a quote's bar stands, on its lines.
    pub(crate) quote: Option<i32>,
    /// A rule's line.
    pub(crate) rule: bool,
    /// Which block it's of; a gap is of none.
    pub(crate) block: Option<usize>,
}

/// Prose set for a width and a screen. Scrolled by line: where it's scrolled to (`top`, the
/// first line shown) is the caller's, as a list's cursor is, and is held inside what there is.
#[derive(Clone, Debug, Default)]
pub struct Prose {
    pub(crate) lines: Vec<Line>,
    pub(crate) ids: Vec<String>,
    pub(crate) scale: f32,
}

/// A word, which may be of several styles: "[Space]," is one.
type Word = Vec<ProseSpan>;

/// Spans as the words a line may be broken between: at spaces in plain words only.
fn words(spans: &[ProseSpan]) -> Vec<Word> {
    let mut out = Vec::new();
    let mut word: Word = Vec::new();
    for s in spans {
        if s.ink != ProseInk::Plain {
            if !s.text.is_empty() {
                word.push(s.clone());
            }
            continue;
        }
        for (i, part) in s.text.split(char::is_whitespace).enumerate() {
            if i > 0 && !word.is_empty() {
                out.push(std::mem::take(&mut word));
            }
            if !part.is_empty() {
                word.push(ProseSpan { text: part.to_string(), ..s.clone() });
            }
        }
    }
    if !word.is_empty() {
        out.push(word);
    }
    out
}

/// What's being set: the fonts, the screen's scale, and the lines so far.
struct Setter<'a> {
    fonts: &'a Fonts,
    scale: f32,
    lines: Vec<Line>,
    y: i32,
    block: usize,
}

impl Setter<'_> {
    fn len(&self, l: f32) -> i32 {
        ((l * self.scale).round() as i32).max(1)
    }

    /// A character's width at `size`.
    fn cw(&self, size: f32, bold: bool) -> i32 {
        let (f, k) = self.fonts.pick(size * self.scale, bold);
        (f.width * k) as i32
    }

    fn push(&mut self, h: i32, segs: Vec<Seg>, ground: Option<i32>, block: Option<usize>) {
        self.lines.push(Line { y: self.y, h, segs, ground, quote: None, rule: false, block });
        self.y += h;
    }

    /// How wide a piece of a word is: a key has half a character of key each side.
    fn width(&self, s: &ProseSpan, size: f32, bold: bool) -> i32 {
        let cw = self.cw(size, bold || s.strong);
        let pad = if s.ink == ProseInk::Key { cw } else { 0 };
        s.text.chars().count() as i32 * cw + pad
    }

    /// `spans` wrapped from `x` to `right`: each line's pieces.
    fn wrap(
        &self,
        spans: &[ProseSpan],
        x: i32,
        right: i32,
        size: f32,
        bold: bool,
        tone: Tone,
    ) -> Vec<Vec<Seg>> {
        let space = self.cw(size, bold);
        let mut lines: Vec<Vec<Seg>> = Vec::new();
        let mut line: Vec<Seg> = Vec::new();
        let mut at = x;
        let mut waiting: std::collections::VecDeque<Word> = words(spans).into();
        while let Some(mut word) = waiting.pop_front() {
            let w: i32 = word.iter().map(|s| self.width(s, size, bold)).sum();
            let gap = if line.is_empty() { 0 } else { space };
            if at + gap + w > right {
                if !line.is_empty() {
                    lines.push(std::mem::take(&mut line));
                    at = x;
                    waiting.push_front(word);
                    continue;
                }
                // Longer than a whole line: cut where the line ends.
                let rest = self.cut(&mut word, right - at, size, bold);
                if !rest.is_empty() {
                    waiting.push_front(rest);
                }
            }
            at += gap;
            for s in word {
                let w = self.width(&s, size, bold);
                let b = bold || s.strong;
                line.push(Seg { x: at, w, text: s.text, px: size, bold: b, ink: s.ink, tone });
                at += w;
            }
        }
        if !line.is_empty() {
            lines.push(line);
        }
        lines
    }

    /// Keeps in `word` what fits in `room`, never less than a character, and gives the rest.
    fn cut(&self, word: &mut Word, room: i32, size: f32, bold: bool) -> Word {
        let mut left = room;
        for i in 0..word.len() {
            let w = self.width(&word[i], size, bold);
            if w <= left {
                left -= w;
                continue;
            }
            let cw = self.cw(size, bold || word[i].strong).max(1);
            let pad = if word[i].ink == ProseInk::Key { cw } else { 0 };
            let mut fit = ((left - pad) / cw).max(0) as usize;
            if i == 0 {
                fit = fit.max(1);
            }
            let chars: Vec<char> = word[i].text.chars().collect();
            let fit = fit.min(chars.len());
            let mut rest: Word = word.split_off(i + 1);
            if fit < chars.len() {
                let after = ProseSpan { text: chars[fit..].iter().collect(), ..word[i].clone() };
                rest.insert(0, after);
            }
            if fit == 0 {
                word.pop();
            } else {
                word[i].text = chars[..fit].iter().collect();
            }
            return rest;
        }
        Vec::new()
    }

    fn block(&mut self, b: &ProseBlock, right: i32, look: &ProseLook) {
        let size = look.size;
        let lh = self.len(look.line_h as f32);
        let x = if b.indent > 0 { self.len(b.indent as f32) } else { 0 };
        // Always room for a character, however deep the indent.
        let x = x.min((right - 3 * self.cw(size, false)).max(0));
        let tone = b.color.map_or(Tone::Text, Tone::Given);
        let me = Some(self.block);
        match &b.body {
            ProseBody::Para(text) => {
                for segs in self.wrap(text, x, right, size, false, tone) {
                    self.push(lh, segs, None, me);
                }
            }
            ProseBody::Heading(text) => {
                for segs in self.wrap(text, x, right, size + 2.0, true, tone) {
                    self.push(lh, segs, None, me);
                }
            }
            ProseBody::Item { mark, text } => {
                let cw = self.cw(size, false);
                let n = mark.chars().count() as i32;
                let col = x + (n + 1).max(3) * cw;
                let col = col.min((right - 3 * cw).max(x));
                let mut lines = self.wrap(text, col, right, size, false, tone);
                if lines.is_empty() {
                    lines.push(Vec::new());
                }
                let mark_tone = b.color.map_or(Tone::Dim, Tone::Given);
                let first = Seg {
                    x,
                    w: n * cw,
                    text: mark.clone(),
                    px: size,
                    bold: false,
                    ink: ProseInk::Plain,
                    tone: mark_tone,
                };
                lines[0].insert(0, first);
                for segs in lines {
                    self.push(lh, segs, None, me);
                }
            }
            ProseBody::Terms(pairs) => {
                let cw = self.cw(size, false);
                let wide = |s: &Self, term: &[ProseSpan]| -> i32 {
                    let w: Vec<i32> =
                        words(term).iter().map(|w| w.iter().map(|p| s.width(p, size, false)).sum()).collect();
                    w.iter().sum::<i32>() + cw * w.len().saturating_sub(1) as i32
                };
                // The terms' column: as wide as the widest that leaves the meanings most of
                // the room.
                let most = (right - x) * 2 / 5;
                let col = pairs
                    .iter()
                    .map(|(t, _)| wide(self, t) + 2 * cw)
                    .filter(|w| *w <= most)
                    .max()
                    .unwrap_or(4 * cw);
                for (term, meaning) in pairs {
                    let mut left = self.wrap(term, x, right, size, false, tone);
                    let mut beside = self.wrap(meaning, x + col, right, size, false, tone);
                    if wide(self, term) + 2 * cw <= col && !beside.is_empty() && left.len() == 1 {
                        let first = beside.remove(0);
                        left[0].extend(first);
                    }
                    for segs in left.into_iter().chain(beside) {
                        self.push(lh, segs, None, me);
                    }
                }
            }
            ProseBody::Quote(paragraphs) => {
                let cw = self.cw(size, false);
                // The words two characters in from the bar, one of ground left at their right.
                let col = (x + 2 * cw).min((right - 3 * cw).max(x));
                for (i, text) in paragraphs.iter().enumerate() {
                    if i > 0 {
                        let gap = self.len(look.line_h as f32 / 2.0);
                        self.push(gap, Vec::new(), None, me);
                        self.lines.last_mut().expect("the gap").quote = Some(x);
                    }
                    for segs in self.wrap(text, col, (right - cw).max(col), size, false, tone) {
                        self.push(lh, segs, None, me);
                        self.lines.last_mut().expect("the line").quote = Some(x);
                    }
                }
            }
            ProseBody::Rule => {
                self.push(lh, Vec::new(), None, me);
                self.lines.last_mut().expect("the rule").rule = true;
            }
            ProseBody::Code(text) => {
                let cw = self.cw(size, false).max(1);
                let (f, _) = self.fonts.pick(size * self.scale, false);
                let mark = if f.has('›') { "›" } else { ">" };
                // A character of ground each side; what goes on is set in two more.
                let room = (((right - x) / cw) - 2).max(3) as usize;
                for source in text.trim_end_matches('\n').split('\n') {
                    let chars: Vec<char> = source.replace('\t', "    ").chars().collect();
                    let mut from = 0;
                    loop {
                        let on = from > 0;
                        let fit = if on { room - 2 } else { room };
                        let to = (from + fit).min(chars.len());
                        let at = x + cw * if on { 3 } else { 1 };
                        let piece: String = chars[from..to].iter().collect();
                        let w = (to - from) as i32 * cw;
                        let ink = ProseInk::Plain;
                        let mut segs = vec![Seg { x: at, w, text: piece, px: size, bold: false, ink, tone }];
                        if on {
                            segs.push(Seg {
                                x: x + cw,
                                w: cw,
                                text: mark.to_string(),
                                px: size,
                                bold: false,
                                ink,
                                tone: Tone::Faint,
                            });
                        }
                        self.push(lh, segs, Some(x), me);
                        from = to;
                        if from >= chars.len() {
                            break;
                        }
                    }
                }
            }
        }
    }
}

impl Prose {
    /// `blocks` set `w` logical pixels wide (the box it'll be drawn in, the mark's room taken
    /// out of it), on a screen whose [`crate::View`] has this `scale`.
    pub fn set(fonts: &Fonts, scale: f32, blocks: &[ProseBlock], w: i32, look: &ProseLook) -> Prose {
        let mut s = Setter { fonts, scale, lines: Vec::new(), y: 0, block: 0 };
        let right = (((w - GUTTER) as f32 * scale).floor() as i32).max(1);
        for (i, b) in blocks.iter().enumerate() {
            if i > 0 && !b.tight && !s.lines.is_empty() {
                let gap = s.len(look.line_h as f32 / 2.0);
                s.push(gap, Vec::new(), None, None);
            }
            s.block = i;
            s.block(b, right, look);
        }
        Prose { lines: s.lines, ids: blocks.iter().map(|b| b.id.clone()).collect(), scale }
    }

    pub(crate) fn px(&self, h: i32) -> i32 {
        (h as f32 * self.scale).round() as i32
    }

    pub(crate) fn tall(&self) -> i32 {
        self.lines.last().map_or(0, |l| l.y + l.h)
    }

    /// How tall the whole is, in logical pixels.
    pub fn height(&self) -> i32 {
        if self.scale > 0.0 { (self.tall() as f32 / self.scale).ceil() as i32 } else { 0 }
    }

    /// How many lines there are, the gaps between blocks among them.
    pub fn lines(&self) -> usize {
        self.lines.len()
    }

    /// How many whole lines show from `top` in a box `h` tall.
    pub fn shown(&self, top: usize, h: i32) -> usize {
        let Some(first) = self.lines.get(top) else { return 0 };
        let end = first.y + self.px(h);
        self.lines[top..].iter().take_while(|l| l.y + l.h <= end).count()
    }

    /// The furthest it's worth scrolling in a box `h` tall: the first line from which all the
    /// rest shows.
    pub fn last_top(&self, h: i32) -> usize {
        let from = self.tall() - self.px(h);
        let at = self.lines.iter().position(|l| l.y >= from).unwrap_or(self.lines.len());
        at.min(self.lines.len().saturating_sub(1))
    }

    /// `top` held inside what there is.
    pub fn clamp(&self, top: usize, h: i32) -> usize {
        top.min(self.last_top(h))
    }

    /// Whether there's more under what shows from `top`.
    pub fn more_below(&self, top: usize, h: i32) -> bool {
        let top = self.clamp(top, h);
        top + self.shown(top, h) < self.lines.len()
    }

    /// A screenful on from `top`, its last line kept as the next one's first.
    pub fn page_down(&self, top: usize, h: i32) -> usize {
        let on = self.shown(top, h).saturating_sub(1).max(1);
        self.clamp(top + on, h)
    }

    /// A screenful back from `top`, its first line kept as the one before's last.
    pub fn page_up(&self, top: usize, h: i32) -> usize {
        let Some(first) = self.lines.get(self.clamp(top, h)) else { return 0 };
        let from = first.y + first.h - self.px(h);
        let at = self.lines.iter().position(|l| l.y >= from).unwrap_or(0);
        at.min(top.saturating_sub(1))
    }

    /// Scrolls from `top` as little as shows the block with this id, its beginning first if it
    /// won't all fit. `top` if there's none.
    pub fn reveal(&self, id: &str, top: usize, h: i32) -> usize {
        let of = |l: &Line| l.block.is_some_and(|b| self.ids[b] == id);
        let (Some(first), Some(last)) = (self.lines.iter().position(of), self.lines.iter().rposition(of))
        else {
            return self.clamp(top, h);
        };
        let top = self.clamp(top, h);
        if first < top {
            return first;
        }
        let mut at = top;
        while at < first && at + self.shown(at, h) <= last {
            at += 1;
        }
        self.clamp(at, h)
    }

    /// Draws it in `r` from line `top` (held inside what there is), whole lines only, with the
    /// position mark at the right when it doesn't all fit. With `hits`, each block that has an
    /// id can be clicked where it shows.
    pub fn draw(&self, pen: &mut Pen, r: Rect, top: usize, mut hits: Option<&mut Hits>) {
        if self.lines.is_empty() {
            return;
        }
        let d = pen.v.rect(r);
        let top = self.clamp(top, r.h);
        let start = self.lines[top].y;
        // Where each block with an id shows: its first and last pixel down.
        let mut spots: Vec<(usize, i32, i32)> = Vec::new();
        for l in &self.lines[top..] {
            let y = d.y + l.y - start;
            if y + l.h > d.bottom() {
                break;
            }
            if let Some(x) = l.ground {
                pen.sf.fill(Rect::new(d.x + x, y, self.px(r.w - GUTTER) - x, l.h), skin().well);
            }
            if let Some(x) = l.quote {
                pen.sf.fill(Rect::new(d.x + x, y, self.px(r.w - GUTTER) - x, l.h), skin().panel);
                pen.sf.fill(Rect::new(d.x + x, y, self.px(3), l.h), skin().dim);
            }
            if l.rule {
                let across = self.px(r.w - GUTTER);
                let line =
                    Rect::new(d.x + across / 3, y + l.h / 2, across - 2 * (across / 3), self.px(1).max(1));
                pen.sf.fill(line, skin().faint);
            }
            for s in &l.segs {
                let (f, k) = pen.fonts.pick(s.px * pen.v.scale, s.bold);
                let tall = (f.height * k) as i32;
                let ty = y + (l.h - tall) / 2;
                let mut tx = d.x + s.x;
                let given = match s.tone {
                    Tone::Text => skin().text,
                    Tone::Dim => skin().dim,
                    Tone::Faint => skin().faint,
                    Tone::Given(c) => c,
                };
                let color = match s.ink {
                    ProseInk::Plain => given,
                    ProseInk::Code => {
                        pen.sf.fill(Rect::new(tx, y, s.w, l.h), skin().well);
                        given
                    }
                    ProseInk::Key => {
                        let cap = Rect::new(tx + 1, y + 1, s.w - 2, l.h - 2);
                        let (rad, edge) = (pen.v.len(3.0), pen.v.len(1.0));
                        pen.sf.rrect(cap, rad, skin().btn, skin().btn_edge, edge);
                        tx += (f.width * k) as i32 / 2;
                        skin().on_key(skin().text)
                    }
                };
                f.draw(pen.sf, tx, ty, &s.text, color, k);
            }
            if let Some(b) = l.block.filter(|&b| !self.ids[b].is_empty()) {
                match spots.last_mut() {
                    Some(spot) if spot.0 == b => spot.2 = y + l.h,
                    _ => spots.push((b, y, y + l.h)),
                }
            }
        }
        if let Some(hits) = hits.as_mut() {
            for (b, from, to) in spots {
                let down = |y: i32| r.y + ((y - d.y) as f32 / pen.v.scale).round() as i32;
                hits.add(Rect::new(r.x, down(from), r.w - GUTTER, down(to) - down(from)), &self.ids[b]);
            }
        }
        let total = self.height();
        if total > r.h && r.h > 0 {
            let at = (start as f32 / self.scale).round() as i32;
            let mark = Rect::new(r.right() - MARK, r.y, MARK, r.h);
            scroll_mark(pen, mark, 10, total as usize, r.h as usize, at.max(0) as usize);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dark;
    use crate::pen::tests::{fonts, has};
    use crate::{Image, View};

    const LOOK: ProseLook = ProseLook { size: 16.0, line_h: 20 };

    /// The text of each line, a space where there's a gap between pieces.
    fn read(p: &Prose) -> Vec<String> {
        p.lines
            .iter()
            .map(|l| {
                let mut segs = l.segs.clone();
                segs.sort_by_key(|s| s.x);
                let mut out = String::new();
                let mut end = None;
                for s in segs {
                    if end.is_some_and(|e| s.x > e) {
                        out.push(' ');
                    }
                    out.push_str(&s.text);
                    end = Some(s.x + s.w);
                }
                out
            })
            .collect()
    }

    /// Set one to one, `chars` characters of the 16 px font wide.
    fn set(fs: &Fonts, chars: i32, blocks: &[ProseBlock]) -> Prose {
        Prose::set(fs, 1.0, blocks, chars * 8 + GUTTER, &LOOK)
    }

    fn plain(s: &str) -> Vec<ProseSpan> {
        vec![ProseSpan::plain(s)]
    }

    fn within(p: &Prose, chars: i32) {
        for l in &p.lines {
            for s in &l.segs {
                assert!(s.x >= 0 && s.x + s.w <= chars * 8, "{s:?} past {chars} characters");
            }
        }
    }

    #[test]
    fn words_wrap_at_spaces_and_a_long_one_is_cut() {
        let Some(fs) = fonts() else { return };
        let p = set(&fs, 12, &[ProseBlock::para(plain("the quick brown  fox\njumps"))]);
        assert_eq!(read(&p), ["the quick", "brown fox", "jumps"]);
        assert_eq!(p.height(), 60);
        let p = set(&fs, 8, &[ProseBlock::para(plain("a antidisestablishment end"))]);
        assert_eq!(read(&p), ["a", "antidise", "stablish", "ment end"]);
        within(&p, 8);
    }

    #[test]
    fn a_key_and_code_stay_whole_and_hold_to_their_neighbours() {
        let Some(fs) = fonts() else { return };
        let spans = vec![
            ProseSpan::plain("then press "),
            ProseSpan::key("Ctrl Alt"),
            ProseSpan::plain(", and run "),
            ProseSpan::code("git pull"),
            ProseSpan::plain("."),
        ];
        let p = set(&fs, 14, &[ProseBlock::para(spans)]);
        assert_eq!(read(&p), ["then press", "Ctrl Alt, and", "run git pull."]);
        // A key is a character wider than its words, and the comma sits against it.
        let line = &p.lines[1].segs;
        assert_eq!((line[0].ink, line[0].w), (ProseInk::Key, 9 * 8));
        assert_eq!(line[1].x, 9 * 8);
        within(&p, 14);
    }

    #[test]
    fn items_and_terms_hang_and_code_keeps_its_spaces() {
        let Some(fs) = fonts() else { return };
        let blocks = [
            ProseBlock::item("1.", plain("ask for the loudest line")),
            ProseBlock::item("2.", plain("set it")).tight(),
        ];
        let p = set(&fs, 15, &blocks);
        assert_eq!(read(&p), ["1. ask for the", "loudest line", "2. set it"]);
        assert_eq!(p.lines[1].segs[0].x, 3 * 8, "under its own words, not the mark");

        let terms = ProseBlock::terms(vec![
            (plain("XLR"), plain("the microphone lead")),
            (plain("a very long term"), plain("under it")),
        ]);
        let p = set(&fs, 20, &[terms]);
        assert_eq!(read(&p), ["XLR the microphone", "lead", "a very long term", "under it"]);
        assert_eq!(p.lines[1].segs[0].x, p.lines[3].segs[0].x, "the meanings are one column");
        assert_eq!(p.lines[2].segs[0].x, 0);
        within(&p, 20);

        let p = set(&fs, 12, &[ProseBlock::code("ls  -l\n\tx abcdefghij")]);
        assert_eq!(read(&p), ["ls  -l", "    x abcd", "› efghij"]);
        assert!(p.lines.iter().all(|l| l.ground == Some(0)));
        within(&p, 12);
    }

    #[test]
    fn a_quote_is_set_in_and_barred_and_a_rule_is_a_short_line() {
        let Some(fs) = fonts() else { return };
        let blocks =
            [ProseBlock::quote(vec![plain("the quick brown fox jumps"), plain("again")]), ProseBlock::rule()];
        let p = set(&fs, 16, &blocks);
        assert_eq!(read(&p), ["the quick", "brown fox", "jumps", "", "again", "", ""]);
        assert!(p.lines[..5].iter().all(|l| l.quote == Some(0)), "the bar runs through its paragraphs");
        assert!(p.lines[5..].iter().all(|l| l.quote.is_none()));
        assert_eq!(p.lines[0].segs[0].x, 2 * 8);
        for l in &p.lines {
            assert!(l.segs.iter().all(|s| s.x + s.w <= 15 * 8), "{l:?}");
        }
        assert_eq!((p.lines.iter().filter(|l| l.rule).count(), p.lines[6].rule), (1, true));

        let r = Rect::new(10, 10, 16 * 8 + GUTTER, 150);
        let mut img = Image::new(200, 180);
        let mut sf = img.surface();
        let mut pen = Pen { sf: &mut sf, fonts: &fs, v: View::fit(200, 180, 200, 180) };
        p.draw(&mut pen, r, 0, None);
        assert!(has(&img, Rect::new(10, 10, 3, 20), dark::DIM), "the bar");
        assert!(has(&img, Rect::new(14, 10, 100, 20), dark::PANEL), "the ground");
        // The rule, on the last line: in the middle third, and nowhere at the edges.
        let last = 10 + (p.lines[6].y);
        assert!(has(&img, Rect::new(60, last, 20, 20), dark::FAINT));
        assert!(!has(&img, Rect::new(10, last, 30, 20), dark::FAINT));
    }

    #[test]
    fn it_scrolls_by_line_and_by_the_screenful_and_stops_at_the_end() {
        let Some(fs) = fonts() else { return };
        let blocks: Vec<ProseBlock> = (0..10)
            .map(|i| ProseBlock::para(plain(&format!("line {i}"))).tight().id(format!("b{i}")))
            .collect();
        let p = set(&fs, 20, &blocks);
        assert_eq!((p.lines(), p.height()), (10, 200));
        assert_eq!(p.shown(0, 70), 3, "whole lines only");
        assert_eq!(p.last_top(80), 6);
        assert_eq!(p.clamp(99, 80), 6);
        assert!(p.more_below(0, 80) && !p.more_below(6, 80) && !p.more_below(0, 200));
        assert_eq!(p.page_down(0, 80), 3);
        assert_eq!(p.page_down(6, 80), 6);
        assert_eq!(p.page_up(6, 80), 3);
        assert_eq!(p.page_up(1, 80), 0);
        assert_eq!(p.last_top(400), 0);
        // As little as shows it.
        assert_eq!(p.reveal("b2", 0, 80), 0);
        assert_eq!(p.reveal("b5", 0, 80), 2);
        assert_eq!(p.reveal("b1", 5, 80), 1);
        assert_eq!(p.reveal("nothing", 5, 80), 5);
        // A page keeps moving even in a box less than a line tall.
        assert_eq!(p.page_down(0, 5), 1);
        assert_eq!(p.page_up(3, 5), 2);
        assert_eq!(Prose::default().last_top(80), 0);
        assert!(!Prose::default().more_below(0, 80));
    }

    #[test]
    fn drawn_it_stays_in_its_box_with_a_mark_and_somewhere_to_click() {
        let Some(fs) = fonts() else { return };
        let blocks = [
            ProseBlock::heading(plain("A heading")),
            ProseBlock::para(vec![ProseSpan::plain("press "), ProseSpan::key("q")]),
            ProseBlock::item("a", plain("an answer")).colored(dark::GREEN).id("answer:0"),
            ProseBlock::code("x".repeat(60)),
            ProseBlock::para(plain(&"word ".repeat(80))),
        ];
        let r = Rect::new(10, 10, 200, 120);
        let p = Prose::set(&fs, 1.0, &blocks, r.w, &LOOK);
        let mut img = Image::new(300, 160);
        let mut sf = img.surface();
        let mut pen = Pen { sf: &mut sf, fonts: &fs, v: View::fit(300, 160, 300, 160) };
        let mut hits = Hits::new();
        p.draw(&mut pen, r, 0, Some(&mut hits));
        assert!(has(&img, r, dark::TEXT) && has(&img, r, dark::GREEN));
        assert!(has(&img, r, dark::BTN), "the key");
        assert!(has(&img, r, dark::WELL), "the code's ground");
        assert!(has(&img, Rect::new(207, 10, 3, 20), dark::DIM), "the mark, at the top");
        assert!(!has(&img, Rect::new(207, 110, 3, 20), dark::DIM));
        for outside in [Rect::new(0, 0, 300, 10), Rect::new(0, 130, 300, 30), Rect::new(210, 0, 90, 160)] {
            assert!((outside.y..outside.bottom()).all(|y| (outside.x..outside.right())
                .all(|x| img.px[y as usize * 300 + x as usize] == 0)), "{outside:?}");
        }
        // The answer: after the heading, a gap, the line with the key, a gap.
        assert_eq!(hits.at(50.0, 10.0 + 65.0), Some("answer:0"));
        assert_eq!(hits.at(50.0, 15.0), None);
        // At the end, the mark is at the foot.
        let mut img = Image::new(300, 160);
        let mut sf = img.surface();
        let mut pen = Pen { sf: &mut sf, fonts: &fs, v: View::fit(300, 160, 300, 160) };
        p.draw(&mut pen, r, usize::MAX, None);
        assert!(has(&img, Rect::new(207, 110, 3, 20), dark::DIM));
        assert!(!has(&img, Rect::new(207, 10, 3, 20), dark::DIM));
    }

    #[test]
    fn it_fits_at_any_scale_and_width() {
        let Some(fs) = fonts() else { return };
        let blocks = [
            ProseBlock::heading(plain("Gain staging, and what to do when it won't")),
            ProseBlock::item("12.", vec![ProseSpan::key("PgDn"), ProseSpan::code("a b c d e f g h")]),
            ProseBlock::terms(vec![(plain("headroom"), plain("what's left above"))]).indent(24),
            ProseBlock::code("0123456789".repeat(5)),
            ProseBlock::quote(vec![plain("a quoted warning, long enough to wrap"), plain("more")]).indent(24),
            ProseBlock::rule(),
        ];
        for scale in [0.5, 0.75, 1.0, 1.5, 2.0, 4.0] {
            for w in [20, 60, 120, 600] {
                let p = Prose::set(&fs, scale, &blocks, w, &LOOK);
                assert!(p.lines() > 0);
                let right = ((w - GUTTER) as f32 * scale) as i32;
                if w >= 120 && scale >= 1.0 {
                    for s in p.lines.iter().flat_map(|l| &l.segs) {
                        assert!(s.x + s.w <= right, "{scale} {w}: {s:?}");
                    }
                }
            }
        }
    }
}
