//! `?`: a tool's keys, over the screen (`../STYLE.md`, "Keys"). The panel's half of
//! `kitKeysOver` in `page-kit.js`, drawn from the same list the page draws from, the tool's
//! `keys.json`, which is what keeps that list honest: a key left out shows as help that's
//! missing.

use ui_keys::common::{Declared, shown};
use ui_paint::{Align, Pen, Rect, skin};

/// The keys in `list` for the screens named, in that order, in the box `r`, the rest of the
/// canvas shaded. Up to three columns, fewer in a narrow box, a screen's name over its keys.
/// What a key does takes more lines than one if all still fits, and is cut short if not. The
/// panel closes it: Esc, `?` or a click is the usual way.
pub fn keys_over(pen: &mut Pen, list: &[Declared], screens: &[&str], r: Rect) {
    let area = pen.v.area();
    pen.sf.shade(area, skin().page, 0.6);
    pen.rrect(r, 6.0, skin().overlay, skin().rule);
    let head = Rect::new(r.x + 16, r.y + 10, r.w - 32, 20);
    pen.text(head, "THE KEYS", 13.0, true, skin().text, Align::Left);
    pen.text(head, "Esc or ? closes", 10.0, false, skin().faint, Align::Right);
    let cols = ((r.w - 32) / 160).clamp(1, 3);
    let col = (r.w - 32) / cols;
    const LINE: i32 = 18;
    let top = r.y + 42;
    let (mut x, mut y) = (r.x + 16, top);
    // The keys' column: as wide as the widest key shown ("Alt+Tab"), never under 44 or over half.
    let widest = list
        .iter()
        .filter(|d| screens.contains(&d.screen.as_str()))
        .map(|d| pen.width(shown(&d.key), 11.0, true).ceil() as i32)
        .max()
        .unwrap_or(0);
    let kw = widest.clamp(44, (col / 2).max(44));
    let room = col - kw - 12;
    let does = |d: &Declared| match d.note.is_empty() {
        true => d.does.clone(),
        false => format!("{} · {}", d.does, d.note),
    };
    // Is there room for all of it, what's long going on to the next line? Laid out as it will
    // be below, for the column the last line would be in.
    let per = ((r.bottom() - 10 - top) / LINE).max(1) as usize;
    let (mut at, mut furthest) = ((0, 0), 0);
    for screen in screens {
        let here = list.iter().filter(|d| d.screen == *screen);
        let lines: Vec<usize> = here.map(|d| wrap(pen, &does(d), room).len()).collect();
        if lines.is_empty() {
            continue;
        }
        // The heading, each key's lines kept together, then one left blank.
        let drawn = std::iter::once(1).chain(lines).map(|n| (n, true));
        for (n, drawn) in drawn.chain([(1, false)]) {
            let (mut column, mut line) = at;
            if drawn && line != 0 && line + n > per {
                (column, line) = (column + 1, 0);
            }
            if drawn {
                furthest = column + (line + n - 1) / per;
            }
            at = (column + (line + n) / per, (line + n) % per);
        }
    }
    let wraps = furthest < cols as usize;
    let next = |x: &mut i32, y: &mut i32| {
        *y += LINE;
        if *y + LINE > r.bottom() - 10 {
            *y = top;
            *x += col;
        }
    };
    for screen in screens {
        let mut here = list.iter().filter(|d| d.screen == *screen).peekable();
        if here.peek().is_none() {
            continue;
        }
        pen.text(
            Rect::new(x, y, col - 8, LINE),
            &screen.to_uppercase(),
            10.0,
            true,
            skin().amber,
            Align::Left,
        );
        next(&mut x, &mut y);
        for d in here {
            let lines = if wraps { wrap(pen, &does(d), room) } else { vec![does(d)] };
            // A key's lines aren't split between two columns.
            if y != top && y + LINE * lines.len() as i32 > r.bottom() - 10 {
                (x, y) = (x + col, top);
            }
            pen.text(Rect::new(x, y, kw, LINE), shown(&d.key), 11.0, true, skin().text, Align::Left);
            for line in &lines {
                pen.text(Rect::new(x + kw + 4, y, room, LINE), line, 11.0, false, skin().dim, Align::Left);
                next(&mut x, &mut y);
            }
        }
        next(&mut x, &mut y);
    }
}

/// `text` in lines no wider than `room` at the size a key's meaning is set, broken at spaces.
/// A word wider than that is left whole, to be cut where it's drawn.
fn wrap(pen: &Pen, text: &str, room: i32) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        let longer = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
        if !line.is_empty() && pen.width(&longer, 11.0, false) > room as f32 {
            lines.push(std::mem::replace(&mut line, word.to_string()));
        } else {
            line = longer;
        }
    }
    lines.push(line);
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use ui_paint::dark;
    use ui_paint::{Fonts, Image, View};

    fn entry(key: &str, does: &str, note: &str, screen: &str) -> Declared {
        Declared {
            key: key.into(),
            does: does.into(),
            note: note.into(),
            screen: screen.into(),
            differs: String::new(),
        }
    }

    #[test]
    fn the_keys_by_screen_over_a_shaded_canvas() {
        let Ok(fs) = Fonts::terminus(None) else { return };
        let mut img = Image::new(600, 300);
        img.px.fill(dark::PANEL);
        let mut sf = img.surface();
        let mut p = Pen { sf: &mut sf, fonts: &fs, v: View::fit(600, 300, 600, 300) };
        let mut list = vec![
            entry("j", "the next", "a room", "library"),
            entry(" ", "play and stop", "", "library"),
            entry("i", "start changing this in place", "a field", "tags"),
            entry("z", "never shown", "", "nowhere"),
        ];
        // Enough to run into a second column.
        list.extend((0..14).map(|i| entry("x", &format!("thing {i}"), "", "tags")));
        let r = Rect::new(40, 20, 520, 260);
        keys_over(&mut p, &list, &["library", "tags", "empty"], r);
        let count = |r: Rect, c: u32| {
            (r.y..r.bottom())
                .flat_map(|y| (r.x..r.right()).map(move |x| (x, y)))
                .filter(|(x, y)| img.px[*y as usize * 600 + *x as usize] == c)
                .count()
        };
        assert_ne!(img.px[5 * 600 + 5], dark::PANEL, "the rest is shaded");
        assert_eq!(count(Rect::new(0, 0, 40, 300), dark::TEXT), 0);
        let col = (520 - 32) / 3;
        let first = Rect::new(56, 62, col, 210);
        let second = Rect::new(56 + col, 62, col, 210);
        let third = Rect::new(56 + 2 * col, 62, col, 210);
        assert!(count(first, dark::AMBER) > 0 && count(first, dark::TEXT) > 0 && count(first, dark::DIM) > 0);
        assert!(count(second, dark::DIM) > 0, "what doesn't fit goes on in the next column");
        assert_eq!(count(third, dark::DIM), 0);
        assert!(count(Rect::new(56, 30, 200, 20), dark::TEXT) > 0, "its title");
    }

    /// A narrow sheet has fewer columns, and what a key does goes on to the next line rather
    /// than being cut.
    #[test]
    fn a_narrow_sheet_wraps_what_a_key_does() {
        let Ok(fs) = Fonts::terminus(None) else { return };
        let mut img = Image::new(280, 200);
        img.px.fill(dark::PANEL);
        let mut sf = img.surface();
        let mut p = Pen { sf: &mut sf, fonts: &fs, v: View::fit(280, 200, 280, 200) };
        let long = "take the statement's ticked rows and write them, then say which are left";
        let list = [entry("w", long, "", "tags"), entry("x", "gone", "", "tags")];
        keys_over(&mut p, &list, &["tags"], Rect::new(0, 0, 280, 200));
        // The lines: the screen's name, then the first key's, then what it goes on to.
        let dim = |line: i32| {
            let y = 42 + 18 * line;
            (y..y + 18)
                .flat_map(|y| (16..264).map(move |x| (x, y)))
                .filter(|(x, y)| img.px[(*y * 280 + *x) as usize] == dark::DIM)
                .count()
        };
        assert!(dim(1) > 0 && dim(2) > 0, "{} {}", dim(1), dim(2));
    }

    /// Lines left over at the foot of a column, where a key's lines didn't fit, are counted:
    /// nothing goes off into a column the box hasn't got.
    #[test]
    fn a_sheet_that_would_not_quite_fit_wrapped_stays_in_its_box() {
        let Ok(fs) = Fonts::terminus(None) else { return };
        let mut img = Image::new(700, 160);
        img.px.fill(dark::PANEL);
        let mut sf = img.surface();
        let mut p = Pen { sf: &mut sf, fonts: &fs, v: View::fit(700, 160, 700, 160) };
        // Three columns of five lines; a heading and four keys of three lines each is 14.
        let list: Vec<_> =
            (0..4).map(|_| entry("w", "aaaaaaaaaaaa bbbbbbbbbbbb cccccccccccc", "", "tags")).collect();
        keys_over(&mut p, &list, &["tags"], Rect::new(0, 0, 520, 142));
        let outside = (0..160).flat_map(|y| (520..700).map(move |x| (x, y)));
        let drawn =
            outside.filter(|(x, y)| img.px[y * 700 + x] == dark::DIM || img.px[y * 700 + x] == dark::TEXT);
        assert_eq!(drawn.count(), 0);
    }
}
