use super::*;

// Controls written as the specs' tables have them (`crates/eq/docs/spec.md`, `opto.md`, `fet.md`), so the
// rules are tried on every kind the units will declare. The units' own lists are checked in
// their own crates.

#[allow(clippy::too_many_arguments)] // the table's columns, in order
const fn value(
    id: &'static str,
    lo: f64,
    hi: f64,
    scale: Scale,
    fine: f64,
    coarse: f64,
    unit: Unit,
    default: f64,
) -> Control {
    Control {
        id,
        short: "X",
        long: "A control",
        kind: Kind::Value { lo, hi, scale, fine, coarse, unit },
        default,
        detent: default,
    }
}

const FREQ: Control = value("lmf.freq", 200.0, 2500.0, Scale::Log, 1.0 / 12.0, 1.0 / 3.0, Unit::Hz, 400.0);
const HPF: Control = value("hpf.freq", 20.0, 400.0, Scale::Log, 1.0 / 12.0, 1.0 / 3.0, Unit::Hz, 80.0);
const HF: Control = value("hf.freq", 1500.0, 16000.0, Scale::Log, 1.0 / 12.0, 1.0 / 3.0, Unit::Hz, 10000.0);
const GAIN: Control = value("lmf.gain", -15.0, 15.0, Scale::Linear, 0.5, 3.0, Unit::Db, 0.0);
const Q: Control = value("lmf.q", 0.4, 4.0, Scale::Log, 1.0 / 6.0, 0.5, Unit::Q, 1.0);
const THR: Control = value("thr", -40.0, 0.0, Scale::Linear, 1.0, 3.0, Unit::Db, -20.0);
const INPUT: Control = value("input", 0.0, 40.0, Scale::Linear, 0.5, 3.0, Unit::Db, 0.0);
const RATIO: Control = value("knee.ratio", 1.0, 20.0, Scale::Log, 0.25, 1.0, Unit::Ratio, 4.0);

// The FET's attack dial (`fet.md`): 800 µs at 1 to 20 µs at 7, log between.
fn attack(d: f64) -> f64 {
    800e-6 * libm::pow(20.0 / 800.0, (d - 1.0) / 6.0)
}
fn attack_dial(t: f64) -> f64 {
    1.0 + 6.0 * libm::log(t / 800e-6) / libm::log(20.0 / 800.0)
}
const ATTACK: Control = value(
    "attack",
    1.0,
    7.0,
    Scale::Linear,
    0.1,
    1.0,
    Unit::Dial(Law { shows: Shows::Seconds, value: attack, dial: attack_dial }),
    3.0,
);

// The optical's Reduce (`opto.md`): `T = 10 − 50 · (reduce/100)^0.6` dBFS.
fn reduce(r: f64) -> f64 {
    10.0 - 50.0 * libm::pow(r / 100.0, 0.6)
}
fn reduce_dial(t: f64) -> f64 {
    100.0 * libm::pow(((10.0 - t) / 50.0).max(0.0), 1.0 / 0.6)
}
const REDUCE: Control = Control {
    detent: 0.0,
    ..value(
        "reduce",
        0.0,
        100.0,
        Scale::Linear,
        1.0,
        5.0,
        Unit::Dial(Law { shows: Shows::Dbfs, value: reduce, dial: reduce_dial }),
        40.0,
    )
};

const fn switch(id: &'static str, positions: &'static [&'static str], ratios: bool, default: f64) -> Control {
    Control {
        id,
        short: "S",
        long: "A switch",
        kind: Kind::Switch { positions, ratios },
        default,
        detent: default,
    }
}

const IN: Control = switch("in", &["out", "in"], false, 1.0);
const BELL: Control = switch("lf.bell", &["shelf", "bell"], false, 0.0);
const LISTEN: Control = switch("listen", &["off", "band", "taken"], false, 0.0);
const OPTO_RATIO: Control = switch("ratio", &["2A", "2", "4", "8", "12", "20"], true, 2.0);
const FET_RATIO: Control = switch("ratio", &["4", "8", "12", "20", "ALL"], true, 0.0);

const ALL: &[Control] = &[FREQ, HPF, HF, GAIN, Q, THR, INPUT, ATTACK, REDUCE, IN, BELL, LISTEN, OPTO_RATIO];

#[test]
fn every_kind_passes_the_check() {
    check(ALL).unwrap();
    check(&[FET_RATIO, RATIO]).unwrap();
}

#[test]
fn the_check_catches_a_bad_description() {
    let mut c = GAIN;
    c.kind =
        Kind::Value { lo: -15.0, hi: 15.0, scale: Scale::Linear, fine: 0.5, coarse: 1.75, unit: Unit::Db };
    assert!(check(&[c]).unwrap_err().contains("whole number"));
    assert!(check(&[GAIN, GAIN]).unwrap_err().contains("twice"));
    let mut c = GAIN;
    c.detent = 20.0;
    assert!(check(&[c]).is_err());
    let mut c = Q;
    c.kind = Kind::Value { lo: 0.0, hi: 4.0, scale: Scale::Log, fine: 1.0 / 6.0, coarse: 0.5, unit: Unit::Q };
    assert!(check(&[c]).is_err());
    let mut c = IN;
    c.default = 2.0;
    assert!(check(&[c]).is_err());
}

#[test]
fn the_grid_is_anchored_at_the_detent() {
    // A band's default is on its own grid, and the first step lands on a clean value.
    assert_eq!(FREQ.step(400.0, 12, Size::Fine), 800.0);
    assert_eq!(FREQ.step(400.0, 1, Size::Coarse), FREQ.step(400.0, 4, Size::Fine));
    assert_eq!(FREQ.step(400.0, -12, Size::Fine), 200.0);
    assert_eq!(Q.step(1.0, 6, Size::Fine), 2.0);
    assert_eq!(Q.step(1.0, 2, Size::Coarse), 2.0);
    assert_eq!(GAIN.step(0.0, 1, Size::Fine), 0.5);
    assert_eq!(GAIN.step(0.0, -1, Size::Coarse), -3.0);
    assert_eq!(ATTACK.step(3.0, 4, Size::Fine), 3.4);
    assert_eq!(ATTACK.step(3.0, -1, Size::Coarse), 2.0);
}

#[test]
fn stepping_from_off_the_grid() {
    // 0.3 dB: up to 0.5, down to 0.
    assert_eq!(GAIN.step(0.3, 1, Size::Fine), 0.5);
    assert_eq!(GAIN.step(0.3, -1, Size::Fine), 0.0);
    // Coarse from off the grid: m fine steps from the grid point behind it.
    assert_eq!(GAIN.step(0.3, 1, Size::Coarse), 3.0);
    assert_eq!(GAIN.step(0.3, -1, Size::Coarse), -2.5);
    // 1,000 Hz is off the LMF's grid from 400 Hz: the next points either side.
    let up = FREQ.step(1000.0, 1, Size::Fine);
    let down = FREQ.step(1000.0, -1, Size::Fine);
    assert!(up > 1000.0 && up < 1000.0 * libm::pow(2.0, 1.0 / 12.0));
    assert!(down < 1000.0 && down > 1000.0 / libm::pow(2.0, 1.0 / 12.0));
    assert_eq!(FREQ.step(up, -1, Size::Fine), down);
}

#[test]
fn the_ends() {
    // A step past the range lands on the end; a step back goes to the grid point below it.
    assert_eq!(FREQ.step(2400.0, 1, Size::Coarse), 2500.0);
    let below = FREQ.step(2500.0, -1, Size::Fine);
    assert_eq!(below, FREQ.grid(libm::floor(12.0 * libm::log2(2500.0 / 400.0))));
    assert!(below < 2500.0);
    assert_eq!(FREQ.step(200.0, -3, Size::Fine), 200.0);
    assert_eq!(GAIN.step(15.0, 1, Size::Coarse), 15.0);
    assert_eq!(GAIN.step(14.0, 1, Size::Coarse), 15.0);
    assert_eq!(GAIN.step(15.0, -1, Size::Fine), 14.5);
    assert_eq!(HPF.step(400.0, 100, Size::Fine), 400.0);
    // Switches stop at their ends, no wrap, either size.
    assert_eq!(LISTEN.step(2.0, 1, Size::Fine), 2.0);
    assert_eq!(LISTEN.step(0.0, -1, Size::Coarse), 0.0);
    assert_eq!(LISTEN.step(0.0, 1, Size::Coarse), 1.0);
    assert_eq!(LISTEN.step(0.0, 5, Size::Fine), 2.0);
}

#[test]
fn up_and_back_from_anywhere_on_the_grid() {
    for c in [FREQ, HPF, HF, GAIN, Q, ATTACK, REDUCE] {
        for k in -40..40 {
            let v = c.grid(k as f64);
            let Kind::Value { lo, hi, .. } = c.kind else { unreachable!() };
            if !(lo..=hi).contains(&v) {
                continue;
            }
            for n in 1..5 {
                for size in [Size::Fine, Size::Coarse] {
                    let there = c.step(v, n, size);
                    if there == hi {
                        continue;
                    }
                    assert_eq!(c.step(there, -n, size), v, "{} from {v}, {n} {size:?}", c.id);
                }
            }
        }
    }
}

#[test]
fn shown() {
    assert_eq!(HPF.format(80.0), "80 Hz");
    assert_eq!(FREQ.format(450.0), "450 Hz");
    assert_eq!(FREQ.format(1200.0), "1.20 kHz");
    assert_eq!(HF.format(16000.0), "16.0 kHz");
    assert_eq!(HPF.format(HPF.step(80.0, -1, Size::Fine)), "75.5 Hz");
    assert_eq!(FREQ.format(999.7), "1.00 kHz");
    assert_eq!(GAIN.format(3.0), "+3.0 dB");
    assert_eq!(GAIN.format(-4.5), "\u{2212}4.5 dB");
    assert_eq!(GAIN.format(0.0), "0.0 dB");
    assert_eq!(GAIN.format(-0.02), "0.0 dB");
    assert_eq!(Q.format(1.4), "Q 1.40");
    assert_eq!(RATIO.format(4.0), "4:1");
    assert_eq!(RATIO.format(2.5), "2.5:1");
    assert_eq!(OPTO_RATIO.format(0.0), "2A");
    assert_eq!(OPTO_RATIO.format(2.0), "4:1");
    assert_eq!(FET_RATIO.format(4.0), "ALL");
    assert_eq!(ATTACK.format(1.0), "1 (800 µs)");
    assert_eq!(ATTACK.format(7.0), "7 (20.0 µs)");
    assert_eq!(ATTACK.format(4.0), "4 (126 µs)");
    assert_eq!(ATTACK.format(3.4), "3.4 (183 µs)");
    assert_eq!(REDUCE.format(40.0), "40 (\u{2212}18.9 dBFS)");
    assert_eq!(REDUCE.format(0.0), "0 (+10.0 dBFS)");
    assert_eq!(IN.format(1.0), "in");
    assert_eq!(BELL.format(0.0), "shelf");
}

#[test]
fn read_forgivingly() {
    for t in ["1200", "1.2k", "1k2", "1.2 kHz", "1200hz", "1.2KHZ", " 1 200 Hz "] {
        assert_eq!(FREQ.parse(t), Some(1200.0), "{t}");
    }
    for t in ["3", "+3", "3dB", "3 db", "+3.0 dB"] {
        assert_eq!(GAIN.parse(t), Some(3.0), "{t}");
    }
    for t in ["-4.5", "\u{2212}4.5", "\u{2212}4.5 dB", "-4.5dB"] {
        assert_eq!(GAIN.parse(t), Some(-4.5), "{t}");
    }
    for t in ["1.4", "Q1.4", "q 1.4", "Q 1.40"] {
        assert_eq!(Q.parse(t), Some(1.4), "{t}");
    }
    for t in ["4", "4:1", " 4 : 1 "] {
        assert_eq!(RATIO.parse(t), Some(4.0), "{t}");
    }
    // A ratio switch: by name, by what it shows, or a unique prefix.
    assert_eq!(OPTO_RATIO.parse("2a"), Some(0.0));
    assert_eq!(OPTO_RATIO.parse("2"), Some(1.0));
    assert_eq!(OPTO_RATIO.parse("2:1"), Some(1.0));
    assert_eq!(OPTO_RATIO.parse("12:1"), Some(4.0));
    assert_eq!(FET_RATIO.parse("all"), Some(4.0));
    assert_eq!(FET_RATIO.parse("a"), Some(4.0));
    assert_eq!(LISTEN.parse("TAK"), Some(2.0));
    assert_eq!(LISTEN.parse("Band"), Some(1.0));
    assert_eq!(BELL.parse("s"), Some(0.0));
    // A dial: a bare number sets the dial; a time lands on the nearest 0.1 of it, and shows.
    assert_eq!(ATTACK.parse("3.4"), Some(3.4));
    for t in ["330us", "0.33ms", "330 µs", "330 μs", "330 US"] {
        let d = ATTACK.parse(t).unwrap();
        assert_eq!(d, 2.4, "{t}");
        assert_eq!(ATTACK.format(d), "2.4 (338 µs)");
    }
    assert_eq!(REDUCE.parse("-18.9 dBFS"), Some(40.0));
    assert_eq!(REDUCE.parse("40"), Some(40.0));
}

#[test]
fn a_reading_that_shows_as_a_grid_point_is_that_point() {
    // The LMF's grid point above 1 kHz is near 1,008 Hz and shows as 1.01 kHz: that text reads
    // back to it exactly, while a number typed is the number.
    let g = FREQ.step(1000.0, 1, Size::Fine);
    assert_eq!(FREQ.format(g), "1.01 kHz");
    assert_eq!(FREQ.parse("1.01 kHz"), Some(g));
    assert_eq!(FREQ.parse("1.01KHZ"), Some(g));
    assert_eq!(FREQ.parse("1.01k"), Some(1010.0));
    assert_eq!(FREQ.parse("1010"), Some(1010.0));
    let g = ATTACK.grid(4.0);
    assert_eq!(ATTACK.parse(&ATTACK.format(g)), Some(g));
}

#[test]
fn out_of_range_is_held_and_nonsense_refused() {
    assert_eq!(GAIN.parse("40"), Some(15.0));
    assert_eq!(GAIN.parse("-99 dB"), Some(-15.0));
    assert_eq!(FREQ.parse("20k"), Some(2500.0));
    assert_eq!(FREQ.parse("5"), Some(200.0));
    assert_eq!(ATTACK.parse("1s"), Some(1.0));
    assert_eq!(ATTACK.parse("1ns"), None);
    for t in ["", "  ", "loud", "1.2.3", "k", "3 Hz", "nan", "inf", "-inf", "1k2k", "q", "x4"] {
        assert_eq!(GAIN.parse(t), None, "{t:?}");
    }
    for t in ["k", "abc", "1kk", "1.2k3"] {
        assert_eq!(FREQ.parse(t), None, "{t:?}");
    }
    assert_eq!(LISTEN.parse("x"), None);
    assert_eq!(OPTO_RATIO.parse("1"), Some(4.0)); // "12", the one name starting with 1
    assert_eq!(OPTO_RATIO.parse("3"), None);
    assert_eq!(GAIN.clamp(f64::NAN), 0.0);
    assert_eq!(GAIN.clamp(f64::INFINITY), 15.0);
    assert_eq!(LISTEN.clamp(1.6), 2.0);
    assert_eq!(LISTEN.clamp(-3.0), 0.0);
    assert_eq!(GAIN.format(99.0), "+15.0 dB");
}

#[test]
fn found_by_id() {
    assert_eq!(find(ALL, "lmf.q").unwrap().short, "X");
    assert!(find(ALL, "nope").is_none());
}

#[test]
fn a_dial_shows_and_reads_hertz() {
    fn hz_of(v: f64) -> f64 {
        20.0 * libm::pow(2.0, v)
    }
    fn dial_of(hz: f64) -> f64 {
        libm::log2(hz / 20.0)
    }
    let c = Control {
        id: "cutoff",
        short: "CUTOFF",
        long: "Cutoff",
        kind: Kind::Value {
            lo: 0.0,
            hi: 10.0,
            scale: Scale::Linear,
            fine: 0.1,
            coarse: 0.5,
            unit: Unit::Dial(Law { shows: Shows::Hz, value: hz_of, dial: dial_of }),
        },
        default: 5.0,
        detent: 5.0,
    };
    check(&[c]).unwrap();
    assert_eq!(c.format(6.0), "6 (1.28 kHz)");
    assert_eq!(c.parse("6"), Some(6.0));
    assert_eq!(c.parse("1.28k"), Some(6.0));
    assert_eq!(c.parse("1.28 kHz"), Some(6.0));
    assert_eq!(c.parse("80hz"), Some(2.0));
    assert_eq!(c.parse("80"), Some(10.0));
}

/// A gain with the methods a unit has, so [`stage!`](crate::stage!) writes the rest.
struct Gain(f64);

impl Gain {
    fn new(_rate: f64) -> Gain {
        Gain(1.0)
    }
    fn set(&mut self, g: &f64) {
        self.0 = *g;
    }
    fn settings(&self) -> f64 {
        self.0
    }
    fn process(&mut self, x: &mut [f64]) {
        x.iter_mut().for_each(|v| *v *= self.0);
    }
    fn process2(&mut self, l: &mut [f64], r: &mut [f64]) {
        self.process(l);
        self.process(r);
    }
    fn facts(&self) -> crate::Facts {
        crate::Facts::THROUGH
    }
}

crate::stage!(Gain, f64);

#[test]
fn a_stage_is_the_units_own_methods() {
    fn through<S: crate::Stage>(s: &S::Settings) -> (S, [f64; 2], [f64; 2]) {
        let mut u = S::make(48_000.0);
        u.set(s);
        let (mut l, mut r) = ([1.0, 2.0], [3.0, 4.0]);
        u.process(&mut l);
        u.process2(&mut l, &mut r);
        (u, l, r)
    }
    let (u, l, r) = through::<Gain>(&0.5);
    assert_eq!((l, r), ([0.25, 0.5], [1.5, 2.0]));
    assert_eq!((crate::Stage::settings(&u), crate::Stage::facts(&u)), (0.5, crate::Facts::THROUGH));
}

#[test]
fn a_ring_is_counted_to_its_level() {
    // A half at each sample is 6.02 dB: 60 dB takes ten, 150 takes 25.
    assert_eq!((crate::ring(0.5, crate::TAIL_DB), crate::ring(0.5, crate::MEMORY_DB)), (10, 25));
    assert_eq!(crate::ring(-0.5, -60.0), 10);
    assert_eq!(crate::ring(0.0, -60.0), 0);
}

/// A delay turns every frequency by its own part of a cycle; a slope is a gain that goes by it.
#[test]
fn a_mark_passes_what_hardly_moves_it() {
    let late = |by: f64| Mark::of(48_000.0, |hz| (0.1, -std::f64::consts::TAU * by * hz / 48_000.0));
    assert_eq!(
        [late(0.0), late(0.9), late(1.1), late(7.0)],
        [Mark::Passes, Mark::Passes, Mark::Off, Mark::Off]
    );
    let slope =
        |db: f64| Mark::of(48_000.0, |hz| (libm::pow(10.0, db * libm::log2(hz / 2000.0) / 20.0), 0.0));
    assert_eq!(
        [slope(2.9), slope(-2.9), slope(3.2), slope(-3.2)],
        [Mark::Passes, Mark::Passes, Mark::Off, Mark::Off]
    );
    assert_eq!(Mark::of(48_000.0, |_| (0.0, 0.0)), Mark::Off, "nothing comes through");
}

// Read strictly, for recipes (`RFC-recipe.md`, section 6).

const fn dial(id: &'static str, (lo, hi): (f64, f64), unit: Unit, default: f64) -> Control {
    value(id, lo, hi, Scale::Linear, 0.01, 0.1, unit, default)
}

const MIX: Control = value("mix", 0.0, 100.0, Scale::Linear, 1.0, 10.0, Unit::itself(Shows::Percent), 100.0);
// Its ends as the steps from a half come to them, to the bit.
const WIDTH: Control = dial("width", (0.5 - 0.49, 0.5 + 0.49), Unit::PART, 0.5);
/// A time as the synths' parts have it, in octaves of a second: 1 ms to 30 s.
const FALL: Control = dial(
    "fall",
    (-9.965_784_284_662_087, 4.906_890_595_608_519),
    Unit::Dial(Law { shows: Shows::Seconds, value: libm::exp2, dial: libm::log2 }),
    0.0,
);
/// A time in seconds, as lunchbox's `recipe.length`.
const LENGTH: Control =
    value("length", 0.0, 3600.0, Scale::Linear, 1.0, 10.0, Unit::itself(Shows::Seconds), 10.0);
/// And their pitches, in octaves from A4, and their rates, in octaves of a Hz.
fn from_a4(v: f64) -> f64 {
    440.0 * libm::exp2(v)
}
fn to_a4(hz: f64) -> f64 {
    libm::log2(hz / 440.0)
}
const PITCH: Control = value(
    "pitch",
    -6.0,
    5.5,
    Scale::Linear,
    1.0 / 12.0,
    1.0,
    Unit::Dial(Law { shows: Shows::Pitch, value: from_a4, dial: to_a4 }),
    0.0,
);
const RATE: Control = value(
    "rate",
    -9.25,
    7.0,
    Scale::Linear,
    1.0 / 12.0,
    1.0,
    Unit::Dial(Law { shows: Shows::Rate, value: libm::exp2, dial: libm::log2 }),
    0.0,
);
const CENTS: Control =
    value("steps", 0.0, 1199.0, Scale::Linear, 1.0, 100.0, Unit::itself(Shows::Cents), 0.0);
const TURN: Control =
    value("turn", -180.0, 180.0, Scale::Linear, 1.0, 15.0, Unit::itself(Shows::Degrees), 0.0);
const REACH: Control =
    value("reach", -8.0, 8.0, Scale::Linear, 0.125, 1.0, Unit::itself(Shows::Octaves), 1.0);
const DRIVE: Control = value("drive", 0.0, 30.0, Scale::Linear, 0.5, 3.0, Unit::Db, 12.0);
const VOICING: Control = switch("voicing", &["soft", "lopsided", "hard", "fold"], false, 0.0);

const NEW: &[Control] = &[MIX, WIDTH, FALL, PITCH, RATE, CENTS, TURN, REACH, DRIVE, VOICING];

#[test]
fn what_a_control_can_mean_passes_the_check() {
    check(NEW).unwrap();
    assert_eq!(MIX.format(50.0), "50 %");
    assert_eq!(WIDTH.format(0.07), "7 %");
    assert_eq!(PITCH.format(-1.0), "220 Hz");
    assert_eq!(RATE.format(-7.0), "0.00781 Hz");
    assert_eq!(CENTS.format(300.0), "300 cents");
    assert_eq!(
        [REACH.format(1.0), REACH.format(-1.0), REACH.format(0.5)],
        ["1 octave", "\u{2212}1 octave", "0.5 octaves"]
    );
    assert_eq!(TURN.format(-90.0), "\u{2212}90 degrees");
    // And at a panel, forgivingly: a bare number is the control's own.
    assert_eq!(
        [MIX.parse("50"), MIX.parse("50.5 %"), WIDTH.parse("70%")],
        [Some(50.0), Some(50.5), Some(0.7)]
    );
    assert_eq!([PITCH.parse("a3"), PITCH.parse("220hz"), PITCH.parse("-1")], [Some(-1.0); 3]);
    assert_eq!([RATE.parse("120 bpm"), RATE.parse("500ms"), RATE.parse("2 Hz")], [Some(1.0); 3]);
    assert_eq!([MIX.parse("half"), MIX.parse("50 dB"), PITCH.parse("H3")], [None; 3]);
}

#[test]
fn a_recipes_table_of_readings() {
    // Section 6's rows.
    assert_eq!(
        value("cutoff", 20.0, 20_000.0, Scale::Log, 1.0 / 12.0, 1.0, Unit::Hz, 1000.0).read("", "3.4 kHz"),
        Ok(3400.0)
    );
    assert_eq!(FALL.read("", "400 ms"), Ok(libm::log2(0.4)));
    assert_eq!(ATTACK.read("", "330 us"), Ok(attack_dial(330e-6)));
    assert_eq!(MIX.read("", "50 %"), Ok(50.0));
    assert_eq!(PITCH.read("", "A3"), Ok(-1.0));
    let said = |c: Control, text: &str| c.read(&format!("a.{}", c.id), text).unwrap_err();
    assert_eq!(said(DRIVE, "40 dB"), "a.drive = 40 dB is over the most it goes, +30.0 dB");
    assert_eq!(said(FALL, "-3"), "a.fall = -3 needs its unit: as in 1.00 s");
    assert_eq!(said(MIX, "0.5"), "a.mix = 0.5 needs its unit: 0.5 % or 50 %");
    assert_eq!(said(VOICING, "lop"), "no lop in a.voicing. Did you mean lopsided?");
    assert_eq!(said(VOICING, "lopsidded"), "no lopsidded in a.voicing. Did you mean lopsided?");
}

#[test]
fn a_figure_is_what_it_says() {
    for (c, text, v) in [
        (DRIVE, "14 dB", 14.0),
        (DRIVE, "+14dB", 14.0),
        (GAIN, "\u{2212}4.5 dB", -4.5),
        (GAIN, "-0.3 db", -0.3),
        (Q, "4", 4.0),
        (Q, "Q 0.71", 0.71),
        (Q, "q0.71", 0.71),
        (RATIO, "4", 4.0),
        (RATIO, "2.5:1", 2.5),
        (OPTO_RATIO, "4:1", 2.0),
        (OPTO_RATIO, "4", 2.0),
        (OPTO_RATIO, "2a", 0.0),
        (FREQ, "2.3 kHz", 2300.0),
        // What's shown of a grid point is a figure like any other: 1,198.6 Hz is shown so.
        (FREQ, "1.20 kHz", 1200.0),
        (ATTACK, "dial 3", 3.0),
        (ATTACK, "dial 3.21", 3.21),
        (ATTACK, "3 (234 \u{b5}s)", 3.0),
        (ATTACK, "3(234 us)", 3.0),
        (REDUCE, "40 (\u{2212}18.9 dBFS)", 40.0),
        (REDUCE, "0 (+10.0 dBFS)", 0.0),
        (FALL, "1 s", 0.0),
        (FALL, "0.25 min", libm::log2(15.0)),
        (FALL, "1 ms", -9.965_784_284_662_087),
        (FALL, "30 s", 4.906_890_595_608_519),
        (WIDTH, "70 %", 0.7),
        (WIDTH, "1 %", 0.01),
        (PITCH, "440 Hz", 0.0),
        (PITCH, "A4", 0.0),
        (PITCH, "a2", -2.0),
        (PITCH, "C#3", -20.0 / 12.0),
        (PITCH, "Db3", -20.0 / 12.0),
        (PITCH, "C4", -9.0 / 12.0),
        (PITCH, "Bb1", -35.0 / 12.0),
        (PITCH, "bb1", -35.0 / 12.0),
        (PITCH, "B#3", -9.0 / 12.0),
        (PITCH, "A-1", -5.0),
        (RATE, "0.5 Hz", -1.0),
        (RATE, "120 bpm", 1.0),
        (RATE, "4 s", -2.0),
        (RATE, "3 min", libm::log2(1.0 / 180.0)),
        (RATE, "250 ms", 2.0),
        (CENTS, "300 cents", 300.0),
        (CENTS, "7 semitones", 700.0),
        (CENTS, "0.5 octaves", 600.0),
        (CENTS, "1 cent", 1.0),
        (REACH, "1 octave", 1.0),
        (REACH, "-3 semitones", -0.25),
        (REACH, "120 cents", 0.1),
        (TURN, "90 degrees", 90.0),
        (TURN, "-90\u{b0}", -90.0),
    ] {
        let read = c.read(c.id, text).unwrap_or_else(|e| panic!("{e}"));
        // To the bit, but for what goes through a power of two and back.
        let near = if matches!(c.id, "pitch" | "rate" | "fall" | "width") { 1e-12 } else { 0.0 };
        assert!((read - v).abs() <= near, "{} {text}: {read}, not {v}", c.id);
    }
}

#[test]
fn a_figure_that_isnt_one_is_refused_and_why() {
    for (c, text, said) in [
        (GAIN, "3", "a = 3 needs its unit: 3 dB"),
        (GAIN, "99", "a = 99 needs its unit: as in 0.0 dB"),
        (FREQ, "1200", "a = 1200 needs its unit: 1200 Hz"),
        (FREQ, "2", "a = 2 needs its unit: 2 kHz"),
        (FREQ, "1.2k", "a = 1.2k can't be read: it's a frequency, as in 400 Hz"),
        (FREQ, "1 200 Hz", "a = 1 200 Hz can't be read: it's a frequency, as in 400 Hz"),
        (FREQ, "A4", "a = A4 can't be read: it's a frequency, as in 400 Hz"),
        (FREQ, "2 ms", "a = 2 ms can't be read: it's a frequency, as in 400 Hz"),
        (FREQ, "30 kHz", "a = 30 kHz is over the most it goes, 2.50 kHz"),
        (FREQ, "-300 Hz", "a = -300 Hz is under the least it goes, 200 Hz"),
        (PITCH, "3 s", "a = 3 s can't be read: it's a pitch, a note or a frequency, as in 440 Hz"),
        (PITCH, "H3", "a = H3 can't be read: it's a pitch, a note or a frequency, as in 440 Hz"),
        (PITCH, "A", "a = A can't be read: it's a pitch, a note or a frequency, as in 440 Hz"),
        (PITCH, "A10", "a = A10 can't be read: it's a pitch, a note or a frequency, as in 440 Hz"),
        (PITCH, "C-2", "a = C-2 is under the least it goes, 6.88 Hz"),
        (ATTACK, "3", "a = 3 needs its unit: dial 3, which is 234 us"),
        (ATTACK, "1 s", "a = 1 s is over the most it goes, 800 us"),
        (ATTACK, "1 us", "a = 1 us is under the least it goes, 20.0 us"),
        (ATTACK, "0 ms", "a = 0 ms is under the least it goes, 20.0 us"),
        (ATTACK, "dial 9", "a = dial 9 is over the most it goes, dial 7"),
        (ATTACK, "3 (100 us)", "a = 3 (100 us) says two things: 3 (234 us)"),
        (FALL, "20", "a = 20 needs its unit: 20 ms or 20 s"),
        // Neither a time in seconds nor one in octaves has a dial to read it from.
        (FALL, "3", "a = 3 needs its unit: 3 ms or 3 s"),
        (LENGTH, "30", "a = 30 needs its unit: 30 ms or 30 s"),
        (REDUCE, "40", "a = 40 needs its unit: dial 40, which is -18.9 dBFS"),
        (FALL, "-3 s", "a = -3 s is under the least it goes, 1.00 ms"),
        (FALL, "2 hours", "a = 2 hours can't be read: it's a time, as in 1.00 s"),
        (REDUCE, "-18.9 dB", "a = -18.9 dB can't be read: it's a level, as in -18.9 dBFS"),
        (RATE, "2", "a = 2 needs its unit: 2 Hz, 2 bpm or 2 s"),
        (RATE, "0 s", "a = 0 s can't be read: it's a rate, a tempo or the time once round takes, as in 1 Hz"),
        (MIX, "50 dB", "a = 50 dB can't be read: it's a percentage, as in 100 %"),
        (MIX, "130 %", "a = 130 % is over the most it goes, 100 %"),
        (Q, "4 Hz", "a = 4 Hz can't be read: it's a Q, as in Q 1.00"),
        (Q, "1e3", "a = 1e3 can't be read: it's a Q, as in Q 1.00"),
        (Q, "nan", "a = nan can't be read: it's a Q, as in Q 1.00"),
        (Q, "inf", "a = inf can't be read: it's a Q, as in Q 1.00"),
        (Q, "", "a =  can't be read: it's a Q, as in Q 1.00"),
        (Q, "1.2.3", "a = 1.2.3 can't be read: it's a Q, as in Q 1.00"),
        (CENTS, "3", "a = 3 needs its unit: 3 cents or 3 semitones"),
        (FET_RATIO, "2", "no 2 in a. Did you mean 20:1?"),
        (FET_RATIO, "9", "no 9 in a: it's 4:1, 8:1, 12:1, 20:1 or ALL"),
        (IN, "on", "no on in a. Did you mean in?"),
        (VOICING, "gr\u{ef}t", "no gr?t in a: it's soft, lopsided, hard or fold"),
    ] {
        let was = c.read("a", text).unwrap_err();
        assert!(was.is_ascii());
        assert_eq!(was, said, "{} {text}", c.id);
    }
}

#[test]
fn a_value_in_full_reads_back_to_the_bit() {
    for (c, v, full) in [
        (FREQ, 1200.0, "1.2 kHz"),
        (FREQ, 440.0, "440 Hz"),
        (GAIN, 3.0, "+3 dB"),
        (GAIN, -4.5, "-4.5 dB"),
        (Q, std::f64::consts::FRAC_1_SQRT_2, "Q 0.7071067811865476"),
        (RATIO, 4.0, "4:1"),
        (MIX, 50.0, "50 %"),
        (WIDTH, 0.7, "70 %"),
        (ATTACK, 3.0, "dial 3"),
        (ATTACK, 3.4, "dial 3.4"),
        (REDUCE, 40.0, "dial 40"),
        (CENTS, 300.0, "300 cents"),
        (VOICING, 1.0, "lopsided"),
        (OPTO_RATIO, 2.0, "4:1"),
    ] {
        assert_eq!(c.full(v), full);
    }
    // What was typed is what's kept, though the control holds an octave of it.
    for (c, texts) in [
        (FALL, ["400 ms", "1.1 s", "2.5 ms", "17 s"]),
        (ATTACK, ["330 us", "100 us", "47.5 us", "800 us"]),
        (RATE, ["0.07 Hz", "7 Hz", "1.5 Hz", "0.031 Hz"]),
        (PITCH, ["55.3 Hz", "110 Hz", "1.76 kHz", "73.6 Hz"]),
    ] {
        for t in texts {
            assert_eq!(c.full(c.read("", t).unwrap()), t);
        }
    }
    // Anywhere in a range, on a step or not, as the bits themselves fall.
    for c in ALL.iter().chain(NEW) {
        let Kind::Value { lo, hi, .. } = c.kind else { continue };
        for k in 0..=5000 {
            let v = lo + (hi - lo) * (f64::from(k) * 0.618_033_988_749_894_9).fract();
            let full = c.full(v);
            assert!(!full.contains("e-"), "{full}");
            assert_eq!(c.read(c.id, &full).map(f64::to_bits), Ok(v.to_bits()), "{} {v}: {full}", c.id);
        }
    }
}

#[test]
fn a_value_held_is_said_to_be() {
    assert_eq!(DRIVE.parse_held("40"), Some((30.0, true)));
    assert_eq!(DRIVE.parse_held("30"), Some((30.0, false)));
    assert_eq!(GAIN.parse_held("+3"), Some((3.0, false)));
    assert_eq!(GAIN.parse_held("loud"), None);
    assert_eq!(ATTACK.parse_held("1s"), Some((1.0, true)));
    assert_eq!(ATTACK.parse_held("330us"), Some((2.4, false)));
    assert!(!FALL.parse_held("30 s").unwrap().1);
    assert!(FALL.parse_held("31 s").unwrap().1);
    assert_eq!(MIX.parse_held("130 %"), Some((100.0, true)));
    assert_eq!(VOICING.parse_held("lop"), Some((1.0, false)));
    // Never of what a control shows.
    for c in ALL.iter().chain(NEW) {
        let ends = match c.kind {
            Kind::Value { lo, hi, .. } => [lo, hi],
            Kind::Switch { positions, .. } => [0.0, positions.len() as f64 - 1.0],
        };
        for v in ends {
            assert_eq!(c.parse_held(&c.format(v)), Some((v, false)), "{} {v}", c.id);
        }
    }
}

#[test]
fn past_what_a_unit_does_at_a_rate() {
    assert_eq!(HF.within("a", 14_400.0, 14_400.0, 48_000.0), Ok(()));
    assert_eq!(
        HF.within("top.cutoff", 15_000.0, 14_400.0, 48_000.0).unwrap_err(),
        "top.cutoff = 15 kHz is over the most it goes at 48.0 kHz, 14.4 kHz"
    );
    assert_eq!(<Gain as crate::Stage>::most(48_000.0, "gain"), None);
    assert_eq!(<Gain as crate::Stage>::idle(&1.0, "gain"), None);
}

#[test]
fn a_chains_names() {
    use core_resolve::{Answer, resolve};
    let fet = [INPUT, IN, FET_RATIO, value("output", -24.0, 24.0, Scale::Linear, 0.5, 3.0, Unit::Db, 0.0)];
    let drive = [DRIVE, VOICING];
    with_names(&[(&["1", "fet"], &fet), (&["2", "drive"], &drive)], |names| {
        core_resolve::check(names).unwrap();
        let path = |here: &[&str], words: &str, strict| match resolve(names, here, words, strict) {
            Answer::Is { name, rest, .. } => format!("{} | {rest}", name.path.join(" ")),
            other => other.say_in_file().unwrap_or_default(),
        };
        assert_eq!(path(&["2"], "lop", false), "2 drive voicing lopsided | ");
        assert_eq!(path(&["1", "fet"], "out 3", false), "1 fet output | 3");
        assert_eq!(path(&["1", "fet"], "in out", false), "1 fet in out | ");
        assert_eq!(path(&["1", "fet"], "ratio 4:1", false), "1 fet ratio 4 | ");
        assert_eq!(path(&[], "2 drive voicing hard", true), "2 drive voicing hard | ");
        assert_eq!(
            path(&[], "2 drive voicing lopsidded", true),
            "no lopsidded in drive.voicing. Did you mean lopsided?"
        );
    });
    assert_eq!(check_names("fet", &fet).unwrap(), ["in, input"]);
}
