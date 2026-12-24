//! A recipe's `expect` lines as a print's checks, and which print is whose. The lines are held to the family's
//! `RFC-recipe.md`, section 8, and to the sketches' own specs, which were written before there were any.

use std::path::{Path, PathBuf};

use analyze_testkit::signal::{faded, sine};
use core_scratch::Scratch;
use file_recipe::{Hashes, Recipe};
use file_wav::{Bext, Chunk, Format, Writer};
use serde_json::{Value, json};

use super::*;
use crate::{Expect, Verdict};

const LUNCHBOX: &str = "recipe = lunchbox\nrecipe.format = 1\nrecipe.seed = 7\nrecipe.length = 1 s\n\
                        beat = clock\nbass = output\ndrums = output\n";
const FUTZ: &str = "recipe = futz\nrecipe.format = 1\nrecipe.seed = 7\ngrit = drive\n";

/// The plan for the bass, with a start at 0.25 s.
fn planned(head: &str, lines: &str) -> Result<PrintPlan, String> {
    let recipe = Recipe::read(format!("{head}{lines}\n")).unwrap_or_else(|e| panic!("{lines}: {e}"));
    let output = (head == LUNCHBOX).then_some("bass");
    PrintPlan::from_recipe(&recipe, "a print", output, &[0.25]).map_err(|f| f.to_string())
}

/// The one line's check, with no pack round it.
fn one(line: &str) -> PrintCheck {
    let mut plan = planned(FUTZ, line).unwrap_or_else(|e| panic!("{line}: {e}"));
    assert_eq!((plan.checks.len(), plan.pack.is_none()), (1, true));
    plan.checks.remove(0)
}

#[test]
fn a_line_asks_for_what_the_rfc_says_it_does() {
    let (none, any) = (f64::NEG_INFINITY, f64::INFINITY);
    let range = |min, max| Expect::Range { min, max };
    for (line, expect) in [
        ("true_peak under -1 dBTP", range(none, -1.0)),
        ("loudness over -30 LUFS", range(-30.0, any)),
        ("loudness between -20 LUFS and -16 lufs", range(-20.0, -16.0)),
        ("loudness is -14 LUFS within 1 dB", Expect::Near { value: -14.0, tol: 1.0 }),
        ("pitch is 110 Hz within 0.3 Hz", Expect::Near { value: 110.0, tol: 0.3 }),
        ("pitch is A2 within 0.3 Hz", Expect::Near { value: 110.0, tol: 0.3 }),
        ("band 5 kHz to 20 kHz under -40 dBFS", range(none, -40.0)),
        ("falls_by 60 dB under 500 ms", range(none, 0.5)),
        ("ticks is 0 down to -50 dBFS", Expect::Near { value: 0.0, tol: 0.0 }),
        ("length is 30 s", Expect::Near { value: 30.0, tol: 0.0 }),
        ("finite yes", Expect::Holds(true)),
        ("finite no", Expect::Holds(false)),
        // Off to either side: a mean of -0.5 isn't under 0.003 of it.
        ("dc under 0.003 FS", range(-0.003, 0.003)),
    ] {
        assert_eq!(one(&format!("expect {line}")).expect, expect, "{line}");
    }
    // As many cents down as up.
    let Expect::Range { min, max } = one("expect pitch is 440 Hz within 100 cents").expect else {
        panic!("it's a range")
    };
    // The semitones either side of A, as any table of notes has them.
    assert!((min - 415.305).abs() < 1e-3 && (max - 466.164).abs() < 1e-3, "{min} {max}");

    let c = one("expect ticks is 0 from 1 s to 1500 ms down to -46 dBFS counting over -48 dBFS # its edges");
    assert_eq!((c.from_secs, c.to_secs, c.down_to_dbfs), (Some(1.0), Some(1.5), Some(-46.0)));
    assert_eq!((c.over_dbfs, c.why.as_deref()), (Some(-48.0), Some("its edges")));
    let c = one("expect band 5 kHz to 20 kHz under -40 dBFS from 2 s");
    assert_eq!((c.low_hz, c.high_hz), (Some(5000.0), Some(20_000.0)));
    assert_eq!((c.from_secs, c.to_secs), (Some(2.0), None));
    assert_eq!(one("expect falls_by 60 dB under 0.5 s").by_db, Some(60.0));
    let c = one("expect silences -60 dBFS for 0.5 s is 0");
    assert_eq!((c.under_dbfs, c.over_secs), (Some(-60.0), Some(0.5)));
}

#[test]
fn every_measure_has_a_line_but_the_one_that_names_a_file() {
    for m in PrintMeasure::ALL {
        match m.in_a_recipe() {
            Some(line) => assert_eq!(one(line).measure, *m, "{line}"),
            None => assert_eq!(*m, PrintMeasure::SameAs),
        }
    }
}

/// The sketches were held to specs before a recipe could say any of it: the same lines ask for the same.
#[test]
fn the_sketches_specs_can_be_said_as_lines() {
    let ends = "expect peak between -8 dBFS and -0.9 dBFS\nexpect peak under -80 dBFS from 29.9 s\nexpect length is 30 s\n";
    let sweep = include_str!("../../../../synth/lpg/examples/sketches/4-timbre-sweep.toml");
    let sweeps = "expect pitch is 110 Hz within 0.3 Hz from 1 s to 2 s\n\
                  expect pitch is 110 Hz within 0.3 Hz from 16 s to 17 s\n\
                  expect ticks is 0 down to -15 dBFS   # the triangle's corners\n\
                  expect ticks is 0 to 5 s down to -25 dBFS\n\
                  expect ticks is 0 from 15 s down to -50 dBFS";
    // A stretch has a start, in a recipe, so it's said.
    let sweeps = sweeps.replace("is 0 to 5 s", "is 0 from 0 s to 5 s");
    let slopes = include_str!("../../../../synth/lpg/examples/sketches/5-function-generator.toml");
    let slope = "expect ticks is 0 down to -46 dBFS counting over -46 dBFS   # the saws' own edges";
    for (spec, own) in [(sweep, sweeps.as_str()), (slopes, slope)] {
        let bare = |p: PrintPlan| -> Vec<PrintCheck> {
            let start = |s: Option<f64>| s.filter(|s| *s > 0.0);
            let of = |c: PrintCheck| PrintCheck { why: None, from_secs: start(c.from_secs), ..c };
            p.checks.into_iter().map(of).collect()
        };
        let theirs = bare(PrintPlan::from_toml(spec).unwrap());
        assert_eq!(bare(planned(LUNCHBOX, &format!("{ends}{own}")).unwrap()), theirs);
    }
}

#[test]
fn what_cant_be_asked_for_is_refused_with_its_line() {
    for (line, why) in [
        ("lufs under -1 LUFS", "lufs isn't a measure of a print. There's finite, peak"),
        ("thd under -80 dB", "thd isn't a measure of a print"),
        ("same_as yes", "only a spec can name one"),
        ("peak yes", "peak is a figure, as in: expect peak under"),
        ("finite under 3 dB", "finite is yes or no"),
        ("peak under -1", "peak: -1 isn't in dBFS"),
        ("peak under -1 dB", "peak: -1 dB isn't in dBFS"),
        ("peak under -1 dBTP", "isn't in dBFS"),
        ("dc under -0.1 FS", "either way"),
        ("peak is -3 dBFS", "how near?"),
        ("peak is -3 dBFS within 1 dBFS", "within: 1 dBFS isn't in dB,"),
        ("peak is -3 dBFS within -1 dB", "can't be under 0"),
        ("peak between -1 dBFS and -8 dBFS", "the lower comes first"),
        ("ticks is 0", "how small a one has to be ruled out"),
        ("ticks is 0 dB down to -50 dBFS", "0 dB isn't a count"),
        ("ticks is 0 down to -50 dBFS counting over -40 dBFS", "it can't be sure of what it doesn't count"),
        ("peak under -1 dBFS down to -50 dBFS", "down to is for ticks, not peak"),
        ("peak under -1 dBFS counting over -50 dBFS", "counting over is for ticks, not peak"),
        ("length is 30 s from 1 s", "of the whole of it"),
        ("level under -80 dBFS from 3", "from = 3 needs its unit"),
        ("level under -80 dBFS from dial 3", "isn't a figure"),
        ("level under -80 dBFS from 3 s to 2 s", "isn't under 2"),
        ("falls_by under 1 s", "falls_by needs by_db, straight after it"),
        ("band 5 kHz under -40 dBFS", "band needs low_hz and high_hz"),
        ("peak 5 kHz under -40 dBFS", "takes no figure"),
        ("pitch is 110 within 5 cents", "needs its unit"),
        ("begins under -60 dBFS on beat", "on wants one of the outputs, and beat is clock"),
    ] {
        let e = planned(LUNCHBOX, &format!("expect {line}")).unwrap_err();
        assert!(e.starts_with("line 8: ") && e.contains(why), "{line}\ngave: {e}");
    }
    // All of them at once.
    let e = planned(LUNCHBOX, "expect peak yes\nexpect finite yes\nexpect lufs yes").unwrap_err();
    assert!(e.lines().count() == 2 && e.contains("line 10: "), "{e}");
}

#[test]
fn a_lunchbox_print_is_held_to_the_pack_too_and_a_futz_print_isnt() {
    let ticks = |p: PrintPlan| -> Vec<_> {
        let all = p.checks.into_iter().filter(|c| c.measure == PrintMeasure::Ticks);
        all.map(|c| (c.from_pack, c.down_to_dbfs)).collect()
    };
    let bare = planned(LUNCHBOX, "").unwrap();
    assert_eq!((bare.checks.len(), bare.print.seed), (6, Some(7)));
    assert_eq!(ticks(bare), [(true, Some(-50.0))]);
    // Its own in the pack's place; looser, only with a comment, and of a stretch, beside it.
    let line = |at: &str| format!("expect ticks is 0 {at}");
    assert_eq!(ticks(planned(LUNCHBOX, &line("down to -55 dBFS")).unwrap()), [(false, Some(-55.0))]);
    let e = planned(LUNCHBOX, &line("down to -30 dBFS")).unwrap_err();
    assert!(
        e.starts_with("line 8: ticks: it's looser")
            && e.ends_with("say why, in a comment at the end of the line"),
        "{e}"
    );
    let e = planned(LUNCHBOX, &line("down to -50 dBFS counting over -50 dBFS")).unwrap_err();
    assert!(e.contains("say why"), "{e}");
    let why = line("down to -30 dBFS # it's bright");
    assert_eq!(ticks(planned(LUNCHBOX, &why).unwrap()), [(false, Some(-30.0))]);
    let part = line("from 0.5 s down to -30 dBFS");
    assert_eq!(ticks(planned(LUNCHBOX, &part).unwrap()), [(true, Some(-50.0)), (false, Some(-30.0))]);

    // Another output's line isn't this one's, and that's said.
    let on = "expect level under -80 dBFS on drums\nexpect peak under -3 dBFS on bass";
    let plan = planned(LUNCHBOX, on).unwrap();
    assert_eq!(plan.checks.len(), 7);
    let said = plan.pack.unwrap().lines();
    assert_eq!(said[0], "left out level: line 8 is for drums");
    // Though it's read, and its faults are faults.
    assert!(planned(LUNCHBOX, "expect level under -80 on drums").is_err());

    let e = planned(FUTZ, "").unwrap_err();
    assert!(e.contains("it has no expect lines"), "{e}");
}

/// A second of a tone, clean, with a click where it's said to start.
fn sound() -> Vec<f64> {
    let tone = faded(sine(220.0, 0.5, 46_800, 48_000), 2400);
    let mut x = [vec![0.0; 600], tone, vec![0.0; 600]].concat();
    x[12_000] += 0.05;
    x
}

fn print(path: &Path, history: &[&str]) {
    let mut bext = Bext::new();
    history.iter().for_each(|l| bext.push_history(l));
    let bext = Chunk { id: *b"bext", body: bext.to_bytes() };
    let file = std::fs::File::create_new(path).unwrap();
    let mut w = Writer::with_chunks(file, path.to_path_buf(), 48_000, Format::F32, 1, &[bext]).unwrap();
    w.write_f64(&sound()).unwrap();
    w.close().unwrap();
}

struct Kept {
    dir: Scratch,
    text: String,
    id: String,
}

impl Kept {
    fn new(name: &str, head: &str, lines: &str) -> Kept {
        let text = format!("{head}{lines}\n");
        let id = Recipe::read(&text).unwrap().id(&Hashes::new()).unwrap().to_string();
        let kept = Kept { dir: Scratch::new(name), text, id };
        std::fs::write(kept.recipe(), &kept.text).unwrap();
        kept
    }

    fn recipe(&self) -> PathBuf {
        self.dir.join("it.recipe")
    }

    fn tag(&self) -> String {
        format!("T=lunchbox/0.1.0;patch={};out=bass", &self.id[..8])
    }

    fn side(&self) -> Value {
        json!({
            "tag": self.tag(),
            "recipe": { "id": self.id, "text": self.text },
            "starts": { "at_secs": [0.25] },
        })
    }

    /// Judged, with that sidecar, or none.
    fn judged(&self, name: &str, history: &[&str], side: Option<Value>) -> Result<Report, String> {
        let path = self.dir.join(format!("{name}.wav"));
        print(&path, history);
        if let Some(side) = side {
            std::fs::write(path.with_extension("json"), side.to_string()).unwrap();
        }
        judge_recipe(self.recipe(), path, None).map_err(|e| e.to_string())
    }
}

#[test]
fn a_print_is_judged_by_its_own_recipe() {
    let lines =
        "beat -> recipe.starts\nexpect ticks is 0 down to -50 dBFS\nexpect level under -80 dBFS from 0.99 s";
    let k = Kept::new("probe-recipe", LUNCHBOX, lines);
    let tag = k.tag();
    let r = k.judged("good", &["A=PCM", &tag], Some(k.side())).unwrap();
    r.must_pass();
    assert_eq!((r.outcomes.len(), r.outcomes[5].note("at_starts")), (7, Some(1.0)));
    assert_eq!(r.also["recipe"], json!({ "id": k.id, "tool": "lunchbox", "output": "bass" }));
    // The click is one, but for where the sidecar says a note starts.
    let mut later = k.side();
    later["starts"]["at_secs"] = json!([0.5]);
    let r = k.judged("later", &[&tag], Some(later)).unwrap();
    assert_eq!((r.outcomes[5].name.as_str(), r.outcomes[5].verdict), ("ticks", Verdict::Fail));

    // Comments and expectations may change once it's printed.
    let edited =
        k.text.replace("0.99 s", "0.99 s   # its end").replace("beat = clock", "beat = clock   # slow");
    std::fs::write(k.recipe(), edited).unwrap();
    k.judged("edited", &[&tag], Some(k.side())).unwrap().must_pass();

    let refused = |name: &str, history: &[&str], side: Option<Value>, why: &str| {
        let e = k.judged(name, history, side).unwrap_err();
        assert!(e.contains(why), "{name}\ngave: {e}");
    };
    let side = || Some(k.side());
    refused("untagged", &[], side(), "doesn't say what made it");
    refused("other-tool", &["T=futz/0.1.0;chain=01234567"], side(), "is by futz, and");
    refused("since", &[&tag, "T=dexter-tape/0.1.0;snapshot=x"], side(), "is by dexter-tape");
    refused("others", &["T=lunchbox/0.1.0;patch=01234567;out=bass"], side(), "printed from 01234567, and");
    refused("no-id", &["T=lunchbox/0.1.0;out=bass"], side(), "it's another recipe's");
    refused("alone", &[&tag], None, "alone.json, which isn't there");
    let with = |key: &str, v: Value| {
        let mut side = k.side();
        side[key] = v;
        Some(side)
    };
    refused("swapped", &[&tag], with("tag", json!("T=lunchbox/0.1.0;patch=0;out=drums")), "isn't");
    refused("no-recipe", &[&tag], with("recipe", json!({ "id": "0" })), "they don't say the same");
    refused("no-starts", &[&tag], with("starts", json!({ "at_secs": [-1] })), "no starts.at_secs");
    refused("not-json", &[&tag], Some(json!("hello")), "they don't say the same");
    // The ID says nothing of those cables, so they're looked at.
    let moved = k.text.replace("beat -> recipe.starts", "bass -> recipe.starts");
    refused(
        "moved",
        &[&tag],
        with("recipe", json!({ "id": k.id, "text": moved })),
        "aren't those it was printed with",
    );
    // And one that makes another sound isn't its recipe any more.
    std::fs::write(k.recipe(), k.text.replace("seed = 7", "seed = 8")).unwrap();
    refused("changed", &[&tag], side(), "or this one has changed since");
}

#[test]
fn a_print_with_no_starts_needs_no_sidecar_and_a_futz_print_may_have_what_went_in() {
    let k = Kept::new("probe-recipe-alone", LUNCHBOX, "expect level under -80 dBFS from 0.99 s");
    let r = k.judged("alone", &[&k.tag()], None).unwrap();
    let ticks = r.outcomes.iter().find(|o| o.name == "ticks").unwrap();
    assert_eq!((r.exit_code(), ticks.verdict), (1, Verdict::Fail));

    let k =
        Kept::new("probe-recipe-futz", FUTZ, "expect finite yes\nexpect gain_against is 0 dB within 0.01 dB");
    let tag = format!("T=futz/0.1.0;chain={};stages=drive", &k.id[..8]);
    // A sound that a lunchbox print went into, say: the last tag is whose it is.
    let e = k.judged("phone", &["T=lunchbox/0.1.0;patch=01234567;out=bass", &tag], None).unwrap_err();
    assert!(e.contains("it.recipe:6: gain_against is read against the sound that went in"), "{e}");
    let path = k.dir.join("phone.wav");
    let r = judge_recipe(k.recipe(), &path, Some(&path.display().to_string())).unwrap();
    r.must_pass();
    assert_eq!((r.outcomes.len(), r.pack.is_none()), (2, true));
}
