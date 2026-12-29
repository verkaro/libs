use analyze_testkit::rigs::Unit;

use super::*;

const RATE: f64 = 48_000.0;

fn at(rate: f64, air: f64) -> Spool {
    Spool::new(rate, 1, &Settings { air, ..Settings::default() })
}

fn play(s: &mut Spool, secs: f64) -> Vec<f64> {
    (0..samples(secs, s.rate)).map(|_| s.next()).collect()
}

/// Running steadily at a speed.
fn steady(rate: f64, air: f64, speed: f64) -> Spool {
    let mut s = at(rate, air);
    s.set(speed);
    play(&mut s, 2.0);
    s
}

/// dBFS, a full-scale sine's being 0.
fn db(x: &[f64]) -> f64 {
    10.0 * libm::log10(2.0 * x.iter().map(|v| v * v).sum::<f64>() / x.len() as f64)
}

/// A tone's pitch, from the first of its rises through 0 to the last.
fn hz(x: &[f64], rate: f64) -> f64 {
    let rises: Vec<f64> = (1..x.len())
        .filter(|&i| x[i - 1] < 0.0 && x[i] >= 0.0)
        .map(|i| i as f64 - x[i] / (x[i] - x[i - 1]))
        .collect();
    (rises.len() - 1) as f64 * rate / (rises[rises.len() - 1] - rises[0])
}

/// The RFC's table.
const TABLE: [(f64, f64, f64); 6] = [
    (1.0, 180.0, -48.0),
    (2.0, 237.5, -44.0),
    (4.0, 313.4, -40.0),
    (8.0, 413.5, -36.0),
    (32.0, 720.0, -36.0),
    (128.0, 1253.6, -36.0),
];

#[test]
fn the_controls() {
    dsp_control::check(controls()).unwrap();
    let s = Settings { level: 0.0, pitch: 1.0, air: f64::NAN }.held();
    assert_eq!((s.level, s.pitch, s.air), (-20.0, 90.0, 0.6));
    let mut s = Settings::default();
    assert!(s.set_by_id("level", -42.0) && !s.set_by_id("wow", 1.0));
    assert_eq!((s.get("level"), s.get("wow")), (Some(-42.0), None));
}

#[test]
fn the_pitch_and_the_level_go_by_the_speed() {
    for rate in [48_000.0, 96_000.0] {
        for (v, pitch, level) in TABLE {
            for (speed, pitch) in [(v, pitch), (-v, pitch * 2f64.powf(-2.0 / 12.0))] {
                let x = play(&mut steady(rate, 0.0, speed), 2.0);
                assert!((hz(&x, rate) / pitch - 1.0).abs() < 0.01, "{speed}x: {} Hz", hz(&x, rate));
                for air in [0.0, 0.6, 1.0] {
                    let got = db(&play(&mut steady(rate, air, speed), 10.0));
                    assert!((got - level).abs() < 0.5, "{speed}x at {rate}, air {air}: {got} dBFS");
                }
            }
        }
    }
}

/// STOP from 8x: under -90 dBFS in 300 ms, 0 after, and never louder on the way.
#[test]
fn a_stop_runs_down() {
    let mut s = steady(RATE, 0.0, 8.0);
    s.set(0.0);
    let x = play(&mut s, 1.0);
    let end = x.iter().rposition(|&v| v != 0.0).unwrap() as f64 / RATE;
    assert!((0.2..0.3).contains(&end), "{end} s");
    assert!(s.is_silent());
    // By the tallest of each 10 ms, which holds a few of the tone's cycles until it's slow.
    let tall: Vec<f64> = x.chunks(480).map(|c| c.iter().fold(0.0, |p: f64, v| p.max(v.abs()))).collect();
    assert!(tall.windows(2).all(|w| w[1] <= w[0] * 1.01), "{tall:?}");
    // With its air, as it is.
    let mut s = steady(RATE, 0.6, 128.0);
    s.set(0.0);
    let x = play(&mut s, 1.0);
    assert!(x[samples(0.4, RATE)..].iter().all(|&v| v == 0.0));
    assert!(db(&x[..4800]) > db(&x[4800..9600]) && db(&x[4800..9600]) > db(&x[9600..14400]));
}

#[test]
fn a_cut_is_gone_in_20_ms() {
    for speed in [1.0, 8.0, -128.0] {
        let mut s = steady(RATE, 0.6, speed);
        s.cut();
        s.cut(); // said twice, it's one
        let x = play(&mut s, 0.5);
        assert!(x[900] != 0.0 && x[959..].iter().all(|&v| v == 0.0), "{speed}x");
        assert!(s.is_silent());
    }
    // A speed given meanwhile: from still, once it's over.
    let mut s = steady(RATE, 0.0, 128.0);
    s.cut();
    s.set(2.0);
    let x = play(&mut s, 2.0);
    assert_eq!(x[959], 0.0);
    assert!((hz(&x[48_000..], RATE) - 237.5).abs() < 2.4);
    let mut s = at(RATE, 0.6);
    s.cut();
    assert!(s.is_silent(), "nothing to cut");
}

/// No sample to the next moves by more than the highest tone at the loudest could, with 5% over for the level
/// moving too.
#[test]
fn nothing_ticks() {
    let a = 10f64.powf(-36.0 / 20.0);
    for (from, to) in [(0.0, 8.0), (8.0, -8.0), (128.0, 0.0), (0.0, 128.0), (-1.0, 32.0)] {
        for cut in [false, true] {
            let mut s = steady(RATE, 0.0, from);
            let last = s.next();
            if cut {
                s.cut();
            }
            s.set(to);
            let mut x = vec![last];
            x.extend(play(&mut s, 1.0));
            let top = 180.0 * f64::max(from.abs(), to.abs()).powf(0.4);
            let most = a * 2.0 * PI * top / RATE;
            let got = x.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f64::max);
            assert!(got <= 1.05 * most, "{from} to {to}, cut {cut}: {got} over {most}");
        }
    }
}

/// Speeds in steps of 20 ms, as a tool gives them, don't step the pitch: a wind gathering speed is as smooth.
#[test]
fn settings_and_steps_are_smooth() {
    let mut s = steady(RATE, 0.0, 8.0);
    let mut x = play(&mut s, 0.1);
    s.settings(&Settings { level: -20.0, air: 0.0, pitch: 360.0 });
    x.extend(play(&mut s, 0.5));
    let most = 0.1 * 2.0 * PI * 827.0 / RATE;
    let got = x.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f64::max);
    assert!(got <= 1.05 * most, "{got} over {most}");
    assert!((db(&x[19_200..]) + 20.0).abs() < 0.5 && (hz(&x[19_200..], RATE) - 827.0).abs() < 8.0);
}

#[test]
fn the_same_bits_each_time_in_any_blocks() {
    // What it's told, and at which sample.
    let told =
        [(0, Some(8.0)), (30_720, Some(-3.0)), (61_440, None), (62_464, Some(100.0)), (92_160, Some(0.0))];
    let run = |block: usize, seed: u64| {
        let mut s = Spool::new(RATE, seed, &Settings::default());
        let mut out = Vec::new();
        while out.len() < 122_880 {
            for (when, what) in told {
                if when == out.len() {
                    match what {
                        Some(v) => s.set(v),
                        None => s.cut(),
                    }
                }
            }
            out.extend((0..block).map(|_| s.next().to_bits()));
        }
        out
    };
    let one = run(1, 1);
    assert!(run(64, 1) == one && run(1024, 1) == one, "at any block size");
    assert!(run(64, 2) != one, "another seed is another noise");
}

struct Source(Spool);

impl Unit for Source {
    fn process(&mut self, x: &mut [f64]) {
        x.iter_mut().for_each(|v| *v = self.0.next());
    }
    fn process2(&mut self, l: &mut [f64], r: &mut [f64]) {
        self.process(l);
        r.copy_from_slice(l);
    }
    fn gr_db(&self) -> f64 {
        0.0
    }
}

/// The RFC's spec, and that it would have caught one gone wrong.
#[test]
fn the_pack_passes_and_a_broken_one_is_named() {
    let spec = "schema = 1\nname = \"a wind at 9.61x, its tone alone\"\nrate = 48000\npack = \"synth\"\n[stated]\n\
                hz = 445\nlevel_dbfs = -36\nthd_db = -100\naliasing_db = -100\ndc_fs = 0.00001\n";
    let plan = analyze_probe::Plan::from_toml(spec).unwrap();
    let run = |speed: f64| analyze_probe::run(&plan, || Source(steady(RATE, 0.0, speed)));
    // 180 · v^0.4 is 445 Hz, one the pack can read, at this speed.
    let v = (445.0f64 / 180.0).powf(2.5);
    run(v).must_pass();
    assert!(run(0.9 * v).not_passed().contains(&"gain"), "too slow, it's out of tune");
}
