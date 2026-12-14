//! [`Prose`] set by `ui-text`: the same blocks, the same look and the same drawing, its lines
//! wrapped by the layout the family shares and scrolled by it. It's what takes `Prose`'s place
//! (Warren, 2026-12-14); `Prose` stays until grr has moved, and then what's left of it here
//! (the blocks and the drawing) comes to this file. A tool moves by changing the name.
//!
//! It differs from `Prose` only where `Prose` had no good answer: a no-break space holds its two
//! words together; zero-width marks and control characters take no cell; and in a box less than
//! a line tall, a page back from the last line is one line back, where `Prose` goes to the top.

use crate::prose::{GUTTER, Line, Seg, Tone};
use crate::{Fonts, Hits, Pen, Prose, ProseBlock, ProseBody, ProseInk, ProseLook, ProseSpan, Rect};
use ui_text::{Hold, Space, Span, Tab, Wrap, scroll};

impl scroll::Placed for Line {
    fn y(&self) -> i32 {
        self.y
    }
    fn h(&self) -> i32 {
        self.h
    }
}

/// White space that lines aren't broken at.
fn holds(c: char) -> bool {
    matches!(c, '\u{a0}' | '\u{2007}' | '\u{202f}')
}

fn gcd(a: i32, b: i32) -> i32 {
    if b == 0 { a } else { gcd(b, a % b) }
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
        ((f.width * k) as i32).max(1)
    }

    fn push(&mut self, h: i32, segs: Vec<Seg>, ground: Option<i32>, block: Option<usize>) {
        self.lines.push(Line { y: self.y, h, segs, ground, quote: None, rule: false, block });
        self.y += h;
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
        // A letter is as wide as its face, and a bold isn't always as wide as the plain (at the
        // smallest sizes the nearest bold is bigger). So a cell is what both are made of.
        let space = self.cw(size, bold);
        let cell = gcd(space, self.cw(size, true));
        // A newline in prose is white space like any other.
        let texts: Vec<String> = spans
            .iter()
            .map(|s| match s.ink {
                ProseInk::Plain => s.text.replace(|c: char| c.is_whitespace() && !holds(c), " "),
                _ => s.text.clone(),
            })
            .collect();
        // The layout's spans, and which of ours each is from. A space is as wide as the block's,
        // whatever it's in, so in plain words the spaces are spans of their own.
        let (mut held, mut of) = (Vec::new(), Vec::new());
        for (i, (s, text)) in spans.iter().zip(&texts).enumerate() {
            let wide = (self.cw(size, bold || s.strong) / cell) as usize;
            if s.ink == ProseInk::Plain {
                let mut from = 0;
                for part in text.split_inclusive(' ') {
                    let word = part.strip_suffix(' ').unwrap_or(part).len();
                    for (len, wide) in [(word, wide), (part.len() - word, (space / cell) as usize)] {
                        if len > 0 {
                            held.push(Span { wide, ..Span::new(&text[from..from + len]) });
                            of.push(i);
                        }
                        from += len;
                    }
                }
            } else {
                let pad = if s.ink == ProseInk::Key { wide } else { 0 };
                held.push(Span { wide, pad, ..Span::held(text, Hold::Glued) });
                of.push(i);
            }
        }
        let cols = (right.saturating_sub(x).max(0) / cell) as usize;
        let how = Wrap { cols, space: Space::Collapse, mark: false, tab: Tab::Fixed(4) };
        let set = ui_text::wrap(&held, &how);
        set.lines
            .iter()
            .filter(|l| !l.runs.is_empty())
            .map(|l| {
                l.runs
                    .iter()
                    .map(|r| {
                        let s = &spans[of[r.span]];
                        let part = &held[r.span].text[r.at.clone()];
                        Seg {
                            x: x + r.col as i32 * cell,
                            w: r.cells as i32 * cell,
                            text: if part.starts_with(['\t', '\n']) { String::new() } else { part.into() },
                            px: size,
                            bold: bold || s.strong,
                            ink: s.ink,
                            tone,
                        }
                    })
                    .collect()
            })
            .collect()
    }

    /// How wide `spans` are on one line.
    fn wide(&self, spans: &[ProseSpan], size: f32) -> i32 {
        let lines = self.wrap(spans, 0, i32::MAX, size, false, Tone::Text);
        lines.iter().flatten().map(|s| s.x + s.w).max().unwrap_or(0)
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
                let first = Seg {
                    x,
                    w: n * cw,
                    text: mark.clone(),
                    px: size,
                    bold: false,
                    ink: ProseInk::Plain,
                    tone: b.color.map_or(Tone::Dim, Tone::Given),
                };
                lines[0].insert(0, first);
                for segs in lines {
                    self.push(lh, segs, None, me);
                }
            }
            ProseBody::Terms(pairs) => {
                let cw = self.cw(size, false);
                // The terms' column: as wide as the widest that leaves the meanings most of
                // the room.
                let most = (right - x) * 2 / 5;
                let col = pairs
                    .iter()
                    .map(|(t, _)| self.wide(t, size) + 2 * cw)
                    .filter(|w| *w <= most)
                    .max()
                    .unwrap_or(4 * cw);
                for (term, meaning) in pairs {
                    let mut left = self.wrap(term, x, right, size, false, tone);
                    let mut beside = self.wrap(meaning, x + col, right, size, false, tone);
                    if self.wide(term, size) + 2 * cw <= col && !beside.is_empty() && left.len() == 1 {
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
            ProseBody::Code(text) => self.code(text, x, right, size, lh, tone),
        }
    }

    /// Lines as written on their ground, a character of it each side; what goes on is set in two
    /// more, marked.
    fn code(&mut self, text: &str, x: i32, right: i32, size: f32, lh: i32, tone: Tone) {
        let cw = self.cw(size, false);
        let (f, _) = self.fonts.pick(size * self.scale, false);
        let mark = if f.has('›') { "›" } else { ">" };
        let source = [Span::new(text.trim_end_matches('\n'))];
        let cols = (((right - x) / cw) - 2).max(3) as usize;
        let how = Wrap { cols, space: Space::Pre, mark: true, tab: Tab::Fixed(4) };
        let seg = |x: i32, cells: usize, text: &str, tone: Tone| Seg {
            x,
            w: cells as i32 * cw,
            text: text.into(),
            px: size,
            bold: false,
            ink: ProseInk::Plain,
            tone,
        };
        for l in ui_text::wrap(&source, &how).lines {
            // A tab is only room.
            let parts = l.runs.iter().filter(|r| !source[0].text[r.at.clone()].starts_with('\t'));
            let mut segs: Vec<Seg> = parts
                .map(|r| seg(x + cw * (1 + r.col as i32), r.cells, &source[0].text[r.at.clone()], tone))
                .collect();
            if l.marked {
                segs.push(seg(x + cw, 1, mark, Tone::Faint));
            }
            self.push(lh, segs, Some(x), Some(self.block));
        }
    }
}

/// Blocks of prose set for a width and a screen. As [`Prose`], with its blocks, its look and
/// its methods.
#[derive(Clone, Debug, Default)]
pub struct Reading(Prose);

impl Reading {
    /// `blocks` set `w` logical pixels wide (the box it'll be drawn in, the mark's room taken
    /// out of it), on a screen whose [`crate::View`] has this `scale`.
    pub fn set(fonts: &Fonts, scale: f32, blocks: &[ProseBlock], w: i32, look: &ProseLook) -> Reading {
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
        Reading(Prose { lines: s.lines, ids: blocks.iter().map(|b| b.id.clone()).collect(), scale })
    }

    /// How tall the whole is, in logical pixels.
    pub fn height(&self) -> i32 {
        self.0.height()
    }

    /// How many lines there are, the gaps between blocks among them.
    pub fn lines(&self) -> usize {
        self.0.lines.len()
    }

    /// How many whole lines show from `top` in a box `h` tall.
    pub fn shown(&self, top: usize, h: i32) -> usize {
        scroll::shown(&self.0.lines, self.0.px(h), top)
    }

    /// The furthest it's worth scrolling in a box `h` tall.
    pub fn last_top(&self, h: i32) -> usize {
        scroll::last_top(&self.0.lines, self.0.tall(), self.0.px(h))
    }

    /// `top` held inside what there is.
    pub fn clamp(&self, top: usize, h: i32) -> usize {
        scroll::clamp(&self.0.lines, self.0.tall(), self.0.px(h), top)
    }

    /// Whether there's more under what shows from `top`.
    pub fn more_below(&self, top: usize, h: i32) -> bool {
        scroll::more_below(&self.0.lines, self.0.tall(), self.0.px(h), top)
    }

    /// A screenful on from `top`, its last line kept as the next one's first.
    pub fn page_down(&self, top: usize, h: i32) -> usize {
        scroll::page_down(&self.0.lines, self.0.tall(), self.0.px(h), top)
    }

    /// A screenful back from `top`, its first line kept as the one before's last.
    pub fn page_up(&self, top: usize, h: i32) -> usize {
        scroll::page_up(&self.0.lines, self.0.tall(), self.0.px(h), top)
    }

    /// Scrolls from `top` as little as shows the block with this id, its beginning first if it
    /// won't all fit. `top` if there's none.
    pub fn reveal(&self, id: &str, top: usize, h: i32) -> usize {
        let of = |l: &Line| l.block.is_some_and(|b| self.0.ids[b] == id);
        scroll::reveal(&self.0.lines, self.0.tall(), self.0.px(h), top, of)
    }

    /// As [`Prose::draw`].
    pub fn draw(&self, pen: &mut Pen, r: Rect, top: usize, hits: Option<&mut Hits>) {
        self.0.draw(pen, r, top, hits);
    }
}

#[cfg(test)]
mod tests {
    //! Held to `Prose`, pixel for pixel, on made-up pages.

    use super::*;
    use crate::pen::tests::fonts;
    use crate::{Image, View, dark};
    use core_rng::draw;

    /// Made-up choices, the same for the same case.
    struct Dice(u64, u64);

    impl Dice {
        fn below(&mut self, n: usize) -> usize {
            self.1 += 1;
            (draw(2, self.0, self.1, 0) * n as f64) as usize
        }

        fn text(&mut self, bits: &[&str], most: usize) -> String {
            (0..self.below(most)).map(|_| bits[self.below(bits.len())]).collect()
        }

        fn spans(&mut self) -> Vec<ProseSpan> {
            const WORDS: [&str; 10] =
                ["a", "the", "gain", " ", "  ", " ", "\n", "-", ",", "antidisestablishment"];
            const TYPED: [&str; 6] = ["git", " ", "pull", "Ctrl", "-l", "é"];
            (0..self.below(5))
                .map(|_| {
                    let span = match self.below(5) {
                        0 => ProseSpan::code(self.text(&TYPED, 5)),
                        1 => ProseSpan::key(self.text(&TYPED, 4)),
                        _ => ProseSpan::plain(self.text(&WORDS, 14)),
                    };
                    if self.below(4) == 0 { span.strong() } else { span }
                })
                .collect()
        }

        fn block(&mut self, i: usize) -> ProseBlock {
            const CODE: [&str; 8] = ["ls", " ", "  ", "\t", "\n", "abcdefgh", "-l", "|"];
            let b = match self.below(7) {
                0 => ProseBlock::heading(self.spans()),
                1 => ProseBlock::item(["•", "2.", "a", "12."][self.below(4)], self.spans()),
                2 => ProseBlock::terms((0..self.below(4)).map(|_| (self.spans(), self.spans())).collect()),
                3 => ProseBlock::code(self.text(&CODE, 30)),
                4 => ProseBlock::quote((0..self.below(3)).map(|_| self.spans()).collect()),
                5 => ProseBlock::rule(),
                _ => ProseBlock::para(self.spans()),
            };
            let b = if self.below(4) == 0 { b.indent(8 * self.below(30) as i32) } else { b };
            let b = if self.below(3) == 0 { b.tight() } else { b };
            let b = if self.below(4) == 0 { b.colored(dark::GREEN) } else { b };
            if self.below(2) == 0 { b.id(format!("b{i}")) } else { b }
        }
    }

    type Drawn = (Vec<u32>, Vec<(Rect, String)>);

    fn drawn(fonts: &Fonts, scale: f32, w: i32, draw: impl Fn(&mut Pen, Rect, &mut Hits)) -> Drawn {
        let (lw, lh) = (w + 20, 140);
        let (dw, dh) = ((lw as f32 * scale) as usize, (lh as f32 * scale) as usize);
        let mut img = Image::new(dw, dh);
        let mut sf = img.surface();
        let mut pen = Pen { sf: &mut sf, fonts, v: View::fit(lw, lh, dw, dh) };
        let mut hits = Hits::new();
        draw(&mut pen, Rect::new(10, 10, w, 120), &mut hits);
        (img.px, hits.iter().map(|h| (h.r, h.id.to_string())).collect())
    }

    fn same(fonts: &Fonts, scale: f32, blocks: &[ProseBlock], w: i32, case: u64) {
        let look = ProseLook { size: 16.0, line_h: 20 };
        let old = Prose::set(fonts, scale, blocks, w, &look);
        let new = Reading::set(fonts, scale, blocks, w, &look);
        let said = || format!("case {case}, scale {scale}, {w} wide: {blocks:#?}");
        assert_eq!((new.lines(), new.height()), (old.lines(), old.height()), "{}", said());
        for h in [0, 5, 20, 70, 120, 4000] {
            // A box less than a line tall is the one place paging back differs.
            let back = |p: usize| if h < 20 { 0 } else { p };
            assert_eq!(new.last_top(h), old.last_top(h), "{}", said());
            for top in (0..old.lines() + 2).chain([usize::MAX]) {
                let a = [new.clamp(top, h), new.page_down(top, h), back(new.page_up(top, h))];
                // `Prose` overflows on a top past any there is.
                let held = top.min(old.lines() + 2);
                let b = [old.clamp(top, h), old.page_down(held, h), back(old.page_up(held, h))];
                assert_eq!(a, b, "top {top} h {h}, {}", said());
                assert_eq!(new.more_below(top, h), old.more_below(top, h), "{}", said());
                if top < old.lines() {
                    assert_eq!(new.shown(top, h), old.shown(top, h), "{}", said());
                }
                for i in 0..blocks.len() {
                    let id = format!("b{i}");
                    assert_eq!(new.reveal(&id, top, h), old.reveal(&id, top, h), "{id} {}", said());
                }
            }
        }
        for top in [0, 1, old.lines() / 2, usize::MAX] {
            let a = drawn(fonts, scale, w, |p, r, hits| new.draw(p, r, top, Some(hits)));
            let b = drawn(fonts, scale, w, |p, r, hits| old.draw(p, r, top, Some(hits)));
            assert!(a == b, "drawn from {top}, {}", said());
        }
    }

    #[test]
    fn it_draws_and_scrolls_as_prose_does() {
        let Some(fs) = fonts() else { return };
        for case in 0..600 {
            let mut dice = Dice(case, 0);
            let blocks: Vec<ProseBlock> = (0..1 + dice.below(5)).map(|i| dice.block(i)).collect();
            let scale = [0.5, 0.75, 1.0, 1.25, 1.5, 2.0, 3.0][dice.below(7)];
            let w = [13, 20, 40, 60, 90, 121, 200, 333, 600][dice.below(9)];
            same(&fs, scale, &blocks, w, case);
        }
        // Nothing at all.
        same(&fs, 1.0, &[], 100, 0);
    }

    #[test]
    fn a_no_break_space_holds_and_a_zero_width_mark_takes_no_cell() {
        let Some(fs) = fonts() else { return };
        let look = ProseLook { size: 16.0, line_h: 20 };
        let set = |text: &str, chars: i32| {
            let blocks = [ProseBlock::para(vec![ProseSpan::plain(text)])];
            Reading::set(&fs, 1.0, &blocks, chars * 8 + GUTTER, &look)
        };
        let read = |r: &Reading| -> Vec<String> {
            r.0.lines.iter().map(|l| l.segs.iter().map(|s| s.text.as_str()).collect()).collect()
        };
        assert_eq!(read(&set("take 12\u{a0}dB off", 9)), ["take", "12\u{a0}dB off"]);
        assert_eq!(read(&set("co\u{200b}operate", 9)).concat(), "cooperate");
        assert_eq!(set("co\u{200b}operate", 9).lines(), 1);
        let ten = set(&"word ".repeat(10), 4);
        assert_eq!((ten.lines(), ten.page_up(9, 5)), (10, 8));
    }
}
