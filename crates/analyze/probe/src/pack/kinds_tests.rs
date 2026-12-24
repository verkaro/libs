//! The packs that had no unit in libs when they were written, each on a process of plain arithmetic that's
//! right, and on one with a mistake in it. When a unit comes, its own tests hold it to the pack.

use analyze_testkit::rigs::{Broken, Fault, Unit};
use core_units::{db_to_gain as level, gain_to_db as db};
use std::f64::consts::{PI, TAU};

use crate::self_test::{each, echo, hiss, slowed, wobble};
use crate::{Plan, run};

const RATE: f64 = 48_000.0;

fn plan(pack: &str, stated: &str) -> Plan {
    let text = format!("schema = 1\nname = \"it\"\nrate = 48000\npack = \"{pack}\"\n[stated]\n{stated}\n");
    Plan::from_toml(&text).unwrap_or_else(|e| panic!("{e}"))
}

fn fails<U: Unit>(plan: &Plan, make: impl Fn() -> U, by: &str) {
    let r = run(&plan.only(by), make);
    assert_eq!(r.not_passed(), [by]);
}

/// One gain for both channels, made from the louder one's level by `gain`, `late` samples ahead of the
/// sound. The level is a 1 kHz tone's, at once, from two samples a quarter cycle apart.
struct Rides<F> {
    past: Vec<[f64; 2]>,
    at: usize,
    late: usize,
    gain: F,
    now: f64,
}

impl<F: FnMut(f64) -> f64> Rides<F> {
    fn new(late: usize, gain: F) -> Rides<F> {
        Rides { past: vec![[0.0; 2]; 64], at: 0, late, gain, now: 0.0 }
    }

    fn next(&mut self, x: [f64; 2]) -> [f64; 2] {
        let k = self.at;
        self.past[k % 64] = x;
        let was = self.past[(k + 64 - 12) % 64];
        let heard = (0..2).map(|c| x[c].hypot(was[c])).fold(0.0, f64::max);
        self.now = (self.gain)(db(heard.max(1e-15)));
        self.at += 1;
        self.past[(k + 64 - self.late) % 64].map(|v| v * level(self.now))
    }
}

impl<F: FnMut(f64) -> f64> Unit for Rides<F> {
    fn process(&mut self, x: &mut [f64]) {
        x.iter_mut().for_each(|v| *v = self.next([*v, 0.0])[0]);
    }
    fn process2(&mut self, l: &mut [f64], r: &mut [f64]) {
        l.iter_mut().zip(r).for_each(|(l, r)| [*l, *r] = self.next([*l, *r]));
    }
    fn gr_db(&self) -> f64 {
        -self.now
    }
}

/// Everything let by but what's loud: when something over −15 dBFS is coming it goes down over the 48
/// samples before, to where that comes out at −15, and never comes back up.
fn limiter(late: usize) -> Rides<impl FnMut(f64) -> f64> {
    let (mut to, mut down) = (0.0f64, 0.0f64);
    Rides::new(late, move |heard| {
        to = to.max(heard + 15.0);
        down = (down + to / 47.0).min(to);
        -down
    })
}

#[test]
fn the_limiters() {
    let plan = plan("limiter", "ceiling_dbtp = -1\nlatency_samples = 48");
    run(&plan, || limiter(48)).must_pass();
    // It hears it only as it goes by.
    fails(&plan, || limiter(0), "loudest");
    fails(&plan, || limiter(0), "latency");
    fails(&plan, || limiter(47), "latency");
    let up = || {
        let mut l = limiter(48);
        Rides::new(48, move |heard| (l.gain)(heard) + 0.01)
    };
    fails(&plan, up, "gain");
}

/// 2:1 under −40 dBFS, 30 dB at the most, its gain in dB led by a one-pole of `ms`.
fn expander(ratio: f64, ms: f64) -> Rides<impl FnMut(f64) -> f64> {
    let p = libm::exp(-1000.0 / (ms * RATE));
    let mut now = -30.0;
    Rides::new(0, move |heard| {
        let want = ((heard + 40.0) * (ratio - 1.0)).clamp(-30.0, 0.0);
        now = want + p * (now - want);
        now
    })
}

#[test]
fn the_expanders() {
    let plan = plan(
        "expander",
        "open_dbfs = -20\nthreshold_dbfs = -40\nopens_ms = 5\nshuts_ms = 5\n\
         curve = [[-80, -110], [-60, -80], [-50, -60], [-40, -40], [-10, -10]]",
    );
    run(&plan, || expander(2.0, 5.0)).must_pass();
    fails(&plan, || expander(2.2, 5.0), "static_curve");
    fails(&plan, || expander(2.0, 6.0), "attack");
    fails(&plan, || expander(2.0, 6.0), "release");
    // It shuts under a level higher than the one it opens over, and thinks again every 50 ms.
    let wrong_way_round = || {
        let (mut open, mut since, mut now) = (false, 0, -30.0);
        Rides::new(0, move |heard: f64| {
            since += 1;
            let turn = if open { heard < -39.5 } else { heard > -40.5 };
            if turn && since > 2400 {
                (open, since) = (!open, 0);
            }
            let want = if open { 0.0 } else { -30.0 };
            now = want + 0.996 * (now - want);
            now
        })
    };
    fails(&plan, wrong_way_round, "chatter");
}

fn held(n: usize) -> impl Unit {
    let mut was = 0.0;
    each(move |x, k| {
        if k % n == 0 {
            was = x;
        }
        was
    })
}

#[test]
fn the_crushs() {
    // Held six samples of each six, 8 kHz: a line at f is sin(6w) / 6 sin(w), w = πf / rate.
    let line = |f: f64| {
        let w = PI * f / RATE;
        format!("[{f}, {}],", db((libm::sin(6.0 * w) / (6.0 * libm::sin(w))).abs()))
    };
    let lines = [1000.0, 7000.0, 9000.0, 15_000.0, 17_000.0].map(line).concat();
    let hold = plan("crush", &format!("images = [{lines}]"));
    run(&hold, || held(6)).must_pass();
    fails(&hold, || held(5), "product");

    let rounded = |bits: u32| {
        let steps = f64::from(1u32 << (bits - 1));
        move || each(move |x: f64, _| (x * steps).round() / steps)
    };
    let bits = plan("crush", "bits = 8");
    run(&bits, rounded(8)).must_pass();
    fails(&bits, rounded(7), "bits");
}

#[test]
fn the_echos() {
    let half = db(0.5);
    // Through a quarter, a half and a quarter each time round: cos² of half a turn's share of the rate.
    let dark = |f: f64| {
        let c = libm::cos(PI * f / RATE);
        format!("[{f}, {}],", db(0.5 * c * c))
    };
    let dark = [100.0, 5000.0, 12_000.0].map(dark).concat();
    let plan = plan(
        "echo",
        &format!(
            "times = [[1, 4801], [2, 9602], [3, 14403]]\nlevels = [[1, {}]]\ndarkening = [{dark}]\n\
             ends_secs = 1",
            half + db(0.375f64.sqrt())
        ),
    );
    let taps = [0.125, 0.25, 0.125];
    run(&plan, || echo(4800, taps)).must_pass();
    fails(&plan, || echo(4801, taps), "repeat_time");
    fails(&plan, || echo(4800, taps.map(|t| 1.05 * t)), "repeat_level");
    fails(&plan, || echo(4800, [0.0, 0.5 * 0.375f64.sqrt(), 0.0]), "darkening");
    // It never ends: as loud each time.
    fails(&plan, || echo(4800, [0.0, 1.0, 0.0]), "tail");
}

/// The side by `by`, and the left by `left` after it.
struct Wide(f64, f64);

impl Unit for Wide {
    fn process(&mut self, _: &mut [f64]) {}
    fn process2(&mut self, l: &mut [f64], r: &mut [f64]) {
        for (l, r) in l.iter_mut().zip(r) {
            let (m, s) = (0.5 * (*l + *r), 0.5 * (*l - *r) * self.0);
            (*l, *r) = ((m + s) * self.1, m - s);
        }
    }
    fn gr_db(&self) -> f64 {
        0.0
    }
}

#[test]
fn the_widths() {
    let wide = plan("width", "");
    run(&wide, || Wide(1.5, 1.0)).must_pass();
    fails(&wide, || Wide(1.5, 0.9), "side");
    fails(&wide, || Wide(1.5, 0.9), "balance");
    let still = plan("width", "null_db = -150");
    run(&still, || Wide(1.0, 1.0)).must_pass();
    fails(&still, || Wide(1.01, 1.0), "null");
    fails(&plan("width", "fold_down_db = -3"), || Wide(1.5, 1.0), "fold_down");
}

#[test]
fn the_modulations() {
    let swing =
        |by: f64, hz: f64| move || each(move |x, k| x * level(by * libm::sin(TAU * hz * k as f64 / RATE)));
    let tremolo = plan("modulation", "tremolo_hz = 4\ntremolo_db = 6");
    run(&tremolo, swing(3.0, 4.0)).must_pass();
    fails(&tremolo, swing(3.0, 4.2), "tremolo_rate");
    fails(&tremolo, swing(3.2, 4.0), "tremolo_depth");

    // Moved 1 ms each way at 0.5 Hz: the speed goes 2πfA each way.
    let slope = TAU * 0.5 * 0.001;
    let cents = 1200.0 * libm::log2((1.0 + slope) / (1.0 - slope));
    let vibrato = plan("modulation", &format!("vibrato_hz = 0.5\nvibrato_cents = {cents}"));
    run(&vibrato, || wobble(48_000, 0.001, 0.5)).must_pass();
    fails(&vibrato, || wobble(48_000, 0.001, 0.55), "vibrato_rate");
    fails(&vibrato, || wobble(48_000, 0.0011, 0.5), "vibrato_depth");
    // A tone that moves can't be taken out, and hid a click 20 dB under it (found on `dsp-mod`, 2026-12-24).
    fails(&vibrato, || Broken::new(wobble(48_000, 0.001, 0.5), Fault::Click), "clicks");
    fails(&tremolo, || Broken::new(swing(3.0, 4.0)(), Fault::Click), "clicks");

    let ring =
        |hz: f64, dry: f64| move || each(move |x, k| x * (dry + libm::cos(TAU * hz * k as f64 / RATE)));
    let lines = "products = [[560, -6.0206], [1440, -6.0206]]\ntone_left_db = -100";
    let rung = plan("modulation", lines);
    run(&rung, ring(440.0, 0.0)).must_pass();
    fails(&rung, ring(441.0, 0.0), "product");
    fails(&rung, ring(440.0, 0.01), "product");

    // Itself added 48 samples later: gone at every odd multiple of 500 Hz to 21.5 kHz.
    let comb = |by: f64| {
        move || {
            let mut past = [0.0; 48];
            each(move |x, k| x + by * std::mem::replace(&mut past[k % 48], x))
        }
    };
    let still = plan("modulation", "notches = 22");
    run(&still, comb(1.0)).must_pass();
    fails(&still, comb(0.3), "notches");
}

#[test]
fn the_wears() {
    // A hiss 60 dB down: white, so a third of an octave has its share of it, 0.2316 f of 24 kHz.
    let share = |hz: f64| -60.0 + 10.0 * libm::log10(0.231_56 * hz / 24_000.0);
    let bands = format!("[[1000, {}], [8000, {}]]", share(1000.0), share(8000.0));
    let rms = level(-60.0) / 2f64.sqrt();
    let hissed = plan("wear", &format!("hiss_dbfs = -60\nhiss_bands = {bands}"));
    run(&hissed, || hiss(rms, 7)).must_pass();
    fails(&hissed, || hiss(1.2 * rms, 7), "self_noise");
    fails(&hissed, || hiss(1.2 * rms, 7), "noise_band");

    let pct = |by: f64, hz: f64| 100.0 * TAU * hz * by / 2f64.sqrt();
    for (name, by, hz) in [("wow", 2e-4, 1.0), ("flutter", 1e-5, 12.0)] {
        let worn = plan("wear", &format!("{name}_pct = {}", pct(by, hz)));
        run(&worn, || wobble(48_000, by, hz)).must_pass();
        fails(&worn, || wobble(48_000, 1.5 * by, hz), name);
    }
    let cracks = |every: usize| move || each(move |x, k| if k % every == every / 2 { x + 0.05 } else { x });
    let crackled = plan("wear", "crackles_a_second = 2");
    run(&crackled, cracks(24_000)).must_pass();
    fails(&crackled, cracks(12_000), "crackle");
}

#[test]
fn the_pitches() {
    let down = 1200.0 * libm::log2(0.75);
    let list: String = [55.0, 220.0, 440.0, 1760.0].map(|f| format!("[{f}, {down}],")).concat();
    let slow = plan("pitch", &format!("shift = [{list}]\nformant_cents = {down}"));
    run(&slow, || slowed(0.75)).must_pass();
    fails(&slow, || slowed(0.76), "shift");
    // It's held, says the spec, and it isn't.
    fails(&plan("pitch", &format!("shift = [{list}]\nformant_cents = 0")), || slowed(0.75), "formant");
}
