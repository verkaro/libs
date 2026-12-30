//! Drawn in three skins, with Terminus from the machine: a test that needs it says so and passes
//! where it isn't installed. `UI_DECK_SHOTS=DIR` writes each picture there, to be looked at.

use std::path::Path;
use std::sync::Mutex;

use ui_paint::{Fonts, Image, Pen, Rgb, Skin, View, set_skin, skin};

use super::*;

/// The skin is the program's, so the tests that set it take turns.
static SKIN: Mutex<()> = Mutex::new(());

fn fonts() -> Option<Fonts> {
    match Fonts::terminus(None) {
        Ok(f) => Some(f),
        Err(e) => {
            eprintln!("skipped, no Terminus: {e}");
            None
        }
    }
}

fn drawn(fonts: &Fonts, f: impl FnOnce(&mut Pen)) -> Image {
    drawn_at(fonts, 1, f)
}

fn drawn_at(fonts: &Fonts, by: usize, f: impl FnOnce(&mut Pen)) -> Image {
    let mut img = Image::new(W as usize * by, H as usize * by);
    let v = View::fit(W, H, img.w, img.h);
    let mut sf = img.surface();
    sf.clear(skin().bg);
    f(&mut Pen { sf: &mut sf, fonts, v });
    img
}

fn count(img: &Image, r: Rect, c: Rgb) -> usize {
    (r.y..r.bottom())
        .flat_map(|y| (r.x..r.right()).map(move |x| (x, y)))
        .filter(|&(x, y)| img.px[y as usize * img.w + x as usize] == c)
        .count()
}

fn dexters<'a>(sends: &'a [Send<'a>]) -> Strip<'a> {
    Strip {
        name: "Kick",
        number: "01",
        tape: Some(false),
        in_bank: true,
        heard: Some(Heard::In),
        meter: Some((9, 11)),
        sends,
        in_hand: Some(0),
        level: Some(sends[0]),
        pan: Some(-0.4),
        route: Some(("In 1", false)),
        under: "Mic 1",
        armed: true,
        arm_lit: true,
        mute: Some(false),
        solo: Some(Solo { label: "SOLO", on: false }),
        ..Strip::default()
    }
}

/// The whole deck: Dexter's strips in the first bank, vkro's in the second.
fn deck(p: &mut Pen) {
    boxes(p);
    let four = [("CR", -8.9), ("A1", 0.0), ("A2", 3.0), ("A3", -80.0)].map(|(label, db)| Send {
        label,
        db,
        ..Send::default()
    });
    for slot in 0..7 {
        let mut s = dexters(&four);
        s.mute = Some(slot == 2);
        s.solo = Some(Solo { label: "SOLO", on: slot == 3 });
        s.clip = slot == 4;
        s.chip = slot == 5;
        strip(p, slot, &s);
    }
    empty(p, 7);
    let one = [Send { label: "TAPE", db: -6.0, ..Send::default() }];
    for slot in 8..16 {
        let s = Strip {
            name: "Dialogue",
            number: "09",
            heard: Some(Heard::Tape),
            meter: Some((slot, 0)),
            sends: &one,
            level: Some(one[0]),
            pan: Some(0.3),
            route: Some(("ADAT 1", slot == 9)),
            arm_off: slot == 10,
            solo: Some(Solo { label: "SOLO·HERE", on: slot == 11 }),
            ..Strip::default()
        };
        strip(p, slot, &s);
    }
    outline(p, 9);

    p.rrect(Column::BOX, 3.0, skin().column, skin().rule);
    key(p, Column::TOP, "TAKE 002", Key::default());
    counter(p, Column::COUNTER, "00:01:20.0");
    for (i, k) in ["RTZ", "REW", "FF", "STOP", "PLAY", "REC"].into_iter().enumerate() {
        let lit = (k == "REC").then_some(skin().red);
        key(p, Column::transport(i), k, Key { lit, off: k == "FF", ..Key::default() });
    }
    level_knob(p, Column::TALK_LEVEL, 0.6, "-12.0", false);
    for (i, t) in ["MARKS", "PUNCH", "SETUP"].into_iter().enumerate() {
        tab(p, Column::tab(i), t, i == 1);
    }
    trim_knob(p, Column::TRIM_KNOB, TrimKnob { level: 4, step_ms: 30, hear_ms: 350, on: true });
    checkbox(p, Column::REHEARSE, "rehearse", true, skin().column);
    point(p, Column::PUNCH_IN, "IN", "002", true);
    key(p, Column::PUNCH, "PUNCH", Key { word: Some(skin().red), edge: Some(skin().red), ..Key::default() });
    point(p, Column::PUNCH_OUT, "OUT", "END", false);
}

#[test]
fn it_draws_in_every_skin() {
    let Some(fonts) = fonts() else { return };
    let _turn = SKIN.lock().unwrap_or_else(|e| e.into_inner());
    let was = skin();
    for s in Skin::ALL {
        set_skin(s);
        let img = drawn(&fonts, deck);
        if let Some(dir) = std::env::var_os("UI_DECK_SHOTS") {
            let path = Path::new(&dir).join(format!("deck-{}.png", s.name));
            // On a full screen, where every word has its room.
            ui_paint::write_png(&path, &drawn_at(&fonts, 2, deck).surface()).unwrap();
        }
        // REC, an armed track's ARM, a mute, a solo, the cursor's edge and the clip, in the skin's own.
        assert!(count(&img, Column::transport(5), s.red) > 1500, "{}", s.name);
        assert!(count(&img, StripAt::new(0).arm, s.red) > 200, "{}", s.name);
        assert!(count(&img, StripAt::new(2).mute, s.amber) > 200, "{}", s.name);
        assert!(count(&img, StripAt::new(3).solo, s.green) > 200, "{}", s.name);
        assert!(count(&img, StripAt::new(4).number, s.red) > 50, "{}", s.name);
        let o = StripAt::new(9).outline;
        assert_eq!(count(&img, Rect::new(o.x, o.y, o.w, 1), s.amber), o.w as usize, "{}", s.name);
        assert!(count(&img, StripAt::new(8).tape, s.tape) == 0, "{}: no tape asked for", s.name);
    }
    set_skin(was);
}

#[test]
fn a_strip_has_the_parts_it_was_given() {
    let Some(fonts) = fonts() else { return };
    let _turn = SKIN.lock().unwrap_or_else(|e| e.into_inner());
    let one = [Send { label: "TAPE", db: 0.0, ..Send::default() }];
    let four = [one[0]; 4];
    let two = [one[0], Send::default()];
    let mut parts = Vec::new();
    drawn(&fonts, |p| {
        parts.push(strip(p, 0, &dexters(&four)));
        parts.push(strip(
            p,
            1,
            &Strip { sends: &one, solo: Some(Solo { label: "SOLO·HERE", on: false }), ..Strip::default() },
        ));
        parts.push(strip(p, 2, &Strip::default()));
        parts.push(strip(p, 3, &Strip { sends: &two, ..Strip::default() }));
    });
    let has = |k: usize, w: Part| parts[k].iter().find(|(p, _)| *p == w).map(|(_, r)| *r);
    assert!([Part::Send(3), Part::Mute, Part::Pan, Part::Meter].iter().all(|&w| has(0, w).is_some()));
    assert_eq!(has(0, Part::Solo), Some(StripAt::new(0).solo));
    assert!(has(1, Part::Send(0)).is_some() && has(1, Part::Send(1)).is_none());
    assert!(has(3, Part::Send(0)).is_some() && has(3, Part::Send(1)).is_none(), "no mix there");
    // With no MUTE, SOLO has its room too.
    let g = StripAt::new(1);
    assert_eq!(has(1, Part::Mute), None);
    assert_eq!(has(1, Part::Solo), Some(Rect::new(g.mute.x, g.mute.y, 58, 21)));
    assert_eq!(
        parts[2].iter().map(|(p, _)| *p).collect::<Vec<_>>(),
        [Part::Body, Part::Name, Part::Number, Part::Arm]
    );
}

#[test]
fn every_part_is_in_its_strip_and_no_strip_on_another() {
    for slot in 0..STRIPS {
        let g = StripAt::new(slot);
        let bank = banks()[slot / PER_BANK];
        assert!(bank.contains(g.outline), "{slot}");
        let all = [g.name, g.tape, g.number, g.heard, g.level, g.ladder, g.route, g.pan, g.arm, g.solo];
        assert!(all.iter().chain(&g.sends).all(|r| g.outline.contains(*r)), "{slot}");
        if slot % PER_BANK > 0 {
            assert!(StripAt::new(slot - 1).outline.right() < g.outline.x, "{slot}");
        }
    }
    let foot = Column::low(1, 2);
    assert!(Column::BOX.contains(foot) && Column::BOX.contains(Column::transport(5)));
    assert!(Column::tab(0).y > Column::TALK.bottom());
    assert!(Column::low(0, 0).y > Column::PUNCH.bottom());
}

#[test]
fn the_marks_list_keeps_its_ends_and_the_one_it_is_about() {
    let Some(fonts) = fonts() else { return };
    let _turn = SKIN.lock().unwrap_or_else(|e| e.into_inner());
    let line = |number: &str, pinned| MarkLine { number: number.into(), pinned, ..MarkLine::default() };
    let mut lines = vec![line("TOP", true)];
    lines.extend((1..=20).map(|i| line(&format!("{i:03}"), false)));
    lines.push(line("END", true));
    let shown = |about, lines: &[MarkLine]| {
        let mut v = Vec::new();
        drawn(&fonts, |p| v = marks(p, Column::BODY, lines, about, "no marks", false));
        assert!(v.iter().all(|(_, r)| Column::BODY.contains(*r)));
        v.into_iter().map(|(i, _)| i).collect::<Vec<_>>()
    };
    assert_eq!(shown(0, &lines), [0, 1, 2, 3, 4, 21]);
    assert_eq!(shown(10, &lines), [0, 8, 9, 10, 11, 21]);
    assert_eq!(shown(21, &lines), [0, 17, 18, 19, 20, 21]);
    let two = [line("TOP", true), line("END", true)];
    assert_eq!(shown(0, &two), [0, 1]);
    assert_eq!(shown(0, &[]), Vec::<usize>::new());
}

#[test]
fn trims_knob_reads_a_click() {
    let r = Column::TRIM_KNOB;
    let (cx, cy) = (r.x as f32 + 22.0, r.y as f32 + 22.0);
    // Its left foot is 0, the top between 4 and 5, its right foot 9; off it, nothing.
    assert_eq!(trim_level_at(r, cx - 10.0, cy + 10.0), Some(0));
    assert_eq!(trim_level_at(r, cx - 2.0, cy - 14.0), Some(4));
    assert_eq!(trim_level_at(r, cx + 2.0, cy - 14.0), Some(5));
    assert_eq!(trim_level_at(r, cx + 10.0, cy + 10.0), Some(9));
    assert_eq!(trim_level_at(r, cx + 1.0, cy + 14.0), Some(9));
    assert_eq!(trim_level_at(r, cx + 40.0, cy), None);
}

#[test]
fn the_faders_travel_goes_there_and_back() {
    assert_eq!(fader_pos(-90.0), 0.0);
    assert_eq!(fader_pos(0.0), 0.8);
    assert_eq!(fader_pos(9.0), 1.0);
    for db in [-65.0, -40.0, -20.0, -6.0, 3.0] {
        assert!((fader_db(fader_pos(db)) - db).abs() < 1e-3, "{db}");
    }
    let words = [-80.0, -8.9, -0.01, 0.0, 3.0].map(db_text);
    assert_eq!(words, ["OFF", "-8.9", "0.0", "0.0", "+3.0"]);
}

/// 15ips's deck: every part, a wind going.
fn reel_deck(p: &mut Pen) {
    use reels::At;
    let mut turn = reels::Turn::default();
    let t0 = std::time::Instant::now();
    for k in 0..40u32 {
        let now = t0 + std::time::Duration::from_millis(u64::from(k) * 33);
        turn.moved(60_000 + k * 33 * 6, 0.3, true, now);
    }
    reels::plate(p, reels::Machine { gone: 0.3, way: reels::Way::On, turn: &turn });
    reels::caption(p, At::TAPE_TIME, "TAPE TIME");
    counter(p, At::COUNTER, "00:01:20.0");
    for (r, words) in [(At::PUNCH_RULE, "AUTO-PUNCH"), (At::TRIM_RULE, "TRIM"), (At::MEMORY_RULE, "MEMORY")] {
        reels::caption(p, r, words);
    }
    checkbox(p, At::REHEARSE, "rehearse", true, skin().column);
    key(p, At::PRE, "5s", Key::default());
    point(p, At::PUNCH_IN, "IN", "002", true);
    key(p, At::PUNCH, "PUNCH", Key::default());
    point(p, At::PUNCH_OUT, "OUT", "END", true);
    reels::trim_knob(p, TrimKnob { level: 4, step_ms: 30, hear_ms: 350, on: true });
    for slot in 0..7 {
        let s = Strip {
            name: "Lead Vox",
            number: "01",
            meter: Some((slot * 2, slot * 2 + 1)),
            clip: slot == 4,
            chip: slot == 5,
            tape: Some(slot == 0),
            armed: slot < 2,
            arm_lit: slot == 0,
            mute: (slot != 6).then_some(slot == 2),
            solo: Some(Solo { label: "S", on: slot == 6 }),
            ..Strip::default()
        };
        reels::strip(p, slot, &s);
    }
    reels::empty(p, 7);
    reels::outline(p, 5);
    key(p, At::TAKE, "TAKE 002", Key::default());
    let mark = |n: u32| MarkLine {
        number: format!("{n:03}"),
        at: "00:00:10.0".into(),
        note: "Chorus, the second one".into(),
        sign: (n == 3).then_some(Sign::Here),
        pinned: false,
    };
    let lines: Vec<MarkLine> = (1..=20).map(mark).collect();
    reels::marks(p, &lines, 2, "no marks", false);
    for i in 0..6 {
        let s = reels::Scene { stored: i < 3, last: i == 1 || i == 2, moved: i == 2 };
        reels::scene_key(p, At::scene(i), &(i + 1).to_string(), s);
        key(p, At::transport(i), "PLAY", Key::default());
    }
    key(p, At::TALK, "TALK", Key::default());
    for i in 0..4 {
        reels::talk_lamp(p, At::talk_to(i), "A1", i == 1, i == 1);
    }
    reels::level_knob(p, 0.6, "-12 dB", false);
    reels::lamp_key(p, At::SAFE, "SAFE", true);
    key(p, At::FIND, "FIND", Key::default());
    key(p, At::half(0), "PATCH", Key::default());
    key(p, At::half(1), "STATIONS", Key::default());
    reels::foot(p);
}

/// MIX: a page of strips and the column's frame.
fn mix_page(p: &mut Pen) {
    mix::boxes(p, "MIX A·B");
    let r = mix::tab(p, mix::AREA.x, "TAPE", true);
    mix::tab(p, r.right() + 4, "MIX A·B", false);
    for slot in 0..23 {
        let s = mix::Strip {
            number: "01",
            name: "Lead Vox",
            live: slot == 1,
            db: [0.0, 6.0, -80.0, -12.5][slot % 4],
            pan: (slot % 5 != 4).then_some(-0.4),
            side: (slot % 5 == 4).then_some("LEFT"),
            meter: Some((slot % 16, slot % 16 + 1)),
            tape: (slot < 8).then_some(slot == 0),
            flipped: Some(slot == 3),
            solo: Some(slot == 4),
            mute: (slot < 16).then_some(slot == 5),
            ..mix::Strip::default()
        };
        mix::strip(p, slot, &s);
    }
    mix::empty(p, 23);
    mix::outline(p, 6);
}

#[test]
fn the_reels_and_the_mix_draw_in_every_skin() {
    let Some(fonts) = fonts() else { return };
    let _turn = SKIN.lock().unwrap_or_else(|e| e.into_inner());
    let was = skin();
    for s in Skin::ALL {
        set_skin(s);
        let img = drawn(&fonts, reel_deck);
        // An armed and lit ARM, a mute, a solo with no MUTE, the clip and the cursor's edge.
        assert!(count(&img, reels::StripAt::new(0).arm, s.red) > 200, "{}", s.name);
        assert!(count(&img, reels::StripAt::new(2).mute, s.amber) > 200, "{}", s.name);
        assert!(count(&img, reels::StripAt::new(6).mute, s.green) > 200, "{}", s.name);
        assert!(count(&img, reels::StripAt::new(4).number, s.red) > 50, "{}", s.name);
        let o = reels::StripAt::new(5).outline;
        assert_eq!(count(&img, Rect::new(o.x, o.y, o.w, 1), s.amber), o.w as usize, "{}", s.name);
        let mixed = drawn(&fonts, mix_page);
        assert!(count(&mixed, mix::StripAt::new(4).solo, s.green) > 100, "{}", s.name);
        assert!(count(&mixed, mix::StripAt::new(5).mute, s.amber) > 100, "{}", s.name);
        if let Some(dir) = std::env::var_os("UI_DECK_SHOTS") {
            for (name, f) in [("reels", reel_deck as fn(&mut Pen)), ("mix", mix_page)] {
                let path = Path::new(&dir).join(format!("{name}-{}.png", s.name));
                ui_paint::write_png(&path, &drawn_at(&fonts, 2, f).surface()).unwrap();
            }
        }
    }
    set_skin(was);
}

/// The kept picture of a reel is drawn again where the tape has moved, and nowhere else.
#[test]
fn a_reel_kept_is_the_reel_drawn() {
    let Some(fonts) = fonts() else { return };
    let _turn = SKIN.lock().unwrap_or_else(|e| e.into_inner());
    let turn = reels::Turn::default();
    let at = |gone: f32| {
        drawn(&fonts, |p| reels::plate(p, reels::Machine { gone, way: reels::Way::Still, turn: &turn })).px
    };
    let first = at(0.2);
    assert!(first == at(0.2), "the second from the kept picture");
    assert!(first != at(0.8));
    assert!(first == at(0.2));
}

#[test]
fn a_mix_strip_has_the_parts_it_was_given() {
    let Some(fonts) = fonts() else { return };
    let _turn = SKIN.lock().unwrap_or_else(|e| e.into_inner());
    let mut parts = Vec::new();
    drawn(&fonts, |p| {
        parts.push(mix::strip(p, 0, &mix::Strip { solo: Some(false), pan: Some(0.0), ..Default::default() }));
        parts.push(mix::strip(p, 1, &mix::Strip { side: Some("LEFT"), ..Default::default() }));
    });
    let has = |k: usize, w: mix::Part| parts[k].iter().find(|(p, _)| *p == w).map(|(_, r)| *r);
    let g = mix::StripAt::new(0);
    assert_eq!(has(0, mix::Part::Solo).map(|r| r.right()), Some(g.mute.right()), "MUTE's room too");
    assert!(has(0, mix::Part::Pan).is_some() && has(0, mix::Part::Mute).is_none());
    assert!(has(1, mix::Part::Fader).is_some() && has(1, mix::Part::Pan).is_none());
}
