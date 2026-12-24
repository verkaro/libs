//! What a finished sound is held to: the `print` pack on a clean one and on each fault, what's refused,
//! what can't be told, and a file. The measures' own known answers are the self-test's.

use analyze_testkit::signal::{faded, noise, sine};
use core_scratch::Scratch;
use file_wav::{Format, Writer};

use super::*;
use crate::Verdict;
use crate::self_test::print_plan;

const R: u32 = 48_000;

/// A second of a chord that swells, faded in and out with 12 ms of nothing at either end: dark enough for a
/// tick of −50 dBFS to be seen anywhere in it.
fn chord(rate: u32) -> Vec<f64> {
    let n = rate as usize;
    let mut x = vec![0.0; n];
    for (hz, amp) in [(110.0, 0.3), (554.4, 0.2), (3000.0, 0.05)] {
        x.iter_mut().zip(sine(hz, amp, n, rate)).for_each(|(x, v)| *x += v);
    }
    let swell = |k: usize| 0.7 + 0.3 * (k as f64 * 9.0 / n as f64).sin();
    x.iter_mut().enumerate().for_each(|(k, v)| *v *= swell(k));
    shaped(x, rate)
}

/// Nothing, 50 ms of a fade, the sound, and the same again backwards.
fn shaped(mut x: Vec<f64>, rate: u32) -> Vec<f64> {
    let (n, still) = (x.len(), rate as usize * 12 / 1000);
    x[..still].fill(0.0);
    x[n - still..].fill(0.0);
    let middle = faded(x[still..n - still].to_vec(), rate as usize / 20);
    x[still..n - still].copy_from_slice(&middle);
    x
}

fn spec(rest: &str) -> String {
    format!("schema = 1\nname = \"a print\"\npack = \"print\"\n{rest}")
}

fn packed() -> PrintPlan {
    PrintPlan::from_toml(&spec("[print]\n")).unwrap()
}

/// The one check's outcome, on one channel.
fn one(x: &[f64], print: &str, check: &str) -> Outcome {
    judge(&print_plan(print, &[check]), &[x], R).unwrap().outcomes.remove(0)
}

fn invalid(o: &Outcome, because: &str) {
    assert_eq!(o.verdict, Verdict::Invalid, "{}", o.line());
    assert!(o.reason.as_ref().is_some_and(|r| r.contains(because)), "{}", o.line());
}

/// The prints' brief's own test of P2 being done.
#[test]
fn the_pack_passes_a_clean_print_and_each_fault_fails_by_its_own_check() {
    for rate in [44_100, 48_000, 96_000] {
        let x = chord(rate);
        let n = x.len();
        judge(&packed(), &[&x, &x], rate).unwrap().must_pass();
        let broken = |by: &str, x: &[f64]| {
            // In the second channel of two, and the first as it was.
            let r = judge(&packed(), &[&chord(rate)[..x.len()], x], rate).unwrap();
            let failed: Vec<&Outcome> = r.outcomes.iter().filter(|o| o.verdict == Verdict::Fail).collect();
            let lines: Vec<String> = r.outcomes.iter().map(Outcome::line).collect();
            assert!(failed.len() == 1 && failed[0].name == by, "{by} at {rate}: {lines:#?}");
            assert_eq!((failed[0].note("channel"), r.exit_code()), (Some(2.0), 1), "{by}");
            r
        };
        let mut tick = x.clone();
        tick[n / 3] += 0.02;
        let r = broken("ticks", &tick);
        let at = r.outcomes[5].note("at_secs").unwrap() * rate as f64;
        assert!((at - (n / 3) as f64).abs() < rate as f64 / 1000.0, "{at}");
        // A step that settles back over 20 ms.
        let (mut step, back) = (x.clone(), rate as usize / 50);
        step[n / 2..n / 2 + back].iter_mut().enumerate().for_each(|(k, v)| {
            *v += 0.01 * (1.0 - k as f64 / back as f64);
        });
        broken("ticks", &step);
        // An offset that comes and goes with the sound.
        let offset = shaped(vec![0.02; n], rate);
        broken("dc", &x.iter().zip(offset).map(|(x, d)| x + d).collect::<Vec<_>>());
        let over = 1.0 / measure::peak(&x);
        broken("true_peak", &x.iter().map(|v| v * over).collect::<Vec<_>>());
        // Cut off at a crest, and begun at one: which is a step from nothing as well.
        let crest = n / 2 + peak_at(&x[n / 2..n / 2 + rate as usize / 100]);
        let failed = |x: &[f64]| judge(&packed(), &[x], rate).unwrap().not_passed().join(" ");
        assert_eq!(failed(&x[..=crest]), "ends");
        assert_eq!(failed(&x[crest..]), "begins ticks");
        // A note from the first moment is no fault, its start said; and a jump one sample in is a tick.
        let mut note = sine(110.0, 0.5, n, rate);
        let still = shaped(vec![1.0; n], rate);
        note[n / 2..].iter_mut().zip(&still[n / 2..]).for_each(|(x, g)| *x *= g);
        let said = PrintPlan::from_toml(&spec("[print]\nstarts = { at_secs = [0] }\n")).unwrap();
        judge(&said, &[&note], rate).unwrap().must_pass();
        assert_eq!(failed(&[&[0.0], &x[crest..]].concat()), "ticks");
        let mut none = x.clone();
        none[n / 4] = f64::NAN;
        let r = broken("finite", &none);
        // And nothing else of it is believed.
        assert_eq!(r.count(Verdict::Invalid), 5);
        invalid(&r.outcomes[1], &format!("sample {} isn't a number", n / 4));
    }
}

#[test]
fn a_print_spec_is_read_strictly() {
    let check = |c: &str| {
        let text = format!("schema = 1\nname = \"x\"\n[print]\n[[check]]\n{c}\n");
        PrintPlan::from_toml(&text).map(|_| ()).unwrap_err()
    };
    let max = "expect = { max = 0 }";
    for (c, says) in [
        (format!("measure = \"thd\"\n{max}"), "thd is read on what's played through a process"),
        (format!("measure = \"aliasing\"\n{max}"), "For a print there's finite, peak, true_peak"),
        (format!("measure = \"warmth\"\n{max}"), "warmth isn't a measure"),
        (format!("measure = \"thd\"\n{max}"), "line 5"),
        (format!("measure = \"peak\"\nat_dbfs = -6\n{max}"), "at_dbfs"),
        (format!("measure = \"peak\"\nby_db = 6\n{max}"), "check 1 at line 4: peak has no use for by_db"),
        (format!("measure = \"begins\"\nfrom_secs = 1\n{max}"), "begins has no use for from_secs"),
        (format!("measure = \"length\"\nchannel = 1\n{max}"), "length has no use for channel"),
        (format!("measure = \"falls_by\"\n{max}"), "falls_by needs by_db"),
        (format!("measure = \"band\"\nlow_hz = 100\n{max}"), "band needs high_hz"),
        (format!("measure = \"band\"\nlow_hz = 100\nhigh_hz = 50\n{max}"), "low_hz = 100 isn't under 50"),
        (format!("measure = \"silences\"\nunder_dbfs = -60\n{max}"), "silences needs over_secs"),
        (format!("measure = \"ticks\"\n{max}"), "ticks needs down_to_dbfs"),
        (format!("measure = \"ticks\"\ndown_to_dbfs = 50\n{max}"), "isn't between -300 and 40"),
        (format!("measure = \"ticks\"\ndown_to_dbfs = -50\nover_dbfs = -40\n{max}"), "is over down_to_dbfs"),
        (format!("measure = \"ticks\"\ndown_to_dbfs = 0\nover_dbfs = -301\n{max}"), "isn't between -300 and"),
        (format!("measure = \"start_ticks\"\nover_dbfs = -40\n{max}"), "no use for over_dbfs"),
        (format!("measure = \"start_ticks\"\n{max}"), "starts, in [print]"),
        ("measure = \"same_as\"\nexpect = { holds = true }".into(), "same_as needs file"),
        (format!("measure = \"finite\"\n{max}"), "holds = true"),
        ("measure = \"peak\"\nexpect = { holds = true }".into(), "a number, in dBFS"),
        ("measure = \"peak\"\nexpect = { curve = [[0, 0]], tol = 1 }".into(), "not a curve"),
        (format!("measure = \"peak\"\nfrom_secs = 2\nto_secs = 1\n{max}"), "from_secs = 2 isn't under 1"),
        (format!("measure = \"peak\"\nfrom_secs = nan\n{max}"), "from_secs = NaN isn't between"),
        (format!("measure = \"peak\"\nfrom_secs = -1\n{max}"), "from_secs = -1 isn't between"),
        (format!("measure = \"peak\"\nchannel = 0\n{max}"), "counted from 1"),
        ("measure = \"peak\"\nexpect = { mux = 0 }".into(), "mux"),
    ] {
        let e = check(&c);
        assert!(e.contains(says), "{c}\ngave: {e}");
    }
    let peak = format!("[[check]]\nmeasure = \"peak\"\n{max}\n");
    let says =
        |top: &str| PrintPlan::from_toml(&format!("name = \"x\"\n{top}\n{peak}")).map(|_| ()).unwrap_err();
    for (top, why) in [
        ("schema = 1\n[print]\n[process]\nchannels = 1", "one or the other"),
        ("schema = 1\nrate = 48000", "it has no [print]"),
        ("schema = 1\nrate = 48000\n[print]", "rate: a print's is its file's"),
        ("schema = 1\nceiling_dbfs = -1\n[print]", "ceiling_dbfs is for what's played"),
        ("schema = 2\n[print]", "schema 2"),
        ("schema = 1\n[print]\nstart = 3", "start"),
        ("schema = 1\n[print]\nseed = -1", "seed"),
        ("schema = 1\n[print]\nlate_samples = 0.5", "late_samples"),
        ("schema = 1\n[print]\nlate_samples = -100000000", "longer than any sound"),
        ("schema = 1\n[print]\nstarts = { every_secs = 0.02 }", "takes 0.05 or more"),
        ("schema = 1\n[print]\nstarts = { from_secs = 1 }", "or { at_secs = [0, 0.5] }"),
        ("schema = 1\n[print]\nstarts = { every_secs = 1, at_secs = [0] }", "or { at_secs = [0, 0.5] }"),
        ("schema = 1\n[print]\nstarts = { at_secs = [0, -1] }", "a start at -1 s"),
        ("schema = 1\n[print]\nstarts = { at_secs = [] }", "leave starts out"),
        ("schema = 1\npack = \"eq\"\n[print]", "is for a process. For a finished sound"),
        ("schema = 1\npack = \"print\"\n[print]\n[stated]\ncurve = 1", "takes nothing"),
        ("schema = 1\n[print]\n[stated]\ncurve = 1", "[stated] is for a pack"),
    ] {
        let e = says(top);
        assert!(e.contains(why), "{top}\ngave: {e}");
    }
    let e = PrintPlan::from_toml("schema = 1\nname = \"x\"\n[print]\n").unwrap_err();
    assert!(e.contains("no checks"), "{e}");
    // And a process's spec won't have it.
    let e = crate::Plan::from_toml(&spec("[print]\n")).unwrap_err();
    assert!(e.contains("that's judged, not run"), "{e}");
}

#[test]
fn a_specs_own_check_stands_for_the_packs() {
    let ticks = |own: &str| PrintPlan::from_toml(&spec(&format!("[print]\n[[check]]\n{own}\n")));
    let of = |p: &PrintPlan| -> Vec<bool> {
        let all = p.checks.iter().filter(|c| c.measure == PrintMeasure::Ticks);
        all.map(|c| c.from_pack).collect()
    };
    let clean = "measure = \"ticks\"\nexpect = { value = 0, tol = 0 }";
    // Tighter, by how small a one there must be no room for.
    assert_eq!(of(&ticks(&format!("{clean}\ndown_to_dbfs = -55")).unwrap()), [false]);
    let e = ticks(&format!("{clean}\ndown_to_dbfs = -30")).unwrap_err();
    assert!(e.contains("down to -50 dBFS: say why"), "{e}");
    let why = format!("{clean}\ndown_to_dbfs = -30\nwhy = \"a saw at 8 kHz, 2026-12-23\"");
    assert_eq!(of(&ticks(&why).unwrap()), [false]);
    // Passing over the small ones is looser, and it's still the pack's check that it stands for.
    let e = ticks(&format!("{clean}\ndown_to_dbfs = -50\nover_dbfs = -50")).unwrap_err();
    assert!(e.contains("say why"), "{e}");
    let why =
        format!("{clean}\ndown_to_dbfs = -50\nover_dbfs = -50\nwhy = \"a saw's own edges, 2026-12-23\"");
    assert_eq!(of(&ticks(&why).unwrap()), [false]);
    // Of one channel, it's another check.
    assert_eq!(of(&ticks(&format!("{clean}\ndown_to_dbfs = -30\nchannel = 1")).unwrap()), [true, false]);
}

#[test]
fn the_worst_channel_is_the_one_shown_and_a_stretch_is_only_itself() {
    let (quiet, loud) = (sine(100.0, 0.1, 48_000, R), sine(100.0, 0.4, 48_000, R));
    let read = |check: &str| {
        let r = judge(&print_plan("", &[check]), &[&quiet, &loud, &quiet], R).unwrap();
        let o = &r.outcomes[0];
        (o.verdict, (o.value.unwrap() * 100.0).round() / 100.0, o.note("channel"))
    };
    assert_eq!(read("level | | max = -10"), (Verdict::Fail, -7.96, Some(2.0)));
    assert_eq!(read("level | | max = 0"), (Verdict::Pass, -7.96, Some(2.0)));
    // The worst for a least is the quietest, and of two alike the first.
    assert_eq!(read("level | | min = -30"), (Verdict::Pass, -20.0, Some(1.0)));
    assert_eq!(read("level | channel = 3 | max = -10"), (Verdict::Pass, -20.0, Some(3.0)));
    let r = judge(&print_plan("", &["level | channel = 4 | max = 0"]), &[&quiet, &loud], R).unwrap();
    invalid(&r.outcomes[0], "it has 2 channels, and no 4");

    // Loud until a half second, and then not: cut there, or anywhere in it, it isn't a tick, nor a peak.
    let mut x = loud.clone();
    x[24_000..].iter_mut().for_each(|v| *v *= 0.01);
    for (check, value) in [
        ("level | from_secs = 0.5 | max = 0", db(0.004)),
        ("peak | to_secs = 0.4 | max = 0", db(0.4)),
        ("true_peak | from_secs = 0.103, to_secs = 0.402 | max = 0", db(0.4)),
        ("ticks | from_secs = 0.103, to_secs = 0.402, down_to_dbfs = -50 | max = 9", 0.0),
        ("falls_by | from_secs = 0.25, by_db = 20 | min = 0", 0.249_84),
    ] {
        let o = one(&x, "", check);
        assert!((o.value.unwrap() - value).abs() < 0.001, "{}", o.line());
        assert_eq!(o.verdict, Verdict::Pass);
    }
    let ends = "it ends at 1 s, before";
    invalid(&one(&x, "", "level | from_secs = 1 | max = 0"), &format!("{ends} from_secs = 1"));
    invalid(
        &one(&x, "", "level | from_secs = 0.5, to_secs = 1.5 | max = 0"),
        &format!("{ends} to_secs = 1.5"),
    );
    assert_eq!(one(&x, "", "level | to_secs = 1 | max = 0").verdict, Verdict::Pass);
}

#[test]
fn what_cant_be_told_is_invalid_and_never_a_pass() {
    // Too bright to see a tick of −50 in; and one that's seen anyway is a failure, however bright.
    let hiss = faded(noise(48_000, 0.1, 5), 2400);
    let none = "ticks | down_to_dbfs = -50 | value = 0, tol = 0";
    let o = one(&hiss, "", none);
    invalid(&o, "it's too bright: a step of -50 dBFS could hide in");
    let clear = o.note("clear_to_dbfs").unwrap();
    let down = |to: f64| one(&hiss, "", &format!("ticks | down_to_dbfs = {to} | value = 0, tol = 0")).verdict;
    assert_eq!((down(clear + 0.01), down(clear - 0.01)), (Verdict::Pass, Verdict::Invalid));
    let mut hit = hiss.clone();
    hit[20_000] += 0.9;
    assert_eq!(one(&hit, "", none).verdict, Verdict::Fail);
    // Asked for more than were found, there may be more.
    invalid(&one(&hiss, "", "ticks | down_to_dbfs = -50 | min = 3"), "too bright");

    let quiet = vec![0.0; 48_000];
    invalid(&one(&quiet, "", "loudness | | max = 0"), "over -70 LUFS");
    invalid(&one(&quiet, "", "falls_by | by_db = 40 | max = 9"), "silent");
    invalid(&one(&quiet, "", "pitch | | min = 1"), "no pitch");
    assert_eq!(one(&quiet, "", "band | low_hz = 100, high_hz = 200 | max = -80").verdict, Verdict::Pass);
    invalid(&one(&quiet, "", "band | low_hz = 100, high_hz = 30000 | max = 0"), "within 0 and 24000");
    let low = judge(&print_plan("", &[none]), &[&quiet], 22_050).unwrap();
    invalid(&low.outcomes[0], "22050 Hz has too little there");
    // And what isn't a sound at all is refused.
    for (sound, why) in [
        (vec![], "no sound"),
        (vec![&[][..]], "no sound"),
        (vec![&quiet[..], &quiet[1..]], "aren't one length"),
    ] {
        assert!(judge(&packed(), &sound, R).unwrap_err().to_string().contains(why));
    }
}

#[test]
fn a_tick_smaller_than_what_counts_is_said_and_not_counted() {
    // Two steps in a low tone, of −40 and −60 dBFS.
    let mut x = shaped(sine(110.0, 0.5, 48_000, R), R);
    x[16_000..].iter_mut().for_each(|v| *v += level(-40.0));
    x[32_000..].iter_mut().for_each(|v| *v -= level(-60.0));
    let read = |over: &str| one(&x, "", &format!("ticks | down_to_dbfs = -30{over} | value = 0, tol = 0"));
    let o = read("");
    assert_eq!((o.value, o.note("smaller")), (Some(2.0), None));
    let o = read(", over_dbfs = -50");
    assert_eq!((o.verdict, o.value, o.note("smaller")), (Verdict::Fail, Some(1.0), Some(1.0)));
    assert!((o.places[0].0 - 16_000.0 / 48_000.0).abs() < 0.001 && o.places.len() == 1, "{:?}", o.places);
    let o = read(", over_dbfs = -35");
    assert_eq!((o.verdict, o.value, o.note("smaller")), (Verdict::Pass, Some(0.0), Some(2.0)));
    // By the high-pass, a step reads 15 dB less than it is.
    assert!((o.note("loudest_smaller_dbfs").unwrap() + 55.0).abs() < 1.0, "{}", o.line());
}

#[test]
fn whats_at_a_start_is_held_to_a_level_of_its_own() {
    let mut x = chord(R);
    for at in [12_000, 24_000, 36_000] {
        x[at] += 0.01;
    }
    let starts = "starts = { every_secs = 0.25, from_secs = 0.25 }";
    let none = "ticks | down_to_dbfs = -50 | value = 0, tol = 0";
    assert_eq!(one(&x, "", none).value, Some(3.0));
    let o = one(&x, starts, none);
    assert_eq!((o.verdict, o.value, o.note("at_starts")), (Verdict::Pass, Some(0.0), Some(3.0)));
    // By the high-pass a sample out of place is about 10 dB under its size.
    let o = one(&x, starts, "start_ticks | | max = -45");
    assert_eq!((o.verdict, o.places.len()), (Verdict::Pass, 3), "{}", o.line());
    assert!((-52.0..-48.0).contains(&o.value.unwrap()), "{}", o.line());
    assert_eq!(one(&x, starts, "start_ticks | | max = -55").verdict, Verdict::Fail);
    // One that isn't at a start is a tick still.
    x[30_000] += 0.01;
    let o = one(&x, starts, none);
    assert_eq!((o.verdict, o.value), (Verdict::Fail, Some(1.0)));
    assert!((o.note("at_secs").unwrap() - 0.625).abs() < 0.001);

    // Nothing there: known only down to what could be. And in a bright start one could be, and isn't seen.
    let o = one(&chord(R), starts, "start_ticks | | max = -60");
    assert!(o.verdict == Verdict::Pass && o.places.is_empty() && o.value == o.floor, "{}", o.line());
    let mut bright = chord(R);
    bright[11_900..14_400].iter_mut().zip(noise(2500, 0.05, 9)).for_each(|(x, v)| *x += v);
    invalid(
        &one(&bright, "starts = { at_secs = [0.25] }", "start_ticks | | max = -60"),
        "the least this can",
    );

    // A start that isn't in the sound, or in the stretch.
    for check in [none, "start_ticks | | max = 0"] {
        invalid(&one(&x, "starts = { at_secs = [0.5, 1.5] }", check), "a start is said at 1.5 s");
        invalid(&one(&x, "starts = { every_secs = 1, from_secs = 1 }", check), "a start is said at 1 s");
    }
    invalid(&one(&x, starts, "start_ticks | to_secs = 0.2 | max = 0"), "none of the starts");
}

fn write(path: &Path, format: Format, x: &[&[f64]]) {
    let mut w = Writer::create_channels(path, R, format, x.len() as u16).unwrap();
    let frames: Vec<f64> = (0..x[0].len()).flat_map(|k| x.iter().map(move |c| c[k])).collect();
    w.write_f64(&frames).unwrap();
    w.sync(false).unwrap();
}

#[test]
fn a_file_is_judged_as_its_samples_are_and_the_report_says_which_it_was() {
    let d = Scratch::new("probe-print");
    let path = d.path().join("a print.wav");
    let x: Vec<f64> = chord(R).iter().map(|v| *v as f32 as f64).collect();
    write(&path, Format::F32, &[&x, &x]);
    let before = std::fs::read(&path).unwrap();
    let own = "[print]\nseed = 7\nstarts = { at_secs = [0] }\n[[check]]\nmeasure = \"level\"\nfrom_secs = 0.5\n\
               expect = { max = 0 }\nwhy = \"to see it\"\n";
    let plan = PrintPlan::from_toml(&spec(own)).unwrap();
    let r = judge_file(&plan, &path).unwrap();
    r.must_pass();
    assert_eq!(r.outcomes, judge(&plan, &[&x, &x], R).unwrap().outcomes);
    assert_eq!(judge_file(&plan, &path).unwrap().to_json(), r.to_json());
    assert_eq!(std::fs::read(&path).unwrap(), before);

    let json: Value = serde_json::from_str(&r.to_json()).unwrap();
    let keys = |v: &Value| v.as_object().unwrap().keys().cloned().collect::<Vec<_>>().join(" ");
    assert_eq!(keys(&json), "schema engine name rate print pack checks summary");
    assert_eq!(keys(&json["print"]), "file sha256 format channels samples secs starts seed");
    assert_eq!(json["print"]["format"], "32-bit float");
    assert_eq!(
        (&json["print"]["secs"], &json["print"]["seed"], &json["rate"]),
        (&json!(1.0), &json!(7), &json!(R))
    );
    let sum = std::process::Command::new("sha256sum").arg(&path).output().unwrap();
    let sum = String::from_utf8(sum.stdout).unwrap();
    assert!(sum.contains(json["print"]["sha256"].as_str().unwrap()), "{sum}");
    let checks = json["checks"].as_array().unwrap();
    assert_eq!(
        keys(&checks[1]),
        "n measure value at_secs channel unit method valid expect from_pack verdict"
    );
    assert_eq!(
        keys(checks.last().unwrap()),
        "n measure from_secs value channel unit method valid expect why verdict"
    );

    // 24 bits, and what isn't a sound.
    write(&d.path().join("24.wav"), Format::S24, &[&x]);
    let r = judge_file(&packed(), d.path().join("24.wav")).unwrap();
    r.must_pass();
    assert!(r.to_json().contains("\"format\": \"24-bit\""));
    write(&d.path().join("none.wav"), Format::S24, &[&[]]);
    for (name, why) in [("none.wav", "there's no sound in it"), ("absent.wav", "absent.wav")] {
        let e = judge_file(&packed(), d.path().join(name)).unwrap_err().to_string();
        assert!(e.contains(why) && e.contains(name), "{e}");
    }
}

#[test]
fn the_same_as_another_file_or_not_and_where() {
    let d = Scratch::new("probe-print-same");
    let x: Vec<f64> = chord(R).iter().map(|v| *v as f32 as f64).collect();
    let mut bit = x.clone();
    bit[1200] = f32::from_bits((x[1200] as f32).to_bits() ^ 1) as f64;
    let file = |name: &str, x: &[&[f64]]| {
        let path = d.path().join(name);
        write(&path, Format::F32, x);
        path.display().to_string()
    };
    let (kept, short) = (file("kept.wav", &[&x]), file("short.wav", &[&x[..40_000]]));
    let both = file("both.wav", &[&x, &x]);
    let same = |sound: &[&[f64]], rate: u32, keys: &str| {
        let check = format!("same_as | {keys} | holds = true");
        let r = judge(&print_plan("", &[&check]), sound, rate).unwrap();
        let o = r.outcomes.into_iter().next().unwrap();
        (o.verdict == Verdict::Pass, o)
    };
    let of = |f: &str| format!("file = {f:?}");
    assert!(same(&[&x], R, &of(&kept)).0 && same(&[&x, &x], R, &of(&both)).0);
    let (is, o) = same(&[&bit], R, &of(&kept));
    assert_eq!((is, o.note("at_secs")), (false, Some(0.025)));
    assert!(same(&[&bit], R, &format!("{}, from_secs = 0.5", of(&kept))).0);
    let (is, o) = same(&[&x], R, &of(&short));
    assert_eq!((is, o.note("other_samples")), (false, Some(40_000.0)));
    assert!(same(&[&x], R, &format!("{}, to_secs = 0.5", of(&short))).0);
    let (is, o) = same(&[&x[..40_000]], R, &of(&kept));
    assert_eq!((is, o.note("other_samples"), o.note("at_secs")), (false, Some(48_000.0), None));
    assert_eq!(same(&[&x], 44_100, &of(&kept)).1.note("other_rate"), Some(48_000.0));
    assert_eq!(same(&[&x], R, &of(&both)).1.note("other_channels"), Some(2.0));
    assert!(!same(&[&x, &x], R, &of(&kept)).0);
    // One that isn't there is no finding: nothing's judged.
    let plan = print_plan("", &["same_as | file = \"no such.wav\" | holds = true"]);
    let e = judge_file(&plan, &kept).unwrap_err().to_string();
    assert!(e.starts_with("no such.wav: "), "{e}");
}

#[test]
fn what_went_in_is_a_file_or_samples_and_said_in_the_report() {
    let d = Scratch::new("probe-print-against");
    let x: Vec<f64> = noise(R as usize, 0.2, 9).iter().map(|v| *v as f32 as f64).collect();
    let y: Vec<f64> = x.iter().map(|v| 0.5 * v).chain(vec![0.0; 4800]).collect();
    let (dry, wet) = (d.path().join("dry.wav"), d.path().join("wet.wav"));
    write(&dry, Format::F32, &[&x]);
    write(&wet, Format::F32, &[&y, &y]);
    let checks = [
        "gain_against | | value = -6.0206, tol = 0.001",
        "band_against | low_hz = 500, high_hz = 1000 | value = -6.0206, tol = 0.001",
        "length_against | | value = 0.1, tol = 0",
    ];
    let mut plan = print_plan(&format!("against = {:?}\nseed = 2", dry.display().to_string()), &checks);
    let r = judge_file(&plan, &wet).unwrap();
    r.must_pass();
    let json: Value = serde_json::from_str(&r.to_json()).unwrap();
    let went = &json["print"]["against"];
    let keys: Vec<&String> = went.as_object().unwrap().keys().collect();
    assert_eq!(keys, ["file", "sha256", "format", "samples"]);
    assert_eq!((&went["samples"], &json["print"]["seed"]), (&json!(48_000), &json!(2)));
    assert_ne!(went["sha256"], json["print"]["sha256"]);
    // Both channels against the one that went in, over as much as there is of it.
    let first = &json["checks"][0];
    assert_eq!((&first["compared_secs"], &first["late_samples"]), (&json!(1.0), &json!(0.0)));

    let by_samples = judge_against(&plan, &[&y, &y], &[&x], R).unwrap();
    assert_eq!(by_samples.outcomes, r.outcomes);
    plan.print.against = None;
    assert_eq!(judge_against(&plan, &[&y, &y], &[&x], R).unwrap().outcomes, r.outcomes);
    let e = judge_file(&plan, &wet).unwrap_err().to_string();
    assert!(
        e.contains("gain_against is read against") && e.contains("against = \"a.wav\", in [print]"),
        "{e}"
    );
    plan.print.against = Some("no such.wav".into());
    let e = judge_file(&plan, &wet).unwrap_err().to_string();
    assert!(e.starts_with("no such.wav: "), "{e}");
}

#[test]
fn against_what_went_in_what_cant_be_told_is_invalid() {
    let x = noise(3 * R as usize, 0.2, 9);
    let read = |print: &str, y: &[&[f64]], x: &[&[f64]], check: &str| {
        judge_against(&print_plan(print, &[check]), y, x, R).unwrap().outcomes.remove(0)
    };
    let gain = "gain_against | | max = 100";
    // Another sound; the same one, but nothing like it now; and the same, too late to be believed.
    let other = noise(x.len(), 0.2, 10);
    invalid(&read("", &[&other], &[&x], gain), "it can't be laid over what went in");
    let ring: Vec<f64> = x.iter().zip(sine(440.0, 1.0, x.len(), R)).map(|(x, s)| x * s).collect();
    invalid(&read("", &[&ring], &[&x], gain), "say late_samples in [print]");
    let o = read("late_samples = 0", &[&ring], &[&x], "gain_against | | value = -3.01, tol = 0.1");
    assert_eq!((o.verdict, o.note("alike")), (Verdict::Pass, None), "{}", o.line());
    let late = [vec![0.0; 60_000], x.clone()].concat();
    invalid(&read("", &[&late], &[&x], gain), "100% in common at the best, 60000 samples late");
    assert_eq!(read("late_samples = 60000", &[&late], &[&x], gain).value, Some(0.0));

    // A stretch is the print's, and what's held against it is what it was made of: a tone that came in at
    // 1 s, twice as loud, 100 samples late.
    let mut dry = vec![0.0; 96_000];
    dry[48_000..].copy_from_slice(&x[..48_000]);
    let wet: Vec<f64> = (0..96_000).map(|k: usize| if k < 100 { 0.0 } else { 2.0 * dry[k - 100] }).collect();
    let o = read("", &[&wet], &[&dry], "gain_against | from_secs = 1 | value = 6.0206, tol = 0.001");
    assert_eq!((o.verdict, o.note("late_samples")), (Verdict::Pass, Some(100.0)), "{}", o.line());
    invalid(&read("", &[&wet], &[&dry], "gain_against | to_secs = 0.9 | max = 100"), "under -120 dBFS there");
    let tail = [wet.clone(), vec![0.1; 48_000]].concat();
    invalid(&read("", &[&tail], &[&dry], "gain_against | from_secs = 2.5 | max = 100"), "nothing there");
    invalid(&read("late_samples = -200000", &[&wet], &[&dry], gain), "nothing there");

    // Nothing in the band to begin with; and all but nothing left there, which is only known to be no more.
    let tone = sine(300.0, 0.5, 96_000, R);
    let high = "low_hz = 5000, high_hz = 6000";
    invalid(
        &read("", &[&tone], &[&tone], &format!("band_against | {high} | max = 0")),
        "has too little between",
    );
    let mut gone = x.clone();
    for _ in 0..8 {
        let mut z = 0.0;
        gone.iter_mut().for_each(|v| {
            z += 0.06 * (*v - z);
            *v = z;
        });
    }
    assert_eq!(
        read("", &[&gone], &[&x], &format!("band_against | {high} | max = -60")).verdict,
        Verdict::Pass
    );
    invalid(
        &read("", &[&gone], &[&x], &format!("band_against | {high} | max = -90")),
        "under the least this can read",
    );
    assert_eq!(
        read("", &[&gone], &[&x], &format!("band_against | {high} | min = -60")).verdict,
        Verdict::Fail
    );

    // Channels, and what isn't a number.
    invalid(&read("", &[&x, &x, &x], &[&x, &x], gain), "what went in has 2 channels, and no 3");
    let mut nan = x.clone();
    nan[7] = f64::NAN;
    invalid(&read("", &[&x], &[&nan], gain), "sample 7 of what went in");
    invalid(&read("", &[&nan], &[&x], gain), "sample 7 isn't a number");
    let plan = print_plan("", &[gain]);
    assert!(judge_against(&plan, &[&x], &[&[]], R).unwrap_err().to_string().contains("no sound"));
}

#[test]
fn another_rate_is_no_good_for_a_level_and_is_for_a_length() {
    let d = Scratch::new("probe-print-rate");
    let x = noise(R as usize, 0.2, 9);
    let dry = d.path().join("dry.wav");
    write(&dry, Format::F32, &[&x]);
    let at = format!("against = {:?}", dry.display().to_string());
    let r = judge(
        &print_plan(&at, &["gain_against | | max = 100", "length_against | | value = 0, tol = 0"]),
        &[&x[..44_100]],
        44_100,
    );
    let r = r.unwrap();
    invalid(&r.outcomes[0], "what went in is at 48000 Hz, and this at 44100");
    assert_eq!(r.outcomes[1].verdict, Verdict::Pass, "{}", r.outcomes[1].line());
}

#[test]
fn a_long_list_of_places_says_what_it_left_out() {
    let mut x = vec![0.0; 3 * 48_000];
    x.iter_mut().skip(200).step_by(480).for_each(|v| *v = 0.1);
    let gaps = "silences | under_dbfs = -60, over_secs = 0.005 | value = 299, tol = 0";
    let r = judge(&print_plan("", &[gaps]), &[&x], R).unwrap();
    let json: Value = serde_json::from_str(&r.to_json()).unwrap();
    let c = &json["checks"][0];
    assert_eq!((c["places"].as_array().unwrap().len(), &c["places_left_out"]), (200, &json!(99)));
    assert_eq!((&c["verdict"], &c["places"][0][1]), (&json!("pass"), &json!(479.0 / 48_000.0)));
}
