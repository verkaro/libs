//! A take judged, so a spoiled one is done again before the room is left: a line each with a word
//! and a number, and where it isn't OK, why and what to do (moved here from irma-sweep's
//! `check.rs`, 2026-12-20, `VENDORED.md`, for moldymike). **The bars below are first guesses**
//! (Claude, 2026-11-29), to be moved by what Warren hears.
//!
//! What to do about the sweep itself is a tool's own to say ([`Remedy`]): irma-sweep's way is a new
//! sweep file, by its command's flags ([`flags`]).

use crate::{Plan, Take, harmonic_lead};

/// How a line, or a whole take, stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Word {
    Ok,
    /// Worth a look: the IR may well be fine.
    Look,
    /// Measure it again.
    Redo,
}

impl Word {
    pub fn text(self) -> &'static str {
        match self {
            Word::Ok => "OK",
            Word::Look => "LOOK",
            Word::Redo => "REDO",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub name: &'static str,
    pub word: Word,
    /// What was found, and where it isn't OK, what to do.
    pub said: String,
}

/// The take's word: its worst line's.
pub fn worst(lines: &[Line]) -> Word {
    lines.iter().map(|l| l.word).max().unwrap_or(Word::Ok)
}

/// What the recording itself was like.
#[derive(Clone, Copy, Debug)]
pub struct Recording {
    /// Its loudest sample, dBFS (a float file's can be over 0).
    pub peak_db: f64,
    /// Samples at full scale in a fixed-point file.
    pub clipped: usize,
}

/// The noise: under the first, the IR is no use; under the second, its decay is short.
const NOISE_REDO: f64 = 35.0;
const NOISE_LOOK: f64 = 45.0;
/// A recording quieter than this at its loudest was set far too low, dBFS.
const QUIET: f64 = -40.0;
/// More of a sweep left out than this is worth saying.
const SHARE: f64 = 0.05;
/// A room ringing more than this many times as long as the second harmonic comes ahead has the
/// harmonic's tail less than 40 dB down where it lies on the IR's start.
pub const RINGS: f64 = 1.5;
/// Two sweeps further than this from their middle don't agree, dB.
const APART: f64 = -30.0;

/// What would put a line right, for a tool to say in its own way, after the fault and a colon.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Remedy {
    /// The IR is too near its noise: louder, a quieter room, or more sweeps than the plan's.
    Louder,
    /// The room rings longer than the sweeps are apart: this gap would do, seconds.
    Gap(f64),
    /// The room rings into the speaker's distortion: a sweep this long sends it clear, seconds.
    Secs(f64),
}

/// irma-sweep's words for a [`Remedy`], naming its flags.
pub fn flags(r: Remedy) -> String {
    match r {
        Remedy::Louder => "play it louder, quieten the room, or make a sweep with a higher --count".into(),
        Remedy::Gap(s) => format!("make a sweep with --gap {s:.0}"),
        Remedy::Secs(s) => format!("a sweep with --secs {s:.0} sends it clear"),
    }
}

/// The lines for `take` of `plan`, its reverberation time `rt` seconds where it can be told, and
/// `remedy` the tool's words for what to do about the sweep.
pub fn check(
    plan: &Plan,
    take: &Take,
    rt: Option<f64>,
    rec: Recording,
    remedy: impl Fn(Remedy) -> String,
) -> Vec<Line> {
    let mut lines = vec![];
    let mut line = |name, word, said: String| lines.push(Line { name, word, said });

    let found = take.sweeps.len();
    let used = take.sweeps.iter().filter(|s| s.used).count();
    let count = plan.count as usize;
    if found == 1 {
        line(
            "sweeps",
            Word::Look,
            "1 found: the clocks can't be measured from one, so any difference stays in. Play all of them."
                .into(),
        );
    } else if found < count {
        line(
            "sweeps",
            Word::Look,
            format!(
                "{found} of {count} found, {used} used: was the recorder stopped early, or a sweep drowned?"
            ),
        );
    } else {
        line("sweeps", Word::Ok, format!("{found} of {count} found, {used} used"));
    }

    let apart = take.sweeps.iter().filter_map(|s| s.off).fold(f64::MIN, f64::max);
    let out: Vec<String> =
        take.sweeps.iter().filter(|s| !s.used).map(|s| format!("sweep {}", s.number)).collect();
    let sliced: Vec<String> = take
        .sweeps
        .iter()
        .filter(|s| s.used && s.share > SHARE)
        .map(|s| format!("{:.0}% of sweep {}", s.share * 100.0, s.number))
        .collect();
    if found == 2 && apart > APART {
        line(
            "agreement",
            Word::Redo,
            format!(
                "the two sweeps differ ({apart:.0} dB), and two can't say which is right: measure again, with three or more"
            ),
        );
    } else if !out.is_empty() || !sliced.is_empty() {
        let mut said = vec![];
        if !out.is_empty() {
            said.push(format!("{} left out whole", out.join(" and ")));
        }
        if !sliced.is_empty() {
            said.push(format!("{} left out", sliced.join(", ")));
        }
        line(
            "agreement",
            Word::Look,
            format!("{}: a noise in the room? The rest make the IR.", said.join("; ")),
        );
    } else if found >= 3 {
        let any = take.sweeps.iter().any(|s| s.share > 0.0);
        line(
            "agreement",
            Word::Ok,
            if any { "they agree, but for a little, left out".into() } else { "they agree".into() },
        );
    } else if found == 2 {
        line("agreement", Word::Ok, format!("the two agree ({apart:.0} dB)"));
    }

    match rec.clipped {
        0 => line("clipping", Word::Ok, "none".into()),
        n => line(
            "clipping",
            Word::Redo,
            format!("{n} samples at full scale: lower the recorder's gain, or record in 32-bit float"),
        ),
    }

    let peak = rec.peak_db;
    if peak < QUIET {
        line(
            "level",
            Word::Look,
            format!("the recording peaks at {peak:.0} dBFS: very quiet. Set the gain by the tone."),
        );
    } else {
        line("level", Word::Ok, format!("the recording peaks at {peak:.1} dBFS"));
    }

    let range = take.range;
    let quieter = take
        .quieter
        .map_or(String::new(), |q| format!("; averaging brought the noise {q:.0} dB under one sweep's"));
    let more = remedy(Remedy::Louder);
    if range < NOISE_REDO {
        line("noise", Word::Redo, format!("the IR is only {range:.0} dB over its noise: {more}"));
    } else if range < NOISE_LOOK {
        line("noise", Word::Look, format!("the IR is {range:.0} dB over its noise{quieter}: {more}"));
    } else {
        line("noise", Word::Ok, format!("the IR is {range:.0} dB over its noise{quieter}"));
    }

    if let Some(rt) = rt {
        let clear = harmonic_lead(plan, 2);
        if rt > plan.gap {
            line(
                "ringing",
                Word::Look,
                format!(
                    "the room rings {rt:.1} s and the sweeps are {} s apart: {}",
                    plan.gap,
                    remedy(Remedy::Gap((rt * 1.5).ceil().min(60.0)))
                ),
            );
        } else if rt > RINGS * clear {
            // Long enough to send the harmonic out as far ahead as the room rings.
            let secs = ((plan.secs * rt / clear / 5.0).ceil() * 5.0).min(60.0);
            line(
                "ringing",
                Word::Look,
                format!(
                    "the room rings {rt:.1} s, and the speaker's distortion comes only {clear:.1} s ahead, so some may lie on the IR's start: {}",
                    remedy(Remedy::Secs(secs))
                ),
            );
        } else {
            line("ringing", Word::Ok, format!("{rt:.2} s, clear of the distortion ({clear:.1} s ahead)"));
        }
    }
    lines
}
