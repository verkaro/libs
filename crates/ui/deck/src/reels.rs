//! 15ips's deck: eight tracks a page, laid out as a 1980s 8-track reel-to-reel (Warren,
//! 2026-12-27). The locator, the meters' window, the view with its small machine, and the control
//! panel under them.
//!
//! - **Rectangles:** [`At`] and [`StripAt::new`].
//! - **The machine:** [`plate`], with a [`Machine`]: how much tape has gone over, which way it goes,
//!   and its [`Turn`], which the caller keeps and moves with the counter.
//! - **The rest:** [`strip`], [`marks`], [`trim_knob`], [`scene_key`], [`lamp_key`], [`caption`] and
//!   [`foot`]. The keys, the counter, the boxes and the punch's points are blues2's:
//!   [`crate::key`], [`crate::counter`], [`crate::checkbox`], [`crate::point`].

use std::cell::RefCell;
use std::f32::consts::{PI, TAU};
use std::time::Instant;

use ui_paint::{Align, Pen, Rect, Rgb, Surface, hex, ladder, mix, skin};

use crate::column::{A0, MARK_LINE, MarkLine, SWEEP, Sign, TrimKnob, window};
use crate::strip::{Part, Strip};

/// Strips on a page.
pub const PER_PAGE: usize = 8;

const GLASS: Rgb = hex("#070708");
const FACE: Rgb = hex("#121214");
/// The mark at the counter, behind its line.
const HERE: Rgb = hex("#08303d");
const SCREW: Rgb = hex("#3d3d42");
const HUB: Rgb = hex("#141416");
const REEL: Rgb = hex("#232327");
const HEAD: Rgb = hex("#8f949b");
const PACK: Rgb = hex("#5a3622");
const PACK_OFF: Rgb = hex("#29292e");
const LAMP_DIM: Rgb = hex("#2c1905");
const SPIN: [Rgb; 3] = [hex("#fff1d0"), hex("#a8946c"), hex("#5a5040")];
const SPIN_OFF: Rgb = hex("#2c2c30");

/// Where the parts are, on the canvas [`crate::W`] × [`crate::H`]. All of them, whatever a tool draws
/// there.
pub struct At;

const fn r(x: i32, y: i32, w: i32, h: i32) -> Rect {
    Rect { x, y, w, h }
}

impl At {
    /// The machine's face, and the three windows in it.
    pub const PLATE: Rect = r(4, 2, 952, 296);
    pub const LOCATOR: Rect = r(14, 12, 238, 278);
    pub const METERS: Rect = r(260, 12, 454, 278);
    pub const VIEW: Rect = r(722, 12, 224, 278);

    pub const TAPE_TIME: Rect = r(24, 21, 120, 12);
    pub const COUNTER: Rect = r(24, 36, 218, 46);
    /// The line under the counter.
    pub const HEALTH: Rect = r(24, 87, 218, 12);
    pub const PUNCH_RULE: Rect = r(24, 113, 140, 12);
    pub const REHEARSE: Rect = r(172, 113, 70, 12);
    pub const PRE: Rect = r(24, 128, 50, 24);
    pub const PUNCH_IN: Rect = r(76, 127, 40, 26);
    pub const PUNCH: Rect = r(120, 128, 72, 24);
    pub const PUNCH_OUT: Rect = r(194, 127, 48, 26);
    pub const TRIM_RULE: Rect = r(24, 171, 60, 12);
    pub const TRIM_KNOB: Rect = r(26, 188, 60, 60);

    pub const TITLE: Rect = r(730, 20, 208, 12);
    pub const TAKE: Rect = r(730, 36, 208, 24);
    pub const FACE: Rect = r(728, 64, 212, 170);
    pub const SUPPLY: Rect = r(729, 70, 100, 100);
    pub const TAKE_UP: Rect = r(839, 70, 100, 100);
    pub const HEAD: Rect = r(818, 158, 32, 18);
    /// Under the head: TAPE LEFT, or what a tool has there.
    pub const UNDER_HEAD: Rect = r(738, 182, 192, 48);
    /// Three lines of 16.
    pub const STATUS: Rect = r(730, 238, 208, 48);

    /// The control panel.
    pub const PANEL: Rect = r(4, 302, 952, 212);
    pub const MEMORY_RULE: Rect = r(16, 309, 120, 12);
    pub const MARK: Rect = r(236, 306, 80, 14);
    pub const MARKS: Rect = r(16, 322, 300, 184);
    pub const SCENES_RULE: Rect = r(332, 309, 306, 12);
    pub const TALK_RULE: Rect = r(332, 351, 106, 12);
    pub const TALK: Rect = r(332, 364, 98, 24);
    pub const TALK_LEVEL: Rect = r(554, 358, 84, 30);
    pub const ARM_RULE: Rect = r(332, 393, 120, 12);
    pub const AUTO_INPUT: Rect = r(560, 393, 78, 12);
    pub const TRANSPORT_RULE: Rect = r(654, 309, 120, 12);
    pub const ROLL: Rect = r(874, 309, 70, 12);
    pub const SAFE: Rect = r(654, 430, 141, 28);
    pub const FIND: Rect = r(803, 430, 141, 28);
    /// PATCH's row, whole; [`At::half`] for two keys on it.
    pub const PATCH: Rect = r(654, 466, 290, 28);
    pub const FOOTER: Rect = r(4, 518, 952, 20);

    /// Scenes 1 to 5, then STORE.
    pub fn scene(i: usize) -> Rect {
        r(332 + i as i32 * 52, 322, 46, 24)
    }

    /// TALKBACK's lamps, four of them.
    pub fn talk_to(i: usize) -> Rect {
        r(443 + i as i32 * 26, 361, 20, 29)
    }

    /// ARM RECORD's three keys: the arms, the mutes, INVERT.
    pub fn arms(i: usize) -> Rect {
        r(332 + i as i32 * 104, 408, 98, 24)
    }

    /// The two rows under them, two keys to a row: REVERT, MIX, then PAGE, UTIL.
    pub fn low(row: usize, col: usize) -> Rect {
        r(332 + col as i32 * 156, 440 + row as i32 * 32, 150, 24)
    }

    /// STOP, PLAY, REC, then RTZ, REW, FF: a tape machine's order.
    pub fn transport(i: usize) -> Rect {
        let i = i as i32;
        r(654 + i % 3 * 99, 326 + i / 3 * 50, 92, 42)
    }

    /// PATCH's row as two keys.
    pub fn half(i: usize) -> Rect {
        r(654 + i as i32 * 149, 466, 141, 28)
    }
}

/// Where a strip's parts are.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StripAt {
    /// The whole strip: the cursor's outline.
    pub outline: Rect,
    pub number: Rect,
    pub ladder: Rect,
    /// The name, reading up.
    pub name: Rect,
    pub tape: Rect,
    pub arm: Rect,
    /// MUTE, or SOLO where there's no MUTE.
    pub mute: Rect,
}

impl StripAt {
    /// The strip in `slot`, 0 to [`PER_PAGE`] − 1.
    pub fn new(slot: usize) -> StripAt {
        let x = At::METERS.x + 3 + slot as i32 * 56;
        StripAt {
            outline: r(x + 1, 15, 54, 272),
            number: r(x, 20, 56, 12),
            ladder: r(x + 12, 38, 20, 216),
            name: r(x + 36, 38, 12, 216),
            tape: r(x + 8, 259, 40, 3),
            arm: r(x + 8, 264, 19, 20),
            mute: r(x + 29, 264, 19, 20),
        }
    }
}

// ---- The machine ----

/// Which way the tape goes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Way {
    #[default]
    Still,
    Back,
    On,
}

/// The small machine: how much of the tape is on the take-up reel, 0 to 1, which way it goes, and its
/// lamps.
#[derive(Clone, Copy, Debug)]
pub struct Machine<'a> {
    pub gone: f32,
    pub way: Way,
    pub turn: &'a Turn,
}

/// The lamps round each reel, and the most a second the quicker one's go, so a wind reads as fast
/// and never flickers.
const LAMPS: usize = 16;
const CAP: f32 = 20.0;
/// The lamps a second at which the lit lamp and each of its tail start to show, and are whole: none on
/// a still reel, one on a full reel in play (5.6), two by the time it's bare (12.8), and three in a
/// wind.
const SHOWS: [(f32, f32); 3] = [(0.5, 2.0), (7.0, 11.0), (12.0, 18.0)];
/// How long the speed is taken over, in seconds, so the tail neither flickers nor jumps.
const OVER: f32 = 0.3;
/// The rings the tape is drawn in, 3 apart; the hub it's wound on and the edge of a full reel; and
/// the tape's speed at play: a full reel turns 0.35 times a second and a bare hub 0.8, as a
/// 10½-inch reel's do against each other.
const PACKS: i32 = 8;
const HUB_R: f32 = 18.0;
const FULL_R: f32 = 41.0;
const TAPE: f32 = 0.35 * FULL_R;

/// Where each reel's lit lamp is, how fast it goes (in lamps a second) and which way it last went,
/// and the counter when it was last moved.
#[derive(Clone, Debug)]
pub struct Turn {
    phase: [f32; 2],
    speed: [f32; 2],
    dir: [f32; 2],
    at: Option<(u32, Instant)>,
}

impl Default for Turn {
    fn default() -> Turn {
        Turn { phase: [0.0; 2], speed: [0.0; 2], dir: [-1.0; 2], at: None }
    }
}

impl Turn {
    /// The counter at `pos` ms, `now`, with `gone` of the tape on the take-up reel: the lamps go
    /// anticlockwise as the tape plays, back on REW, each reel the quicker the less is on it. A
    /// wind past the cap slows both alike. Not `rolling`, the lamps go out at once: that's the
    /// transport's word, since a frame may come with the counter unmoved while the tape rolls.
    pub fn moved(&mut self, pos: u32, gone: f32, rolling: bool, now: Instant) {
        if let Some((was, then)) = self.at {
            let dt = now.saturating_duration_since(then).as_secs_f32();
            let cap = CAP * dt.min(0.25);
            let tape = (was as f32 - pos as f32) / 1000.0 * TAPE * LAMPS as f32;
            let steps = [1.0 - gone, gone].map(|share| tape / pack(share.clamp(0.0, 1.0)));
            let most = steps[0].abs().max(steps[1].abs());
            for (i, step) in steps.into_iter().enumerate() {
                let step = if most > cap { step * cap / most } else { step };
                if step != 0.0 {
                    self.dir[i] = step.signum();
                }
                self.phase[i] = (self.phase[i] + step).rem_euclid(LAMPS as f32);
                if dt > 0.0 {
                    let kept = (-dt / OVER).exp();
                    self.speed[i] = self.speed[i] * kept + step.abs() / dt * (1.0 - kept);
                }
            }
        }
        if !rolling {
            self.speed = [0.0; 2];
        }
        self.at = Some((pos, now));
    }

    /// How much of reel `i`'s lit lamp and of each of its tail shows, 0 to 1: the faster it turns,
    /// the more.
    fn shows(&self, i: usize) -> [f32; 3] {
        SHOWS.map(|(from, whole)| ((self.speed[i] - from) / (whole - from)).clamp(0.0, 1.0))
    }

    /// Reel `i`'s lit lamp and the two its tail is in, the lit one first.
    fn lit(&self, i: usize) -> [usize; 3] {
        let head = self.phase[i].round() as i32;
        [0, 1, 2].map(|k| (head - k * self.dir[i] as i32).rem_euclid(LAMPS as i32) as usize)
    }
}

/// The edge of the tape on a reel with this share of it: the tape's area is what's in proportion.
fn pack(share: f32) -> f32 {
    (HUB_R * HUB_R + (FULL_R * FULL_R - HUB_R * HUB_R) * share).sqrt()
}

/// Part of a ring, as `Surface::arc`, looking only where the part is: a lamp is a small piece of a
/// large ring, and there are six to move in every frame.
fn lamp(sf: &mut Surface, cx: f32, cy: f32, rad: f32, t: f32, k: usize, c: Rgb) {
    let mid = TAU * k as f32 / LAMPS as f32 - PI / 2.0;
    let half = 7.5_f32.to_radians();
    let (ux, uy) = (mid.cos(), mid.sin());
    let (px, py) = (cx + ux * (rad - t / 2.0), cy + uy * (rad - t / 2.0));
    let reach = rad * half.sin() + t + 1.0;
    for y in (py - reach).floor() as i32..=(py + reach).ceil() as i32 {
        for x in (px - reach).floor() as i32..=(px + reach).ceil() as i32 {
            let (dx, dy) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
            let d = dx.hypot(dy);
            if dx * ux + dy * uy < d * half.cos() {
                continue;
            }
            let a = (rad + 0.5 - d).clamp(0.0, 1.0).min((d - (rad - t) + 0.5).clamp(0.0, 1.0));
            if a > 0.0 {
                sf.put(x, y, c, a);
            }
        }
    }
}

/// A reel but for its lit lamps, as it was last drawn: it changes only when the edge of the tape has
/// moved a quarter of a pixel, and its discs are most of a frame's work.
struct Still {
    at: (Rect, i32),
    px: Vec<u32>,
}

thread_local! {
    static STILL: RefCell<[Option<Still>; 2]> = const { RefCell::new([None, None]) };
}

fn reel(p: &mut Pen, r: Rect, i: usize, share: f32, turn: &Turn) {
    let s = p.v.scale;
    // The tape's edge, in quarters of a pixel.
    let edge = (pack(share) * s * 4.0).round() as i32;
    let d = p.v.rect(r);
    let (cx, cy, rad) = (d.x as f32 + d.w as f32 / 2.0, d.y as f32 + d.h as f32 / 2.0, r.w as f32 / 2.0);
    // A pixel more all round, for the smoothed edge.
    let sq = Rect::new(d.x - 2, d.y - 2, d.w + 4, d.h + 4);
    let on_screen = sq.x >= 0 && sq.y >= 0 && sq.right() as usize <= p.sf.w && sq.bottom() as usize <= p.sf.h;
    let stride = p.sf.stride;
    let rows = (sq.y..sq.bottom()).map(|y| y as usize * stride + sq.x as usize);
    let w = sq.w as usize;
    let kept = on_screen
        && STILL.with_borrow(|all| match &all[i] {
            Some(k) if k.at == (sq, edge) => {
                for (from, at) in k.px.chunks(w).zip(rows.clone()) {
                    p.sf.px[at..at + w].copy_from_slice(from);
                }
                true
            }
            _ => false,
        });
    if !kept {
        p.sf.disc(cx, cy, rad * s, REEL);
        for k in 0..PACKS {
            // A ring is 2 wide and 1 from the next; the last goes to the tape's edge.
            let (from, tape) = ((HUB_R + 3.0 * k as f32) * s, edge as f32 / 4.0);
            p.sf.ring(cx, cy, from + 2.0 * s, 2.0 * s, PACK_OFF);
            let to = if tape >= from + 3.0 * s { from + 2.0 * s } else { tape };
            if to > from {
                p.sf.ring(cx, cy, to, to - from, PACK);
            }
        }
        p.sf.disc(cx, cy, 13.0 * s, HUB);
        p.sf.disc(cx, cy, 5.0 * s, HEAD);
        p.sf.ring(cx, cy, rad * s, 6.0 * s, HUB);
        for k in 0..LAMPS {
            lamp(p.sf, cx, cy, (rad - 1.0) * s, 4.0 * s, k, SPIN_OFF);
        }
        if on_screen {
            let px = rows.flat_map(|at| p.sf.px[at..at + w].to_vec()).collect();
            STILL.with_borrow_mut(|all| all[i] = Some(Still { at: (sq, edge), px }));
        }
    }
    for ((k, c), shows) in turn.lit(i).into_iter().zip(SPIN).zip(turn.shows(i)) {
        if shows > 0.0 {
            lamp(p.sf, cx, cy, (rad - 1.0) * s, 4.0 * s, k, mix(SPIN_OFF, c, shows));
        }
    }
}

/// The machine's face with its three windows and the small machine in the view, and the control panel
/// under them: drawn before what's on them.
pub fn plate(p: &mut Pen, m: Machine) {
    let s = p.v.scale;
    let r = At::PLATE;
    p.rrect(r, 6.0, skin().panel, skin().rule);
    for x in [r.x as f32 + 11.5, r.right() as f32 - 10.5] {
        for y in [r.y as f32 + 11.5, r.bottom() as f32 - 10.5] {
            let (x, y) = (p.v.x(x) as f32, p.v.y(y) as f32);
            p.sf.disc(x, y, 3.5 * s, SCREW);
        }
    }
    p.rrect(At::LOCATOR, 3.0, skin().column, skin().rule);
    p.rrect(At::METERS, 3.0, GLASS, skin().rule);
    p.rrect(At::VIEW, 3.0, GLASS, skin().rule);
    p.rrect(At::FACE, 8.0, FACE, FACE);
    let gone = m.gone.clamp(0.0, 1.0);
    reel(p, At::SUPPLY, 0, 1.0 - gone, m.turn);
    reel(p, At::TAKE_UP, 1, gone, m.turn);
    // After the reels: its corners are in their squares, whose kept pictures would cover its arrow.
    let h = At::HEAD;
    p.rrect(h, 4.0, HEAD, skin().rule);
    p.fill(Rect::new(h.x + h.w / 2 - 1, h.y, 2, h.h), HUB);
    way(p, h, m.way);
    p.rrect(At::PANEL, 3.0, skin().column, skin().rule);
}

/// Which way the tape goes, on the head: `◁` on its left half as it rewinds, `▷` on its right as it
/// goes on, and neither while it's still.
fn way(p: &mut Pen, h: Rect, way: Way) {
    let back = match way {
        Way::Still => return,
        Way::Back => true,
        Way::On => false,
    };
    // As high as it's wide, its point the way the tape goes, in the middle of its half.
    let s = p.v.scale;
    let n = (10.0 * s).round() as i32;
    let cx = h.x as f32 + h.w as f32 * if back { 0.25 } else { 0.75 };
    let (cx, cy) = (p.v.x(cx), p.v.y(h.y as f32 + h.h as f32 / 2.0));
    for i in 0..n {
        let x = if back { cx + n / 2 - 1 - i } else { cx - n / 2 + i };
        let half = (n - i) / 2;
        p.sf.fill(Rect::new(x, cy - half, 1, 2 * half), HUB);
    }
}

// ---- The strips ----

/// Draws `s` in `slot`, its parts given back as [`crate::strip`]'s are. It has room for the number, the
/// ladder, the name, the tape bar, ARM, and MUTE or else SOLO; the rest of a [`Strip`] isn't drawn.
pub fn strip(p: &mut Pen, slot: usize, s: &Strip) -> Vec<(Part, Rect)> {
    let g = StripAt::new(slot);
    let mut parts = vec![(Part::Body, g.outline)];
    let muted = s.mute == Some(true);
    let num = g.number;
    if s.clip {
        p.fill(Rect::new(num.x + 2, num.y - 1, num.w - 4, num.h + 2), skin().red);
    }
    let chip = s.chip && !s.clip;
    if chip {
        let w = (s.number.chars().count() as i32 * 7 + 8).min(num.w - 4);
        p.rrect(Rect::new(num.x + (num.w - w) / 2, num.y, w, num.h), 3.0, skin().amber, skin().amber);
    }
    let c = match () {
        _ if s.clip => skin().on_red,
        _ if chip => skin().bg,
        _ if muted => skin().faint,
        _ if s.in_bank => skin().amber,
        _ => skin().text,
    };
    p.text(num, s.number, 11.0, true, c, Align::Centre);
    parts.push((Part::Number, num));
    if let Some((lit, peak)) = s.meter {
        let lad = p.v.rect(g.ladder);
        let (gap, glow) = (p.v.len(2.0), p.v.len(2.0));
        ladder(p.sf, lad, lit, peak, &skin().leds(16), gap, glow);
        if muted {
            p.sf.shade(lad, GLASS, 0.6);
        }
        parts.push((Part::Meter, Rect::new(g.ladder.x - 4, g.ladder.y, g.ladder.w + 6, g.ladder.h)));
    }
    p.text_up(g.name, s.name, if muted { skin().faint } else { skin().dim });
    parts.push((Part::Name, Rect::new(g.name.x - 2, g.name.y, g.name.w + 6, g.name.h)));
    if let Some(rolling) = s.tape {
        p.fill(g.tape, if rolling { skin().red } else { skin().tape });
    }
    let key = |p: &mut Pen, r: Rect, word: &str, lit: Option<Rgb>, idle: Rgb, edge: Option<Rgb>| {
        let edge = lit.or(edge).unwrap_or(skin().btn_edge);
        p.rrect(r, 2.0, lit.unwrap_or(skin().btn), edge);
        p.text(r, word, 10.0, true, if lit.is_some() { skin().on_red } else { idle }, Align::Centre);
    };
    let idle = match () {
        _ if s.arm_off && !s.armed => skin().faint,
        _ if s.armed => skin().arm_text,
        _ => skin().arm_idle,
    };
    key(p, g.arm, "A", s.arm_lit.then_some(skin().red), idle, s.armed.then_some(skin().red));
    parts.push((Part::Arm, g.arm));
    if let Some(on) = s.mute {
        key(p, g.mute, "M", on.then_some(skin().amber), skin().arm_idle, None);
        parts.push((Part::Mute, g.mute));
    } else if let Some(solo) = s.solo {
        key(p, g.mute, solo.label, solo.on.then_some(skin().green), skin().arm_idle, None);
        parts.push((Part::Solo, g.mute));
    }
    parts
}

/// A slot with no track.
pub fn empty(p: &mut Pen, slot: usize) {
    p.text(StripAt::new(slot).number, "··", 11.0, false, skin().faint, Align::Centre);
}

/// The strip cursor: `slot`'s strip outlined in amber. Drawn after the strips.
pub fn outline(p: &mut Pen, slot: usize) {
    let d = p.v.rect(StripAt::new(slot).outline);
    let k = p.v.len(1.0);
    p.sf.frame(d, k, skin().amber);
}

// ---- The control panel ----

/// A part's name on the machine's panel: words alone, with no line.
pub fn caption(p: &mut Pen, r: Rect, words: &str) {
    p.text(r, words, 9.0, true, skin().faint, Align::Left);
}

/// The marks' list in its well, [`At::MARKS`], as [`crate::marks`] has it: a display in the counter's
/// colour. The lines drawn, by their place in `lines`, and where.
pub fn marks(p: &mut Pen, lines: &[MarkLine], about: usize, none: &str, off: bool) -> Vec<(usize, Rect)> {
    p.rrect(At::MARKS, 2.0, skin().well, skin().rule);
    let ml = Rect::new(24, 327, 284, 174);
    let shown = window(lines, about, (ml.h / MARK_LINE) as usize);
    if let Some(row) = shown.none {
        let at = Rect::new(ml.x + 4, ml.y + row as i32 * MARK_LINE, ml.w - 8, MARK_LINE);
        p.text(at, none, 11.0, false, skin().faint, Align::Centre);
    }
    let mut drawn = Vec::new();
    for &(i, row) in &shown.rows {
        let line = &lines[i];
        let r = Rect::new(ml.x, ml.y + row as i32 * MARK_LINE, ml.w, MARK_LINE);
        let on = matches!(line.sign, Some(Sign::Here | Sign::Trimming));
        if on {
            p.fill(Rect::new(r.x, r.y + 1, r.w, r.h - 2), HERE);
        }
        let sign = match line.sign {
            Some(Sign::Trimming) => "T",
            Some(Sign::Bound) => p.first_of(&["→", ">"]),
            Some(Sign::Here) => p.first_of(&["▶", "►", ">"]),
            None => " ",
        };
        let c = match line.sign {
            _ if off && !on => skin().dim,
            Some(_) => skin().readout,
            None => skin().text,
        };
        let words = format!("{sign} {}  {}  {}", line.number, line.at, line.note);
        p.text(Rect::new(r.x + 4, r.y, r.w - 8, r.h), &words, 11.0, on, c, Align::Left);
        drawn.push((i, r));
    }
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

/// TRIM's knob in [`At::TRIM_KNOB`], larger than blues2's, its words beside it.
pub fn trim_knob(p: &mut Pen, k: TrimKnob) {
    let r = At::TRIM_KNOB;
    let (cx, cy, rad) = (r.x as f32 + r.w as f32 / 2.0, r.y as f32 + r.h as f32 / 2.0, 22.0);
    crate::column::trim_dial(p, (cx, cy, rad), k);
    let (x0, y0, w) = (cx as i32 - rad as i32, cy as i32, rad as i32 * 2);
    let c = skin().on_key(if k.on { skin().amber } else { skin().text });
    p.text(Rect::new(x0, y0 - 9, w, 14), &k.step_ms.to_string(), 12.0, true, c, Align::Centre);
    p.text(Rect::new(x0, y0 + 4, w, 10), "ms", 8.0, false, skin().on_key(skin().dim), Align::Centre);
    let x = r.right() + 10;
    p.text(Rect::new(x, y0 - 14, 90, 12), &format!("LEVEL {}", k.level), 9.0, true, skin().dim, Align::Left);
    let hear = format!("HEAR {} s", k.hear_ms as f32 / 1000.0);
    p.text(Rect::new(x, y0 + 2, 90, 12), &hear, 9.0, false, skin().faint, Align::Left);
}

/// The level at (x, y) on the knob, as [`crate::trim_level_at`] has it. `None` off it.
pub fn trim_level_at(x: f32, y: f32) -> Option<usize> {
    crate::column::trim_detent(At::TRIM_KNOB, x, y, 36.0)
}

/// TALKBACK's level, a knob with its words at its right; `on`, its arc in red.
pub fn level_knob(p: &mut Pen, pos: f32, words: &str, on: bool) {
    let r = At::TALK_LEVEL;
    let s = p.v.scale;
    let (cx, cy) = (p.v.x(r.x as f32 + 15.0) as f32, p.v.y(r.y as f32 + 15.0) as f32);
    let rad = 12.0 * s;
    p.text(Rect::new(r.x + 32, r.y + 9, r.w - 32, 12), words, 9.0, true, skin().dim, Align::Centre);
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

/// A talkback's lamp in `r`, the name of where it goes under it: `lit`, amber, or red while talking.
pub fn talk_lamp(p: &mut Pen, r: Rect, name: &str, lit: bool, talking: bool) {
    let s = p.v.scale;
    let (cx, cy) = (p.v.x(r.x as f32 + r.w as f32 / 2.0) as f32, p.v.y(r.y as f32 + 10.0) as f32);
    let c = match (lit, talking) {
        (true, true) => skin().red,
        (true, false) => skin().amber,
        _ => skin().rule,
    };
    p.sf.disc(cx, cy, 6.0 * s, c);
    if !lit {
        p.sf.disc(cx, cy, 5.0 * s, skin().well);
    }
    let c = if lit { skin().text } else { skin().faint };
    p.text(Rect::new(r.x, r.bottom() - 11, r.w, 10), name, 8.0, true, c, Align::Centre);
}

/// How a scene's key looks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Scene {
    /// It holds a scene.
    pub stored: bool,
    /// The one last stored or recalled.
    pub last: bool,
    /// Something it holds has been moved since.
    pub moved: bool,
}

/// A scene's square key.
pub fn scene_key(p: &mut Pen, r: Rect, label: &str, s: Scene) {
    let k = skin();
    let on = s.last && !s.moved;
    let edge = if s.last { k.amber } else { k.rule };
    let fill = match () {
        _ if on => k.amber,
        _ if s.stored => k.dim,
        _ => k.well,
    };
    p.rrect(r, 2.0, edge, edge);
    p.fill(r.inset(if s.last && s.moved { 2 } else { 1 }), fill);
    p.text(r, label, 11.0, true, if on || s.stored { k.bg } else { k.faint }, Align::Centre);
}

/// A key with a lamp in it that says a state always, as SAFE's: amber while it's `on`.
pub fn lamp_key(p: &mut Pen, r: Rect, label: &str, on: bool) {
    p.rrect(r, 3.0, skin().btn, skin().btn_edge);
    let s = p.v.scale;
    let (x, y) = (p.v.x(r.x as f32 + 17.0) as f32, p.v.y(r.y as f32 + r.h as f32 / 2.0) as f32);
    p.sf.disc(x, y, 5.0 * s, skin().rule);
    p.sf.disc(x, y, 4.0 * s, if on { skin().amber } else { LAMP_DIM });
    p.text(r, label, 12.0, true, skin().text, Align::Centre);
}

/// The foot's glass, and where its words go.
pub fn foot(p: &mut Pen) -> Rect {
    let r = At::FOOTER;
    p.rrect(r, 3.0, GLASS, skin().rule);
    Rect::new(r.x + 6, r.y, r.w - 10, r.h)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// The tape's area is what's in proportion: with half of it gone the two reels are alike.
    #[test]
    fn the_tape_goes_from_reel_to_reel() {
        assert_eq!((pack(0.0), pack(1.0)), (HUB_R, FULL_R));
        assert!((pack(0.5).powi(2) * 2.0 - HUB_R.powi(2) - FULL_R.powi(2)).abs() < 0.01);
    }

    /// Anticlockwise in play, clockwise on REW, the reel with less on it the faster; a wind or a jump
    /// no faster than the cap, the two still in proportion; still while the counter is.
    #[test]
    fn the_reels_turn_with_the_tape() {
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let mut t = Turn::default();
        t.moved(5000, 0.0, true, at(0));
        t.moved(5000, 0.0, true, at(100));
        assert_eq!((t.phase, t.lit(0)), ([0.0, 0.0], [0, 1, 2]));
        // A tenth of a second at play: 0.35 turns a second full, 0.8 bare.
        t.moved(5100, 0.0, true, at(200));
        assert!((t.phase[0] - (16.0 - 0.56)).abs() < 1e-3 && (t.phase[1] - (16.0 - 1.2756)).abs() < 1e-3);
        let was = t.phase;
        t.moved(4100, 0.0, true, at(300));
        assert_eq!(t.dir, [1.0, 1.0]);
        assert!((t.phase[1] - (was[1] + 2.0).rem_euclid(16.0)).abs() < 1e-3, "20 a second at most");
        let slower = 2.0 * HUB_R / FULL_R;
        assert!((t.phase[0] - (was[0] + slower).rem_euclid(16.0)).abs() < 1e-3, "in proportion");
    }

    /// A still reel is dark, a full one in play has a lamp and no tail, a wind the whole tail; a stop
    /// puts them out at once.
    #[test]
    fn the_lamps_go_by_the_speed() {
        let t0 = Instant::now();
        let after = |rate: u32, gone: f32| {
            let mut t = Turn::default();
            for k in 0..=60u32 {
                t.moved(1000 + k * 33 * rate, gone, true, t0 + Duration::from_millis(u64::from(k) * 33));
            }
            t
        };
        assert_eq!(after(0, 0.5).shows(0), [0.0; 3]);
        assert_eq!(after(1, 0.0).shows(0), [1.0, 0.0, 0.0]);
        assert_eq!(after(30, 0.5).shows(0), [1.0; 3]);
        let mut t = after(30, 0.5);
        t.moved(900_000, 0.5, false, t0 + Duration::from_millis(61 * 33));
        assert_eq!([t.shows(0), t.shows(1)], [[0.0; 3]; 2]);
    }

    /// The parts keep to the canvas and off each other.
    #[test]
    fn nothing_overlaps() {
        let mut all = vec![At::PRE, At::PUNCH_IN, At::PUNCH, At::PUNCH_OUT, At::COUNTER, At::HEALTH];
        all.extend([At::TRIM_KNOB, At::TITLE, At::TAKE, At::STATUS, At::MARK, At::MARKS, At::TALK]);
        all.extend([At::TALK_LEVEL, At::SAFE, At::FIND, At::PATCH, At::ROLL, At::AUTO_INPUT, At::REHEARSE]);
        all.extend((0..6).flat_map(|i| [At::scene(i), At::transport(i)]));
        all.extend((0..3).map(At::arms));
        all.extend((0..4).map(|i| At::low(i / 2, i % 2)));
        all.extend((0..4).map(At::talk_to));
        for (i, a) in all.iter().enumerate() {
            assert!(a.x >= 0 && a.y >= 0 && a.right() <= crate::W && a.bottom() <= crate::H, "{a:?}");
            for b in &all[i + 1..] {
                let apart = a.right() <= b.x || b.right() <= a.x || a.bottom() <= b.y || b.bottom() <= a.y;
                assert!(apart, "{a:?} and {b:?}");
            }
        }
        for slot in 0..PER_PAGE {
            let g = StripAt::new(slot);
            assert!(g.outline.x >= At::METERS.x && g.outline.right() <= At::METERS.right());
        }
    }
}
