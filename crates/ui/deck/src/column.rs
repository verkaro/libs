//! The column at the strips' right: its keys, the counter, the tabs and what's under them.

use std::f32::consts::PI;

use ui_paint::{Align, Pen, Rect, Rgb, skin};

/// A dial's sweep: from its left foot round to its right.
pub(crate) const A0: f32 = 0.75 * PI;
pub(crate) const SWEEP: f32 = 1.5 * PI;

/// How a key looks: plain unless said.
#[derive(Clone, Copy, Debug, Default)]
pub struct Key {
    /// Its light, over the whole key.
    pub lit: Option<Rgb>,
    /// It can't be pressed now.
    pub off: bool,
    /// Its word's colour, for a state worth seeing.
    pub word: Option<Rgb>,
    pub edge: Option<Rgb>,
}

/// A key of the column, or anywhere beside the strips. Its word is 11 to 12 px, by its height.
pub fn key(p: &mut Pen, r: Rect, label: &str, k: Key) {
    let edge = match (k.lit, k.edge) {
        (Some(l), _) => l,
        (None, Some(e)) => skin().on_key(e),
        (None, None) if k.off => skin().on_key(skin().rule),
        (None, None) => skin().on_key(skin().btn_edge),
    };
    p.rrect(r, 3.0, k.lit.unwrap_or(skin().btn), edge);
    let c = match k.lit {
        Some(_) => skin().on_red,
        None if k.off => skin().on_key(skin().faint),
        None => skin().on_key(k.word.unwrap_or(skin().text)),
    };
    p.text(r.inset(2), label, (r.h as f32 * 0.55).min(12.0), true, c, Align::Centre);
}

/// The counter, in its well.
pub fn counter(p: &mut Pen, r: Rect, text: &str) {
    p.rrect(r, 3.0, skin().well, skin().rule);
    // To a thousandth, as TRIM shows it, it's smaller, so it fits.
    let size = r.h as f32 * if text.chars().count() > 11 { 0.52 } else { 0.62 };
    p.text(r, text, size, true, skin().readout, Align::Centre);
}

/// A box at the right end of `r`, its label before it, amber when on. Unticked, it shows `under`,
/// what it sits on.
pub fn checkbox(p: &mut Pen, r: Rect, label: &str, on: bool, under: Rgb) {
    let bx = r.right() - 10;
    let (fill, edge) = if on { (skin().amber, skin().amber) } else { (under, skin().btn_edge) };
    p.rrect(Rect::new(bx, r.y + 1, 10, 10), 2.0, fill, edge);
    let c = if on { skin().amber } else { skin().dim };
    p.text(Rect::new(r.x, r.y, bx - 5 - r.x, r.h), label, 9.0, true, c, Align::Right);
}

/// One tab: its word, and the line under it, thick and in the tape's colour on the one in sight.
pub fn tab(p: &mut Pen, r: Rect, label: &str, on: bool) {
    p.text(r, label, 10.0, true, if on { skin().text } else { skin().dim }, Align::Centre);
    let h = if on { 2 } else { 1 };
    p.fill(Rect::new(r.x, r.bottom() - h, r.w, h), if on { skin().tape } else { skin().rule });
}

/// A line of the marks' list is this high.
pub const MARK_LINE: i32 = 14;

/// What a mark's line has before its number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sign {
    /// The counter is here.
    Here,
    /// A wind is going there.
    Bound,
    /// It's being trimmed.
    Trimming,
}

/// A line of the marks' list.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MarkLine {
    /// `TOP`, `003`, `END`.
    pub number: String,
    pub at: String,
    pub note: String,
    pub sign: Option<Sign>,
    /// Always there: at the start of the list on its first row, at the end on its last.
    pub pinned: bool,
}

/// Which of a list's lines are in sight, by their place, and the row each is on.
pub(crate) struct Window {
    pub rows: Vec<(usize, usize)>,
    /// The row for the words that say there are none but the pinned.
    pub none: Option<usize>,
    /// The first and last row of the window, where there are more before and after.
    pub above: Option<usize>,
    pub below: Option<usize>,
}

/// `rows` of `lines`: the pinned ones at each end always, and the rest a window kept round `about`.
pub(crate) fn window(lines: &[MarkLine], about: usize, rows: usize) -> Window {
    let head = lines.iter().take_while(|l| l.pinned).count();
    let foot = lines[head..].iter().rev().take_while(|l| l.pinned).count();
    let (first, last) = (head, lines.len() - foot);
    let between = rows.saturating_sub(head + foot);
    let most = (last - first).saturating_sub(between);
    let from = first + about.saturating_sub(first + between / 2).min(most);
    let to = (from + between).min(last);
    let shown = (0..first)
        .map(|i| (i, i))
        .chain((from..to).map(|i| (i, head + i - from)))
        .chain((last..lines.len()).map(|i| (i, rows.saturating_sub(lines.len() - i))))
        .collect();
    Window {
        rows: shown,
        none: (first == last).then_some(head),
        above: (from > first).then_some(head),
        below: (to < last).then(|| (head + to - from).saturating_sub(1)),
    }
}

/// The marks' list in `r`, its well included: `lines` in order, those that are pinned always
/// there and the rest a window of them kept round `about`, a place in `lines`; `none` said where
/// nothing but pinned lines are. `off`: they can't be gone to now. The lines drawn, by their
/// place in `lines`, and where.
pub fn marks(
    p: &mut Pen,
    r: Rect,
    lines: &[MarkLine],
    about: usize,
    none: &str,
    off: bool,
) -> Vec<(usize, Rect)> {
    p.rrect(r, 3.0, skin().well, skin().rule);
    let ml = Rect::new(r.x + 2, r.y + 2, r.w - 4, r.h - 2);
    let rows = (ml.h / MARK_LINE).max(0) as usize;
    let shown = window(lines, about, rows);
    if let Some(row) = shown.none {
        let at = Rect::new(ml.x + 4, ml.y + row as i32 * MARK_LINE, ml.w - 8, MARK_LINE);
        p.text(at, none, 10.0, false, skin().faint, Align::Left);
    }
    let mut drawn = Vec::new();
    for &(i, row) in &shown.rows {
        let line = &lines[i];
        let y = ml.y + row as i32 * MARK_LINE;
        let at = |x: i32, w: i32| Rect::new(ml.x + x, y, w, MARK_LINE);
        let on = matches!(line.sign, Some(Sign::Here | Sign::Trimming));
        if on {
            p.fill(Rect::new(ml.x, y + 1, ml.w, MARK_LINE - 2), skin().btn_hi);
        }
        let c = match line.sign {
            _ if off => skin().faint,
            Some(_) => skin().amber,
            None => skin().text,
        };
        if let Some(sign) = line.sign {
            let word = match sign {
                Sign::Trimming => "T",
                Sign::Bound => p.first_of(&["→", ">"]),
                Sign::Here => p.first_of(&["▶", "►", ">"]),
            };
            p.text(at(3, 8), word, 9.0, true, c, Align::Left);
        }
        p.text(at(12, 24), &line.number, 11.0, true, c, Align::Left);
        p.text(at(38, 62), &line.at, 11.0, false, if off { skin().faint } else { skin().dim }, Align::Left);
        if !line.note.is_empty() {
            let nc = if on { skin().amber } else { skin().text };
            p.text(at(104, ml.w - 118), &line.note, 10.0, true, nc, Align::Left);
        }
        drawn.push((i, at(0, ml.w)));
    }
    // Marks out of sight, before and after.
    let mut arrow = |words: &[&'static str], row: usize| {
        let word = p.first_of(words);
        let at = Rect::new(ml.right() - 10, ml.y + row as i32 * MARK_LINE, 8, 12);
        p.text(at, word, 8.0, false, skin().faint, Align::Centre);
    };
    if let Some(row) = shown.above {
        arrow(&["▲", "^"], row);
    }
    if let Some(row) = shown.below {
        arrow(&["▼", "v"], row);
    }
    drawn
}

/// TRIM's knob, ten detents, 0 to 9: the step in its middle, the level and the audition beside it.
#[derive(Clone, Copy, Debug)]
pub struct TrimKnob {
    pub level: usize,
    pub step_ms: i64,
    pub hear_ms: i64,
    /// Trimming now: amber.
    pub on: bool,
}

/// The level at (x, y) on TRIM's knob in `r`: the detent nearest it, by its angle. `None` off it.
pub fn trim_level_at(r: Rect, x: f32, y: f32) -> Option<usize> {
    trim_detent(r, x, y, 27.0)
}

/// As [`trim_level_at`], on a knob that's pressed within `reach` of the middle of `r`.
pub(crate) fn trim_detent(r: Rect, x: f32, y: f32, reach: f32) -> Option<usize> {
    let (dx, dy) = (x - r.x as f32 - r.w as f32 / 2.0, y - r.y as f32 - r.h as f32 / 2.0);
    if dx.hypot(dy) > reach {
        return None;
    }
    let turn = std::f32::consts::TAU;
    let t = (dy.atan2(dx) - A0).rem_euclid(turn);
    // In the gap at the foot, the end that's nearer.
    let t = match t {
        t if t <= SWEEP => t,
        t if t - SWEEP < turn - t => SWEEP,
        _ => 0.0,
    };
    Some((9.0 * t / SWEEP).round() as usize)
}

/// TRIM's knob without its words: its middle, and its radius.
pub(crate) fn trim_dial(p: &mut Pen, (cx, cy, rad): (f32, f32, f32), k: TrimKnob) {
    let s = p.v.scale;
    let (dx, dy) = (p.v.x(cx) as f32, p.v.y(cy) as f32);
    for v in 0..=9 {
        let a = A0 + SWEEP * v as f32 / 9.0;
        let d = (rad + 5.0) * s;
        let (c, size) = if v == k.level { (skin().amber, 2.0) } else { (skin().dim, 1.2) };
        p.sf.disc(dx + a.cos() * d, dy + a.sin() * d, size * s, c);
    }
    p.sf.disc(dx, dy, rad * s, if k.on { skin().amber } else { skin().btn_edge });
    p.sf.disc(dx, dy, (rad - 1.0) * s, skin().btn);
    let a = A0 + SWEEP * k.level.min(9) as f32 / 9.0;
    let (r0, r1) = ((rad - 6.0) * s, (rad - 1.0) * s);
    let (x, y) = (a.cos(), a.sin());
    p.sf.line(dx + x * r0, dy + y * r0, dx + x * r1, dy + y * r1, 2.0 * s, skin().on_key(skin().amber));
}

/// Draws TRIM's knob in `r`, a square, and its words at its right.
pub fn trim_knob(p: &mut Pen, r: Rect, k: TrimKnob) {
    let (cx, cy) = (r.x as f32 + r.w as f32 / 2.0, r.y as f32 + r.h as f32 / 2.0);
    trim_dial(p, (cx, cy, 13.0), k);
    let c = skin().on_key(if k.on { skin().amber } else { skin().text });
    let middle = Rect::new(cx as i32 - 10, cy as i32 - 7, 20, 14);
    p.text(middle, &k.step_ms.to_string(), 10.0, true, c, Align::Centre);
    let x = r.right() + 4;
    p.text(Rect::new(x, r.y + 8, 52, 12), &format!("LEVEL {}", k.level), 9.0, true, skin().dim, Align::Left);
    let hear = format!("HEAR {} s", k.hear_ms as f32 / 1000.0);
    p.text(Rect::new(x, r.y + 22, 58, 12), &hear, 9.0, false, skin().faint, Align::Left);
}

/// A punch's point: its caption small over its mark, amber once it's frozen.
pub fn point(p: &mut Pen, r: Rect, caption: &str, mark: &str, frozen: bool) {
    p.text(Rect::new(r.x, r.y + 1, r.w, 10), caption, 8.0, true, skin().dim, Align::Centre);
    let c = if frozen { skin().amber } else { skin().dim };
    p.text(Rect::new(r.x, r.y + 12, r.w, 13), mark, 11.0, true, c, Align::Centre);
}

/// A small knob in the top of `r`, `pos` 0 to 1 round, and its words under it: TALKBACK's level.
/// `on`: its arc in red.
pub fn level_knob(p: &mut Pen, r: Rect, pos: f32, words: &str, on: bool) {
    let s = p.v.scale;
    let rad = 10.0 * s;
    let (cx, cy) = (p.v.x(r.x as f32 + r.w as f32 / 2.0) as f32, p.v.y(r.y as f32 + 11.0) as f32);
    p.text(Rect::new(r.x, r.bottom() - 10, r.w, 9), words, 9.0, true, skin().dim, Align::Centre);
    let pos = pos.clamp(0.0, 1.0);
    p.sf.arc(cx, cy, rad + 1.25 * s, 2.5 * s, (A0, A0 + SWEEP), skin().well);
    if pos > 0.0 {
        let c = if on { skin().red } else { skin().amber };
        p.sf.arc(cx, cy, rad + 1.25 * s, 2.5 * s, (A0, A0 + SWEEP * pos), c);
    }
    p.sf.disc(cx, cy, rad - 3.0 * s, skin().btn_edge);
    p.sf.disc(cx, cy, rad - 4.0 * s, skin().btn);
    let a = A0 + SWEEP * pos;
    let d = rad - 5.0 * s;
    p.sf.line(cx, cy, cx + a.cos() * d, cy + a.sin() * d, 2.0 * s, skin().on_key(skin().text));
}
