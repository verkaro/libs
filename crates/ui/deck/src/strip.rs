//! One strip: the name and tape bar, the number, IN or TAPE and a level, the ladder, the sends, a
//! route, a pan, and its keys.

use std::f32::consts::PI;

use ui_paint::{Align, Pen, Rect, Rgb, ladder, skin};

use crate::{PER_BANK, SEND_ROWS, StripAt, banks, db_text, fader_pos};

/// What's heard of a track.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Heard {
    In,
    Tape,
}

/// A send's row, a faint dot when it has no name (a place with no mix): its lamp, lit while it's above off (it's no switch), its name, and a short fader.
#[derive(Clone, Copy, Debug, Default)]
pub struct Send<'a> {
    pub label: &'a str,
    pub db: f32,
    /// Not to be moved now: HELD in the fader's place.
    pub held: bool,
    /// Its knob under a hand.
    pub dragging: bool,
}

/// SOLO's key: its words, and whether it's lit. With no MUTE it has MUTE's room too.
#[derive(Clone, Copy, Debug)]
pub struct Solo<'a> {
    pub label: &'a str,
    pub on: bool,
}

/// A strip's values. `None`, or an empty list, leaves the part out.
#[derive(Clone, Copy, Debug, Default)]
pub struct Strip<'a> {
    pub name: &'a str,
    pub number: &'a str,
    /// The tape bar: `Some(true)` in red, `Some(false)` in the tape's colour.
    pub tape: Option<bool>,
    /// A clip held: the number on red.
    pub clip: bool,
    /// The number on an amber chip.
    pub chip: bool,
    /// In the bank the digit keys are on: its number in amber.
    pub in_bank: bool,
    pub heard: Option<Heard>,
    /// The ladder: LEDs lit of 16, and the held peak's (0: none).
    pub meter: Option<(usize, usize)>,
    pub sends: &'a [Send<'a>],
    /// The send in hand, where there's more than one: its row marked. With one, none is.
    pub in_hand: Option<usize>,
    /// The send in hand's level in words, and the pan: −1 to 1.
    pub level: Option<Send<'a>>,
    pub pan: Option<f32>,
    /// Where the track's sound comes from, amber when it's out of the usual, and a line under it.
    pub route: Option<(&'a str, bool)>,
    pub under: &'a str,
    pub armed: bool,
    /// ARM's lamp, lit now: it may blink while armed.
    pub arm_lit: bool,
    /// ARM can't be pressed now.
    pub arm_off: bool,
    pub mute: Option<bool>,
    pub solo: Option<Solo<'a>>,
}

/// A part of a strip, as drawn: where a click on it lands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// The strip, and nothing of it to press.
    Body,
    Name,
    Number,
    Meter,
    /// A send, by its place.
    Send(usize),
    Pan,
    Arm,
    Mute,
    Solo,
}

/// A send's fader in its row: from the row's left, and how wide. A long name takes from its left.
const SLIDER: (i32, i32) = (31, 37);

/// Draws `s` in `slot`: its parts, the later on top. [`boxes`] is drawn first, once.
pub fn strip(p: &mut Pen, slot: usize, s: &Strip) -> Vec<(Part, Rect)> {
    let g = StripAt::new(slot);
    let mut parts = vec![(Part::Body, g.outline)];
    let muted = s.mute == Some(true);
    // The name, low in its box to clear a plate over the bank, and the tape bar.
    let low = Rect::new(g.name.x, g.name.y + 2, g.name.w, g.name.h);
    p.text(low, s.name, 12.0, true, if muted { skin().faint } else { skin().text }, Align::Centre);
    parts.push((Part::Name, g.name));
    if let Some(rolling) = s.tape {
        p.fill(g.tape, if rolling { skin().red } else { skin().tape });
    }

    let num = g.number;
    if s.clip {
        p.fill(num, skin().red);
    }
    let chip = s.chip && !s.clip;
    if chip {
        let w = (s.number.chars().count() as i32 * 7 + 8).min(num.w + 6);
        let r = Rect::new(num.x + (num.w - w) / 2, num.y, w, num.h);
        p.rrect(r, 3.0, skin().amber, skin().amber);
    }
    let nc = match () {
        _ if s.clip => skin().on_red,
        _ if chip => skin().bg,
        _ if muted => skin().faint,
        _ if s.in_bank => skin().amber,
        _ => skin().text,
    };
    p.text(num, s.number, 10.0, true, nc, Align::Centre);
    if muted {
        let w = p.width(s.number, 10.0, true).ceil() as i32 + 2;
        p.fill(Rect::new(num.x + (num.w - w) / 2, num.y + num.h / 2, w, 1), skin().dim);
    }
    parts.push((Part::Number, Rect::new(num.x - 3, num.y - 1, num.w + 3, num.h + 2)));
    if let Some(h) = s.heard {
        let (word, c) = match h {
            Heard::In => ("IN", skin().arm_text),
            Heard::Tape => ("TAPE", skin().dim),
        };
        p.text(g.heard, word, 9.0, true, c, Align::Left);
    }
    if let Some(l) = s.level {
        let (word, c) = match l.db {
            _ if l.held => ("HELD".to_string(), skin().amber),
            db if db <= -80.0 => (db_text(db), skin().faint),
            db if db > 0.04 => (db_text(db), skin().amber),
            db => (db_text(db), skin().text),
        };
        p.text(g.level, &word, 10.0, true, c, Align::Right);
    }
    if let Some((lit, peak)) = s.meter {
        let lad = p.v.rect(g.ladder);
        let (gap, glow) = (p.v.len(2.0), p.v.len(2.0));
        ladder(p.sf, lad, lit, peak, &skin().leds(16), gap, glow);
        if muted {
            p.sf.shade(lad, skin().panel, 0.6);
        }
        parts.push((Part::Meter, Rect::new(g.ladder.x - 4, g.ladder.y, g.ladder.w + 6, g.ladder.h)));
    }

    for (k, (send, r)) in s.sends.iter().zip(g.sends).enumerate().take(SEND_ROWS) {
        if s.in_hand == Some(k) {
            p.rrect(Rect::new(r.x, r.y, r.w, r.h - 1), 3.0, skin().well, skin().tape);
        }
        if send.label.is_empty() {
            p.text(Rect::new(r.x + 14, r.y, 10, r.h), "·", 9.0, false, skin().faint, Align::Left);
            continue;
        }
        send_row(p, r, send);
        parts.push((Part::Send(k), r));
    }
    if let Some((from, amber)) = s.route {
        p.text(g.route, from, 10.0, false, if amber { skin().amber } else { skin().dim }, Align::Left);
    }
    if !s.under.is_empty() {
        p.text(g.under, s.under, 9.0, false, skin().dim, Align::Left);
    }
    if let Some(pan) = s.pan {
        pan_dial(p, g.pan, pan);
        parts.push((Part::Pan, Rect::new(g.pan.x - 8, g.pan.y - 4, g.pan.w + 12, g.pan.h + 6)));
    }

    let idle = match () {
        _ if s.arm_off && !s.armed => skin().faint,
        _ if s.armed => skin().arm_text,
        _ => skin().arm_idle,
    };
    let lit = s.arm_lit.then_some(skin().red);
    strip_key(p, g.arm, "ARM", lit, idle, s.armed.then_some(skin().red));
    parts.push((Part::Arm, g.arm));
    if let Some(on) = s.mute {
        strip_key(p, g.mute, "MUTE", on.then_some(skin().amber), skin().arm_idle, None);
        parts.push((Part::Mute, g.mute));
    }
    if let Some(solo) = s.solo {
        let r = match s.mute {
            Some(_) => g.solo,
            None => Rect::new(g.mute.x, g.mute.y, g.solo.right() - g.mute.x, g.mute.h),
        };
        strip_key(p, r, solo.label, solo.on.then_some(skin().green), skin().arm_idle, None);
        parts.push((Part::Solo, r));
    }
    parts
}

/// A slot with no track.
pub fn empty(p: &mut Pen, slot: usize) {
    let g = StripAt::new(slot);
    let r = Rect::new(g.outline.x, g.name.y, g.outline.w, g.name.h);
    p.text(r, "··", 11.0, false, skin().faint, Align::Centre);
}

/// The banks' boxes, and the lines between their strips: drawn before the strips.
pub fn boxes(p: &mut Pen) {
    for b in banks() {
        p.rrect(b, 3.0, skin().panel, skin().rule);
        p.fill(Rect::new(b.x + 1, b.y + 1, b.w - 2, 21), skin().well);
    }
    for slot in (0..crate::STRIPS).filter(|s| !s.is_multiple_of(PER_BANK)) {
        let o = StripAt::new(slot).outline;
        p.fill(Rect::new(o.x - 1, o.y + 4, 1, o.h - 6), skin().rule);
    }
}

/// The strip cursor: `slot`'s strip outlined in amber. Drawn after the strips.
pub fn outline(p: &mut Pen, slot: usize) {
    let d = p.v.rect(StripAt::new(slot).outline);
    let k = p.v.len(1.0);
    p.sf.frame(d, k, skin().amber);
}

fn send_row(p: &mut Pen, r: Rect, send: &Send) {
    let on = send.db > -80.0 && !send.held;
    let cy = r.y as f32 + r.h as f32 / 2.0;
    let s = p.v.scale;
    let lamp = if on { skin().amber } else { skin().lamp_off };
    p.sf.disc(p.v.x(r.x as f32 + 7.0) as f32, p.v.y(cy) as f32, 3.5 * s, lamp);
    let lc = if on { skin().text } else { skin().dim };
    // Two letters have 16; a longer name what it needs, from the fader's left.
    let words = (p.width(send.label, 9.0, true).ceil() as i32 + 1).max(16);
    p.text(Rect::new(r.x + 14, r.y, words, r.h), send.label, 9.0, true, lc, Align::Left);
    let from = SLIDER.0.max(14 + words + 2);
    let (x0, w) = (r.x + from, SLIDER.0 + SLIDER.1 - from);
    let mid = r.y + r.h / 2;
    if send.held {
        p.text(Rect::new(x0, r.y, w, r.h), "HELD", 9.0, true, skin().amber, Align::Centre);
        return;
    }
    let px = x0 as f32 + 3.0 + (w - 6) as f32 * fader_pos(send.db);
    p.fill(Rect::new(x0, mid - 1, w, 2), skin().rule);
    if on {
        p.fill(Rect::new(x0, mid - 1, (px - x0 as f32).round() as i32, 2), skin().dim);
    }
    let knob = match () {
        _ if send.dragging => skin().amber,
        _ if on => skin().text,
        _ => skin().faint,
    };
    p.sf.disc(p.v.x(px) as f32, p.v.y(cy) as f32, 3.5 * s, knob);
}

/// A wedge from the top to where the pan is.
fn pan_dial(p: &mut Pen, q: Rect, pan: f32) {
    let s = p.v.scale;
    let (cx, cy) = (p.v.x(q.x as f32 + q.w as f32 / 2.0) as f32, p.v.y(q.y as f32 + q.h as f32 / 2.0) as f32);
    let rad = (q.w.min(q.h) as f32 / 2.0 - 1.0) * s;
    let top = -PI / 2.0;
    let a = top + pan.clamp(-1.0, 1.0) * 0.75 * PI;
    p.sf.disc(cx, cy, rad, skin().btn);
    if pan.abs() >= 0.005 {
        p.sf.arc(cx, cy, rad, rad, (top.min(a), top.max(a)), skin().green);
    }
    p.sf.line(cx, cy, cx + a.cos() * rad, cy + a.sin() * rad, 1.5 * s, skin().on_key(skin().text));
}

/// ARM, MUTE or SOLO: lit, else a key with its word in `idle`.
fn strip_key(p: &mut Pen, r: Rect, label: &str, lit: Option<Rgb>, idle: Rgb, edge: Option<Rgb>) {
    let edge = lit.unwrap_or_else(|| skin().on_key(edge.unwrap_or(skin().btn_edge)));
    p.rrect(r, 3.0, lit.unwrap_or(skin().btn), edge);
    let c = if lit.is_some() { skin().on_red } else { skin().on_key(idle) };
    p.text(r, label, 9.0, true, c, Align::Centre);
}
