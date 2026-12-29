//! Five winds to listen to, for Warren's word on the whir (`RFC-spool.md`, step 1).
//!
//! ```sh
//! cargo run -p synth-spool --example winds -- OUT
//! ```
//!
//! writes them, 48 kHz and 24-bit, to a new numbered folder in `OUT`, and never over anything. The speeds are
//! Dexter's, as it would give them: every 20 ms, REW and FF at 1x for two seconds and then up to 8x over
//! five, and jumps by its `docs/locate.md` with `{near: 2, far: 8}`.

use std::io;
use std::path::Path;
use std::process::ExitCode;

use dsp_control::samples;
use dsp_svf::{Coef, Svf};
use file_wav::{Format, Writer};
use synth_osc::noise::White;
use synth_osc::{Osc, Shape};
use synth_spool::{Settings, Spool};

const RATE: f64 = 48_000.0;
/// How often Dexter's deck says how far the tape went.
const BLOCK: usize = 960;
const BLOCK_S: f64 = BLOCK as f64 / RATE;

/// A file's name, and what makes it.
type Named = (&'static str, fn() -> Vec<f64>);

const WINDS: [Named; 5] = [
    ("1-music-then-ff-then-play", music),
    ("2-ff-held-then-stop", || held(1.0)),
    ("3-rew-held-then-stop", || held(-1.0)),
    ("4-jump-to-a-near-mark", || jump(10.0)),
    ("5-jump-across-a-reel", || jump(55.0 * 60.0)),
];

/// REW's and FF's speed, `t` seconds in.
fn by_hand(t: f64) -> f64 {
    1.0 + 7.0 * ((t - 2.0) / 5.0).clamp(0.0, 1.0)
}

/// A whir told a speed every 20 ms, for as long as there are any.
fn whir(speeds: impl Iterator<Item = f64>) -> Vec<f64> {
    let mut s = Spool::new(RATE, 1, &Settings::default());
    let mut out = Vec::new();
    for v in speeds {
        s.set(v);
        out.extend((0..BLOCK).map(|_| s.next()));
    }
    out
}

/// Half a second of nothing, a wind held for ten seconds, and STOP.
fn held(way: f64) -> Vec<f64> {
    whir((0..600).map(|k| {
        let t = k as f64 * BLOCK_S - 0.5;
        if (0.0..10.0).contains(&t) { way * by_hand(t) } else { 0.0 }
    }))
}

/// Half a second of nothing, a jump forwards over so many seconds of tape, and a second after it.
fn jump(tape: f64) -> Vec<f64> {
    let takes = (8.0 - 6.0 / (1.0 + tape / 120.0)).min(tape);
    let at = |t: f64| {
        let u = (t / takes).clamp(0.0, 1.0);
        tape * u * u * (3.0 - 2.0 * u)
    };
    whir((0..((takes + 1.5) / BLOCK_S) as usize).map(|k| {
        let t = k as f64 * BLOCK_S - 0.5;
        (at(t + BLOCK_S) - at(t)) / BLOCK_S
    }))
}

/// Four seconds of a band, FF for seven, and PLAY: the band again, the whir cut as it starts.
fn music() -> Vec<f64> {
    let (first, wind) = (samples(4.0, RATE), samples(7.0, RATE));
    let band = band(samples(5.0, RATE));
    // Stopping, the tape fades out as Dexter's does, in a period or so.
    let mut out = band[..first].to_vec();
    for (k, v) in out.iter_mut().rev().take(480).enumerate() {
        *v *= k as f64 / 480.0;
    }
    let mut s = Spool::new(RATE, 1, &Settings::default());
    for k in 0..wind {
        if k % BLOCK == 0 {
            s.set(by_hand(k as f64 / RATE));
        }
        out.push(s.next());
    }
    s.cut();
    out.extend(band.iter().map(|v| v + s.next()));
    out
}

/// A synthetic band at 100 beats a minute, about −18 dBFS: a kick, a hat, a bass and a chord.
fn band(n: usize) -> Vec<f64> {
    let beat = samples(0.6, RATE);
    let mut kick = Osc::new(0.0);
    let mut hiss = White::new(9, 0);
    let mut strings = [0.0, 0.3, 0.7, 0.1].map(Osc::new);
    let (mut low, mut soft, mut top) = (Svf::new(), Svf::new(), Svf::new());
    let filter = |hz: f64| Coef::new(libm::tan(std::f64::consts::PI * hz / RATE), 1.4);
    let (under, mid, over) = (filter(400.0), filter(1_600.0), filter(7_000.0));
    (0..n)
        .map(|k| {
            let since = (k % beat) as f64 / RATE;
            let half = (k % (beat / 2)) as f64 / RATE;
            let bar = [1.0, 0.75][k / (4 * beat) % 2];
            let hit = kick.next(Shape::Sine, (48.0 + 90.0 * libm::exp(-since / 0.03)) / RATE);
            let hat = top.run(&over, hiss.advance()).hp * libm::exp(-half / 0.03);
            let bass = strings[0].next(Shape::Saw, 55.0 * bar / RATE) * libm::exp(-half / 0.25);
            let chord: f64 = [220.0, 261.6, 329.6]
                .iter()
                .zip(&mut strings[1..])
                .map(|(hz, o)| o.next(Shape::Saw, hz * bar / RATE))
                .sum();
            0.32 * hit * libm::exp(-since / 0.15)
                + 0.05 * hat
                + 0.22 * low.run(&under, bass).lp
                + 0.05 * soft.run(&mid, chord).lp
        })
        .collect()
}

fn main() -> ExitCode {
    let Some(out) = std::env::args_os().nth(1) else {
        eprintln!("winds OUT: writes five winds to a new folder in OUT");
        return ExitCode::from(2);
    };
    match write(Path::new(&out)) {
        Ok(dir) => {
            println!("{}", dir.display());
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("winds: {e}");
            ExitCode::FAILURE
        }
    }
}

fn write(out: &Path) -> io::Result<std::path::PathBuf> {
    let mut n = 1;
    let dir = loop {
        let dir = out.join(format!("winds-{n:03}"));
        match std::fs::create_dir(&dir) {
            Ok(()) => break dir,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => n += 1,
            Err(e) => return Err(e),
        }
    };
    for (name, make) in WINDS {
        let x: Vec<f32> = make().iter().map(|&v| v as f32).collect();
        let mut w = Writer::create(dir.join(format!("{name}.wav")), RATE as u32, Format::S24)?;
        w.write(&x)?;
        w.close()?;
    }
    Ok(dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db(x: &[f64]) -> f64 {
        10.0 * libm::log10(2.0 * x.iter().map(|v| v * v).sum::<f64>() / x.len() as f64)
    }

    /// The winds alone: quiet to begin with and at the end, and at the level it's set to when fast.
    #[test]
    fn the_winds() {
        for (name, make) in &WINDS[1..] {
            let x = make();
            let tall = x.iter().fold(0.0f64, |p, v| p.max(v.abs()));
            println!("{name}: {:.1} s, up to {:.1} dBFS", x.len() as f64 / RATE, 20.0 * tall.log10());
            assert!(x[..samples(0.48, RATE)].iter().all(|&v| v == 0.0), "{name}");
            assert!(x[x.len() - samples(0.5, RATE)..].iter().all(|&v| v == 0.0), "{name}");
            assert!((0.01..0.1).contains(&tall), "{name}: {tall}");
        }
        let ff = held(1.0);
        assert!((db(&ff[samples(8.5, RATE)..samples(10.4, RATE)]) + 36.0).abs() < 0.5);
    }

    /// The band well over the whir, and nothing of the whir left 20 ms into PLAY.
    #[test]
    fn the_music() {
        let (x, band) = (music(), band(samples(5.0, RATE)));
        assert!((-21.0..-15.0).contains(&db(&band)), "the band: {:.1} dBFS", db(&band));
        assert!(x.iter().all(|v| v.abs() < 0.9));
        let play = samples(11.0, RATE);
        assert_eq!(x[play + 960..], band[960..]);
    }
}
