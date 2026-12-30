//! MIX: up to 24 strips, a fader, a pan and keys on each, in three boxes of eight, with a fourth box
//! for the outputs and the column kept at their right. Dexter's (`crates/panel/src/mix.rs`), in the
//! rectangles its classic deck gives it.
//!
//! [`boxes`] first, then [`strip`] for each and [`outline`] for the cursor's; [`tab`] along the top for
//! each mix. What the fourth box holds is the caller's, in [`MODULE`].

use ui_paint::{Align, Pen, Rect, Rgb, mix as blend, skin};

use crate::{db_text, fader_pos};

/// Strips on a page.
pub const PER_PAGE: usize = 24;
/// The whole of it, the tabs' row at its top.
pub const AREA: Rect = Rect { x: 6, y: 32, w: 730, h: 482 };
/// The tabs' height.
pub const TAB_H: i32 = 18;
const TOP: i32 = AREA.y + TAB_H + 6;
const ROW_H: i32 = 224;
const BOX_W: i32 = 363;
const GAP: i32 = 10;

/// The fourth box, for the outputs.
pub const MODULE: Rect = Rect { x: 373, y: TOP + ROW_H + GAP, w: BOX_W, h: ROW_H };

/// The dB marked beside a fader.
const MARKS: [f32; 7] = [6.0, 0.0, -6.0, -12.0, -20.0, -30.0, -50.0];

/// The three boxes of strips.
pub fn panels() -> [Rect; 3] {
    [
        Rect::new(6, TOP, BOX_W, ROW_H),
        Rect::new(373, TOP, BOX_W, ROW_H),
        Rect::new(6, TOP + ROW_H + GAP, BOX_W, ROW_H),
    ]
}

/// Where a strip's parts are.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StripAt {
    /// The whole strip: the cursor's outline.
    pub outline: Rect,
    pub number: Rect,
    pub level: Rect,
    /// The fader's whole travel, as wide as the strip.
    pub fader: Rect,
    pub groove: Rect,
    pub meter: Rect,
    /// The name, reading up.
    pub name: Rect,
    pub pan: Rect,
    /// Ø, beside the pan.
    pub flip: Rect,
    pub solo: Rect,
    pub mute: Rect,
}

impl StripAt {
    /// The strip in `slot`, 0 to [`PER_PAGE`] − 1.
    pub fn new(slot: usize) -> StripAt {
        let b = panels()[(slot / 8).min(2)];
        let s = (slot % 8) as i32;
        let x = b.x + 8 + s * 351 / 8;
        let w = b.x + 8 + (s + 1) * 351 / 8 - 4 - x;
        let (y0, y1) = (b.y + 8, b.bottom() - 8);
        let fader = Rect::new(x, y0 + 34, w, y1 - 56 - (y0 + 34));
        let unity = fader.y + (fader.h as f32 * (1.0 - fader_pos(0.0))) as i32 + 2;
        let keys = x + (w - 30) / 2;
        StripAt {
            outline: Rect::new(x - 1, b.y + 4, w + 2, b.h - 8),
            number: Rect::new(x, y0, w, 14),
            level: Rect::new(x, y0 + 16, w, 12),
            fader,
            groove: Rect::new(x + 17, fader.y, 4, fader.h),
            meter: Rect::new(x + 4, unity, 5, fader.bottom() - unity),
            name: Rect::new(x + 28, fader.y, 9, fader.h),
            pan: Rect::new(x + 3, y1 - 38, w - 6 - 12, 10),
            flip: Rect::new(x + w - 3 - 11, y1 - 38, 11, 10),
            solo: Rect::new(keys, y1 - 20, 14, 20),
            mute: Rect::new(keys + 16, y1 - 20, 14, 20),
        }
    }
}

/// A strip's values. `None` leaves the part out.
#[derive(Clone, Copy, Debug, Default)]
pub struct Strip<'a> {
    pub number: &'a str,
    pub name: &'a str,
    /// Heard from the interface, not the tape: IN beside the number.
    pub live: bool,
    pub db: f32,
    pub pan: Option<f32>,
    /// One side alone, said in the pan's place: `LEFT`.
    pub side: Option<&'a str>,
    /// LEDs lit of 16, and the held peak's (0: none).
    pub meter: Option<(usize, usize)>,
    pub clip: bool,
    /// The tape bar: `Some(true)` in red, `Some(false)` in the tape's colour.
    pub tape: Option<bool>,
    pub flipped: Option<bool>,
    pub solo: Option<bool>,
    pub mute: Option<bool>,
    /// Its fader under a hand.
    pub dragging: bool,
}

/// A part of a strip, as drawn: where a press on it lands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// The strip, and nothing of it to press.
    Body,
    Number,
    Level,
    Fader,
    Name,
    Pan,
    Flip,
    Solo,
    Mute,
}

/// Draws `s` in `slot`: its parts, the later on top.
pub fn strip(p: &mut Pen, slot: usize, s: &Strip) -> Vec<(Part, Rect)> {
    let mut g = StripAt::new(slot);
    if s.flipped.is_none() {
        // With no Ø, the pan has its place too.
        g.pan.w = g.flip.right() - g.pan.x;
    }
    let mut parts = vec![(Part::Body, g.outline), (Part::Number, g.number), (Part::Level, g.level)];
    let muted = s.mute == Some(true);
    let nc = match () {
        _ if s.clip => skin().red,
        _ if muted => skin().faint,
        _ => skin().amber,
    };
    // A track's number is large; a longer name for a source is set to fit.
    let size = if s.number.chars().count() > 3 { 9.0 } else { 11.0 };
    p.text(g.number, s.number, size, true, nc, Align::Centre);
    if s.live {
        p.text(g.number, "IN", 8.0, true, skin().red, Align::Right);
    }
    let lc = match s.db {
        db if db <= -80.0 => skin().faint,
        db if db > 0.04 => skin().amber,
        _ => skin().text,
    };
    p.text(g.level, &db_text(s.db), 10.0, false, lc, Align::Centre);
    p.text_up(g.name, s.name, if muted { skin().faint } else { skin().dim });
    if let Some((lit, peak)) = s.meter {
        let c = skin().leds(16);
        let seg = g.meter.h as f32 / 16.0;
        for k in 0..16 {
            let on = k < lit || (peak > 0 && k + 1 == peak);
            let y = g.meter.bottom() as f32 - (k + 1) as f32 * seg + 1.0;
            let at = Rect::new(g.meter.x, y as i32, g.meter.w, (seg - 1.0).max(1.0) as i32);
            p.fill(at, if on { c.lit[k] } else { c.unlit[k] });
        }
    }
    // The fader: its marks, the groove, and the cap at the level; faint while muted.
    let fade = |c: Rgb| if muted { blend(skin().panel, c, 0.4) } else { c };
    let at = |db: f32| g.fader.y + (g.fader.h as f32 * (1.0 - fader_pos(db))) as i32;
    for m in MARKS {
        let (dx, w) = if m == 0.0 { (4, 12) } else { (2, 8) };
        let c = fade(if m == 0.0 { skin().dim } else { skin().rule });
        p.fill(Rect::new(g.groove.x - dx, at(m), w, 1), c);
    }
    p.rrect(g.groove, 2.0, skin().well, fade(skin().rule));
    let cy = at(s.db);
    let cap = Rect::new(g.groove.x + 2 - 8, cy - 5, 16, 10);
    let edge = if s.dragging { skin().amber } else { skin().btn_edge };
    p.rrect(cap, 2.0, fade(skin().btn), fade(edge));
    p.fill(Rect::new(cap.x + 2, cy, cap.w - 4, 1), fade(skin().on_key(skin().text)));
    parts.push((Part::Fader, Rect::new(g.fader.x, g.fader.y - 8, g.fader.w, g.fader.h + 16)));
    parts.push((Part::Name, Rect::new(g.name.x - 2, g.name.y, g.name.w + 4, g.name.h)));

    if let Some(pan) = s.pan {
        // A line from the middle to where it is.
        p.rrect(g.pan, 2.0, skin().well, skin().rule);
        let mid = g.pan.x as f32 + g.pan.w as f32 / 2.0;
        let px = mid + pan * (g.pan.w - 4) as f32 / 2.0;
        let c = fade(if pan.abs() < 0.005 { skin().dim } else { skin().amber });
        let (a, b) = (mid.min(px), mid.max(px));
        p.fill(Rect::new(a as i32, g.pan.y + 3, ((b - a) as i32).max(1), g.pan.h - 6), c);
        p.fill(Rect::new(px as i32 - 1, g.pan.y + 1, 2, g.pan.h - 2), c);
        let over = Rect::new(g.pan.x, g.pan.y - 11, g.pan.w, 9);
        p.text(over, &pan_text(pan), 8.0, false, skin().faint, Align::Centre);
        parts.push((Part::Pan, Rect::new(g.pan.x, g.pan.y - 10, g.pan.w, g.pan.h + 12)));
    } else if let Some(side) = s.side {
        p.text(g.pan, side, 8.0, true, skin().faint, Align::Centre);
    }
    if let Some(rolling) = s.tape {
        let bar = Rect::new(g.solo.x, g.solo.y - 5, g.mute.right() - g.solo.x, 3);
        p.fill(bar, if rolling { skin().red } else { skin().tape });
    }
    let key = |p: &mut Pen, r: Rect, label: &str, on: bool, lit: Rgb| {
        p.rrect(r, 2.0, if on { lit } else { skin().btn }, if on { lit } else { skin().btn_edge });
        let size = if r.h < 14 { 8.0 } else { 10.0 };
        p.text(r, label, size, true, if on { skin().on_red } else { skin().arm_idle }, Align::Centre);
    };
    if let Some(on) = s.flipped {
        key(p, g.flip, "Ø", on, skin().amber);
        parts.push((Part::Flip, Rect::new(g.flip.x - 2, g.flip.y - 4, g.flip.w + 4, g.flip.h + 8)));
    }
    // One of the two alone has both their places.
    let both = Rect::new(g.solo.x, g.solo.y, g.mute.right() - g.solo.x, g.solo.h);
    if let Some(on) = s.solo {
        let r = if s.mute.is_some() { g.solo } else { both };
        key(p, r, "S", on, skin().green);
        parts.push((Part::Solo, r));
    }
    if let Some(on) = s.mute {
        let r = if s.solo.is_some() { g.mute } else { both };
        key(p, r, "M", on, skin().amber);
        parts.push((Part::Mute, r));
    }
    parts
}

/// A pan in words, as a strip has it: `C`, `L30`, `R100`.
pub fn pan_text(pan: f32) -> String {
    let n = (pan.abs() * 100.0).round();
    match n {
        0.0 => "C".into(),
        n => format!("{}{n}", if pan < 0.0 { "L" } else { "R" }),
    }
}

/// A slot with nothing in it.
pub fn empty(p: &mut Pen, slot: usize) {
    p.text(StripAt::new(slot).number, "··", 11.0, false, skin().faint, Align::Centre);
}

/// The four boxes, with the mix's `name` large and faint behind the strips, to be seen from across the
/// room: drawn before the strips.
pub fn boxes(p: &mut Pen, name: &str) {
    for r in panels().into_iter().chain([MODULE]) {
        p.rrect(r, 3.0, skin().panel, skin().rule);
    }
    let n = name.chars().count();
    if n > 0 {
        let size = (AREA.w as f32 * 0.9 / n as f32 * 2.0).min(AREA.h as f32 * 0.4);
        let behind = Rect::new(AREA.x, AREA.y + TAB_H, AREA.w, AREA.h - TAB_H);
        p.text(behind, name, size, true, blend(skin().panel, skin().text, 0.07), Align::Centre);
    }
}

/// A mix's tab at `x` along the top, `on` for the one in sight: where it was drawn.
pub fn tab(p: &mut Pen, x: i32, label: &str, on: bool) -> Rect {
    let w = p.width(label, 10.0, true).ceil() as i32 + 20;
    let r = Rect::new(x, AREA.y, w, TAB_H);
    p.rrect(r, 3.0, skin().btn, skin().on_key(if on { skin().amber } else { skin().btn_edge }));
    p.text(r, label, 10.0, true, skin().on_key(if on { skin().amber } else { skin().text }), Align::Centre);
    r
}

/// The strip cursor: `slot`'s strip outlined in amber. Drawn after the strips.
pub fn outline(p: &mut Pen, slot: usize) {
    let d = p.v.rect(StripAt::new(slot).outline);
    let k = p.v.len(1.0);
    p.sf.frame(d, k, skin().amber);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_strips_are_in_their_boxes_and_apart() {
        for slot in 0..PER_PAGE {
            let (g, b) = (StripAt::new(slot), panels()[slot / 8]);
            for r in [g.outline, g.number, g.level, g.fader, g.groove, g.meter, g.name, g.pan, g.flip] {
                assert!(r.x >= b.x && r.right() <= b.right() && r.y >= b.y && r.bottom() <= b.bottom());
            }
            assert!(g.pan.right() <= g.flip.x && g.solo.right() < g.mute.x);
            assert!(g.meter.right() < g.groove.x && g.groove.right() < g.name.x);
            if slot % 8 > 0 {
                assert!(StripAt::new(slot - 1).outline.right() <= g.outline.x + 1);
            }
        }
        assert!(panels().iter().all(|b| b.bottom() <= AREA.bottom() && b.right() <= AREA.right()));
        assert_eq!((MODULE.right(), MODULE.bottom()), (AREA.right(), AREA.bottom()));
    }

    #[test]
    fn a_pan_in_words() {
        assert_eq!([-1.0, -0.3, 0.0, 0.004, 0.5].map(pan_text), ["L100", "L30", "C", "C", "R50"]);
    }
}
