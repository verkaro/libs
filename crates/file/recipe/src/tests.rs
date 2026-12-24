//! `RFC-recipe.md`, section 10's list. The nine recipes in `testdata/` are its own two examples and
//! Appendix A's four, and the three in `BRIEF-lunchbox.md`'s. None has been printed yet.

use core_scratch::Scratch;

use super::*;

const PHONE: &str = include_str!("../testdata/phone.recipe");
const BONGO: &str = include_str!("../testdata/bongo.recipe");
const DOOR: &str = include_str!("../testdata/door.recipe");

const ALL: [(&str, &str); 9] = [
    ("phone", PHONE),
    ("bongo", BONGO),
    ("lead", include_str!("../testdata/lead.recipe")),
    ("sequence", include_str!("../testdata/sequence.recipe")),
    ("sweep", include_str!("../testdata/sweep.recipe")),
    ("generator", include_str!("../testdata/generator.recipe")),
    ("bass", include_str!("../testdata/bass.recipe")),
    ("door", DOOR),
    ("drone", include_str!("../testdata/drone.recipe")),
];

/// Worked out by a script written from the RFC's words and sharing no code with this
/// (2026-12-24), each quoted file's hash being that of `made up: ` and its path.
const IDS: [(&str, &str); 9] = [
    ("phone", "feb37dc1d1948353b02b0a88f549cb219b05d325a7f4c22faaed533e893ed8b9"),
    ("bongo", "ef7acb5d9f8a53897c79cde831840e12876012aba75a85fa1e57e4e0ddf0d921"),
    ("lead", "08264980a16c6baabcf8b9372080863abab42e2e078bfb97060f9eb6fd916335"),
    ("sequence", "59269594f0fd26bc6d1a9bbf7b196fa2544fa0ecb2b51030192540a54dcbf54e"),
    ("sweep", "cc61316c4ca06868f04a81355861a176a786d8c9f204089db02aeb4e08d5354d"),
    ("generator", "cffc57455f7e99369c194325197abe4dd53c5f298a58c7bca6cbbf076078df8b"),
    ("bass", "818ea268d6375e58b42c3f0557705220334b58e3e00e0dfa5a534649254539fd"),
    ("door", "3b684cfd982af67160cd5fce69c399e280be96e8ababc5dafd4c5f141111d2e3"),
    ("drone", "af57fad109e66268756b794ab6e8df8309b98afd1bc0d87d86be7bc05df62c97"),
];

fn made_up(r: &Recipe) -> Hashes {
    use sha2::{Digest, Sha256};
    let hash = |p: &str| Sha256::digest(format!("made up: {p}")).iter().map(|b| format!("{b:02x}")).collect();
    r.files().iter().map(|(p, _)| (p.to_string(), hash(p))).collect()
}

fn id(text: &str) -> String {
    let r = Recipe::read(text).unwrap_or_else(|e| panic!("{e}\n{text}"));
    r.id(&made_up(&r)).unwrap().to_string()
}

/// The three lines every recipe has, then `rest`, from line 4 for futz and 5 for lunchbox.
fn futz(rest: &str) -> String {
    format!("recipe = futz\nrecipe.format = 1\nrecipe.seed = 1\n{rest}")
}

fn lunchbox(rest: &str) -> String {
    format!("recipe = lunchbox\nrecipe.format = 1\nrecipe.seed = 1\nrecipe.length = 1 s\n{rest}")
}

fn faults(text: &str) -> Vec<(usize, String)> {
    let e = Recipe::read(text).expect_err(text);
    assert!(e.to_string().is_ascii(), "{e}");
    e.0.into_iter().map(|f| (f.line, f.said)).collect()
}

#[test]
fn the_nine_read_as_they_say() {
    let counts: Vec<_> = ALL
        .iter()
        .map(|(name, text)| {
            let r = Recipe::read(text).unwrap_or_else(|e| panic!("{}", e.in_file(name)));
            assert_eq!(r.text(), *text);
            let settings: usize = r.stages().iter().map(|s| s.settings.len()).sum();
            (*name, r.stages().len(), settings, r.cables().len(), r.starts().len(), r.expects().len())
        })
        .collect();
    // Counted in the files by awk: named, set (less `recipe`'s own), arrows, starts, expects.
    assert_eq!(
        counts,
        [
            ("phone", 4, 9, 0, 0, 1),
            ("bongo", 9, 11, 11, 1, 2),
            ("lead", 12, 21, 15, 1, 1),
            ("sequence", 10, 14, 11, 1, 1),
            ("sweep", 12, 19, 15, 2, 1),
            ("generator", 11, 22, 10, 0, 1),
            ("bass", 11, 18, 17, 1, 2),
            ("door", 13, 12, 19, 1, 2),
            ("drone", 17, 27, 19, 0, 1),
        ]
    );
}

#[test]
fn a_patch_is_taken_apart() {
    let r = Recipe::read_for(BONGO, Tool::Lunchbox).unwrap();
    assert_eq!((r.tool(), r.seed(), r.length().unwrap().value.text()), (Tool::Lunchbox, 1, "30 s"));
    assert!(r.rate().is_none());
    let scale = r.stage("scale").unwrap();
    assert_eq!((scale.unit.as_str(), scale.line), ("quantize", 15));
    let steps = &scale.setting("steps").unwrap().value;
    assert_eq!(steps.items(), ["0 cents", "300 cents", "500 cents", "700 cents", "1000 cents"]);
    assert_eq!(steps.file(), None);
    let cables: Vec<String> = r
        .cables()
        .iter()
        .map(|c| format!("{} {} {}", c.from, c.to, c.by.as_deref().unwrap_or("-")))
        .collect();
    assert_eq!(cables[2], "tune scale 0.9 octaves");
    assert_eq!(cables[5], "gate.level skin.pitch 0.12 octaves");
    assert_eq!(cables[7..], ["skin bend -", "bend steady -", "steady gate -", "gate out 0.8"]);
    assert_eq!(r.starts(), [Start { from: Jack { name: "beat".into(), jack: None }, line: 49 }]);
}

#[test]
fn a_changed_value_changes_nothing_else() {
    for (name, text) in ALL {
        let r = Recipe::read(text).unwrap();
        let mut set = vec![("recipe".to_owned(), "seed".to_owned())];
        for s in r.stages() {
            set.extend(s.settings.iter().map(|c| (s.name.clone(), c.control.clone())));
        }
        for (stage, control) in set {
            let value = if stage == "recipe" { "987654321" } else { "987.654 made-up" };
            let mut new = r.clone();
            new.set(&stage, &control, value).unwrap();
            // The one line, by hand.
            let by_hand: Vec<String> = text
                .split_inclusive('\n')
                .map(|l| match l.strip_prefix(&format!("{stage}.{control} = ")) {
                    Some(rest) => {
                        let end = rest.find(" #").unwrap_or(rest.len());
                        let old = rest[..end].trim_end();
                        format!("{stage}.{control} = {value}{}", &rest[old.len()..])
                    }
                    None => l.to_owned(),
                })
                .collect();
            assert_eq!(new.text(), by_hand.concat(), "{name}: {stage}.{control}");
            assert_ne!(new.text(), text);
            assert_ne!(new.id(&made_up(&new)).unwrap(), r.id(&made_up(&r)).unwrap());
            let old = match stage.as_str() {
                "recipe" => r.seed().to_string(),
                s => r.stage(s).unwrap().setting(&control).unwrap().value.text().to_owned(),
            };
            new.set(&stage, &control, &old).unwrap();
            assert_eq!(new.text(), text);
        }
    }
}

#[test]
fn a_value_not_there_yet_gets_a_line() {
    let mut r = Recipe::read(futz("a = drive\na.bias = 1   # x\n\nb = eq")).unwrap();
    r.set("a", "drive", "3 dB").unwrap();
    r.set("b", "hpf.freq", "80 Hz").unwrap();
    assert_eq!(r.text(), futz("a = drive\na.bias = 1   # x\na.drive = 3 dB\n\nb = eq\nb.hpf.freq = 80 Hz"));

    let mut windows = Recipe::read(lunchbox("line = midi\n").replace('\n', "\r\n")).unwrap();
    windows.set("line", "file", "\"take 1.mid\"").unwrap();
    windows.set("recipe", "length", "2 min").unwrap();
    windows.set("recipe", "rate", "96 kHz").unwrap();
    let want = "recipe = lunchbox\nrecipe.format = 1\nrecipe.seed = 1\nrecipe.length = 2 min\nrecipe.rate = 96 kHz\n\
                line = midi\nline.file = \"take 1.mid\"\n";
    assert_eq!(windows.text(), want.replace('\n', "\r\n"));
}

#[test]
fn a_value_that_wouldnt_read_changes_nothing() {
    let mut r = Recipe::read(futz("grit = drive\ngrit.drive = 1 dB\n")).unwrap();
    let before = r.text().to_owned();
    for (stage, control, value, said) in [
        ("grti", "drive", "1", "no grti is named here. Did you mean grit?"),
        ("grit", "drive", "", "grit.drive is set to nothing"),
        ("grit", "drive", "3 dB # more", "3 dB # more isn't one value"),
        ("grit", "drive", "3 dB\ngrit.bias = 1", "3 dB?grit.bias = 1 isn't one value"),
        ("grit", "bias = 1\ngrit.mix", "1", "1 isn't one value"),
        ("grit", "drive", "\"a", "a file's name has no closing quote"),
        ("grit", "seed", "4", "grit.seed isn't yours to set"),
        ("recipe", "seed", "-1", "recipe.seed is a whole number"),
        ("recipe", "length", "3 s", "recipe.length isn't for futz"),
        ("recipe", "format", "2", "this recipe is in format 2"),
    ] {
        match r.set(stage, control, value) {
            Err(e) => assert!(e.contains(said), "{e}"),
            Ok(()) => panic!("{stage}.{control} = {value}"),
        }
        assert_eq!(r.text(), before);
    }
}

#[test]
fn the_ids_are_those_worked_out_elsewhere() {
    for ((name, text), (_, want)) in ALL.iter().zip(IDS) {
        assert_eq!(id(text), want, "{name}");
    }
    let r = Recipe::read(PHONE).unwrap();
    assert_eq!(r.id(&Hashes::new()).unwrap().short(), "feb37dc1");
}

#[test]
fn what_doesnt_make_the_sound_keeps_the_id() {
    for ((name, text), (_, want)) in ALL.iter().zip(IDS) {
        let lines = |f: &dyn Fn(&str) -> String| text.lines().map(f).collect::<String>();
        let bare = |l: &str| match l.find(" #") {
            Some(i) if !l.contains('"') => l[..i].to_owned(),
            _ if l.starts_with('#') => String::new(),
            _ => l.to_owned(),
        };
        let kept = [
            ("no comments", lines(&|l| bare(l) + "\n")),
            ("more comments", lines(&|l| l.to_owned() + " # \"more, = -> \n")),
            ("no blank lines", lines(&|l| if l.is_empty() { String::new() } else { l.to_owned() + "\n" })),
            ("blank lines", lines(&|l| format!("\n \t \n{l}\n"))),
            ("Windows endings", text.replace('\n', "\r\n")),
            ("no last newline", text.trim_end().to_owned()),
            ("a mark before it", format!("\u{feff}{text}")),
            ("tight", lines(&|l| bare(l).replace(" = ", "=").replace(" -> ", "->").replace(", ", ",") + "\n")),
            ("loose", lines(&|l| match bare(l) {
                b if b.contains('"') => b,
                b => format!("\t{}  ", b.replace(' ', "   ").replace(',', " ,\u{a0}")),
            } + "\n")),
            (
                "units closed up",
                lines(&|l| {
                    let mut l = bare(l);
                    for unit in ["Hz", "kHz", "ms", "s", "min", "dB", "%", "cents", "octaves", "octave"] {
                        for digit in '0'..='9' {
                            let (apart, end) = (format!("{digit} {unit}"), format!("{digit}{unit}"));
                            l = match l.strip_suffix(&apart) {
                                Some(before) => format!("{before}{end}"),
                                None => l.replace(&format!("{apart},"), &format!("{end},")),
                            };
                        }
                    }
                    l + "\n"
                }),
            ),
            (
                "no expects",
                lines(&|l| if l.starts_with("expect") { String::new() } else { l.to_owned() + "\n" }),
            ),
            ("another expect", format!("{text}\nexpect dc under 0.1 FS\n")),
            (
                "no starts",
                lines(&|l| if l.ends_with("recipe.starts") { String::new() } else { l.to_owned() + "\n" }),
            ),
        ];
        for (what, new) in kept {
            assert_eq!(id(&new), want, "{name}, {what}:\n{new}");
        }
    }
}

#[test]
fn what_makes_the_sound_moves_the_id() {
    let (mut moved, mut refused) = (0, 0);
    for ((name, text), (_, was)) in ALL.iter().zip(IDS) {
        let lines: Vec<&str> = text.lines().collect();
        let makes = |l: &str| {
            !(l.is_empty() || l.starts_with('#') || l.starts_with("expect") || l.ends_with("recipe.starts"))
        };
        let mut try_one = |what: &str, new: Vec<&str>| match Recipe::read(new.join("\n")) {
            Ok(r) => {
                moved += 1;
                assert_ne!(r.id(&made_up(&r)).unwrap().to_string(), was, "{name}, {what}");
            }
            Err(_) => refused += 1,
        };
        for (i, line) in lines.iter().enumerate().filter(|(_, l)| makes(l)) {
            let mut without = lines.clone();
            without.remove(i);
            try_one(&format!("without {line}"), without);
            if let Some(next) = (i + 1..lines.len()).find(|n| makes(lines[*n]) && lines[*n] != *line) {
                let mut swapped = lines.clone();
                swapped.swap(i, next);
                try_one(&format!("{line} moved down"), swapped);
            }
        }
        // A name everywhere it's used, and a unit.
        let r = Recipe::read(text).unwrap();
        for s in r.stages() {
            let other = text.replace(&format!("{} = {}", s.name, s.unit), &format!("{} = other", s.name));
            try_one(&format!("{} another unit", s.name), other.lines().collect());
        }
    }
    assert!(moved > 400, "only {moved} read, and {refused} didn't");
}

#[test]
fn a_quoted_files_contents_are_in_the_id_and_its_name_isnt() {
    let dir = Scratch::new("file-recipe-files");
    let (a, b) = (dir.path().join("hall #2.wav"), dir.path().join("b.wav"));
    std::fs::write(&a, "one").unwrap();
    std::fs::write(&b, "one").unwrap();
    let text = futz(
        "hall = convolve\nhall.ir = \"hall #2.wav\"   # the big one\nagain = convolve\nagain.ir = \"hall #2.wav\"\n",
    );
    let r = Recipe::read(&text).unwrap();
    assert_eq!(r.stages()[0].settings[0].value.file(), Some("hall #2.wav"));
    assert_eq!(r.files(), [("hall #2.wav", 5)]);
    let hashes = r.hashes(dir.path()).unwrap();
    // sha256sum's, of `one`.
    assert_eq!(hashes["hall #2.wav"], "7692c3ad3540bb803c020b3aee66cd8887123234ea0c6e7143c0add73ff431ed");
    let was = r.id(&hashes).unwrap();
    let renamed = Recipe::read(text.replace("hall #2", "b")).unwrap();
    assert_eq!(renamed.id(&renamed.hashes(dir.path()).unwrap()).unwrap(), was);
    std::fs::write(&a, "two").unwrap();
    assert_ne!(r.id(&r.hashes(dir.path()).unwrap()).unwrap(), was);
    assert_eq!(r.id(&hashes).unwrap(), was, "by the hashes a sidecar kept");
    assert_eq!(r.id(&Hashes::new()).unwrap_err(), "no hash for \"hall #2.wav\"");

    std::fs::remove_file(&a).unwrap();
    std::fs::create_dir(&a).unwrap();
    assert_eq!(
        r.hashes(dir.path()).unwrap_err().to_string(),
        "line 5: \"hall #2.wav\" can't be read: it isn't a file"
    );
    std::fs::remove_dir(&a).unwrap();
    assert_eq!(r.hashes(dir.path()).unwrap_err().to_string(), "line 5: there's no file \"hall #2.wav\"");
}

#[test]
fn a_hash_a_quote_and_a_note() {
    let r = Recipe::read(lunchbox(
        "a = b # c\na.note = C#3\na.notes = C#3, Bb1 #, D2\na.file = \"hall #2.wav\"\na.two = \"a, b.wav\", \"c.wav\"#x\n",
    ));
    assert_eq!(
        r.unwrap_err().to_string(),
        "line 9: a.two is \"c.wav\"#x: a file is in double quotes, with nothing else"
    );
    let r = Recipe::read(lunchbox(
        "a = b # c\na.note = C#3\na.notes = C#3, Bb1 #, D2\na.file = \"hall #2.wav\"\na.two = \"a, b.wav\", \"c.wav\"\n",
    ))
    .unwrap();
    let a = &r.stages()[0];
    let is: Vec<_> = a.settings.iter().map(|s| (s.value.items(), s.value.file())).collect();
    assert_eq!(a.unit, "b");
    assert_eq!(is[0], (vec!["C#3"], None));
    assert_eq!(is[1], (vec!["C#3", "Bb1"], None));
    assert_eq!(is[2], (vec!["\"hall #2.wav\""], Some("hall #2.wav")));
    assert_eq!(is[3], (vec!["\"a, b.wav\"", "\"c.wav\""], None));
    assert_eq!(r.files().len(), 3);
}

#[test]
fn a_line_is_evened_out() {
    let r = Recipe::read(lunchbox(
        "a=b\na.x=\t3  (234   us)\na.y = dial   3\na.w =Q 0.71\na.z= -3   dB ,4 : 1,.5\u{b5}s\nb=c\na->b.x   by  \u{2212}2   octaves\n",
    ))
    .unwrap();
    assert_eq!(
        r.sound(&Hashes::new()).unwrap(),
        "recipe = lunchbox\nrecipe.format = 1\nrecipe.seed = 1\nrecipe.length = 1s\na = b\na.x = 3 (234us)\n\
         a.y = dial 3\na.w = Q 0.71\na.z = -3dB, 4 : 1, .5\u{b5}s\nb = c\na -> b.x by \u{2212}2octaves\n"
    );
}

#[test]
fn each_fault_is_said_with_its_line() {
    for (text, line, said) in [
        ("", 1, "there's nothing in this recipe"),
        ("# only this\n\n", 1, "there's nothing in this recipe"),
        (
            "\ngrit = drive\nrecipe.format = 1\nrecipe.seed = 1",
            2,
            "the first line says which tool prints this: recipe = futz",
        ),
        (
            "recipe = fuzt\nrecipe.format = 1\nrecipe.seed = 1",
            1,
            "fuzt doesn't print recipes: futz and lunchbox do. Did you mean futz?",
        ),
        ("recipe = futz\nrecipe.format = 1", 1, "recipe.seed has to be there: any whole number"),
        ("recipe = futz\nrecipe.seed = 1", 1, "recipe.format has to be there: the format it's in, 1"),
        (
            "recipe = lunchbox\nrecipe.format = 1\nrecipe.seed = 1",
            1,
            "recipe.length has to be there: how long the print is",
        ),
        ("recipe = futz\nrecipe.format = 1.0\nrecipe.seed = 1", 2, "recipe.format is 1, not 1.0"),
        ("recipe = futz\nrecipe.format = 0\nrecipe.seed = 1", 2, "recipe.format is 1, not 0"),
        (
            "recipe = futz\nrecipe.format = 1\nrecipe.seed = +1",
            3,
            "recipe.seed is a whole number up to 18446744073709551615, not +1",
        ),
        (
            "recipe = futz\nrecipe.format = 1\nrecipe.seed = 18446744073709551616",
            3,
            "recipe.seed is a whole number up to 18446744073709551615, not 18446744073709551616",
        ),
    ] {
        assert_eq!(faults(text), [(line, said.to_owned())], "{text}");
    }
    for (rest, said) in [
        ("recipe = futz", "recipe says which tool prints this, once, on the first line"),
        (
            "recipe.length = 3 s",
            "recipe.length isn't for futz: a print is as long as its source, and its tails",
        ),
        ("recipe.rate = 48 kHz", "recipe.rate isn't for futz: a print is at its source's rate"),
        ("recipe.sed = 3", "no sed in recipe: it has format, seed, length and rate. Did you mean seed?"),
        ("recipe.starts = 3", "recipe.starts takes a cable, as in beat -> recipe.starts"),
        ("recipe.seed = 2", "recipe.seed is set already, on line 3"),
        ("a = drive\nb = drive\na = eq", "a is named already, on line 4"),
        ("a =", "a is what? A unit's name comes after the ="),
        ("= drive", "there's no name before the ="),
        (
            "Grit = drive",
            "Grit can't be a name: names are lower-case letters, digits and hyphens, a letter first",
        ),
        (
            "2nd = drive",
            "2nd can't be a name: names are lower-case letters, digits and hyphens, a letter first",
        ),
        (
            "gr\u{ef}t = drive",
            "gr?t can't be a name: names are lower-case letters, digits and hyphens, a letter first",
        ),
        (
            "a = drive 2",
            "drive 2 can't be a unit: names are lower-case letters, digits and hyphens, a letter first",
        ),
        (
            "a = drive\na..x = 1",
            "a..x can't be a control: names are lower-case letters, digits and hyphens, a letter first",
        ),
        ("a = drive\na.x =   # 3", "a.x is set to nothing"),
        ("a = drive\na.x = 1\na.x = 1", "a.x is set already, on line 5"),
        ("a = drive\na.seed = 1", "a.seed isn't yours to set: it comes from recipe.seed and the name a"),
        ("a = drive\na.x = 1 = 2", "a.x is set on this line, so it can't have another ="),
        ("a = drive\na.x = 1 -> a", "a.x is set on this line, so it can't have a cable too"),
        ("a = drive\na.x = A2,, A3", "a.x has a comma with nothing beside it"),
        ("a = drive\na.x = A2,", "a.x has a comma with nothing beside it"),
        ("a = drive\na.x = \"a.wav", "a file's name has no closing quote"),
        ("a = drive\na.x = \"\"", "a.x names no file: there's nothing in the quotes"),
        (
            "a = drive\na.x = \"a.wav\" loud",
            "a.x is \"a.wav\" loud: a file is in double quotes, with nothing else",
        ),
        ("grit.drive = 3 dB", "no grit is named here"),
        (
            "a = drive\ngrit drive",
            "grit drive isn't a line a recipe has: they name, set (=), join (->) or expect",
        ),
        ("a = drive\nb = eq\na -> b", "futz has no cables: its stages run in the order they're named"),
        ("a = drive\nexpect finite yes on a", "futz prints one file, so there's no on"),
        ("a = drive # \u{7}", "there's a character on this line that can't be seen"),
        ("# hidden\ra = drive", "there's a character on this line that can't be seen"),
    ] {
        let last = 3 + rest.lines().count();
        assert_eq!(faults(&futz(rest)), [(last, said.to_owned())], "{rest}");
    }
    for (cable, said) in [
        ("a -> c", "no c is named here"),
        ("beet -> a", "no beet is named here. Did you mean beat?"),
        ("a -> ", "a cable goes from something to something: there's a -> with nothing beside it"),
        ("-> a", "a cable goes from something to something: there's a -> with nothing beside it"),
        ("a -> beat by", "by how much, into beat?"),
        ("a by 3 -> beat", "by belongs after what a cable goes into, not what it comes from"),
        ("a -> beat times 3", "times 3 doesn't belong after beat: only by does"),
        (
            "a -> beat.rate -> a",
            "beat.rate is in the middle of a row, so it would be a way in and out: end this line there",
        ),
        ("a -> recipe.starts by 2", "a cable to recipe.starts has a line to itself, with no by"),
        ("beat -> a -> recipe.starts", "a cable to recipe.starts has a line to itself, with no by"),
        ("recipe.starts -> a", "nothing comes out of recipe.starts"),
        ("a -> recipe", "the one jack recipe has is recipe.starts, for what starts a note"),
        ("a -> recipe.seed", "the one jack recipe has is recipe.starts, for what starts a note"),
        ("a -> A.x", "A.x can't be a jack: names are lower-case letters, digits and hyphens, a letter first"),
        ("a -> beat by 1 = 2", "a cable sets nothing and names no file, so it has no = or quotes"),
        ("a -> \"x.wav\"", "a cable sets nothing and names no file, so it has no = or quotes"),
        ("expect finite yes on beet", "no beet is named here. Did you mean beat?"),
        ("recipe.rate = \"x\"", "recipe.rate is a figure: only a file is in quotes"),
    ] {
        assert_eq!(
            faults(&lunchbox(&format!("a = fold\nbeat = clock\n{cable}"))),
            [(7, said.to_owned())],
            "{cable}"
        );
    }
}

#[test]
fn all_the_faults_are_said_and_each_once() {
    let text =
        futz("grit.bias = 1\ngrit = drive\ngrit.drive =\ngrti.mix = 50 %\nBad = eq\nBad.trim = 1 dB\nwhat\n");
    let e = Recipe::read(text).unwrap_err();
    assert_eq!(
        e.in_file("phone.recipe"),
        "phone.recipe:4: grit is set before it's named, on line 5\n\
         phone.recipe:6: grit.drive is set to nothing\n\
         phone.recipe:7: no grti is named here. Did you mean grit?\n\
         phone.recipe:8: Bad can't be a name: names are lower-case letters, digits and hyphens, a letter first\n\
         phone.recipe:10: what isn't a line a recipe has: they name, set (=), join (->) or expect"
    );
}

#[test]
fn a_cable_may_come_before_its_ends_are_named() {
    let r = Recipe::read(lunchbox("a -> b\na = noise\nb = output\n")).unwrap();
    assert_eq!(r.cables().len(), 1);
}

#[test]
fn a_newer_format_or_the_other_tools_is_said_alone() {
    for format in ["2", "99999999999999999999"] {
        let text = format!("recipe = vst {{\n  Bad\nrecipe.format = {format}   # so there\ngrit ~ 3\n");
        assert_eq!(
            faults(&text),
            [(3, format!("this recipe is in format {format}, and this reads format 1"))]
        );
    }
    let e = Recipe::read_for(BONGO.replace("beat.rate = 7 Hz", "??"), Tool::Futz).unwrap_err();
    assert_eq!(e.to_string(), "line 3: this is a recipe for lunchbox, not futz");
    let e = Recipe::read_for(PHONE, Tool::Lunchbox).unwrap_err();
    assert_eq!(e.0.len(), 1);
}

#[test]
fn an_expectation_is_taken_apart() {
    let read = |line: &str| {
        let r = Recipe::read(lunchbox(&format!("bass = output\n{line}\n")))
            .unwrap_or_else(|e| panic!("{line}: {e}"));
        r.expects()[0].clone()
    };
    let s = |s: &str| s.to_owned();
    // Section 8's two tables.
    for (line, wanted) in [
        ("expect true_peak under -1 dBTP", Wanted::Under(s("-1 dBTP"))),
        ("expect lufs over  -30   LUFS", Wanted::Over(s("-30 LUFS"))),
        ("expect lufs between -20 LUFS and -16 LUFS", Wanted::Between(s("-20 LUFS"), s("-16 LUFS"))),
        (
            "expect pitch is 110 Hz within 5 cents",
            Wanted::Is { value: s("110 Hz"), within: Some(s("5 cents")) },
        ),
        ("expect ticks is 0", Wanted::Is { value: s("0"), within: None }),
        ("expect finite yes", Wanted::Yes),
        ("expect finite no", Wanted::No),
    ] {
        let e = read(line);
        assert_eq!((e.wanted, e.needs.len(), e.line), (wanted, 0, 6));
        assert_eq!((e.from, e.to, e.on, e.down_to, e.why), (None, None, None, None, None));
        assert_eq!(e.counting, None);
    }
    let e = read("expect ticks is 0 from 1 s to 2 s on bass down to -50 dBFS # the brief's");
    assert_eq!((e.from, e.to, e.on), (Some(s("1 s")), Some(s("2 s")), Some(s("bass"))));
    assert_eq!((e.down_to, e.why), (Some(s("-50 dBFS")), Some(s("the brief's"))));
    let e = read("expect ticks is 0 down to -46 dBFS counting over -46 dBFS # a saw's own edges");
    assert_eq!((e.down_to, e.counting, e.to), (Some(s("-46 dBFS")), Some(s("-46 dBFS")), None));
    let e = read("expect silences -60 dBFS for 0.5 s is 0 counting over 3 dB");
    assert_eq!((e.needs, e.counting), (vec![s("-60 dBFS"), s("0.5 s")], Some(s("3 dB"))));
    let e = read("expect level under -80 dBFS on bass from 29.5 s");
    assert_eq!((e.from, e.to, e.on), (Some(s("29.5 s")), None, Some(s("bass"))));
    assert_eq!(read("expect falls_by 60 dB under 0.5 s").needs, ["60 dB"]);
    let e = read("expect band 5 kHz to 20 kHz between -40 dB and -30 dB from 0 s to 1 s");
    assert_eq!((e.needs, e.to), (vec![s("5 kHz"), s("20 kHz")], Some(s("1 s"))));

    for (line, said) in [
        ("expect", "expect what? A measure comes next, as in expect true_peak under -1 dBTP"),
        ("expect level", "expect level doesn't say what's wanted: under, over, between, is, yes or no"),
        (
            "expect level about -3 dB",
            "expect level doesn't say what's wanted: under, over, between, is, yes or no",
        ),
        ("expect True under 1", "True isn't a measure's name"),
        ("expect level under", "a figure is missing after under"),
        ("expect level under from 3 s", "a figure is missing after under"),
        ("expect level under loud", "loud isn't a figure"),
        ("expect level under 3 dB to 5 dB", "to doesn't belong after under"),
        ("expect level under 3 dB under 5 dB", "under doesn't belong after under"),
        ("expect level between 3 dB", "between wants two figures, with and in the middle"),
        (
            "expect level under 3 dB down",
            "down doesn't belong there: from, on, down to or counting over might",
        ),
        ("expect finite yes please", "please doesn't belong there: from, on, down to or counting over might"),
        ("expect finite yes on", "on what? An output's name comes next"),
        ("expect level under 3 dB from 1 s from 2 s", "from is there twice"),
        (
            "expect ticks is 0 counting -46 dBFS",
            "counting doesn't belong there: from, on, down to or counting over might",
        ),
        ("expect ticks is 0 counting over", "a figure is missing after counting over"),
        ("expect level under 3 dB for 5 s", "for doesn't belong after under"),
    ] {
        let was = faults(&lunchbox(&format!("bass = output\n{line}")));
        assert_eq!(was, [(6, said.to_owned())], "{line}");
    }
}

#[test]
fn expect_is_a_name_like_any_other() {
    let r = Recipe::read(lunchbox("expect = fold\nexpect.gain = 1\nexpect -> expect\n")).unwrap();
    assert_eq!((r.stages().len(), r.cables().len(), r.expects().len()), (1, 1, 0));
}

#[test]
fn a_names_chance_is_its_own() {
    let r = Recipe::read(BONGO).unwrap();
    // Worked out by the same script as the IDs.
    assert_eq!(r.seed_of("tune"), 6971581402046791961);
    assert_eq!(r.seed_of("grit"), 12196864823493952666);
    let more = Recipe::read(BONGO.replace("beat = clock", "new = random\nbeat = clock")).unwrap();
    assert_eq!(more.seed_of("tune"), 6971581402046791961);
}

#[test]
fn any_bytes_are_read_or_refused() {
    let bits = |n: u64, what: u64| core_rng::mix(n << 8 | what);
    let odd: [&[u8]; 12] = [
        b"\"",
        b" #",
        b"->",
        b"=",
        b",",
        b".",
        b"\r",
        b"\n",
        b"\xff",
        b"\0",
        "\u{2212}\u{feff}".as_bytes(),
        b" by ",
    ];
    let mut read = 0;
    let scraps = if std::env::var_os("FAMILY_SLOW").is_some() { 200_000 } else { 10_000 };
    for n in 0..scraps {
        let text = ALL[n as usize % ALL.len()].1.as_bytes();
        let from = bits(n, 0) as usize % text.len();
        // Half keep the first lines, or few would get past them.
        let from = if n % 2 == 0 { 0 } else { from };
        let to = from + bits(n, 1) as usize % (text.len() - from + 1);
        let mut some = text[from..to].to_vec();
        for k in 0..bits(n, 2) % 4 {
            let at = bits(n, 3 + k) as usize % (some.len() + 1);
            let new = odd[bits(n, 9 + k) as usize % odd.len()];
            some.splice(at..at, new.iter().copied());
        }
        match Recipe::read(&some) {
            Ok(r) => {
                read += 1;
                assert_eq!(r.text().as_bytes(), some);
                r.id(&made_up(&r)).unwrap();
            }
            Err(e) => {
                let lines = 1 + some.iter().filter(|b| **b == b'\n').count();
                assert!(
                    !e.0.is_empty() && e.0.iter().all(|f| (1..=lines).contains(&f.line) && f.said.is_ascii())
                );
                assert!(e.0.is_sorted_by_key(|f| f.line));
            }
        }
    }
    assert!(read > scraps / 30, "{read}");
}
