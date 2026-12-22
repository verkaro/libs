//! The brief's list (`BRIEF-core-resolve.md`, 3.7), on names made up here. What's expected comes
//! from the rules, never from what the code gave.

use super::*;

const BARE: Kind = Kind::Position { bare: true };
const HELD: Kind = Kind::Position { bare: false };

const fn n<'t>(path: &'t [&'t str], kind: Kind) -> Name<'t> {
    Name { path, aliases: &[], kind }
}

/// A chain of three, and some verbs. `in out` isn't bare, as `output` starts with it, nor is
/// `in in`, nor `ratio`'s numbers.
const TABLE: &[Name] = &[
    n(&["undo"], Kind::Verb),
    n(&["up"], Kind::Verb),
    Name { path: &["find"], aliases: &["look"], kind: Kind::Verb },
    n(&["1"], Kind::Place),
    n(&["1", "press"], Kind::Place),
    n(&["1", "press", "in"], Kind::Control),
    n(&["1", "press", "in", "out"], HELD),
    n(&["1", "press", "in", "in"], HELD),
    n(&["1", "press", "ratio"], Kind::Control),
    n(&["1", "press", "output"], Kind::Control),
    n(&["2"], Kind::Place),
    n(&["2", "grit"], Kind::Place),
    n(&["2", "grit", "in"], Kind::Control),
    n(&["2", "grit", "in", "out"], HELD),
    n(&["2", "grit", "in", "in"], HELD),
    n(&["2", "grit", "grit"], Kind::Control),
    n(&["2", "grit", "voicing"], Kind::Control),
    n(&["2", "grit", "voicing", "soft"], BARE),
    n(&["2", "grit", "voicing", "solid"], BARE),
    n(&["2", "grit", "voicing", "lopsided"], BARE),
    n(&["2", "grit", "bias"], Kind::Control),
    n(&["2", "grit", "output"], Kind::Control),
    n(&["3"], Kind::Place),
    n(&["3", "clamp"], Kind::Place),
    n(&["3", "clamp", "ratio"], Kind::Control),
    n(&["3", "clamp", "ratio", "4"], HELD),
    n(&["3", "clamp", "ratio", "12"], HELD),
    n(&["3", "clamp", "attack"], Kind::Control),
    n(&["3", "clamp", "bits"], Kind::Control),
    Name { path: &["3", "clamp", "law"], aliases: &["curve"], kind: Kind::Control },
    Name { path: &["3", "clamp", "law", "μ-law"], aliases: &["mu-law", "ulaw"], kind: BARE },
    n(&["3", "clamp", "law", "A-law"], BARE),
];

const TOP: &[&str] = &[];
const PRESS: &[&str] = &["1", "press"];
const GRIT: &[&str] = &["2", "grit"];
const CLAMP: &[&str] = &["3", "clamp"];
const HERES: [&[&str]; 5] = [TOP, PRESS, GRIT, CLAMP, &["2", "grit", "voicing"]];

fn paths(names: &[&Name]) -> String {
    names.iter().map(|n| n.path.join(" ")).collect::<Vec<_>>().join(", ")
}

/// An answer on one line, for reading in a test.
fn line(a: &Answer) -> String {
    match a {
        Answer::Is { name, by, rest } => format!("{} [{rest}] {by:?}", name.path.join(" ")),
        Answer::Which(at, names) => format!("which {}: {}", at.word, paths(names)),
        Answer::Mean(at, names) => format!("mean {}: {}", at.word, paths(names)),
        Answer::No(at) => format!("no {}", at.word),
    }
}

fn at(here: &[&str], words: &str) -> String {
    line(&resolve(TABLE, here, words, false))
}

fn strict(words: &str) -> String {
    line(&resolve(TABLE, GRIT, words, true))
}

#[test]
fn each_line_of_the_order() {
    // 1: whole, here, by name or alias, and here's own name.
    assert_eq!(at(GRIT, "bias .3"), "2 grit bias [.3] Whole");
    assert_eq!(at(TOP, "look phone booth"), "find [phone booth] Alias");
    assert_eq!(at(CLAMP, "clamp"), "3 clamp [] Whole");
    assert_eq!(at(GRIT, "lopsided"), "2 grit voicing lopsided [] Whole");
    // 2: a prefix, here; several.
    assert_eq!(at(GRIT, "bi .3"), "2 grit bias [.3] Prefix");
    assert_eq!(at(GRIT, "so"), "which so: 2 grit voicing soft, 2 grit voicing solid");
    // 3: whole, anywhere; several.
    assert_eq!(at(PRESS, "bias .3"), "2 grit bias [.3] Elsewhere");
    assert_eq!(at(PRESS, "curve ulaw"), "3 clamp law μ-law [] Elsewhere");
    assert_eq!(at(GRIT, "ratio 4"), "which ratio: 1 press ratio, 3 clamp ratio");
    // 4: a slip, here, then anywhere.
    assert_eq!(at(GRIT, "biass .3"), "mean biass: 2 grit bias");
    assert_eq!(at(PRESS, "lopsidded"), "mean lopsidded: 2 grit voicing lopsided");
    // 5.
    assert_eq!(at(GRIT, "warmer"), "no warmer");
}

#[test]
fn where_two_lines_could_answer_the_first_does() {
    // 1 over 2: `in` is whole, and starts `inner`.
    let table = [
        n(&["a"], Kind::Place),
        n(&["a", "in"], Kind::Control),
        n(&["a", "inner"], Kind::Control),
        n(&["a", "bold"], Kind::Control),
        n(&["b"], Kind::Place),
        n(&["b", "in"], Kind::Control),
        n(&["b", "inn"], Kind::Control),
        n(&["b", "bolt"], Kind::Control),
    ];
    let a = |words| line(&resolve(&table, &["a"], words, false));
    assert_eq!(a("in"), "a in [] Whole", "1 over 2, and 1 over 3");
    assert_eq!(a("inn"), "a inner [] Prefix", "2 over 3");
    assert_eq!(a("bolt"), "b bolt [] Elsewhere", "3 over 4, a slip from a's bold");
    assert_eq!(a("bol"), "a bold [] Prefix", "2 over 4");
    assert_eq!(a("bolx"), "mean bolx: a bold", "4: here before anywhere");
    // 1 over 4: one real name is a slip from another.
    let table = [n(&["fold"], Kind::Control), n(&["hold"], Kind::Control)];
    assert_eq!(line(&resolve(&table, &[], "hold", false)), "hold [] Whole");
    // A prefix isn't followed outside here, only offered if it's also a slip.
    assert_eq!(at(PRESS, "lop"), "no lop");
    assert_eq!(at(PRESS, "bia"), "mean bia: 2 grit bias");
}

#[test]
fn the_words_after_go_down_and_never_out() {
    assert_eq!(at(CLAMP, "2 grit bias .3"), "2 grit bias [.3] Elsewhere");
    assert_eq!(at(CLAMP, "2 bias .3"), "2 grit bias [.3] Elsewhere", "a level left out");
    assert_eq!(at(TOP, "2 bi .3"), "2 grit bias [.3] Prefix");
    assert_eq!(at(TOP, "2 lopsided"), "2 grit voicing lopsided [] Whole");
    assert_eq!(at(GRIT, "voicing lop"), "2 grit voicing lopsided [] Prefix");
    assert_eq!(at(GRIT, "voicing s"), "which s: 2 grit voicing soft, 2 grit voicing solid");
    assert_eq!(at(TOP, "2 attack 3"), "no attack", "another stage's");
    assert_eq!(at(TOP, "2 grit biass"), "mean biass: 2 grit bias");
    assert_eq!(at(GRIT, "voicing lopsidded"), "mean lopsidded: 2 grit voicing lopsided");
    assert_eq!(at(GRIT, "voicing brown"), "2 grit voicing [brown] Whole", "for the tool to refuse");
    assert_eq!(at(TOP, "up 3 bias"), "up [3 bias] Whole", "a verb's words are its own");
    assert_eq!(at(TOP, "  2   bias   .3 dB  "), "2 grit bias [.3 dB] Whole");
}

#[test]
fn a_stage_and_its_control_of_one_name() {
    assert_eq!(at(GRIT, "grit 14"), "2 grit grit [14] Whole");
    assert_eq!(at(GRIT, "grit bias .3"), "2 grit bias [.3] Whole");
    assert_eq!(at(GRIT, "grit bi .3"), "2 grit bias [.3] Prefix");
    assert_eq!(at(GRIT, "grit grit 14"), "2 grit grit [14] Whole");
    assert_eq!(at(GRIT, "grit lopsidded"), "mean lopsidded: 2 grit voicing lopsided");
    // From elsewhere it's the stage, and the tool knows its main control.
    assert_eq!(at(PRESS, "grit 14"), "2 grit [14] Elsewhere");
    assert_eq!(at(PRESS, "grit bias .3"), "2 grit bias [.3] Elsewhere");
    // The same unit twice: the one here, or a question.
    let twice = [
        n(&["1"], Kind::Place),
        n(&["1", "grit"], Kind::Place),
        n(&["1", "grit", "grit"], Kind::Control),
        n(&["1", "grit", "bias"], Kind::Control),
        n(&["2"], Kind::Place),
        n(&["2", "grit"], Kind::Place),
        n(&["2", "grit", "grit"], Kind::Control),
        n(&["2", "grit", "bias"], Kind::Control),
        n(&["3"], Kind::Place),
        n(&["3", "other"], Kind::Place),
        n(&["3", "other", "grit"], Kind::Control),
    ];
    let from = |here: &[&str], words| line(&resolve(&twice, here, words, false));
    assert_eq!(from(&["2", "grit"], "grit bias 1"), "2 grit bias [1] Whole");
    assert_eq!(from(&[], "grit bias 1"), "which grit: 1 grit, 2 grit");
    assert_eq!(from(&[], "grit 1"), "which grit: 1 grit, 2 grit, 3 other grit");
    assert_eq!(from(&["3", "other"], "grit 1"), "3 other grit [1] Whole", "a control here");
    assert_eq!(from(&["3", "other"], "grit bias 1"), "which grit: 1 grit, 2 grit");
    // One of the unit, and a control of its name in another: only the stage has a bias.
    let once = &twice[4..];
    assert_eq!(line(&resolve(once, &[], "grit bias 1", false)), "2 grit bias [1] Elsewhere");
    assert_eq!(line(&resolve(once, &[], "grit 1", false)), "which grit: 2 grit, 3 other grit");
}

#[test]
fn a_number_is_a_stage_or_a_value() {
    assert_eq!(at(CLAMP, "ratio 4"), "3 clamp ratio 4 [] Whole");
    assert_eq!(at(CLAMP, "ratio 1"), "3 clamp ratio [1] Whole", "not the start of 12");
    assert_eq!(at(CLAMP, "ratio 13"), "3 clamp ratio [13] Whole", "nor a slip from 12");
    assert_eq!(at(CLAMP, "4"), "no 4", "a ratio only after its control");
    assert_eq!(at(CLAMP, "2"), "2 [] Elsewhere");
    assert_eq!(at(GRIT, ".3"), "no .3");
    assert_eq!(at(GRIT, "output -3 dB"), "2 grit output [-3 dB] Whole");
    assert_eq!(at(GRIT, "output +3"), "2 grit output [+3] Whole");
    assert_eq!(at(GRIT, "output \u{2212}3"), "2 grit output [\u{2212}3] Whole");
    assert_eq!(at(GRIT, "out -3"), "2 grit output [-3] Prefix", "not the bypass");
    assert_eq!(at(TOP, "2 in out"), "2 grit in out [] Whole");
}

#[test]
fn strict_takes_whole_names_at_their_full_path() {
    assert_eq!(strict("2 grit bias .3"), "2 grit bias [.3] Whole");
    assert_eq!(strict("3 clamp curve ulaw"), "3 clamp law μ-law [] Alias");
    assert_eq!(strict("2 grit voicing brown"), "2 grit voicing [brown] Whole");
    assert_eq!(strict("2 grit 14"), "2 grit [14] Whole");
    // Never here, never anywhere, never a prefix, never a level left out; what's near is offered.
    assert_eq!(strict("bias .3"), "mean bias: 2 grit bias");
    assert_eq!(strict("output 3"), "mean output: 1 press output, 2 grit output");
    assert_eq!(strict("2 bias .3"), "mean bias: 2 grit bias");
    assert_eq!(strict("2 grit bi .3"), "mean bi: 2 grit bias");
    assert_eq!(strict("2 grit voicing lop"), "mean lop: 2 grit voicing lopsided");
    assert_eq!(strict("2 grit voicing lopsidded"), "mean lopsidded: 2 grit voicing lopsided");
    assert_eq!(strict("2 grit in otu"), "mean otu: 2 grit in out");
    assert_eq!(strict("und"), "mean und: undo");
    assert_eq!(strict("2 grit warmer 3"), "no warmer");
    assert_eq!(strict("warmer"), "no warmer");
}

#[test]
fn every_name_at_its_full_path_is_itself() {
    assert_eq!(check(TABLE), Ok(()));
    for name in TABLE {
        for own in name.written() {
            let mut words = name.path.to_vec();
            *words.last_mut().unwrap() = own;
            for words in [words.join(" "), words.join(" ").to_uppercase()] {
                for here in HERES {
                    for strict in [false, true] {
                        match resolve(TABLE, here, &words, strict) {
                            Answer::Is { name: got, rest: "", .. } => assert_eq!(got, name, "{words}"),
                            other => panic!("{words} from {here:?}: {}", line(&other)),
                        }
                    }
                }
            }
        }
    }
}

/// Every word one letter from `word`, by the rule's own words.
fn slips(word: &str) -> Vec<String> {
    let w: Vec<char> = word.chars().collect();
    let letters = || ('a'..='z').chain(['-', 'μ']);
    let mut out = Vec::new();
    for i in 0..=w.len() {
        for c in letters() {
            out.push([&w[..i], &[c], &w[i..]].concat());
            if i < w.len() {
                out.push([&w[..i], &[c], &w[i + 1..]].concat());
            }
        }
        if i < w.len() {
            out.push([&w[..i], &w[i + 1..]].concat());
        }
        if i + 1 < w.len() {
            out.push([&w[..i], &[w[i + 1], w[i]], &w[i + 2..]].concat());
        }
    }
    let lower: Vec<char> = word.to_lowercase().chars().collect();
    out.retain(|s| !s.is_empty() && *s != w && *s != lower);
    out.into_iter().map(String::from_iter).collect()
}

#[test]
fn a_slip_is_never_taken() {
    let (mut tried, mut offered) = (0, 0);
    for name in TABLE.iter().filter(|n| !text::is_number(n.own())) {
        for slip in name.written().flat_map(slips) {
            for here in [TOP, GRIT, CLAMP] {
                tried += 1;
                match resolve(TABLE, here, &slip, false) {
                    Answer::Is { name: got, by: By::Prefix, .. } => {
                        let low = slip.to_lowercase();
                        let fits = |n: &&Name| {
                            (n.above() == here || n.bare_at() == Some(here))
                                && n.written().any(|w| w.to_lowercase().starts_with(&low))
                        };
                        let all: Vec<_> = TABLE.iter().filter(fits).collect();
                        assert_eq!(all, [got], "{slip} from {here:?}");
                    }
                    Answer::Is { name: got, .. } => {
                        assert!(got.written().any(|w| w.to_lowercase() == slip.to_lowercase()), "{slip}");
                    }
                    Answer::Mean(_, names) => {
                        offered += 1;
                        assert!(!names.is_empty());
                    }
                    Answer::Which(..) => {}
                    // A word that starts as a value does, or a single letter, is no slip.
                    Answer::No(_) => assert!(
                        text::like_a_value(&slip)
                            || slip.chars().count() < 2
                            || name.own().chars().count() < 2
                            || name.kind == HELD,
                        "{slip} of {}",
                        name.own()
                    ),
                }
            }
            // Strict, at its own path.
            let words = [name.above(), &[slip.as_str()]].concat().join(" ");
            if let Answer::Is { name: got, rest, .. } = resolve(TABLE, &[], &words, true) {
                let left = rest.split_whitespace().count();
                assert_eq!(got.path.len() + left, name.path.len(), "{words}");
                if left == 0 {
                    assert!(got.whole(&slip).is_some(), "{words}");
                }
            }
        }
    }
    assert!(tried > 10_000 && offered > tried / 2, "{offered} of {tried}");
}

/// Words to try from everywhere: every name, its start, a slip, and pairs of them.
fn some_words() -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for n in TABLE {
        for w in n.written() {
            let start: String = w.chars().take(2).collect();
            out.extend([w.to_owned(), start, format!("{w}x"), format!("{w} 4"), format!("{w} bias .3")]);
            out.extend(["1", "2", "grit", "clamp"].map(|p| format!("{p} {w}")));
        }
    }
    out
}

#[test]
fn the_same_again_and_in_another_order() {
    let back: Vec<Name> = TABLE.iter().rev().copied().collect();
    for words in some_words() {
        for here in HERES {
            for strict in [false, true] {
                let a = resolve(TABLE, here, &words, strict);
                assert_eq!(a, resolve(TABLE, here, &words, strict), "{words}");
                let mut b = resolve(&back, here, &words, strict);
                if let Answer::Which(_, names) | Answer::Mean(_, names) = &mut b {
                    names.reverse();
                }
                assert_eq!(a, b, "{words} from {here:?}: lists are in the table's order");
            }
        }
    }
}

#[test]
fn a_name_added_to_one_stage_changes_no_other() {
    let new = ["biased", "soften", "bias", "outer", "undone", "press", "lopsided"];
    for word in new {
        let path = ["3", "clamp", word];
        let mut more = TABLE.to_vec();
        more.push(n(&path, Kind::Control));
        for words in some_words() {
            for here in [TOP, PRESS, GRIT] {
                let (was, is) = (resolve(TABLE, here, &words, false), resolve(&more, here, &words, false));
                let Answer::Is { name, by, .. } = &was else { continue };
                // Under stage 3 its own names do change.
                if name.path[0] == "3" {
                    continue;
                }
                if *by == By::Elsewhere {
                    // A name that was the only one may become a question, never another name.
                    assert!(is == was || matches!(is, Answer::Which(..)), "{words}, with {word}");
                } else {
                    assert_eq!(is, was, "{words} from {here:?}, with {word}");
                }
            }
        }
    }
}

#[test]
fn clashes_are_listed() {
    let table = [
        n(&["2"], Kind::Place),
        n(&["2", "in"], Kind::Control),
        n(&["2", "in", "out"], BARE),
        n(&["2", "in", "in"], BARE),
        n(&["2", "output"], Kind::Control),
        n(&["3"], Kind::Place),
        n(&["3", "outer"], Kind::Control),
    ];
    let said = |t: &[Name]| -> Vec<String> {
        clashes(t).iter().map(|(a, b)| format!("{} / {}", a.path.join(" "), b.path.join(" "))).collect()
    };
    assert_eq!(said(&table), ["2 in / 2 in in", "2 in out / 2 output"], "and not stage 3's outer");
    assert!(check(&table).unwrap_err().contains("in is both 2 in and 2 in in"));
    // With both not bare, nothing's left, and `out` is the output.
    let mut mended = table;
    mended[2].kind = HELD;
    mended[3].kind = HELD;
    assert_eq!(said(&mended), [""; 0]);
    assert_eq!(check(&mended), Ok(()));
    assert_eq!(line(&resolve(&table, &["2"], "out", false)), "2 in out [] Whole", "the accident");
    assert_eq!(line(&resolve(&mended, &["2"], "out", false)), "2 output [] Prefix");
    // An alias counts, and stage 1 isn't the start of stage 12.
    let table = [
        Name { path: &["law"], aliases: &["cur"], kind: Kind::Control },
        n(&["curve"], Kind::Control),
        n(&["1"], Kind::Place),
        n(&["12"], Kind::Place),
    ];
    assert_eq!(said(&table), ["law / curve"]);
}

#[test]
fn a_table_is_checked() {
    let law = |aliases: &'static [&'static str]| {
        check(&[n(&["law"], Kind::Control), Name { path: &["law", "μ-law"], aliases, kind: BARE }])
    };
    assert_eq!(law(&[]).unwrap_err(), "law μ-law: no way to type it in ASCII; it needs an alias");
    assert_eq!(law(&["mu-law"]), Ok(()));
    assert_eq!(law(&["mu-law", "2"]).unwrap_err(), "law μ-law: the alias 2 is a number");
    assert_eq!(law(&["mu law"]).unwrap_err(), "law μ-law: \"mu law\" holds a space");
    assert_eq!(law(&["law"]).unwrap_err(), "law is both law and law μ-law");
    assert!(law(&["mu", ""]).unwrap_err().starts_with("an empty name"));
    let one = |path: &'static [&'static str], kind| check(&[n(path, kind)]);
    assert!(one(&[], Kind::Verb).unwrap_err().starts_with("an empty name"));
    assert!(one(&[""], Kind::Verb).unwrap_err().starts_with("an empty name"));
    assert_eq!(one(&["4"], Kind::Place), Ok(()));
    assert_eq!(one(&["4"], Kind::Control).unwrap_err(), "4: a number alone is a stage's or a value");
    assert_eq!(
        one(&["2", "bias"], Kind::Control).unwrap_err(),
        "2 bias: the place it's in isn't in the table"
    );
    assert_eq!(one(&["law", "even"], BARE).unwrap_err(), "law even: its control isn't in the table");
    let ratio = |kind| check(&[n(&["ratio"], Kind::Control), n(&["ratio", "4"], kind)]);
    assert_eq!(ratio(HELD), Ok(()));
    assert_eq!(ratio(BARE).unwrap_err(), "ratio 4: a number alone is a stage's or a value");
    let twice = [n(&["mix"], Kind::Control), n(&["Mix"], Kind::Control)];
    assert_eq!(check(&twice).unwrap_err(), "mix is both mix and Mix");
}

#[test]
fn a_slip_is_one_letter_or_two_swapped() {
    for word in ["bais", "bas", "biass", "biad", "ibas", "xbias"] {
        assert!(text::one_slip("bias", word), "{word}");
    }
    for word in ["bias", "biasss", "saib", "bsia", "bi", "b", ""] {
        assert!(!text::one_slip("bias", word), "{word}");
    }
    assert!(text::one_slip("aa", "aaa") && text::one_slip("aaa", "aa"));
    assert!(text::one_slip("in", "on") && text::one_slip("in", "ni"));
    assert!(!text::one_slip("in", "i") && !text::one_slip("in", "n") && !text::one_slip("a", "ab"));
    // Letters, not bytes; and the micro sign isn't mu.
    assert!(text::one_slip("μ-law", "é-law") && text::one_slip("μ-law", "μ-lwa"));
    assert!(text::one_slip("μ-law", "µ-law") && !text::same("μ-law", "µ-law"));
}

#[test]
fn odd_lines() {
    for words in ["", "   ", "\t\n"] {
        for strict in [false, true] {
            let a = resolve(TABLE, GRIT, words, strict);
            assert_eq!(a, Answer::No(At { before: "", word: "" }));
            assert_eq!((a.say(), a.say_in_file()), (None, None));
        }
    }
    assert_eq!(resolve(&[], GRIT, "bias", false), Answer::No(At { before: "", word: "bias" }));
    assert_eq!(at(TOP, "i"), "no i", "one letter is no slip from in");
    assert_eq!(at(PRESS, "Μ-LAW"), "3 clamp law μ-law [] Elsewhere");
    let long = "a".repeat(10_000);
    assert_eq!(at(GRIT, &long), format!("no {long}"));
    let many = "bias ".repeat(2_000);
    assert!(at(GRIT, &many).starts_with("2 grit bias [bias bias"));
    // One letter that starts names here is a prefix still.
    assert_eq!(at(GRIT, "b"), "2 grit bias [] Prefix");
}

#[test]
fn the_usual_words() {
    let say = |here: &[&str], words| resolve(TABLE, here, words, false).say().unwrap();
    assert_eq!(say(GRIT, "warmer"), "no warmer here");
    assert_eq!(say(PRESS, "lopsidded"), "no lopsidded. lopsided, stage 2's voicing?");
    assert_eq!(say(GRIT, "2 biass 3"), "no biass. bias, in stage 2 grit?");
    assert_eq!(say(TOP, "udno"), "no udno. undo?");
    assert_eq!(say(TOP, "girt"), "no girt. grit, stage 2?");
    assert_eq!(say(TOP, "outptu"), "no outptu. output, in stage 1 press, or output, in stage 2 grit?");
    assert_eq!(say(GRIT, "ratio 4"), "ratio matches several: 1 press, 3 clamp");
    assert_eq!(say(GRIT, "so"), "so matches several: soft, solid");
    assert_eq!(say(TOP, "u-law"), "no u-law. mu-law, stage 3's law, or A-law, stage 3's law?");
    assert_eq!(say(TOP, &"w".repeat(100)), format!("no {}... here", "w".repeat(40)));
    assert_eq!(resolve(TABLE, GRIT, "bias", false).say(), None);

    let file = |words| resolve(TABLE, &[], words, true).say_in_file().unwrap();
    assert_eq!(file("2 grit voicing lopsidded"), "no lopsidded in grit.voicing. Did you mean lopsided?");
    assert_eq!(file("2 grit warmer 3"), "no warmer in grit");
    assert_eq!(file("warmer"), "no warmer");
    assert_eq!(file("output 3"), "no output. Did you mean press.output or grit.output?");
    // Two of one stage: Which lists the stages.
    let two = [
        n(&["1"], Kind::Place),
        n(&["1", "grit"], Kind::Place),
        n(&["4"], Kind::Place),
        n(&["4", "grit"], Kind::Place),
    ];
    assert_eq!(resolve(&two, &[], "grit 3", false).say().unwrap(), "grit matches several: 1 grit, 4 grit");
}
