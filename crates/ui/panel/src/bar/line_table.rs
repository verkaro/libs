//! [`Bar::line`]'s tests: the table it and the page's bar are both held to (`ui-page`'s
//! `testdata/bar-line.txt`, whose head says how it's written), and what a table can't say.

use super::*;
use crate::snapshot::keys_of;
use ui_paint::{Fonts, Image, View, dark};

/// A line of the table: its words, and what's in quotes after each.
fn read(line: &str) -> Vec<(&str, Vec<&str>)> {
    let mut out: Vec<(&str, Vec<&str>)> = vec![];
    for (i, piece) in line.split('"').enumerate() {
        if i % 2 == 1 {
            out.last_mut().expect("a word before what's in quotes").1.push(piece);
        } else {
            out.extend(piece.split_whitespace().map(|w| (w, vec![])));
        }
    }
    assert!(line.matches('"').count().is_multiple_of(2), "a quote left open: {line}");
    out
}

/// The options from their lines, those `deep` spaces in and under them.
fn options(lines: &mut std::iter::Peekable<std::slice::Iter<&str>>, deep: usize) -> Vec<Opt> {
    let mut out: Vec<Opt> = vec![];
    while let Some(line) = lines.peek() {
        let set = line.len() - line.trim_start().len();
        if set < deep {
            break;
        }
        if set > deep {
            out.last_mut().expect("a level under an option").level = options(lines, set);
            continue;
        }
        let line = lines.next().unwrap().trim();
        let (line, faint) = line.strip_suffix(" !").map_or((line, false), |l| (l, true));
        let (line, more) = line.split_once(" : ").unwrap_or((line, ""));
        let (name, writes) = line.split_once(" = ").unwrap_or((line, ""));
        out.push(Opt::new(name, name).writes(writes).more(more).faint(faint));
    }
    out
}

/// Presses `keys`, `{back}` being Shift+Tab: what came of them, every one taken.
fn press(b: &mut Bar, keys: &str) -> Vec<Act> {
    let mut acts = vec![];
    for (i, part) in keys.split("{back}").enumerate() {
        let mut ks = keys_of(part).unwrap();
        if i > 0 {
            let mut back = keys_of("{tab}").unwrap();
            back[0].mods.shift = true;
            ks.splice(0..0, back);
        }
        for k in ks {
            let t = b.key(&k);
            assert!(t.taken, "{keys}: {k:?} went on to the tool");
            acts.extend(t.act);
        }
    }
    acts
}

/// What's shown to click.
fn offers(l: &Lining) -> Vec<String> {
    let (_, _, all) = l.offered();
    all.iter().map(|o| o.name.clone()).chain(l.which.iter().cloned()).collect()
}

#[test]
fn the_line_does_as_the_table_says() {
    let table = concat!(env!("CARGO_MANIFEST_DIR"), "/../page/testdata/bar-line.txt");
    let table = std::fs::read_to_string(table).expect("ui-page's table");
    let lines: Vec<&str> =
        table.lines().filter(|l| !l.trim().is_empty() && !l.trim_start().starts_with('#')).collect();
    let first = lines.iter().position(|l| l.starts_with("case ")).unwrap();
    assert_eq!(lines[0], "options");
    let all = options(&mut lines[1..first].iter().peekable(), 0);
    let (mut b, mut case, mut held) = (Bar::new(), "", 0);
    for line in &lines[first..] {
        if let Some(name) = line.strip_prefix("case ") {
            case = name;
            b = Bar::new();
            b.line(all.clone(), "line");
            continue;
        }
        let at = format!("{case}: {line}");
        let said = read(line);
        let (what, with) = &said[0];
        let acts = match *what {
            "press" => press(&mut b, with[0]),
            "click" => {
                b.settled();
                let shown = match &b.s {
                    Some(Use::Line(l)) => offers(l),
                    _ => vec![],
                };
                let i = shown.iter().position(|n| n == with[0]);
                assert!(i.is_some() || b.is_waiting(), "{at}: not among {shown:?}");
                b.tap(&format!("bar:opt:{}", i.unwrap_or(0))).into_iter().collect()
            }
            "elsewhere" => {
                b.let_go();
                vec![]
            }
            "refuse" => {
                b.refuse(with[0]);
                assert!(matches!(&b.s, Some(Use::Line(l)) if l.wrong.as_deref() == Some(with[0])), "{at}");
                vec![]
            }
            "which" => {
                b.which(with[0], with[1..].iter().map(|s| s.to_string()).collect());
                vec![]
            }
            "ask" => {
                b.ask(with[0], with[1]);
                vec![]
            }
            _ => panic!("{at}: no such step"),
        };
        let has = |w: &str| said[1..].iter().find(|(k, _)| *k == w).map(|(_, v)| v);
        for (w, _) in &said[1..] {
            let known = ["line", "dim", "sent", "did", "offers", "hint", "at", "closed", "asks", "waits"];
            assert!(known.contains(w) || w.parse::<usize>().is_ok(), "{at}: {w}?");
        }
        let mut want = vec![];
        want.extend(has("sent").map(|v| Act::Typed { id: "line".into(), value: v[0].into() }));
        want.extend(has("did").map(|v| Act::Do(v[0].into())));
        assert_eq!(acts, want, "{at}");
        assert_eq!(!b.is_open(), has("closed").is_some(), "{at}");
        assert_eq!(matches!(b.s, Some(Use::Ask { .. })), has("asks").is_some(), "{at}");
        assert_eq!(b.is_waiting(), has("waits").is_some(), "{at}");
        if let Some(Use::Line(l)) = &b.s {
            let text = has("line").unwrap_or_else(|| panic!("{at}: the line isn't said"));
            assert_eq!(l.line.text(), text[0], "{at}");
            assert_eq!(l.ending(), has("dim").map_or("", |v| v[0]), "{at}: dim");
            if let Some(names) = has("offers") {
                assert_eq!(&offers(l), names, "{at}: offers");
            }
            if let Some(hint) = has("hint") {
                assert_eq!(l.hint(), hint[0], "{at}: hint");
            }
            if let Some(i) = said.iter().position(|(k, _)| *k == "at") {
                assert_eq!(l.line.caret().to_string(), said[i + 1].0, "{at}: the caret");
            }
        }
        held += 1;
    }
    assert_eq!(held, STEPS, "every step of the table");
}

/// How many steps the table has: changed with it, so none is passed over unread.
const STEPS: usize = 115;

fn some() -> Vec<Opt> {
    let tracks = vec![Opt::new("1 kick in", "").writes("1"), Opt::new("2 snare", "").writes("2")];
    vec![Opt::level("patch", vec![Opt::level("ad 3", tracks).writes("ad 3 >")]), Opt::new("undo", "")]
}

#[test]
fn options_that_come_late_keep_what_is_typed() {
    let mut b = Bar::new();
    b.line(vec![], "line");
    press(&mut b, "pat");
    b.options(some());
    assert!(matches!(&b.s, Some(Use::Line(l)) if l.line.text() == "pat" && l.ending() == "ch"));
    // Just come up under the pointer, a click isn't meant for them.
    press(&mut b, "{esc}");
    assert_eq!(b.tap("bar:opt:1"), None);
    b.options(some());
    assert_eq!(b.tap("bar:opt:1"), None);
    b.settled();
    assert!(b.tap("bar:opt:1").is_some());
    // Nothing for a bar in another use, or closed.
    b.choose(vec![Opt::new("play", "play")]);
    b.options(some());
    assert!(matches!(&b.s, Some(Use::Choose(c)) if c.level().len() == 1));
    b.close();
    b.options(some());
    assert!(!b.is_open());
}

#[test]
fn of_two_whole_names_the_longest() {
    let mut two = vec![Opt::new("ad", ""), Opt::level("ad 1", vec![Opt::new("kick", "")])];
    for _ in 0..2 {
        let mut b = Bar::new();
        b.line(two.clone(), "line");
        press(&mut b, "ad 1 ");
        assert!(matches!(&b.s, Some(Use::Line(l)) if offers(l) == ["kick"]));
        two.reverse();
    }
}

#[test]
fn an_answer_that_comes_after_esc_opens_nothing() {
    let mut b = Bar::new();
    b.line(some(), "line");
    press(&mut b, "undo{enter}{esc}");
    assert!(!b.is_open() && !b.is_waiting());
    b.refuse("too late");
    b.which("too late", vec!["undo".into()]);
    assert!(!b.is_open());
}

#[test]
fn a_held_enter_opens_a_level_and_doesnt_send_it() {
    let mut b = Bar::new();
    b.line(some(), "line");
    press(&mut b, "patch{enter}");
    let mut enter = keys_of("{enter}").unwrap()[0];
    enter.state = State::Repeat;
    assert_eq!(b.key(&enter), Took::taken());
    enter.state = State::Release;
    assert_eq!(b.key(&enter), Took::taken());
    assert!(!b.is_waiting());
}

#[test]
fn a_question_of_its_own_closes_as_it_did() {
    let mut b = Bar::new();
    // Asked while a line is being typed, not of it.
    b.line(some(), "line");
    press(&mut b, "pat");
    b.ask("JACK isn't running: start it?", "start");
    assert_eq!(press(&mut b, "y"), [Act::Do("start".into())]);
    assert!(!b.is_open());
    // One asked of a line can be clicked too, and waits.
    b.line(some(), "line");
    press(&mut b, "undo{enter}");
    b.ask("undo?", "7");
    assert_eq!(b.tap("bar:yes"), Some(Act::Do("7".into())));
    assert!(b.is_waiting());
}

/// The bar `w` wide: its pixels inside the edge, and what can be clicked.
fn drawn(b: &Bar, w: i32) -> Option<(Vec<u32>, Hits)> {
    let fs = Fonts::terminus(None).ok()?;
    let mut hits = Hits::new();
    let mut img = Image::new(w as usize, 26);
    let mut sf = img.surface();
    let mut p = Pen { sf: &mut sf, fonts: &fs, v: View::fit(w, 26, w as usize, 26) };
    b.draw(&mut p, &mut hits, Rect::new(0, 0, w, 26), "");
    let inside = img.px.chunks(w as usize).skip(4).take(18).flat_map(|row| row[4..w as usize - 4].to_vec());
    Some((inside.collect(), hits))
}

#[test]
fn drawn_with_what_is_offered_and_what_is_wrong() {
    let mut b = Bar::new();
    b.line(some(), "line");
    let Some((px, hits)) = drawn(&b, 900) else { return };
    assert!(px.contains(&dark::DIM));
    let ids = |h: &Hits| h.iter().map(|h| h.id.clone()).collect::<Vec<_>>();
    assert_eq!(ids(&hits), ["bar:opt:0", "bar:opt:1"]);

    press(&mut b, "pat");
    let (px, hits) = drawn(&b, 900).unwrap();
    assert!(px.contains(&dark::READOUT) && px.contains(&dark::DIM), "typed, and its ending");
    assert_eq!(hits.iter().count(), 0);

    press(&mut b, "{backspace}{backspace}{backspace}undo{enter}");
    let (px, hits) = drawn(&b, 900).unwrap();
    assert!(px.contains(&dark::FAINT) && hits.iter().count() == 0, "waiting, and nothing to click");

    b.refuse("nothing is staged");
    assert!(drawn(&b, 900).unwrap().0.contains(&dark::RED));

    b.which("which?", vec!["undo".into(), "patch ad 3 > 1".into()]);
    let (px, hits) = drawn(&b, 900).unwrap();
    assert!(px.contains(&dark::TEXT) && !px.contains(&dark::RED));
    assert_eq!(ids(&hits), ["bar:opt:0", "bar:opt:1"]);
}

#[test]
fn on_a_narrow_bar_the_end_of_the_line_and_what_is_wrong_both_show() {
    let mut b = Bar::new();
    b.line(some(), "line");
    press(&mut b, &format!("{}{{enter}}", "m".repeat(200)));
    b.refuse("no such command, and quite a lot more to say about it than there is room for");
    for w in [240, 400, 900] {
        let Some((px, hits)) = drawn(&b, w) else { return };
        // Along the bar, the line first and then what's wrong, up to its end and not past it.
        let row = w as usize - 8;
        let reach = |c: u32| {
            let on = |p: &(usize, &u32)| *p.1 == c;
            let xs: Vec<usize> = px.iter().enumerate().filter(on).map(|(i, _)| i % row).collect();
            (*xs.iter().min().unwrap(), *xs.iter().max().unwrap())
        };
        let (typed, red) = (reach(dark::READOUT), reach(dark::RED));
        assert!(typed.1 < red.0 && red.1 < row - 5, "{w}: {typed:?} {red:?}");
        assert!(hits.iter().all(|h| h.r.right() <= w));
    }
}
