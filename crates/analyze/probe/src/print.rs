//! A finished sound held to a spec: a print, a sketch, a render (`../dexter-family/BRIEF-assay-prints.md`,
//! its step P2, 2026-12-23). Nothing's played, so there are no gates: what can't be told of the sound is
//! invalid by its own measure, with why. It can be held against the sound that went in, too (step P4). The measuring is `analyze_testkit::measure`'s, `analyze-loudness`'
//! and `notes`'s.

use std::cell::OnceCell;
use std::collections::BTreeMap;
use std::io::{self, Read};
use std::ops::Range;
use std::path::Path;

use analyze_testkit::measure::{self, TICK_FLOOR_DB, Ticks, not_a_number, peak_at};
use core_units::{db_to_gain as level, gain_to_db_floored as db};
use file_wav::Reader;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use self::notes::Laid;
use crate::report::{Asked, Got, Judged, Outcome, Reading, Report};

mod notes;
mod recipe;
mod spec;

pub use recipe::judge_recipe;
pub use spec::{Print, PrintCheck, PrintMeasure, PrintPlan, Starts};

/// The share of a sound a tick may hide in, and it still be said there are none.
const HIDDEN: f64 = 0.01;
/// How far under the rest of a sound a band of it may be, dB, and still be told from what the rest leaves
/// there; and the least that counts as a sound that went in, dBFS. Starting figures.
const UNDER_DB: f64 = 80.0;
const LEAST_DBFS: f64 = -120.0;
const NOTHING: &str = "there's no sound in it";

/// The sound that was judged.
#[derive(Clone, Debug, PartialEq)]
pub struct Printed {
    /// Where it was read from; `None` for samples.
    pub file: Option<PrintedFile>,
    pub channels: usize,
    /// In one channel.
    pub samples: usize,
    /// What the spec said of it.
    pub print: Print,
    /// The sound that went in, if there's one: its file, `None` for samples, and how long it is.
    pub against: Option<(Option<PrintedFile>, usize)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PrintedFile {
    pub path: String,
    /// Of the whole file, as anything else gives it.
    pub sha256: String,
    /// `24-bit`, `32-bit float`.
    pub format: String,
}

impl PrintedFile {
    fn json(file: &Option<PrintedFile>) -> Map<String, Value> {
        let mut m = Map::new();
        if let Some(f) = file {
            m.insert("file".into(), json!(f.path));
            m.insert("sha256".into(), json!(f.sha256));
            m.insert("format".into(), json!(f.format));
        }
        m
    }
}

impl Printed {
    pub(crate) fn json(&self, rate: u32) -> Value {
        let mut m = PrintedFile::json(&self.file);
        m.insert("channels".into(), json!(self.channels));
        m.insert("samples".into(), json!(self.samples));
        m.insert("secs".into(), json!(self.samples as f64 / rate as f64));
        if let Ok(Value::Object(said)) = serde_json::to_value(&self.print) {
            m.extend(said);
        }
        if let Some((file, samples)) = &self.against {
            let mut a = PrintedFile::json(file);
            a.insert("samples".into(), json!(samples));
            m.insert("against".into(), Value::Object(a));
        }
        Value::Object(m)
    }
}

/// A sound's samples, a channel each, held to a spec: for a crate's own tests, where there's no file. An
/// error is a sound with nothing in it, a file the spec names that can't be read, or a check against the
/// sound that went in with nothing said of which that is.
///
/// ```
/// use analyze_probe::{PrintPlan, judge};
/// let plan = PrintPlan::from_toml(r#"
///     schema = 1
///     name = "a fade"
///     [print]
///     starts = { at_secs = [0] }
///     [[check]]
///     measure = "ticks"
///     down_to_dbfs = -50
///     expect = { value = 0, tol = 0 }
///     [[check]]
///     measure = "level"
///     from_secs = 0.9
///     expect = { max = -80 }
/// "#).unwrap();
/// let fade = |k: usize| (-(k as f64) / 4000.0).exp() * (k as f64 * 0.05).sin();
/// let x: Vec<f64> = (0..48_000).map(fade).collect();
/// judge(&plan, &[&x], 48_000).unwrap().must_pass();
/// ```
pub fn judge(plan: &PrintPlan, sound: &[&[f64]], rate: u32) -> io::Result<Report> {
    let Some(path) = plan.print.against.as_ref().map(Path::new) else {
        return judged(plan, sound, rate, None);
    };
    let file = open(path)?;
    let channels: Vec<&[f64]> = file.channels.iter().map(Vec::as_slice).collect();
    let mut report = judged(plan, sound, rate, Some((&channels, file.rate)))?;
    if let Judged::Print(p) = &mut report.of
        && let Some((of, _)) = &mut p.against
    {
        *of = Some(printed_file(path, file.format)?);
    }
    Ok(report)
}

/// [`judge`], with the sound that went in as samples too, at the same rate: for a unit's own tests. It
/// stands for the file the spec names, if it names one.
///
/// ```
/// use analyze_probe::{PrintPlan, judge_against};
/// let plan = PrintPlan::from_toml(r#"
///     schema = 1
///     name = "half of it"
///     [print]
///     [[check]]
///     measure = "gain_against"
///     expect = { value = -6.02, tol = 0.01 }
/// "#).unwrap();
/// let x: Vec<f64> = (0..48_000).map(|k| (k as f64 * 0.05).sin()).collect();
/// let half: Vec<f64> = x.iter().map(|v| 0.5 * v).collect();
/// judge_against(&plan, &[&half], &[&x], 48_000).unwrap().must_pass();
/// ```
pub fn judge_against(
    plan: &PrintPlan,
    sound: &[&[f64]],
    went_in: &[&[f64]],
    rate: u32,
) -> io::Result<Report> {
    judged(plan, sound, rate, Some((went_in, rate)))
}

fn refused<T>(why: String) -> io::Result<T> {
    Err(io::Error::new(io::ErrorKind::InvalidInput, why))
}

/// How many samples a channel has.
fn length(sound: &[&[f64]], rate: u32) -> io::Result<usize> {
    let len = sound.first().map_or(0, |c| c.len());
    if len == 0 || rate == 0 {
        return refused(NOTHING.into());
    }
    if sound.iter().any(|c| c.len() != len) {
        return refused("its channels aren't one length".into());
    }
    Ok(len)
}

fn judged(
    plan: &PrintPlan,
    sound: &[&[f64]],
    rate: u32,
    went_in: Option<(&[&[f64]], u32)>,
) -> io::Result<Report> {
    let len = length(sound, rate)?;
    let theirs = went_in.map(|(x, rate)| length(x, rate)).transpose()?;
    if let Some(c) = plan.checks.iter().find(|c| c.measure.is_against() && went_in.is_none()) {
        return refused(format!(
            "{} is read against the sound that went in, and none is named: against = \"a.wav\", in [print]",
            c.measure.name()
        ));
    }
    let mut others = BTreeMap::new();
    for name in plan.checks.iter().filter_map(|c| c.file.as_ref()) {
        if !others.contains_key(name) {
            others.insert(name.clone(), open(Path::new(name))?);
        }
    }
    let ticks = sound.iter().map(|_| OnceCell::new()).collect();
    let laid = sound.iter().map(|_| OnceCell::new()).collect();
    let on = Judging { print: &plan.print, sound, rate, len, others, ticks, went_in, laid };
    Ok(Report {
        name: plan.name.clone(),
        rate,
        of: Judged::Print(Box::new(Printed {
            file: None,
            channels: sound.len(),
            samples: len,
            print: plan.print.clone(),
            against: theirs.map(|n| (None, n)),
        })),
        pack: plan.pack.clone(),
        outcomes: plan.checks.iter().map(|c| on.check(c)).collect(),
        also: Map::new(),
    })
}

/// [`judge`], on a WAV. It's only read.
pub fn judge_file(plan: &PrintPlan, path: impl AsRef<Path>) -> io::Result<Report> {
    let path = path.as_ref();
    let file = open(path)?;
    let channels: Vec<&[f64]> = file.channels.iter().map(Vec::as_slice).collect();
    let mut report = judge(plan, &channels, file.rate)?;
    if let Judged::Print(p) = &mut report.of {
        p.file = Some(printed_file(path, file.format)?);
    }
    Ok(report)
}

fn printed_file(path: &Path, format: String) -> io::Result<PrintedFile> {
    Ok(PrintedFile { path: path.display().to_string(), sha256: sha256(path)?, format })
}

fn named(path: &Path, e: &io::Error) -> io::Error {
    io::Error::new(e.kind(), crate::view::named(path, e))
}

struct File {
    channels: Vec<Vec<f64>>,
    rate: u32,
    format: String,
}

fn open(path: &Path) -> io::Result<File> {
    let mut r = Reader::open_any(path).map_err(|e| named(path, &e))?;
    if r.frames() > crate::view::MOST {
        let said = format!("{} samples are more than the {} judged together", r.frames(), crate::view::MOST);
        return Err(named(path, &io::Error::new(io::ErrorKind::InvalidInput, said)));
    }
    if r.frames() == 0 {
        return Err(named(path, &io::Error::new(io::ErrorKind::InvalidInput, NOTHING)));
    }
    let channels = r.read_channels_f64().map_err(|e| named(path, &e))?;
    Ok(File { channels, rate: r.rate(), format: crate::view::format(&r) })
}

fn sha256(path: &Path) -> io::Result<String> {
    let mut f = std::fs::File::open(path).map_err(|e| named(path, &e))?;
    let (mut sum, mut piece) = (Sha256::new(), vec![0; 1 << 16]);
    loop {
        match f.read(&mut piece).map_err(|e| named(path, &e))? {
            0 => return Ok(sum.finalize().iter().map(|b| format!("{b:02x}")).collect()),
            n => sum.update(&piece[..n]),
        }
    }
}

struct Judging<'a> {
    print: &'a Print,
    sound: &'a [&'a [f64]],
    rate: u32,
    len: usize,
    /// The files that `same_as` names.
    others: BTreeMap<String, File>,
    /// Each channel's, looked for once.
    ticks: Vec<OnceCell<Result<Ticks, String>>>,
    /// The sound that went in, and its rate.
    went_in: Option<(&'a [&'a [f64]], u32)>,
    /// How each channel lies over it, found once.
    laid: Vec<OnceCell<Result<Laid, String>>>,
}

/// Where, seconds, and how loud, dBFS.
type Place = (f64, f64);

fn number(v: f64, method: &'static str) -> Reading {
    Reading::new(Got::Number(v, None), method)
}

impl Judging<'_> {
    fn secs(&self, sample: usize) -> f64 {
        sample as f64 / self.rate as f64
    }

    fn check(&self, c: &PrintCheck) -> Outcome {
        // One channel by its number, or each of them.
        let channels = match c.channel.map(|n| n as usize) {
            Some(n) if n > self.sound.len() => {
                Err(format!("it has {} channels, and no {n}", self.sound.len()))
            }
            Some(n) => Ok(n - 1..n),
            None => Ok(0..self.sound.len()),
        };
        let readings = match channels.and_then(|ch| Ok((ch, self.stretch(c)?))) {
            Err(why) => vec![Err(why)],
            Ok((ch, at)) => match c.measure {
                PrintMeasure::Length => vec![Ok(number(self.secs(self.len), "samples"))],
                PrintMeasure::LengthAgainst => {
                    let (theirs, rate) = self.theirs();
                    // At one rate, in whole samples, so the same length is 0 and nothing else.
                    let longer = match theirs[0].len() {
                        n if rate == self.rate => (self.len as f64 - n as f64) / rate as f64,
                        n => self.secs(self.len) - n as f64 / rate as f64,
                    };
                    vec![Ok(number(longer, "samples"))]
                }
                PrintMeasure::Loudness => vec![self.loudness(ch, at)],
                _ => ch.map(|ch| self.read(c, ch, at.clone())).collect(),
            },
        };
        Outcome::of(Asked::Print(c.clone()), readings.into_iter().map(|r| (None, r)).collect())
    }

    /// The samples a check is of.
    fn stretch(&self, c: &PrintCheck) -> Result<Range<usize>, String> {
        let at = |s: f64| (s * self.rate as f64).round() as usize;
        let (from, to) = (c.from_secs.map_or(0, at), c.to_secs.map_or(self.len, at));
        let ends = self.secs(self.len);
        match (c.from_secs, c.to_secs) {
            (_, Some(s)) if to > self.len => Err(format!("it ends at {ends} s, before to_secs = {s}")),
            (Some(s), _) if from >= self.len => Err(format!("it ends at {ends} s, before from_secs = {s}")),
            _ if from >= to => Err("there's no sample between from_secs and to_secs".into()),
            _ => Ok(from..to),
        }
    }

    /// A stretch of a channel, if every sample in it is a number.
    fn numbers(&self, ch: usize, at: Range<usize>) -> Result<&[f64], String> {
        let x = &self.sound[ch][at.clone()];
        match not_a_number(x) {
            Some(k) => {
                let k = at.start + k;
                Err(format!("sample {k} isn't a number, at {} s in channel {}", self.secs(k), ch + 1))
            }
            None => Ok(x),
        }
    }

    fn loudness(&self, channels: Range<usize>, at: Range<usize>) -> Result<Reading, String> {
        let x = channels.map(|ch| self.numbers(ch, at.clone())).collect::<Result<Vec<_>, _>>()?;
        let l = analyze_loudness::integrated(&x, self.rate);
        let method = if l.short { "bs1770-4, whole and ungated" } else { "bs1770-4" };
        let none = format!("nothing in it is over {} LUFS", analyze_loudness::ABSOLUTE_GATE);
        Ok(number(l.sum.ok_or(none)?, method))
    }

    /// What's read off one channel, and where in the file it is.
    fn read(&self, c: &PrintCheck, ch: usize, at: Range<usize>) -> Result<Reading, String> {
        use PrintMeasure::*;
        let (rate, from) = (self.rate, at.start);
        let mut found = None;
        let given = |v: Option<f64>| v.expect("a spec without it is refused");
        let mut r = match c.measure {
            Finite => {
                found = not_a_number(&self.sound[ch][at]).map(|k| from + k);
                Reading::new(Got::Flag(found.is_none()), "samples")
            }
            SameAs => {
                let (is, first, notes) = self.same(c, ch, at);
                found = first;
                Reading { notes, ..Reading::new(Got::Flag(is), "samples") }
            }
            Ticks => self.apart(ch, at, given(c.down_to_dbfs), c.over_dbfs)?,
            StartTicks => self.at_starts(ch, at, &c.expect)?,
            GainAgainst | BandAgainst => self.against(ch, at, c.low_hz.zip(c.high_hz))?,
            TruePeak => {
                // Read with what's either side of it, so that has to be numbers too.
                self.numbers(ch, 0..self.len)?;
                let (v, k) = analyze_loudness::true_peak_at(self.sound[ch], at, rate);
                found = Some(k);
                number(db(v), "oversampled")
            }
            _ => {
                let x = self.numbers(ch, at)?;
                match c.measure {
                    Peak => {
                        found = Some(from + peak_at(x));
                        number(db(measure::peak(x)), "samples")
                    }
                    Dc => number(measure::dc(x), "mean"),
                    Level => number(db(measure::rms(x) * 2f64.sqrt()), "rms"),
                    Begins | Ends => {
                        let first = c.measure == Begins;
                        let v = if first { measure::begins(x) } else { measure::ends(x, rate) };
                        let is = |s: &f64| s.abs() == v;
                        found = if first { x.iter().position(is) } else { x.iter().rposition(is) };
                        number(db(v), "samples")
                    }
                    FallsBy => {
                        let k = measure::falls_by(x, given(c.by_db)).ok_or("it's silent")?;
                        found = Some(from + k);
                        number(self.secs(k), "samples")
                    }
                    Pitch => number(notes::pitch(x, rate)?, "autocorrelation"),
                    Band => {
                        let v = notes::band(x, rate, given(c.low_hz), given(c.high_hz))?;
                        number(v.max(-300.0), "fft-bands")
                    }
                    Silences => {
                        let gaps = measure::silences(x, level(given(c.under_dbfs)), given(c.over_secs), rate);
                        found = gaps.iter().max_by_key(|g| g.len).map(|g| from + g.at);
                        let place = |g: &measure::Gap| (self.secs(from + g.at), self.secs(g.len));
                        Reading {
                            places: gaps.iter().map(place).collect(),
                            ..number(gaps.len() as f64, "samples")
                        }
                    }
                    m => unreachable!("{m:?} is read above"),
                }
            }
        };
        r.notes.extend(found.map(|k| ("at_secs", self.secs(k))));
        if self.sound.len() > 1 {
            r.notes.push(("channel", ch as f64 + 1.0));
        }
        Ok(r)
    }

    /// The sound that went in, and its rate: a check that needs it is refused without.
    fn theirs(&self) -> (&[&[f64]], u32) {
        self.went_in.expect("a check against nothing is refused")
    }

    /// The level of a stretch, or of a band of it, over what went in there.
    fn against(&self, ch: usize, at: Range<usize>, band: Option<(f64, f64)>) -> Result<Reading, String> {
        let (theirs, rate) = self.theirs();
        if rate != self.rate {
            return Err(format!(
                "what went in is at {rate} Hz, and this at {}: one rate, to compare",
                self.rate
            ));
        }
        let x = match theirs {
            [one] => one,
            all => {
                *all.get(ch).ok_or(format!("what went in has {} channels, and no {}", all.len(), ch + 1))?
            }
        };
        if let Some(k) = not_a_number(x) {
            return Err(format!("sample {k} of what went in isn't a number"));
        }
        let y = self.numbers(ch, 0..self.len)?;
        let laid = self.laid[ch].get_or_init(|| match self.print.late_samples {
            Some(late) => Ok(Laid { late, alike: None }),
            None => notes::laid(x, y, rate),
        });
        let Laid { late, alike } = laid.clone()?;
        // Where both are.
        let from = (at.start as i64).max(late);
        let to = (at.end as i64).min(x.len() as i64 + late);
        if from >= to {
            return Err("what went in has nothing there: it starts later, or is over".into());
        }
        let y = &y[from as usize..to as usize];
        let x = &x[(from - late) as usize..][..y.len()];
        let whole = [x, y].map(|x| db(measure::rms(x) * 2f64.sqrt()));
        if whole[0] < LEAST_DBFS {
            return Err(format!("what went in is under {LEAST_DBFS} dBFS there"));
        }
        let (value, floor, method) = match band {
            None => (whole[1] - whole[0], None, "rms"),
            Some((low, high)) => {
                let [was, is] = [x, y].map(|x| notes::band(x, rate, low, high));
                let (was, is) = (was?, is?.max(-300.0));
                if was < (whole[0] - UNDER_DB).max(LEAST_DBFS) {
                    return Err(format!(
                        "what went in has too little between {low} and {high} Hz: {was:.1} dBFS, and {:.1} in all",
                        whole[0]
                    ));
                }
                let floor = whole[1] - UNDER_DB;
                ((is.max(floor)) - was, Some(floor - was), "fft-bands")
            }
        };
        let mut r = Reading::new(Got::Number(value, floor), method);
        r.notes.push(("late_samples", late as f64));
        r.notes.extend(alike.map(|a| ("alike", a)));
        if y.len() < at.len() {
            r.notes.push(("compared_secs", self.secs(y.len())));
        }
        Ok(r)
    }

    /// Whether a channel is the other file's; if not, the first sample that isn't, and what else differs.
    fn same(
        &self,
        c: &PrintCheck,
        ch: usize,
        at: Range<usize>,
    ) -> (bool, Option<usize>, Vec<(&'static str, f64)>) {
        let other = &self.others[c.file.as_ref().expect("a spec without it is refused")];
        let theirs = other.channels.first().map_or(0, Vec::len);
        let mut notes = vec![];
        if other.rate != self.rate {
            notes.push(("other_rate", other.rate as f64));
        }
        if other.channels.len() != self.sound.len() {
            notes.push(("other_channels", other.channels.len() as f64));
        }
        // As far as is asked, so a file that goes on after to_secs is no different there.
        if theirs < at.end || (c.to_secs.is_none() && theirs != self.len) {
            notes.push(("other_samples", theirs as f64));
        }
        let first = other.channels.get(ch).and_then(|y| {
            let bits = |v: &f64| v.to_bits();
            at.clone().find(|&k| y.get(k).map(bits) != Some(bits(&self.sound[ch][k])))
        });
        (first.is_none() && notes.is_empty(), first, notes)
    }

    /// What `ticks` finds in a stretch of a channel, and where the starts are. It's looked for in the whole
    /// channel, or where the stretch is cut would be one.
    fn ticks(&self, ch: usize, at: &Range<usize>) -> Result<(Ticks, Vec<usize>), String> {
        let all = self.ticks[ch].get_or_init(|| measure::ticks(self.sound[ch], self.rate)).as_ref()?;
        let ms = at.start * 1000 / self.rate as usize..(at.end * 1000).div_ceil(self.rate as usize);
        let found = all.found.iter().filter(|t| at.contains(&t.at)).copied().collect();
        let hidden = all.hidden[ms.start..ms.end.min(all.hidden.len())].to_vec();
        let starts = self.print.starts.as_ref().map(|s| s.samples(self.len, self.rate)).transpose()?;
        Ok((Ticks { rate: self.rate, found, hidden }, starts.unwrap_or_default()))
    }

    /// A reading's places, and the loudest of them.
    fn list(&self, ticks: &[measure::Tick]) -> (Vec<Place>, Option<Place>) {
        let places: Vec<Place> = ticks.iter().map(|t| (self.secs(t.at), db(t.level))).collect();
        let loudest = places.iter().copied().max_by(|a, b| a.1.total_cmp(&b.1));
        (places, loudest)
    }

    /// The ticks that aren't at a start, and are as loud as a step of `over`, if it's said.
    fn apart(&self, ch: usize, at: Range<usize>, down_to: f64, over: Option<f64>) -> Result<Reading, String> {
        let (t, starts) = self.ticks(ch, &at)?;
        let (apart, at_one) = t.by_start(&starts);
        let least = over.map_or(0.0, |o| t.by_high(level(o)));
        let (apart, smaller): (Vec<_>, Vec<_>) = apart.into_iter().partition(|t| t.level >= least);
        let (places, loudest) = self.list(&apart);
        let clear_to = db(t.clear_to(HIDDEN));
        let mut r = Reading { places, ..number(apart.len() as f64, "high-pass-14k") };
        if let Some((secs, dbfs)) = loudest {
            r.notes.extend([("at_secs", secs), ("loudest_dbfs", dbfs)]);
        }
        r.notes.push(("clear_to_dbfs", clear_to));
        if self.print.starts.is_some() {
            r.notes.push(("at_starts", at_one.len() as f64));
        }
        if over.is_some() {
            r.notes.push(("smaller", smaller.len() as f64));
            r.notes.extend(self.list(&smaller).1.map(|(_, dbfs)| ("loudest_smaller_dbfs", dbfs)));
        }
        let share = t.hides(level(down_to));
        r.unsure = (share > HIDDEN).then(|| {
            let ms = peak_at(&t.hidden);
            format!(
                "it's too bright: a step of {down_to} dBFS could hide in {:.1}% of it, most of all at {:.3} s, and \
                 it's clear only down to {clear_to:.1}",
                100.0 * share,
                self.secs(at.start) + ms as f64 / 1000.0
            )
        });
        Ok(r)
    }

    /// The loudest that stands out at a start; with nothing there, the loudest that could and not be found.
    fn at_starts(&self, ch: usize, at: Range<usize>, expect: &crate::Expect) -> Result<Reading, String> {
        let (t, starts) = self.ticks(ch, &at)?;
        let starts: Vec<usize> = starts.into_iter().filter(|s| at.contains(s)).collect();
        if starts.is_empty() {
            return Err("none of the starts is in this stretch".into());
        }
        let (places, loudest) = self.list(&t.by_start(&starts).1);
        let (first, rate) = (at.start * 1000 / self.rate as usize, self.rate as usize);
        let [before, after] =
            [measure::START_SECS.0, measure::START_SECS.1].map(|s| (s * self.rate as f64).round() as usize);
        // Where one was found, it's known what's there.
        let known: Vec<usize> = t.found.iter().map(|t| t.at * 1000 / rate).collect();
        let could = starts
            .iter()
            .flat_map(|s| s.saturating_sub(before) * 1000 / rate..=(s + after) * 1000 / rate)
            .filter(|ms| !known.contains(ms))
            .filter_map(|ms| t.hidden.get(ms.checked_sub(first)?))
            .fold(0.0, |a, b| f64::max(a, *b));
        let floor = db(t.by_high(could)).max(TICK_FLOOR_DB);
        let most = match expect {
            crate::Expect::Near { value, tol } => value + tol,
            crate::Expect::Range { max, .. } => *max,
            _ => f64::INFINITY,
        };
        // What was found is there, whatever else might be: over what's allowed, it's no less so.
        let over = loudest.is_some_and(|l| l.1 > most);
        let (v, floor) = (loudest.map_or(floor, |l| l.1), (!over).then_some(floor));
        let mut r = Reading { places, ..Reading::new(Got::Number(v, floor), "high-pass-14k") };
        r.notes.extend(loudest.map(|l| ("at_secs", l.0)));
        r.notes.push(("starts", starts.len() as f64));
        Ok(r)
    }
}

#[cfg(test)]
mod recipe_tests;
#[cfg(test)]
mod tests;
