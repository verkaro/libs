//! A process that reads one file and writes another: each probe a WAV of 64-bit float, the bench's
//! sync mark in front of it, and what came back read and lined up (assay's milestone 2, 2026-12-23).
//!
//! - [`run_files`]: each probe made, handed over and read as it's needed, for a command.
//! - [`make_files`], then [`measure_files`]: every probe a spec could need made at once, with a manifest,
//!   for a program that's run by hand.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use analyze_bench::align;
use analyze_bench::check::MARK_RATIO;
use analyze_bench::signal::{MARK_DB, MARK_GAP_SECS, mark};
use analyze_testkit::measure::{peak, rms};
use analyze_testkit::rigs::same;
use core_units::gain_to_db_floored as db;
use file_wav::{Reader, Writer};
use serde::{Deserialize, Serialize};

use crate::gates::Gate;
use crate::read::run_way;
use crate::report::{Judged, Report};
use crate::spec::{Mark, Measure, Plan};
use crate::way::{Back, Between, Way};

/// How far apart two runs may be, by files.
const SAME_DB: f64 = -140.0;
/// The quietest thing the mark may leave behind it, dBFS.
const RING_DB: f64 = -120.0;

/// A file that came back.
struct Heard {
    channels: Vec<Vec<f64>>,
    /// The bits of an integer sample; `None` for a float.
    pcm: Option<u16>,
    bits: u16,
}

/// Handed a probe's name and the whole file's channels.
type Each<'a> = dyn FnMut(&str, &[Vec<f64>]) -> io::Result<Heard> + 'a;

/// A probe through whatever `each` does with it: handed the probe's name and the whole file's
/// channels, the mark in front.
struct Files<'a> {
    rate: u32,
    channels: u16,
    /// The mark and the silence after it; empty if it's off.
    head: Vec<f64>,
    each: Box<Each<'a>>,
    /// What stopped it: a file, or the program. Nothing after it is played.
    broken: Option<io::Error>,
    /// Where the mark first came back, and on what.
    late: Option<(usize, String)>,
    astray: Option<String>,
    short: Option<String>,
    /// How much longer it says it makes a sound, and how long the last file was.
    length: f64,
    got: usize,
    ringing: Option<String>,
    rung: bool,
    making: bool,
}

impl<'a> Files<'a> {
    fn new(plan: &Plan, each: impl FnMut(&str, &[Vec<f64>]) -> io::Result<Heard> + 'a) -> Files<'a> {
        let mut head = vec![];
        if plan.process.mark == Mark::On {
            head = mark(plan.rate, MARK_DB.min(plan.ceiling_dbfs));
            head.resize(head.len() + (MARK_GAP_SECS * plan.rate as f64).round() as usize, 0.0);
        }
        Files {
            rate: plan.rate,
            channels: plan.process.channels,
            head,
            each: Box::new(each),
            broken: None,
            late: None,
            astray: None,
            short: None,
            length: plan.process.length.unwrap_or(1.0),
            got: 0,
            ringing: None,
            rung: false,
            making: false,
        }
    }

    /// `head`, then `x`, there and back: what came back, whole, and of the length that was played.
    fn there_and_back(&mut self, name: &str, head: &[f64], x: &[&[f64]]) -> Result<Heard, String> {
        if let Some(e) = &self.broken {
            return Err(e.to_string());
        }
        let whole: Vec<Vec<f64>> = x.iter().map(|x| [head, x].concat()).collect();
        let mut heard = match (self.each)(name, &whole) {
            Ok(h) => h,
            Err(e) => {
                let said = e.to_string();
                self.broken = Some(e);
                return Err(said);
            }
        };
        // One channel played to a program that only writes two is one channel, if they're the same.
        let alike = heard.channels.windows(2).all(|c| same(&c[0], &c[1]));
        if x.len() == 1 && alike {
            heard.channels.truncate(1);
        }
        if heard.channels.len() != x.len() {
            let said = format!(
                "{name}: played {} channel{}, and {} came back that aren't alike",
                x.len(),
                if x.len() == 1 { "" } else { "s" },
                heard.channels.len()
            );
            self.broken = Some(io::Error::new(io::ErrorKind::InvalidData, said.clone()));
            return Err(said);
        }
        let (want, got) = (whole[0].len(), heard.channels[0].len());
        self.got = got;
        let due = (want as f64 * self.length).floor() as usize - usize::from(self.length != 1.0);
        if got < due && self.short.is_none() {
            self.short = Some(format!("{} samples short on {name}", due - got));
        }
        heard.channels.iter_mut().for_each(|c| c.resize(want, 0.0));
        Ok(heard)
    }

    /// The mark, looked for in what came back of `name`.
    fn look(&mut self, name: &str, y: &[f64]) {
        let played = (analyze_bench::signal::MARK_SECS * self.rate as f64).round() as usize;
        let found = find_mark(&y[..self.head.len()], &self.head[..played], self.rate);
        match (found, &self.late) {
            (None, _) => drop(self.astray.get_or_insert(format!("not found on {name}"))),
            (Some(at), None) => self.late = Some((at, name.to_string())),
            (Some(at), Some((first, on))) if at != *first => {
                let said = format!("{first} samples late on {on}, and {at} on {name}");
                self.astray.get_or_insert(said);
            }
            _ => {}
        }
    }

    /// Whether the mark is still sounding when a probe begins: silence with the mark in front of it,
    /// against silence with nothing. What's left between them is the mark's doing, and if it's dying
    /// away it's ringing, and not a noise that's never the same twice.
    fn ring(&mut self) -> Result<(), String> {
        let (head, quiet) = (self.head.clone(), vec![0.0; 2 * self.rate as usize]);
        let nothing = vec![0.0; head.len()];
        let with = self.there_and_back("the mark alone", &head, &[&quiet])?;
        let without = self.there_and_back("silence in the mark's place", &nothing, &[&quiet])?;
        let left: Vec<f64> = with.channels[0].iter().zip(&without.channels[0]).map(|(a, b)| a - b).collect();
        // The first second and a half against the last fifth of one, so an echo counts as well.
        let left = &left[head.len()..];
        let [first, last] = [&left[..3 * left.len() / 4], &left[9 * left.len() / 10..]].map(rms);
        if db(peak(left)) > RING_DB && first > 1.1 * last {
            self.ringing = Some(format!(
                "the sync mark is still ringing at {:.1} dBFS when a probe begins: in [process], \
                 mark = \"off\", and latency_samples",
                db(peak(left))
            ));
        }
        Ok(())
    }
}

impl Way for Files<'_> {
    fn play(&mut self, name: &str, x: &[&[f64]]) -> Result<Back, String> {
        let head = std::mem::take(&mut self.head);
        let heard = self.there_and_back(name, &head, x);
        self.head = head;
        let heard = heard?;
        if !self.head.is_empty() {
            self.look(name, &heard.channels[0]);
        }
        let mut y = heard.channels;
        y.iter_mut().for_each(|c| drop(c.drain(..self.head.len())));
        let loudest = y.iter().map(|c| peak(c)).fold(0.0, f64::max);
        // Half a step of an integer is the most it's rounded by, whatever the level; a float is rounded
        // by its own size.
        let (abs, rel) = match (heard.pcm, heard.bits) {
            (Some(bits), _) => {
                let abs = -20.0 * 2f64.log10() * bits as f64;
                (abs, (abs - db(loudest)).min(0.0))
            }
            (None, 32) => (crate::FLOOR_DB, -150.0),
            _ => (crate::FLOOR_DB, crate::FLOOR_DB),
        };
        Ok(Back { y, got: self.got.saturating_sub(self.head.len()), abs, rel })
    }

    fn two(&self) -> bool {
        self.channels == 2
    }

    fn only_making(&self) -> bool {
        self.making
    }

    fn same_within(&self) -> Option<f64> {
        Some(SAME_DB)
    }

    fn between(&mut self) -> Result<Between, String> {
        if !self.head.is_empty() && !std::mem::replace(&mut self.rung, true) {
            self.ring()?;
        }
        // Ringing first: it's what loses the mark, when both are so, and what can be put right.
        let mark = (!self.head.is_empty()).then(|| match (&self.ringing, &self.astray, &self.late) {
            (Some(said), ..) | (None, Some(said), _) => Gate { ok: false, said: said.clone() },
            (None, None, Some((late, _))) => {
                Gate { ok: true, said: format!("{late} samples late on every probe") }
            }
            (None, None, None) => Gate { ok: false, said: "nothing's been played".into() },
        });
        let length = match &self.short {
            Some(said) => Gate { ok: false, said: said.clone() },
            None => Gate {
                ok: true,
                said: if self.length == 1.0 {
                    "as long as what was played, or longer, every time".into()
                } else {
                    format!("{} times as long as what was played, or longer, every time", self.length)
                },
            },
        };
        Ok(Between { mark, ringing: self.ringing.clone(), length: Some(length) })
    }
}

/// Where `mark` starts in `x`, which is no more of a file than it's looked for in.
pub(crate) fn find_mark(x: &[f64], mark: &[f64], rate: u32) -> Option<usize> {
    // What a filter leaves of nothing taken as nothing: numbers that small are slow to multiply, and made
    // the search nine tenths of a run.
    let near: Vec<f64> = x.iter().map(|v| if v.abs() < 1e-30 { 0.0 } else { *v }).collect();
    align::find(&near, mark, rate).filter(|f| f.ratio >= MARK_RATIO).map(|f| f.latency)
}

/// `channels` as a new WAV of 64-bit float. Not waited for on the disk: it can be made again.
fn write(path: &Path, rate: u32, channels: &[Vec<f64>]) -> io::Result<()> {
    let named = |e: io::Error| io::Error::new(e.kind(), format!("{}: {e}", path.display()));
    let mut w = Writer::create_f64(path, rate, channels.len() as u16).map_err(named)?;
    let frames: Vec<f64> = match channels {
        [x] => x.clone(),
        _ => (0..channels[0].len()).flat_map(|k| channels.iter().map(move |c| c[k])).collect(),
    };
    w.write_f64(&frames).and_then(|()| w.sync(false)).map_err(named)
}

fn read(path: &Path, rate: u32) -> io::Result<Heard> {
    let mut r = Reader::open_any(path)
        .map_err(|e| io::Error::new(e.kind(), format!("nothing to read of {}: {e}", path.display())))?;
    if r.rate() != rate {
        let said = format!("{} is at {} Hz, and was played at {rate}", path.display(), r.rate());
        return Err(io::Error::new(io::ErrorKind::InvalidData, said));
    }
    let (bits, pcm) = (r.bits(), (!r.is_float()).then_some(r.bits()));
    Ok(Heard { channels: r.read_channels_f64()?, pcm, bits })
}

fn through(plan: &Plan, way: &'static str, mut files: Files) -> io::Result<Report> {
    let mut report = run_way(plan, &mut files);
    if let Ok(Report { of: Judged::Process(ran), .. }) = &mut report {
        ran.way = way;
    }
    match (files.broken.take(), report) {
        (Some(e), _) => Err(e),
        (None, Ok(r)) => Ok(r),
        (None, Err(said)) => Err(io::Error::other(said)),
    }
}

/// Every check of the plan, each probe a file in `dir` for `process` to read and one it's to write,
/// which mustn't be there: `process` is handed both paths. An error is a file or the program, never
/// the measuring.
///
/// Each pair is deleted once it's read, unless `keep`; when something fails the pair it failed on is left.
pub fn run_files(
    plan: &Plan,
    dir: impl AsRef<Path>,
    keep: bool,
    mut process: impl FnMut(&Path, &Path) -> io::Result<()>,
) -> io::Result<Report> {
    let plan = &plan.by_files();
    let (dir, rate, mut n) = (dir.as_ref(), plan.rate, 0);
    let each = move |_: &str, x: &[Vec<f64>]| {
        n += 1;
        let [to, from] = ["in", "out"].map(|w| dir.join(format!("{w}-{n:03}.wav")));
        if from.exists() {
            let said = format!("{} is there already", from.display());
            return Err(io::Error::new(io::ErrorKind::AlreadyExists, said));
        }
        write(&to, rate, x)?;
        process(&to, &from)?;
        let heard = read(&from, rate)?;
        if !keep {
            fs::remove_file(&to)?;
            fs::remove_file(&from)?;
        }
        Ok(heard)
    };
    through(plan, "by-command", Files::new(plan, each))
}

/// What probes are made for.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ask {
    /// A spec's text, to be judged by.
    Spec(String),
    /// Measures only to be read, with nothing expected ([`Plan::reading`]).
    Read { rate: u32, what: Vec<Measure> },
}

impl Ask {
    pub fn plan(&self) -> Result<Plan, String> {
        match self {
            Ask::Spec(text) => Plan::from_toml(text),
            Ask::Read { rate, what } => Plan::reading(*rate, what),
        }
    }
}

/// `manifest.json`: what was made, and what for.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    schema: u32,
    engine: String,
    /// What to do with it, for whoever opens it.
    note: String,
    rate: u32,
    #[serde(rename = "for")]
    ask: Ask,
    probes: Vec<Made>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Made {
    file: String,
    probe: String,
    channels: usize,
    frames: usize,
}

/// An odd number with its bits well spread, for telling one probe's samples from another's.
const SPREAD: u64 = 0x9E37_79B9_7F4A_7C15;

const NOTE: &str = "Put each probe through the process, into another folder under the same file name; \
                    then measure that folder against this manifest.";

/// Every probe `ask` could need as a WAV in `dir`, a new folder, and its manifest, whose path is given back.
///
/// Which probes a process needs depends on what it is: a response is read by an impulse if it's linear,
/// and by tones if it isn't. So the plan is run twice here, on a process that's as linear as can be and
/// on one that isn't, and what either was played is made.
pub fn make_files(ask: &Ask, dir: impl AsRef<Path>) -> io::Result<PathBuf> {
    let refused = |said: String| io::Error::new(io::ErrorKind::InvalidInput, said);
    let (dir, plan) = (dir.as_ref(), ask.plan().map_err(refused)?.by_files());
    fs::create_dir(dir).map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", dir.display())))?;
    let (mut made, mut names) = (vec![], BTreeMap::new());
    let bent = |v: f64| v + 0.2 * v * v - 0.2 * v * v * v;
    for process in [|v: f64| v, bent] {
        let each = |name: &str, x: &[Vec<f64>]| {
            let sum =
                x.iter().flatten().fold(0u64, |h, v| (h.rotate_left(5) ^ v.to_bits()).wrapping_mul(SPREAD));
            if let Some(was) = names.insert(name.to_string(), sum) {
                assert_eq!(was, sum, "two probes are called \"{name}\"");
            } else {
                let file = format!("probe-{:03}.wav", made.len() + 1);
                write(&dir.join(&file), plan.rate, x)?;
                made.push(Made { file, probe: name.into(), channels: x.len(), frames: x[0].len() });
            }
            let channels = x.iter().map(|x| x.iter().map(|v| process(*v)).collect()).collect();
            Ok(Heard { channels, pcm: None, bits: 64 })
        };
        through(&plan, "by-files", Files { making: true, ..Files::new(&plan, each) })?;
    }
    let m = Manifest {
        schema: 1,
        engine: crate::ENGINE.into(),
        note: NOTE.into(),
        rate: plan.rate,
        ask: ask.clone(),
        probes: made,
    };
    let path = dir.join("manifest.json");
    let mut f = core_keep::create_new(&path)?;
    f.write_all((serde_json::to_string_pretty(&m)? + "\n").as_bytes())?;
    f.sync_all()?;
    Ok(path)
}

/// What a process made of the probes beside `manifest`, each in `out` under its probe's name. The
/// probes are held to what this engine would make: one that isn't the same is refused.
pub fn measure_files(manifest: impl AsRef<Path>, out: impl AsRef<Path>) -> io::Result<Report> {
    let (path, out) = (manifest.as_ref(), out.as_ref());
    let refused =
        |said: String| io::Error::new(io::ErrorKind::InvalidData, format!("{}: {said}", path.display()));
    let text =
        fs::read_to_string(path).map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", path.display())))?;
    let m: Manifest = serde_json::from_str(&text).map_err(|e| refused(e.to_string()))?;
    if m.schema != 1 {
        return Err(refused(format!("schema {} isn't one this reads: 1 is", m.schema)));
    }
    let plan = m.ask.plan().map_err(&refused)?.by_files();
    let dir = path.parent().unwrap_or(Path::new("."));
    let each = |name: &str, x: &[Vec<f64>]| {
        let made = m.probes.iter().find(|p| p.probe == name);
        let file = &made.ok_or_else(|| refused(format!("it has no probe \"{name}\": make them again")))?.file;
        let played = read(&dir.join(file), plan.rate)?.channels;
        if played.len() != x.len() || !played.iter().zip(x).all(|(a, b)| same(a, b)) {
            return Err(refused(format!("{file} isn't the probe this engine makes: make them again")));
        }
        read(&out.join(file), plan.rate)
    };
    through(&plan, "by-files", Files::new(&plan, each))
}
