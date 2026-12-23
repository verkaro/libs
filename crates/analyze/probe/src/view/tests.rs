use std::path::PathBuf;

use analyze_testkit::measure::loop_area;
use analyze_testkit::signal::{loop_tone, noise, sine};
use core_scratch::Scratch;
use file_wav::{Format, Writer};
use serde_json::Value;

use super::*;

const R: u32 = 48_000;

/// `channels` as a WAV of 64-bit float in `dir`.
fn wav(dir: &Scratch, name: &str, channels: &[&[f64]]) -> PathBuf {
    let path = dir.path().join(name);
    let mut w = Writer::create_f64(&path, R, channels.len() as u16).unwrap();
    let frames: Vec<f64> = (0..channels[0].len()).flat_map(|k| channels.iter().map(move |c| c[k])).collect();
    w.write_f64(&frames).unwrap();
    w.close().unwrap();
    path
}

fn open(p: &PathBuf) -> Sound {
    Sound::open(p, 1).unwrap()
}

/// The view as whoever reads the file has it.
fn read(v: &View) -> Value {
    serde_json::from_str(&v.to_json()).unwrap()
}

fn close(v: &Value, want: f64, tol: f64) {
    let got = v.as_f64().unwrap_or_else(|| panic!("{v} isn't a number"));
    assert!((got - want).abs() <= tol, "{got} against {want}");
}

/// Hiss at −80 dBFS with a click of `size` at sample 12,345.
fn clicked(size: f64) -> Vec<f64> {
    let mut x = noise(48_000, 1e-5, 9);
    x[12_345] = size;
    x
}

#[test]
fn a_trace_triggered_on_a_click_starts_at_it() {
    let dir = Scratch::new("view-click");
    for (n, (size, on, what)) in [
        (0.5, Trigger::Rising(0.1), "rising"),
        (-0.5, Trigger::Falling(-0.1), "falling"),
        (-0.5, Trigger::Above(0.1), "above"),
    ]
    .into_iter()
    .enumerate()
    {
        let p = wav(&dir, &format!("click-{n}.wav"), &[&clicked(size)]);
        let span = Span { trigger: Some(on), len: Some(Time::Samples(100)), ..Span::default() };
        let j = read(&trace(&mut [open(&p)], &span, Late::Samples(0), 10).unwrap());
        assert_eq!(j["span"]["from_sample"], 12_345);
        assert_eq!(j["span"]["trigger"]["on"], what);
        assert_eq!(j["traces"][0]["values"].as_array().unwrap().len(), 100);
        assert_eq!(j["traces"][0]["values"][0], size);
        // With some of what's before it, the trigger is where it was.
        let span = Span { before: Some(Time::Secs(0.001)), ..span };
        let j = read(&trace(&mut [open(&p)], &span, Late::Samples(0), 10).unwrap());
        assert_eq!((&j["span"]["from_sample"], &j["span"]["samples"]), (&12_297.into(), &148.into()));
        assert_eq!(j["span"]["trigger"]["sample"], 12_345);
        assert_eq!(j["traces"][0]["peak_sample"], 12_345);
        // Looked for after it, it isn't there, and what is there is said.
        let span = Span { from: Some(Time::Samples(12_346)), ..span };
        let e = trace(&mut [open(&p)], &span, Late::Samples(0), 10).unwrap_err();
        assert!(e.contains("from sample 12346 on it") && e.contains("it goes from -0.0"), "{e}");
    }
}

#[test]
fn a_trigger_across_the_blocks_its_read_in_is_found() {
    let dir = Scratch::new("view-blocks");
    let mut x = vec![-0.2; 200_000];
    x[65_536..].fill(0.2);
    let p = wav(&dir, "step.wav", &[&x]);
    for from in [0, 65_536] {
        let span =
            Span { trigger: Some(Trigger::Rising(0.0)), from: Some(Time::Samples(from)), ..Span::default() };
        // Begun on the step, the sample before it still counts.
        assert_eq!(span.find(&mut open(&p)).unwrap().from, 65_536);
    }
}

#[test]
fn a_long_trace_is_its_lowest_and_highest() {
    let dir = Scratch::new("view-long");
    let mut x = sine(100.0, 0.5, 48_000, R);
    x[30_001] = 0.9;
    let (long, short) = (wav(&dir, "long.wav", &[&x]), wav(&dir, "short.wav", &[&x[..24_000]]));
    let v = trace(&mut [open(&long), open(&short)], &Span::default(), Late::Samples(0), 100).unwrap();
    let j = read(&v);
    assert_eq!(j["column_samples"], 480.0);
    // A column is a whole cycle.
    for c in 0..100 {
        close(&j["traces"][0]["lo"][c], -0.5, 1e-9);
        close(&j["traces"][0]["hi"][c], if c == 62 { 0.9 } else { 0.5 }, 1e-9);
        assert_eq!(j["traces"][1]["hi"][c].is_null(), c >= 50, "nothing's there after it's ended: {c}");
    }
    let Drawing::Lines(p) = &v.drawing else { panic!() };
    assert_eq!((p.len(), p[0].series.len()), (1, 2));
}

#[test]
fn two_files_are_lined_up_by_the_mark_or_by_fit() {
    let dir = Scratch::new("view-late");
    let mut x = mark(R, MARK_DB);
    x.resize(head(R) as usize, 0.0);
    x.extend(noise(9600, 0.1, 4));
    let y: Vec<f64> = [vec![0.0; 777], x.iter().map(|v| -0.5 * v).collect()].concat();
    let (a, b) = (wav(&dir, "in.wav", &[&x]), wav(&dir, "out.wav", &[&y]));
    let span = Span { len: Some(Time::Samples(50)), from: Some(Time::Samples(12_000)), ..Span::default() };
    for (late, by) in [(Late::Mark, "mark"), (Late::Match, "match"), (Late::Samples(777), "said")] {
        let j = read(&trace(&mut [open(&a), open(&b)], &span, late, 10).unwrap());
        assert_eq!((&j["late_samples"], &j["late_by"]), (&777.into(), &by.into()));
        for k in 0..50 {
            let was = j["traces"][0]["values"][k].as_f64().unwrap();
            close(&j["traces"][1]["values"][k], -0.5 * was, 1e-9);
        }
    }
    // By the mark, what's drawn against what starts after it.
    let j = read(&xy(&mut open(&a), &mut open(&b), &Span::default(), Late::Mark).unwrap());
    assert_eq!((&j["span"]["from_sample"], &j["span"]["samples"]), (&10_560.into(), &9600.into()));
    let p = wav(&dir, "none.wav", &[&noise(48_000, 0.1, 5)]);
    assert!(open(&p).mark().unwrap_err().contains("no sync mark"));
}

#[test]
fn a_cubic_draws_no_loop_and_its_own_curve() {
    let dir = Scratch::new("view-cubic");
    // 997 Hz, so nothing falls where it did a cycle before, and no whole number of cycles.
    let x = sine(997.0, 0.9, 20_011, R);
    let y: Vec<f64> = x.iter().map(|x| x - x * x * x / 3.0).collect();
    let (a, b) = (wav(&dir, "in.wav", &[&x]), wav(&dir, "out.wav", &[&y]));
    let j = read(&xy(&mut open(&a), &mut open(&b), &Span::default(), Late::Samples(0)).unwrap());
    assert_eq!(j["loop"]["open"], false, "{}", j["loop"]);
    assert!(j["loop"]["area"].as_f64().unwrap() < 1e-8, "{}", j["loop"]);
    close(&j["tone"]["hz"], 997.0, 1e-5);
    close(&j["tone"]["phase_deg"], 0.0, 1e-6);
    let curve = j["curve"].as_array().unwrap();
    assert!((180..=182).contains(&curve.len()), "{}", curve.len());
    for c in curve {
        let [x, y, lo, hi] = [0, 1, 2, 3].map(|k| c[k].as_f64().unwrap());
        // The mean of a step of a curve that bends is off it by the bend and the step's width.
        assert!((y - (x - x * x * x / 3.0)).abs() < 1e-5, "{c}");
        assert!(lo <= y && y <= hi && hi - lo <= 0.0101, "{c}");
    }
    assert_eq!(curve.iter().map(|c| c[4].as_f64().unwrap()).sum::<f64>(), 20_011.0);
    assert_eq!((&j["points_every"], j["points"].as_array().unwrap().len()), (&5.into(), 4003));
    // As few cycles as it takes, and one too few.
    let few = |n| Span { len: Some(Time::Samples(n)), ..Span::default() };
    let j = read(&xy(&mut open(&a), &mut open(&b), &few(390), Late::Samples(0)).unwrap());
    assert_eq!(j["loop"]["open"], false, "{}", j["loop"]);
    assert!(j["loop"]["area"].as_f64().unwrap() < 1e-7, "{}", j["loop"]);
    let j = read(&xy(&mut open(&a), &mut open(&b), &few(380), Late::Samples(0)).unwrap());
    assert!(j["loop"]["reason"].as_str().unwrap().contains("too few"), "{}", j["loop"]);
}

#[test]
fn a_filters_loop_is_its_phases() {
    let dir = Scratch::new("view-loop");
    // One pole: its gain and phase at 500 Hz from its own transfer function.
    let (hz, k) = (500.0, 0.05);
    let w = std::f64::consts::TAU * hz / R as f64;
    let (re, im) = (1.0 - (1.0 - k) * libm::cos(w), (1.0 - k) * libm::sin(w));
    let (gain, phase) = (k / re.hypot(im), -libm::atan2(im, re));
    let x = loop_tone(hz, 0.5, 4800, 9600, R);
    let mut z = 0.0;
    let y: Vec<f64> = x
        .iter()
        .map(|x| {
            z += k * (x - z);
            z
        })
        .collect();
    let (a, b) = (wav(&dir, "in.wav", &[&x]), wav(&dir, "out.wav", &[&y]));
    let span = Span { from: Some(Time::Samples(4800)), ..Span::default() };
    let j = read(&xy(&mut open(&a), &mut open(&b), &span, Late::Samples(0)).unwrap());
    close(&j["tone"]["phase_deg"], phase.to_degrees(), 1e-6);
    let want = std::f64::consts::PI * 0.25 * gain * libm::sin(-phase);
    close(&j["loop"]["area"], want, 1e-8);
    assert_eq!(j["loop"]["open"], true);
    // And what the engine's own measure says, whose chords cut the corners a little.
    let area = loop_area(&x[4800..], &y[4800..]) / 100.0;
    assert!((area / want - 1.0).abs() < 1e-3, "{area} against {want}");
    // Not a tone, no loop.
    let hiss = noise(9600, 0.1, 2);
    let p = wav(&dir, "hiss.wav", &[&hiss]);
    let j = read(&xy(&mut open(&p), &mut open(&p), &Span::default(), Late::Samples(0)).unwrap());
    assert!(j["loop"]["area"].is_null() && j["loop"]["reason"].is_string(), "{}", j["loop"]);
}

#[test]
fn a_spectrum_lists_whats_there() {
    let dir = Scratch::new("view-spectrum");
    let parts = [(997.0, 0.5), (2991.0, 5e-4), (60.0, 1e-5)];
    let mut x = vec![0.01; 48_000];
    for (hz, amp) in parts {
        x.iter_mut().zip(sine(hz, amp, 48_000, R)).for_each(|(x, s)| *x += s);
    }
    // In 24 bits, as most files are.
    let p = dir.path().join("three.wav");
    let mut w = Writer::create(&p, R, Format::S24).unwrap();
    w.write_f64(&x).unwrap();
    w.close().unwrap();
    let span = Span { from: Some(Time::Secs(0.1)), len: Some(Time::Samples(33_333)), ..Span::default() };
    let v = spectrum(&mut open(&p), &span, Window::BlackmanHarris7, -110.0, 10, true).unwrap();
    let j = read(&v);
    assert_eq!(j["peaks"].as_array().unwrap().len(), 3, "{}", j["peaks"]);
    for (k, (hz, amp)) in parts.iter().enumerate() {
        close(&j["peaks"][k][0], *hz, 0.01);
        close(&j["peaks"][k][1], 20.0 * amp.log10(), 0.01);
    }
    close(&j["dc"], 0.01, 1e-6);
    assert_eq!(j["bins_dbfs"].as_array().unwrap().len(), 16_667);
    assert_eq!(j["files"][0]["format"], "24-bit");
    // With no window, a third of a second isn't whole cycles, and it says so; a second is.
    let j = read(&spectrum(&mut open(&p), &span, Window::Rectangular, -110.0, 10, false).unwrap());
    assert!(j["leaks"].is_string() && j.get("bins_dbfs").is_none());
    let whole = Span::default();
    let j = read(&spectrum(&mut open(&p), &whole, Window::Rectangular, -110.0, 10, false).unwrap());
    assert!(j.get("leaks").is_none(), "{}", j["leaks"]);
    close(&j["peaks"][0][1], 20.0 * 0.5f64.log10(), 1e-5);
    let short = Span { len: Some(Time::Samples(20)), ..Span::default() };
    let e = spectrum(&mut open(&p), &short, Window::BlackmanHarris7, -110.0, 10, false).unwrap_err();
    assert!(e.contains("too few"), "{e}");
}

#[test]
fn a_difference_is_whats_been_added() {
    let dir = Scratch::new("view-diff");
    let x = noise(48_000, 0.1, 6);
    let hum = sine(50.0, 1e-3, 48_000, R);
    let late = |g: f64, add: &[f64]| -> Vec<f64> {
        (0..48_000).map(|k| if k < 10 { 0.0 } else { g * x[k - 10] } + add[k]).collect()
    };
    let nothing = vec![0.0; 48_000];
    let a = wav(&dir, "before.wav", &[&x, &x]);
    let b = wav(&dir, "after.wav", &[&late(0.5, &nothing), &late(-0.25, &hum)]);
    let mut pairs: Vec<(Sound, Sound)> =
        [1, 2].map(|c| (Sound::open(&a, c).unwrap(), Sound::open(&b, c).unwrap())).into();
    let v = diff(&mut pairs, &Span::default(), Late::Match, None).unwrap();
    let j = read(&v);
    let (one, two) = (&j["channels"][0], &j["channels"][1]);
    assert_eq!(
        (&one["same"], &one["late_samples"], &one["reversed"]),
        (&true.into(), &10.0.into(), &false.into())
    );
    close(&one["gain_db"], 20.0 * 0.5f64.log10(), 1e-6);
    assert_eq!((&two["same"], &two["reversed"]), (&false.into(), &true.into()));
    // The hum's RMS and its frequency.
    close(&two["rms_dbfs"], 20.0 * (1e-3 / 2f64.sqrt()).log10(), 0.01);
    close(&two["peaks"][0][0], 50.0, 0.01);
    close(&two["peaks"][0][1], -60.0, 0.01);
    let Drawing::Lines(p) = &v.drawing else { panic!() };
    assert_eq!(p.len(), 2, "the second channel's spectra, and what's left of it");
    // Said to be neither late nor quieter, it's both.
    let j = read(&diff(&mut pairs[..1], &Span::default(), Late::Samples(0), Some(1.0)).unwrap());
    assert!(j["channels"][0]["under_db"].as_f64().unwrap() > -1.0);
    let quiet = wav(&dir, "quiet.wav", &[&nothing]);
    let j = read(&diff(&mut [(open(&quiet), open(&quiet))], &Span::default(), Late::Match, None).unwrap());
    assert_eq!(j["channels"][0]["same"], true);
    let e = diff(&mut [(open(&a), open(&quiet))], &Span::default(), Late::Match, None).unwrap_err();
    assert!(e.contains("silent"), "{e}");
}

#[test]
fn bands_say_where_and_when() {
    let dir = Scratch::new("view-bands");
    // A quarter of a second of nothing, then 1 kHz.
    let x = [vec![0.0; 12_000], sine(1000.0, 0.1, 36_000, R)].concat();
    let p = wav(&dir, "late.wav", &[&x]);
    let v = bands(&mut open(&p), &Span::default(), 32, 50.0, 16_000.0).unwrap();
    let j = read(&v);
    let edges: Vec<f64> = j["edges_hz"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
    let band = edges.windows(2).position(|e| e[0] <= 1000.0 && 1000.0 < e[1]).unwrap();
    let frames = j["frames_dbfs"].as_array().unwrap();
    assert_eq!((frames.len(), frames[0].as_array().unwrap().len()), (100, 32));
    assert!(frames[20][band].is_null());
    close(&frames[60][band], -20.0, 0.1);
    close(&j["over"][band][2], -20.0, 0.1);
    assert!(frames[60][band - 5].as_f64().unwrap() < -80.0);
    let Drawing::Bands { frames, .. } = &v.drawing else { panic!() };
    assert_eq!(frames.len(), 100);
}

#[test]
fn a_view_is_a_line_a_field_and_never_written_over() {
    let dir = Scratch::new("view-json");
    let mut x = sine(1000.0, 0.1, 100, R);
    x[7] = f64::NAN;
    let p = wav(&dir, "odd.wav", &[&x]);
    let mut v = trace(&mut [open(&p)], &Span::default(), Late::Samples(0), 10).unwrap();
    v.also.insert("assay".into(), "1".into());
    let text = v.to_json();
    assert_eq!(text.lines().count(), 2 + read(&v).as_object().unwrap().len(), "{text}");
    let j = read(&v);
    // What isn't a number is there to be seen in a trace, and stops what's worked out from it.
    assert!(j["traces"][0]["values"][7].is_null());
    assert_eq!(
        j.as_object().unwrap().keys().take(4).collect::<Vec<_>>(),
        ["schema", "engine", "view", "assay"]
    );
    let e = spectrum(&mut open(&p), &Span::default(), Window::Hann, -100.0, 5, false).unwrap_err();
    assert!(e.contains("sample 7 isn't a number"), "{e}");
    let [a, b] = [(); 2].map(|()| v.write(dir.path(), "odd-trace").unwrap());
    assert!(a.ends_with("odd-trace-001.json") && b.ends_with("odd-trace-002.json"));
    assert!(Sound::open(&p, 2).is_err_and(|e| e.contains("no channel 2")));
}
