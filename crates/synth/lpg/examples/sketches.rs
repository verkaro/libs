//! Warren's sign-off for lunchbox's libs (`BRIEF-lunchbox-libs.md`, section 9): five sketches of 30 seconds,
//! each made only of these parts, run at twice the rate heard.
//!
//! ```sh
//! cargo run -p synth-lpg --example sketches -- OUT
//! ```
//!
//! writes them, 48 kHz and 24-bit, to a new numbered folder in `OUT`, and never over anything. What each is
//! held to is a spec in `sketches/`, beside this: the test here judges by it, and so does
//! `assay judge sketches/3-west-coast-bongo.toml OUT/lunchbox-sketches-001/3-west-coast-bongo.wav`.

use std::io;
use std::path::Path;
use std::process::ExitCode;

use dsp_biquad::First;
use dsp_resample::twice::Down;
use dsp_svf::{Coef, Svf};
use file_wav::{Format, Writer};
use synth_clock::{Dir, Divide, Edge, Pulse, Stepper};
use synth_cv::{Law, Mode as Step, Vca, pitch, quantize};
use synth_env::slope::{Curve as Way, Mode as Does, Slope};
use synth_env::{Contour, Glide, Steps};
use synth_fold::{Curve, Fold};
use synth_ladder::{Ladder, coef};
use synth_lpg::{Lpg, Mode};
use synth_osc::noise::White;
use synth_osc::sync::Synced;
use synth_osc::{Osc, Shape};
use synth_random::{Hold, Mode as Holds, Stored};

/// The rate heard, and the one the parts run at.
const HEARD: u32 = 48_000;
const RATE: f64 = 2.0 * HEARD as f64;
const SECS: u32 = 30;
/// Nothing new starts after this, so the last sound dies away inside the file.
const LAST: f64 = 28.5;

type Sketch = Box<dyn FnMut() -> f64>;
type Make = fn() -> Sketch;

const SKETCHES: [(&str, Make); 5] = [
    ("1-east-coast-lead", lead),
    ("2-east-coast-sequence", sequence),
    ("3-west-coast-bongo", bongo),
    ("4-timbre-sweep", sweep),
    ("5-function-generator", generator),
];

/// An oscillator's phase as a gate, `width` of each cycle, until [`LAST`].
struct Clock {
    osc: Osc,
    edge: Edge,
    n: u64,
}

impl Clock {
    fn new() -> Clock {
        Clock { osc: Osc::new(0.0), edge: Edge::default(), n: 0 }
    }

    /// Whether a beat begins here, and the gate.
    fn next(&mut self, hz: f64, width: f64) -> (bool, f64) {
        let on = self.osc.phase() < width && (self.n as f64) < LAST * RATE;
        self.osc.next(Shape::Saw, hz / RATE);
        self.n += 1;
        let gate = f64::from(u8::from(on));
        (self.edge.next(gate).rose.is_some(), gate)
    }
}

/// Takes the DC out, from 15 Hz down.
struct Block(First, [f64; 2]);

impl Block {
    fn new() -> Block {
        Block(First::highpass(15.0, RATE), [0.0; 2])
    }

    fn run(&mut self, x: f64) -> f64 {
        let mut x = [x];
        self.0.process(&mut x, &mut self.1);
        x[0]
    }
}

/// A saw synced to a master, its own pitch swept by the contour, through the ladder and a VCA.
fn lead() -> Sketch {
    const NOTES: [f64; 16] =
        [0.0, 0.0, 12.0, 10.0, 7.0, 0.0, 3.0, 5.0, 0.0, 0.0, 15.0, 12.0, 10.0, 7.0, 5.0, -2.0];
    let (mut clock, mut steps) = (Clock::new(), Stepper::new(NOTES.len(), Dir::Forward));
    let (mut master, mut slave, mut slow) = (Osc::new(0.0), Synced::new(0.0), Osc::new(0.0));
    let (mut ladder, mut block, vca) = (Ladder::new(), Block::new(), Vca::new(Law::Linear, 0.0));
    let (mut loud, mut tear) = (Contour::default(), Contour::default());
    let adsr = Steps::new(0.004, 0.25, 0.6, 0.18, RATE);
    let sweep = Steps::new(0.010, 0.60, 0.15, 0.30, RATE);
    let mut glide = Glide::new(-2.0);
    glide.set(0.05, RATE);
    let (mut was, mut note) = (0.0, 0.0);
    Box::new(move || {
        let (beat, gate) = clock.next(4.0, 0.7);
        if beat {
            note = NOTES[steps.next(true, false)] / 12.0 - 2.0;
            loud.trigger();
            tear.trigger();
        } else if gate < was {
            loud.release();
            tear.release();
        }
        was = gate;
        let hz = pitch::hz(glide.advance(note));
        let (loud, tear) = (loud.advance(&adsr), tear.advance(&sweep));
        let drift = 0.5 + 0.5 * slow.next(Shape::Sine, 0.07 / RATE);
        master.next(Shape::Saw, hz / RATE);
        let ratio = 1.1 + 0.5 * drift + 3.2 * tear;
        let saw = block.run(slave.next(Shape::Saw, hz * ratio / RATE, master.wrapped()));
        let cutoff = pitch::hz(1.0 + 2.8 * tear);
        vca.run(ladder.run(0.4 * saw, coef(cutoff, RATE, 1.2), 1.2), loud) * 1.9
    })
}

/// A pulse through the ladder, its cutoff held from noise each beat.
fn sequence() -> Sketch {
    const NOTES: [f64; 8] = [0.0, 0.0, 12.0, 0.0, 3.0, 0.0, 10.0, 7.0];
    let (mut clock, mut steps) = (Clock::new(), Stepper::new(NOTES.len(), Dir::Forward));
    let (mut osc, mut noise, mut hold) = (Osc::new(0.0), White::new(1, 0), Hold::new(Holds::Sample));
    let (mut ladder, vca) = (Ladder::new(), Vca::new(Law::Linear, 0.0));
    let mut block = Block::new();
    let (mut loud, adr) = (Contour::default(), Steps::new(0.003, 0.30, 0.0, 0.05, RATE));
    let mut note = 0.0;
    Box::new(move || {
        let (beat, gate) = clock.next(8.0, 0.5);
        if beat {
            note = NOTES[steps.next(true, false)] / 12.0 - 3.0;
            loud.trigger();
        }
        let held = hold.next(noise.advance(), gate);
        let pulse = block.run(osc.next(Shape::Pulse(0.3), pitch::hz(note) / RATE));
        let cutoff = pitch::hz(0.3 + 2.2 * held);
        let y = ladder.run(0.4 * pulse, coef(cutoff, RATE, 2.6), 2.6);
        vca.run(y, loud.advance(&adr)) * 2.0
    })
}

/// A sine, folded, through the low-pass gate, pinged by a clock that skips some beats, its pitch random.
fn bongo() -> Sketch {
    const SCALE: [f64; 5] = [0.0, 300.0, 500.0, 700.0, 1000.0];
    let (mut clock, mut fours, mut ping) = (Clock::new(), Divide::new(4, 0), Pulse::new(RATE));
    let (mut chance, mut tune, mut force) = (Stored::new(1, 0), Stored::new(1, 1), Stored::new(1, 2));
    let (mut osc, mut fold, mut gate) = (Osc::new(0.0), Fold::new(Curve::Sine), Lpg::new(RATE));
    let (mut block, mut note, mut hard) = (Block::new(), 0.0, 0.0);
    Box::new(move || {
        let (beat, _) = clock.next(7.0, 0.5);
        let strong = fours.next(beat);
        let hit = beat && (strong || chance.next(beat, 0.0) > -0.1);
        if hit {
            note = quantize(-1.0 + 0.9 * tune.next(true, 0.0), &SCALE, Step::Nearest);
            hard = if strong { 1.0 } else { 0.7 + 0.25 * force.next(true, 0.0) };
        }
        // 5 ms of light; and a struck skin is a little sharp until it settles.
        let light = hard * ping.next(hit, -7.65);
        let level = gate.cell.level();
        let sine = osc.next(Shape::Sine, pitch::hz(note + 0.12 * level) / RATE);
        // The bias's DC goes before the gate, or each ping would thump.
        let folded = block.run(fold.run(sine, 1.2 + 1.6 * level, 0.15));
        gate.run(folded, light, Mode::Both) * 0.8
    })
}

/// A sine with the fold's gain rising slowly: by the triangle, and again by the sine.
fn sweep() -> Sketch {
    let (mut osc, mut block) = (Osc::new(0.0), Block::new());
    let mut folds = [Curve::Tri, Curve::Sine].map(Fold::new);
    let mut open = Slope::new(Does::Sustained, Way::Linear, Way::Linear, RATE);
    let mut loud = Slope::new(Does::Sustained, Way::Linear, Way::Linear, RATE);
    let mut n = 0u64;
    Box::new(move || {
        let t = n as f64 / RATE;
        n += 1;
        // Each half is 15 s: open for 14, a rest, and the gain back at the bottom in it.
        let half = (t / 15.0) as usize % 2;
        let on = f64::from(u8::from(t % 15.0 < 14.0));
        let gain = 0.5 + 9.5 * open.next(0.0, on, libm::log2(13.5), -3.0).level;
        let loud = loud.next(0.0, on, -4.0, -3.0).level;
        let sine = osc.next(Shape::Sine, 110.0 / RATE);
        block.run(folds[half].run(sine, gain, 0.0)) * 0.6 * loud
    })
}

/// A cycling slope on a state-variable filter's cutoff, its rise and its fall each on a slow sine.
fn generator() -> Sketch {
    let (mut a, mut b) = (Osc::new(0.0), Osc::new(0.3));
    let (mut rise, mut fall) = (Osc::new(0.0), Osc::new(0.25));
    let mut slope = Slope::new(Does::Cycle, Way::Linear, Way::Exp, RATE);
    let (mut svf, mut block) = (Svf::new(), Block::new());
    let mut loud = Slope::new(Does::Sustained, Way::Linear, Way::Linear, RATE);
    let mut n = 0u64;
    Box::new(move || {
        let on = f64::from(u8::from((n as f64) < LAST * RATE));
        n += 1;
        let up = -3.0 + 2.0 * rise.next(Shape::Sine, 0.05 / RATE);
        let down = -2.0 + 2.0 * fall.next(Shape::Sine, 0.031 / RATE);
        let level = slope.next(0.0, 0.0, up, down).level;
        let saws = a.next(Shape::Saw, 55.0 / RATE) + b.next(Shape::Saw, 55.3 / RATE);
        let at = Coef::new(coef(pitch::hz(-2.0 + 4.5 * level), RATE, 0.0), 0.25);
        block.run(svf.run(&at, saws).lp) * 0.14 * loud.next(0.0, on, -3.0, -1.0).level
    })
}

/// `secs` of a sketch, at the rate heard.
fn render(make: Make, secs: u32) -> Vec<f64> {
    let (mut next, mut down) = (make(), Down::new());
    (0..secs * HEARD)
        .map(|_| {
            let (a, b) = (next(), next());
            down.pair(a, b)
        })
        .collect()
}

fn write(out: &Path) -> io::Result<()> {
    let folder = core_keep::Folder::new(out, "lunchbox-sketches")?;
    for (name, make) in SKETCHES {
        let mut w = Writer::create(folder.path().join(format!("{name}.wav")), HEARD, Format::S24)?;
        w.write_f64(&render(make, SECS))?;
        w.close()?;
    }
    println!("{}", folder.finish()?.display());
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let [out] = &args[..] else {
        eprintln!("sketches OUT: writes five sketches to a new folder in OUT, which must be there");
        return ExitCode::from(2);
    };
    match write(Path::new(out)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{}: {e}", Path::new(out).display());
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use analyze_probe::{Asked, PrintMeasure, PrintPlan, Verdict, judge};
    use analyze_testkit::level;

    /// What each is held to, in the order of [`SKETCHES`].
    const SPECS: [&str; 5] = [
        include_str!("sketches/1-east-coast-lead.toml"),
        include_str!("sketches/2-east-coast-sequence.toml"),
        include_str!("sketches/3-west-coast-bongo.toml"),
        include_str!("sketches/4-timbre-sweep.toml"),
        include_str!("sketches/5-function-generator.toml"),
    ];

    /// Each passes its spec, and is the same twice. And a step a little over what each of its `ticks` says it
    /// can be sure of, half way through that check's stretch, fails that check.
    #[test]
    fn each_passes_its_spec_and_wouldnt_with_a_tick_in_it() {
        std::thread::scope(|s| {
            for ((name, make), spec) in SKETCHES.into_iter().zip(SPECS) {
                s.spawn(move || {
                    let plan = PrintPlan::from_toml(spec).unwrap_or_else(|e| panic!("{name}: {e}"));
                    let y = render(make, SECS);
                    let report = judge(&plan, &[&y], HEARD).unwrap();
                    report.must_pass();
                    for (k, o) in report.outcomes.iter().enumerate() {
                        let Some(Asked::Print(c)) = &o.check else { continue };
                        if c.measure != PrintMeasure::Ticks {
                            continue;
                        }
                        let secs = (c.from_secs.unwrap_or(0.0) + c.to_secs.unwrap_or(SECS.into())) / 2.0;
                        // Not at a beat, where it would be taken for the note's.
                        let at = ((secs + 0.05) * f64::from(HEARD)) as usize;
                        let by = level(c.down_to_dbfs.unwrap() + 1.0);
                        let mut stepped = y.clone();
                        stepped[at..].iter_mut().for_each(|v| *v += by);
                        let o = &judge(&plan, &[&stepped], HEARD).unwrap().outcomes[k];
                        assert_eq!(o.verdict, Verdict::Fail, "{name}: {}", o.line());
                        assert!((o.places[0].0 - secs - 0.05).abs() < 0.002, "{name}: {:?}", o.places);
                    }
                    let again = render(make, 3);
                    assert!(again.iter().zip(&y).all(|(a, b)| a.to_bits() == b.to_bits()), "{name}");
                });
            }
        });
    }
}
