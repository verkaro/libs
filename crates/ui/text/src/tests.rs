//! What webber's layout and `Prose` do with the same words, asked of [`wrap`]; positions there
//! and back; and made-up blocks held to what's true of any.

use super::*;
use core_rng::draw;

/// Each line as it would sit on a grid: its mark, its runs at their columns.
fn read(spans: &[Span], set: &Set) -> Vec<String> {
    set.lines
        .iter()
        .map(|l| {
            let mut out: Vec<char> = if l.marked { vec!['›'] } else { Vec::new() };
            for r in &l.runs {
                out.resize(out.len().max(r.col), ' ');
                let text = &spans[r.span].text[r.at.clone()];
                out.extend(text.chars().map(|c| if c.is_whitespace() { ' ' } else { c }));
                out.resize(r.col + r.cells, ' ');
            }
            out.into_iter().collect()
        })
        .collect()
}

fn lines(text: &str, how: Wrap) -> Vec<String> {
    let spans = [Span::new(text)];
    read(&spans, &wrap(&spans, &how))
}

/// webber's way with a paragraph, and with preformatted text.
fn marked(cols: usize) -> Wrap {
    Wrap { mark: true, ..Wrap::new(cols) }
}

fn pre(cols: usize) -> Wrap {
    Wrap { space: Space::Pre, ..marked(cols) }
}

fn keep(cols: usize) -> Wrap {
    Wrap { space: Space::Keep, ..Wrap::new(cols) }
}

#[test]
fn words_wrap_at_spaces_and_a_long_one_is_cut() {
    // webber marks what it cuts.
    assert_eq!(lines("the quick  brown fox jumps", marked(10)), ["the quick", "brown fox", "jumps"]);
    assert_eq!(
        lines("see http://example.lan/a/long/address now", marked(12)),
        ["see", "http://examp", "› le.lan/a/l", "› ong/addres", "› s now"]
    );
    // A no-break space holds two words together.
    assert_eq!(
        lines("take 12\u{a0}dB off", marked(9)),
        ["take", "12\u{a0}dB off".replace('\u{a0}', " ").as_str()]
    );
    // `Prose` doesn't.
    assert_eq!(lines("a antidisestablishment end", Wrap::new(8)), ["a", "antidise", "stablish", "ment end"]);
    // White space across spans is one space, and there's none at either end.
    let spans = [Span::new("  a \t "), Span::new(" \r b  ")];
    assert_eq!(read(&spans, &wrap(&spans, &Wrap::new(8))), ["a b"]);
}

#[test]
fn preformatted_keeps_its_spaces_and_wraps_marked() {
    let text = "ls  -l\n\n\tx abcdefghij";
    let spans = [Span::new(text)];
    let set = wrap(&spans, &pre(12));
    assert_eq!(read(&spans, &set), ["ls  -l", "", "        x ab", "› cdefghij"]);
    assert_eq!(set.lines.iter().map(|l| l.at.start).collect::<Vec<_>>(), [0, 7, 8, 13]);
    // `Prose`'s code: a tab is four, and a tab cut in two is on both lines.
    let fixed = Wrap { tab: Tab::Fixed(4), ..pre(10) };
    assert_eq!(lines("ls  -l\n\tx abcdefghij", fixed), ["ls  -l", "    x abcd", "› efghij"]);
    assert_eq!(lines("12345678\tx", Wrap { tab: Tab::Fixed(4), ..pre(10) }), ["12345678  ", "›   x"]);
}

#[test]
fn a_key_and_code_stay_whole_and_hold_to_their_neighbours() {
    let spans = [
        Span::new("then press "),
        Span { pad: 1, ..Span::held("Ctrl Alt", Hold::Glued) },
        Span::new(", and run "),
        Span::held("git pull", Hold::Glued),
        Span::new("."),
    ];
    let set = wrap(&spans, &Wrap::new(14));
    assert_eq!(read(&spans, &set), ["then press", "Ctrl Alt , and", "run git pull."]);
    // The key is a cell wider than its words, and the comma sits against it.
    let line = &set.lines[1];
    assert_eq!((line.runs[0].cells, line.runs[1].col, line.width()), (9, 9, 14));
    // Wider than the line, it's cut, with its room on each piece.
    let spans = [Span { pad: 1, ..Span::held("abcdefg", Hold::Glued) }];
    let set = wrap(&spans, &Wrap::new(4));
    assert_eq!(set.lines.iter().map(Line::width).collect::<Vec<_>>(), [4, 4, 2]);
    assert_eq!(read(&spans, &set), ["abc ", "def ", "g "]);
}

#[test]
fn a_unit_goes_over_whole_and_may_be_broken_from_either_side() {
    let spans = [Span::new("one two "), Span::held("[\u{a0}\u{a0}\u{a0}]", Hold::Unit), Span::new("after")];
    assert_eq!(
        read(&spans, &wrap(&spans, &marked(40))),
        ["one two [\u{a0}\u{a0}\u{a0}]after".replace('\u{a0}', " ")]
    );
    // The space ahead of it goes with the break.
    let set = wrap(&spans, &marked(11));
    assert_eq!(set.lines.len(), 2);
    assert_eq!(set.lines[0].width(), 7);
    assert_eq!(set.lines[1].width(), 10);
    // And it may end a line with what follows against it on the next.
    let set = wrap(&spans, &marked(14));
    assert_eq!(set.lines.iter().map(Line::width).collect::<Vec<_>>(), [13, 5]);
    assert!(set.lines.iter().all(|l| !l.marked));
}

#[test]
fn a_wider_face_takes_more_cells_a_letter() {
    // A bold of 8 pixels beside a regular of 6: cells of 2, three and four of them a letter.
    let spans = [
        Span { wide: 3, ..Span::new("ab ") },
        Span { wide: 4, ..Span::new("cd") },
        Span { wide: 3, ..Span::new(" ef") },
    ];
    let set = wrap(&spans, &Wrap::new(17));
    assert_eq!(read(&spans, &set).len(), 2);
    assert_eq!((set.lines[0].width(), set.lines[1].width()), (17, 6));
    assert_eq!((set.place(3), set.at(0, 12), set.at(0, 13)), ((0, 9), 3, 4));
}

#[test]
fn a_position_has_a_place_and_back() {
    let text = "the quick brown fox\njumps";
    let spans = [Span::new(text)];
    let set = wrap(&spans, &Wrap::new(10));
    assert_eq!(read(&spans, &set), ["the quick", "brown fox", "jumps"]);
    assert_eq!(set.place(0), (0, 0));
    assert_eq!(set.place(4), (0, 4));
    // The space broken at is the end of its line; what's after it starts the next.
    assert_eq!((set.place(9), set.place(10)), ((0, 9), (1, 0)));
    assert_eq!((set.at(0, 99), set.at(1, 99), set.at(2, 99)), (9, 19, text.len()));
    assert_eq!((set.at(1, 0), set.at(1, 6), set.at(9, 0)), (10, 16, 20));
    // A cut word: the place of the cut is on the line after, and the end of the line before is
    // its last character.
    let set = wrap(&[Span::new("abcdefgh")], &Wrap::new(3));
    assert_eq!((set.place(3), set.at(0, 99), set.at(2, 99)), ((1, 0), 2, 8));
    // Bytes, not characters.
    let set = wrap(&[Span::new("né ou")], &Wrap::new(2));
    assert_eq!((set.place(1), set.place(3), set.at(0, 1), set.at(0, 2)), ((0, 1), (0, 2), 1, 3));
}

#[test]
fn an_editor_keeps_every_space() {
    let text = "  one   two three    \nx";
    let spans = [Span::new(text)];
    let set = wrap(&spans, &keep(8));
    assert_eq!(
        set.lines.iter().map(|l| &text[l.at.clone()]).collect::<Vec<_>>(),
        ["  one   ", "two ", "three    ", "x"]
    );
    // What goes past the width stays on its line.
    assert_eq!(set.lines[2].width(), 9);
    assert_eq!(set.place(8), (1, 0));
    assert_eq!(set.at(0, 99), 7, "the line's last space, not the next line's first letter");
    assert_eq!(set.at(2, 99), 21, "the end, before the newline");
    for at in 0..=text.len() {
        let (line, col) = set.place(at);
        assert_eq!(set.at(line, col), at, "{at}");
    }
    // Indented further than a word has room beside it.
    assert_eq!(lines("      abc", keep(8)), ["      ", "abc"]);
}

#[test]
fn what_is_hidden_takes_no_room_and_keeps_its_positions() {
    let spans = [Span::new("keep "), Span::held("{-cut-} ", Hold::Hidden), Span::new("this")];
    let set = wrap(&spans, &Wrap::new(20));
    assert_eq!(read(&spans, &set), ["keep this"]);
    assert_eq!(set.place(13), (0, 5));
    assert_eq!(set.place(7), (0, 5));
    assert_eq!(set.at(0, 5), 13);
    assert_eq!((visible(&spans, 2), visible(&spans, 7), visible(&spans, 13)), (2, 13, 13));
    // With nothing after it that shows, back to what's before.
    let spans = [Span::new("né"), Span::held("gone", Hold::Hidden)];
    assert_eq!((visible(&spans, 4), visible(&spans, 7)), (1, 7));
    assert_eq!(visible(&[Span::held("all", Hold::Hidden)], 1), 0);
}

#[test]
fn marks_that_take_no_cell_take_none() {
    let text = "co\u{ad}op\u{200b}er\u{7}ate";
    let spans = [Span::new(text)];
    let set = wrap(&spans, &keep(20));
    assert_eq!(read(&spans, &set), ["cooperate"]);
    assert_eq!(set.lines[0].width(), 9);
    assert_eq!(set.place(4), (0, 2));
}

#[test]
fn a_terminal_is_a_cell_of_one_by_one() {
    assert_eq!(measure(80, 1, 70, 1), (5, 70));
    assert_eq!(measure(40, 1, 70, 1), (1, 38));
    // webber's: the margins go first, then the measure, never to nothing.
    let at = |w| measure(w, 8, 70, 1);
    assert_eq!(
        [at(1920), at(960), at(576), at(480), at(0)],
        [(680, 70), (200, 70), (8, 70), (8, 58), (0, 4)]
    );
    let spans = [Span::new("the quick brown fox")];
    let (_, cols) = measure(12, 1, 70, 1);
    assert_eq!(read(&spans, &wrap(&spans, &Wrap::new(cols))), ["the quick", "brown fox"]);
}

#[test]
fn an_empty_block_is_a_line() {
    for spans in [&[][..], &[Span::new("")][..], &[Span::new("  ")][..]] {
        let set = wrap(spans, &Wrap::new(10));
        assert_eq!((set.lines.len(), set.place(0), set.at(0, 5)), (1, (0, 0), 0));
    }
    let set = wrap(&[Span::new("a\n\nb\n")], &Wrap::new(10));
    assert_eq!(set.lines.iter().map(|l| l.at.start).collect::<Vec<_>>(), [0, 2, 3, 5]);
}

/// Blocks of every sort of thing, at every small width.
#[test]
fn any_block_is_set_whole_and_in_order() {
    const BITS: [&str; 12] =
        ["a", "word", " ", "  ", "\n", "\t", "é", "\u{a0}", "\u{200b}", "-", "antidisestablish", "→"];
    const HOLDS: [Hold; 4] = [Hold::Words, Hold::Glued, Hold::Unit, Hold::Hidden];
    for case in 0..3000 {
        let pick = |what: u64, n: usize| (draw(1, case, what, 0) * n as f64) as usize;
        let texts: Vec<String> = (0..1 + pick(0, 4) as u64)
            .map(|s| (0..pick(1 + s, 8) as u64).map(|i| BITS[pick(100 + s * 20 + i, BITS.len())]).collect())
            .collect();
        let spans: Vec<Span> = texts
            .iter()
            .enumerate()
            .map(|(s, t)| {
                let hold = HOLDS[pick(200 + s as u64, 6).min(3) % 4];
                let wide = if pick(500 + s as u64, 4) == 0 { 2 + pick(600 + s as u64, 3) } else { 1 };
                Span { wide, pad: usize::from(pick(300 + s as u64, 5) == 0), ..Span::held(t, hold) }
            })
            .collect();
        let text: String = texts.concat();
        for space in [Space::Collapse, Space::Pre, Space::Keep] {
            let how = Wrap { cols: pick(400, 14), space, mark: pick(401, 2) == 0, tab: Tab::Stops(4) };
            let set = wrap(&spans, &how);
            let said = || format!("case {case} {how:?} {spans:?}\n{set:?}");
            assert!(!set.lines.is_empty(), "{}", said());
            let mut got = String::new();
            let mut last = (0, 0);
            for l in &set.lines {
                assert!(l.at.start >= last.0 && l.at.start <= l.at.end, "{}", said());
                assert!(l.at.end <= text.len() && text.is_char_boundary(l.at.end), "{}", said());
                last = (l.at.start, l.at.end);
                let mut col = if l.marked { 2 } else { 0 };
                for r in &l.runs {
                    assert_eq!(r.col, col, "{}", said());
                    col += r.cells;
                    let part = &spans[r.span].text[r.at.clone()];
                    if !part.starts_with('\t') {
                        let long = part.chars().count() * spans[r.span].wide;
                        assert_eq!(r.cells, long + spans[r.span].pad_of(l, r), "{}", said());
                        got.push_str(part);
                    }
                }
                // Wider than asked only with spaces that hang, or one thing that can't be less.
                if how.space != Space::Keep {
                    assert!(l.width() <= how.cols || l.cells.len() == 1, "{}", said());
                }
            }
            // Every character that isn't white or nothing is there once, in order.
            let solid = |s: &str| -> String {
                s.chars().filter(|c| !c.is_ascii_whitespace() && !no_cell(*c)).collect()
            };
            let shows: String = spans.iter().filter(|s| s.hold != Hold::Hidden).map(|s| s.text).collect();
            assert_eq!(solid(&got), solid(&shows), "{}", said());
            for l in 0..set.lines.len() {
                for col in 0..=set.lines[l].width() {
                    let at = set.at(l, col);
                    assert!(text.is_char_boundary(at), "{}", said());
                }
            }
            for (at, _) in text.char_indices() {
                let (line, col) = set.place(at);
                assert!(line < set.lines.len() && col <= set.lines[line].width(), "{}", said());
            }
        }
    }
}

impl Span<'_> {
    /// The pad a run has: it's on the last of its span's runs on a line.
    fn pad_of(&self, l: &Line, r: &Run) -> usize {
        let after = l.runs.iter().find(|n| n.col > r.col);
        if after.is_none_or(|n| n.span != r.span) { self.pad } else { 0 }
    }
}

struct Row(i32, i32, usize);

impl scroll::Placed for Row {
    fn y(&self) -> i32 {
        self.0
    }
    fn h(&self) -> i32 {
        self.1
    }
}

impl scroll::Anchored for Row {
    fn anchor(&self) -> scroll::Anchor {
        scroll::Anchor { block: self.2 / 10, at: self.2 % 10 }
    }
}

#[test]
fn lines_scroll_by_line_and_by_the_screenful_and_hold_a_position() {
    use scroll::*;
    let rows: Vec<Row> = (0..10).map(|i| Row(i * 20, 20, i as usize * 5)).collect();
    let l = &rows[..];
    assert_eq!(shown(l, 70, 0), 3, "whole lines only");
    assert_eq!((last_top(l, 200, 80), clamp(l, 200, 80, 99), last_top(l, 200, 400)), (6, 6, 0));
    assert!(more_below(l, 200, 80, 0) && !more_below(l, 200, 80, 6));
    assert_eq!((page_down(l, 200, 80, 0), page_down(l, 200, 80, 6)), (3, 6));
    assert_eq!((page_up(l, 200, 80, 6), page_up(l, 200, 80, 1)), (3, 0));
    // A page keeps moving in a view less than a line tall.
    assert_eq!((page_down(l, 200, 5, 0), page_up(l, 200, 5, 3)), (1, 2));
    let one = |n: usize| move |r: &Row| r.2 == n * 5;
    assert_eq!(reveal(l, 200, 80, 0, one(2)), 0);
    assert_eq!(reveal(l, 200, 80, 0, one(5)), 2);
    assert_eq!(reveal(l, 200, 80, 5, one(1)), 1);
    assert_eq!(reveal(l, 200, 80, 5, |_| false), 5);
    // Rows begin at 0.0, 0.5, 1.0, 1.5: a position between two is on the first.
    assert_eq!(line_of(l, Anchor { block: 1, at: 7 }), 3);
    assert_eq!(anchor_of(l, 3), Anchor { block: 1, at: 5 });
    assert_eq!(anchor_of(l, 99), anchor_of(l, 9));
    let none: &[Row] = &[];
    assert_eq!((last_top(none, 0, 80), line_of(none, Anchor::default()), page_up(none, 0, 80, 3)), (0, 0, 0));
}
