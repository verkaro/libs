//! Every part a panel is made of, drawn once to a PNG, for whoever changes one to look at:
//!
//! ```sh
//! cargo run -p ui-panel --example parts -- /tmp/parts.png [1920x1080] [seventies]
//! ```
//!
//! The last names the skin (`dark` by default). `tests/skin.rs` draws the same in 70s.
//!
//! A picture proves the drawing, not a screen.

use ui_keys::common::{Declared, KEYS};
use ui_paint::{
    Align, Cell, Column, Dial, Disc, Field, FieldState, Fonts, Hits, Image, KeyLook, List, ListLook, Marker,
    Pen, Prose, ProseBlock, ProseLook, ProseSpan, Rect, Scale, Skin, Surface, View, Wave, Whole, Window,
    knob_pos, set_skin, skin, write_png,
};
use ui_panel::bar::{Bar, Opt};
use ui_panel::keys::keys_over;
use ui_panel::sheet::{Line, Lists, Picker, Word};
use ui_panel::snapshot::keys_of;

fn main() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let path = args.next().ok_or("parts PNG [WxH] [skin]")?;
    let size = args.next().unwrap_or("1400x2350".into());
    let (w, h) = size.split_once('x').ok_or("the size is WxH")?;
    let (w, h): (usize, usize) = (w.parse().map_err(|_| "W")?, h.parse().map_err(|_| "H")?);
    if let Some(name) = args.next() {
        set_skin(Skin::named(&name).ok_or("the skin is dark or seventies")?);
    }
    let fonts = Fonts::terminus(None).map_err(|e| e.to_string())?;
    let mut img = Image::new(w, h);
    let mut sf = img.surface();
    draw(&mut sf, &fonts, std::env::var_os("PARTS_KEYS").is_some())?;
    write_png(std::path::Path::new(&path), &sf).map_err(|e| e.to_string())?;
    println!("{path} ({w}×{h}, {})", skin().name);
    Ok(())
}

/// A sound of six seconds with a quiet stretch in it: the lowest and highest sample of each of
/// `columns` columns from `from` to `to`, in ms, 0 where there's no sound.
fn pictured(from: f64, to: f64, columns: usize) -> (Vec<f32>, Vec<f32>) {
    let at = |t: f64| -> f32 {
        if !(0.0..6000.0).contains(&t) {
            return 0.0;
        }
        let wobble = 0.55 + 0.45 * ((t as u64 * 7919) % 97) as f32 / 97.0;
        // Four hits, each dying away, and nearly nothing from 2.6 s to 3.1 s.
        let since = [3_100.0, 1_900.0, 700.0, 100.0].iter().find(|s| t >= **s).map_or(t, |s| t - s);
        let level = if (2_600.0..3_100.0).contains(&t) { 0.002 } else { 0.9 * (-since / 260.0).exp() as f32 };
        wobble * level.max(0.002)
    };
    let width = (to - from) / columns as f64;
    let hi: Vec<f32> = (0..columns)
        .map(|k| (0..8).map(|j| at(from + (k as f64 + j as f64 / 8.0) * width)).fold(0.0, f32::max))
        .collect();
    (hi.iter().map(|v| -v).collect(), hi)
}

fn windows(pen: &mut Pen) {
    let (lo, hi) = pictured(0.0, 6000.0, 2000);
    let whole = Whole { lo: &lo, hi: &hi, from: 0.0, to: 6000.0 };
    let db = Scale::Db { floor: -72.0 };
    // Where the mark is, the step its digits set, how it's drawn, and the name.
    let four = [
        (3_100.0, 30.0, Scale::Linear, "AT A MARK"),
        (60.0, 10.0, Scale::Linear, "AT THE START"),
        (5_950.0, 30.0, db, "AT THE END, dB"),
        (6_300.0, 15.0, db, "PAST THE END, dB"),
    ];
    for (k, (mark, step, scale, name)) in four.into_iter().enumerate() {
        let (x, y) = (10 + 695 * (k as i32 % 2), 1346 + 206 * (k as i32 / 2));
        pen.rule(Rect::new(x + 10, y, 665, 16), name);
        let win = Window::open(mark, step);
        let (lo, hi) = pictured(win.from, win.to, 700);
        let markers = [Marker { at: mark, label: "MARK", color: skin().amber }];
        let wave = Wave {
            lo: &lo,
            hi: &hi,
            from: win.from,
            to: win.to,
            unit: "ms",
            scale,
            curve: &[],
            markers: &markers,
        };
        pen.wave_with_whole(Rect::new(x, y + 20, 685, 176), &wave, &whole);
    }
}

fn prose(pen: &mut Pen, hits: &mut Hits) {
    let say = |s: &str| ProseSpan::plain(s);
    let blocks = [
        ProseBlock::heading(vec![say("Too hot")]),
        ProseBlock::para(vec![
            say("Turn down the "),
            say("first").strong(),
            say(" gain in the chain, the one nearest the microphone: usually the preamp. "),
            say("Turning down anything later only makes a clipped signal quieter."),
        ]),
        ProseBlock::item("1.", vec![say("Ask the actor for the loudest line of the scene.")]),
        ProseBlock::item("2.", vec![say("Clear the clip lamps with "), ProseSpan::key("c"), say(".")])
            .tight(),
        ProseBlock::terms(vec![
            (vec![ProseSpan::key("Ctrl Alt F3")], vec![say("a console of your own")]),
            (vec![say("headroom")], vec![say("what's left above the loudest line before the ceiling")]),
        ]),
        ProseBlock::code(
            "git -C library pull\ngrr check library   # says every fault, with its line and column",
        ),
        ProseBlock::item("a", vec![say("-12 dBFS")]).colored(skin().green).id("answer:0"),
        ProseBlock::item("b", vec![say("0 dBFS")]).colored(skin().red).tight().id("answer:1"),
        ProseBlock::para(vec![say("A sample that wants to be louder is cut flat.")])
            .indent(24)
            .tight()
            .colored(skin().dim),
    ];
    let look = ProseLook { size: 16.0, line_h: 20 };
    for (r, end) in [(Rect::new(20, 1770, 600, 400), false), (Rect::new(660, 1770, 360, 300), true)] {
        pen.fill(r.inset(-8), skin().panel);
        let set = Prose::set(pen.fonts, pen.v.scale, &blocks, r.w, &look);
        set.draw(pen, r, if end { usize::MAX } else { 0 }, Some(&mut *hits));
    }
}

/// Every part, in the thread's skin, on a 1400 × 2350 canvas fitted to `sf`; the keys over them
/// with `keys`.
pub fn draw(sf: &mut Surface, fonts: &Fonts, keys: bool) -> Result<(), String> {
    sf.clear(skin().page);
    let v = View::fit(1400, 2350, sf.w, sf.h);
    let mut pen = Pen { sf, fonts, v };
    let mut hits = Hits::new();
    pen.fill(Rect::new(0, 0, 1400, 2350), skin().bg);

    // A list, the hand on it.
    pen.fill(Rect::new(10, 10, 560, 400), skin().panel);
    pen.rule(Rect::new(20, 14, 540, 16), "LIBRARY");
    let cols = [
        Column { head: "NAME", w: 0, align: Align::Left },
        Column { head: "KIND", w: 90, align: Align::Left },
        Column { head: "RT", w: 50, align: Align::Right },
        Column { head: "LEN", w: 50, align: Align::Right },
        Column { head: "", w: 14, align: Align::Centre },
    ];
    let look = ListLook { row_h: 20, size: 12.0, empty: "nothing found" };
    let area = Rect::new(10, 34, 560, 370);
    let mut list = List::default();
    list.keep(9, 60, List::rows(area, &look, &cols));
    let row = |i: usize| {
        vec![
            Cell::new(format!("room {i:02}, the stairwell behind the old hall")),
            Cell::colored("stairwell", skin().dim),
            Cell::new(format!("{:.2}", 0.2 + i as f32 * 0.07)),
            Cell::colored(format!("{:.1}", 0.5 + i as f32 * 0.1), skin().dim),
            if i % 4 == 1 { Cell::colored("•", skin().amber) } else { Cell::default() },
        ]
    };
    list.draw(&mut pen, area, &look, &cols, 60, Some(9), true, row, Some((&mut hits, "row")));

    // A form: plain, empty, under the cursor, waiting, being typed in.
    pen.fill(Rect::new(580, 10, 400, 190), skin().panel);
    pen.rule(Rect::new(590, 14, 380, 16), "WHAT'S SAID");
    let field = |label, value, waiting, state| Field {
        label,
        value,
        hint: "not said",
        waiting,
        state,
        label_w: 80,
        size: 12.0,
    };
    let fields = [
        field("NAME", "oak hall, from the gallery", false, FieldState::Plain),
        field("PLACE", "", false, FieldState::Plain),
        field("KIND", "hall", false, FieldState::Cursor),
        field("SIZE", "large", true, FieldState::Plain),
        field("NOTES", "the doors were open, and it ra", false, FieldState::Typing { caret: 30 }),
    ];
    for (i, f) in fields.iter().enumerate() {
        pen.field(Rect::new(590, 38 + 30 * i as i32, 380, 24), f);
    }

    // Keys: plain, lit, not for now.
    hits.section("ROOM");
    pen.key(&mut hits, Rect::new(990, 14, 90, 26), "KEEP", "keep", KeyLook::default());
    pen.key(
        &mut hits,
        Rect::new(1090, 14, 90, 26),
        "PLAY",
        "play",
        KeyLook { lit: Some(skin().green), ..KeyLook::default() },
    );
    pen.key(
        &mut hits,
        Rect::new(1190, 14, 90, 26),
        "EXPORT",
        "export",
        KeyLook { faint: true, ..KeyLook::default() },
    );
    hits.section("");
    pen.key(
        &mut hits,
        Rect::new(1290, 14, 90, 26),
        "? KEYS",
        "keys",
        KeyLook { name: Some("keys"), ..KeyLook::default() },
    );

    // Dials, a mix's gain (−80 to +12) with 0 dB marked: off and silent, a quiet signal, a full
    // one under the hand, a caution, a clip latched, a line on the interface's knob, and one
    // being typed in. The last two have no meter, so no ring.
    let zero = Some(knob_pos(Some(0.0), -80.0, 12.0));
    let dial = |label, value, db: Option<f64>, ring| Dial {
        label,
        value,
        pos: knob_pos(db, -80.0, 12.0),
        mark: zero,
        ring,
        ..Dial::default()
    };
    let dials = [
        dial("ADAT 3", "OFF", None, Some(Disc::Off)),
        dial("ANALOGUE 1", "-20.0", Some(-20.0), Some(Disc::Signal(0.4))),
        Dial { cursor: true, ..dial("PCM 1", "0.0", Some(0.0), Some(Disc::Signal(1.0))) },
        dial("ANALOGUE 2", "+4.0", Some(4.0), Some(Disc::Caution)),
        dial("S/PDIF 1", "+12.0", Some(12.0), Some(Disc::Clip)),
        Dial { held: true, ..dial("MONITOR L", "-12.0", Some(-12.0), None) },
        Dial { typing: Some("-6.5"), ..dial("MIX A", "-3.0", Some(-3.0), None) },
        Dial { inner: Some(Disc::Caution), ..dial("PCM 2", "+6.0", Some(6.0), Some(Disc::Signal(0.8))) },
    ];
    hits.section("MIX A");
    for (i, d) in dials.iter().enumerate() {
        pen.dial(&mut hits, Rect::new(994 + 50 * i as i32, 52, 48, 100), d, &format!("dial{i}"));
    }
    hits.section("");

    // A waveform, straight and in dB, of a click and a fall from it.
    let n = 1200;
    let hi: Vec<f32> = (0..n)
        .map(|k| {
            let t = k as f32 / n as f32;
            let wobble = 0.6 + 0.4 * ((k * 7919) % 97) as f32 / 97.0;
            if k < 6 { 1.0 } else { wobble * 10f32.powf(-3.2 * t) * if k < 150 { 0.5 } else { 1.0 } }
        })
        .collect();
    let lo: Vec<f32> = hi.iter().map(|v| -v * 0.9).collect();
    let curve: Vec<Option<f32>> =
        (0..n).map(|k| (k >= 6).then(|| -64.0 * (k - 6) as f32 / n as f32)).collect();
    let markers = [
        Marker { at: 3.0, label: "ONSET", color: skin().green },
        Marker { at: 75.0, label: "TAIL", color: skin().amber },
    ];
    let wave = Wave {
        lo: &lo,
        hi: &hi,
        from: 0.0,
        to: 600.0,
        unit: "ms",
        scale: Scale::Linear,
        curve: &curve,
        markers: &markers,
    };
    pen.wave(Rect::new(580, 210, 810, 190), &wave);
    pen.wave(Rect::new(10, 420, 1380, 240), &Wave { scale: Scale::Db { floor: -90.0 }, ..wave });

    // A window to place a mark by, over the strip of the whole sound: on a mark, at the start,
    // at the end (each running past it), and wholly past the end, in dB.
    windows(&mut pen);

    // The bar, each way it's used, and closed.
    let options = Bar::screen(&hits, vec![Opt::new("quit", "quit")]);
    let mut bars: [Bar; 6] = std::array::from_fn(|_| Bar::new());
    bars[1].ask("discard room 09? it isn't confirmed", "discard");
    bars[2].offer("mark 7", 'i', "note", "note");
    bars[3].type_in("search", "kind:hall rt:>1", 0, "search");
    bars[4].choose(options.clone());
    bars[5].choose(options);
    for k in keys_of("room{enter}ex{enter}").map_err(|e| e.to_string())? {
        bars[5].key(&k);
    }
    for (i, bar) in bars.iter().enumerate() {
        bar.draw(
            &mut pen,
            &mut hits,
            Rect::new(10, 670 + 31 * i as i32, 1380, 26),
            "?  the keys     :  what this screen does",
        );
    }

    // A whole line, along the bottom: nothing typed, one ending that fits, words of one's own to
    // come, refused, and which of several, with Tab on the second.
    let track = |n: &str, name: &str| Opt::level(name, vec![Opt::new("off", "")]).writes(n).more("dB");
    let words = vec![
        Opt::new("patch", "").faint(true),
        Opt::level("level", vec![track("1", "1 kick in"), track("5", "5 lead vox")]),
        Opt::new("rearm", ""),
        Opt::new("remute", ""),
    ];
    let typed = ["", "lev", "level 5 ", "take 9{enter}", "level vox -6{enter}"];
    let mut lines: [Bar; 5] = std::array::from_fn(|_| Bar::new());
    for (bar, keys) in lines.iter_mut().zip(typed) {
        bar.line(words.clone(), "line");
        for k in keys_of(keys).map_err(|e| e.to_string())? {
            bar.key(&k);
        }
    }
    lines[3].refuse("no take 9");
    lines[4].which("vox matches several", vec!["level lead vox -6".into(), "level vox dbl -6".into()]);
    for k in keys_of("{tab}{tab}").map_err(|e| e.to_string())? {
        lines[4].key(&k);
    }
    for (i, bar) in lines.iter().enumerate() {
        bar.draw(&mut pen, &mut hits, Rect::new(10, 2190 + 31 * i as i32, 1380, 26), "");
    }

    // The sheet: a source picked, one destination fed, a line staged to a speaker.
    let word = |id: &str, label: &str, small: &str, fed: bool, staged: bool| Word {
        id: id.into(),
        label: label.into(),
        small: small.into(),
        fed,
        staged,
    };
    let from = [
        word("0", "out_L/R", "scape", false, false),
        word("1", "out_1/2", "brr", false, false),
        word("2", "a very long name for a port, longer than its row", "x", false, false),
    ];
    let to =
        [word("0", "playback_1/2", "system", true, false), word("1", "playback_3/4", "system", false, true)];
    let staged = [
        Line { words: "scape out_L/R TO playback_3/4".into(), warn: true },
        Line { words: "brr out_1/2 CUT playback_1/2".into(), warn: false },
    ];
    let lists = Lists {
        title: "PATCH",
        from_kinds: &["PROGRAMS", "INPUTS"],
        to_kinds: &["OUTPUTS", "PROGRAMS"],
        from: &from,
        to: &to,
        staged: &staged,
        pairs: true,
        can_undo: false,
    };
    let mut picker = Picker::new(false, false);
    picker.tap("sheet:from:0", &lists);
    picker.key("]", &lists);
    picker.key("]", &lists);
    picker.key("j", &lists);
    pen.fill(Rect::new(10, 866, 1380, 470), skin().panel);
    picker.draw(&mut pen, &mut hits, Rect::new(236, 876, 928, 456), &lists);

    // Prose: from its top in a wide measure, and scrolled to its end in a narrow one.
    prose(&mut pen, &mut hits);

    if keys {
        let list: Vec<Declared> = KEYS
            .iter()
            .map(|(k, m)| Declared {
                key: k.to_string(),
                does: m.to_string(),
                screen: "everywhere".into(),
                ..Declared::default()
            })
            .collect();
        keys_over(&mut pen, &list, &["everywhere"], Rect::new(200, 120, 1000, 560));
    }
    Ok(())
}
