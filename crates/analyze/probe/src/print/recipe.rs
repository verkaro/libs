//! A print held to the recipe it was made from (`../dexter-family/BRIEF-assay-prints.md`, step P5, 2026-12-24): the
//! recipe's `expect` lines read as a `[print]`'s checks, as the family's `RFC-recipe.md` says in its section 8,
//! and a print told from another's by the ID it carries.

use std::fs;
use std::io;
use std::path::Path;

use dsp_control::{Control, Kind, Scale, Shows, Unit};
use file_provenance::Tag;
use file_recipe::{Expect as Line, Fault, Faults, Recipe, Tool, Wanted};
use file_wav::{Bext, Reader};
use serde_json::{Value, json};

use super::spec::{Print, PrintCheck, PrintMeasure, PrintPlan, Starts};
use super::{judge_file, named, refused};
use crate::pack::Pack;
use crate::report::Report;
use crate::spec::Expect;

const DAY: f64 = 86_400.0;
/// How a line of a recipe says why.
const WHY: &str = "in a comment at the end of the line";

impl PrintPlan {
    /// A recipe's `expect` lines as a spec for its print. A lunchbox recipe's print is held to the `print` pack as
    /// well, and a line that asks for the same as one of the pack's takes its place; the line's comment is its
    /// `why`. A futz recipe's is held to its lines alone, since what went in may be a voice.
    ///
    /// `output` is the one the print is of: a line `on` another is left out, and the report says so. `starts`
    /// are the times its `recipe.starts` went high, seconds, which only whoever printed it knows. Every fault is
    /// said, with its line.
    ///
    /// ```
    /// use analyze_probe::PrintPlan;
    /// use file_recipe::Recipe;
    /// let recipe = Recipe::read(
    ///     "recipe = lunchbox\nrecipe.format = 1\nrecipe.seed = 1\nrecipe.length = 2 s\n\
    ///      bass = output\nexpect level under -60 dBFS from 1.5 s   # it has died away\n",
    /// ).unwrap();
    /// let plan = PrintPlan::from_recipe(&recipe, "a bass", Some("bass"), &[0.0]).unwrap();
    /// let own = plan.checks.last().unwrap();
    /// assert_eq!((own.from_secs, own.why.as_deref()), (Some(1.5), Some("it has died away")));
    /// ```
    pub fn from_recipe(
        recipe: &Recipe,
        name: &str,
        output: Option<&str>,
        starts: &[f64],
    ) -> Result<PrintPlan, Faults> {
        let print = Print {
            starts: (!starts.is_empty()).then(|| Starts::At(starts.to_vec())),
            seed: Some(recipe.seed()),
            ..Print::default()
        };
        let pack = (recipe.tool() == Tool::Lunchbox)
            .then(|| Pack::of("print", true).expect("a pack is read by a test"));
        let (mut own, mut left_out, mut faults) = (vec![], vec![], vec![]);
        for e in recipe.expects() {
            let read = check(e, recipe).and_then(|c| {
                c.fault(&print)?;
                // Alone first, so what's looser and doesn't say why has its line.
                pack.as_ref()
                    .map_or(Ok(()), |p| p.with(&toml::Table::new(), vec![c.clone()], WHY).map(drop))?;
                Ok(c)
            });
            match (read, &e.on) {
                (Err(said), _) => faults.push(Fault { line: e.line, said }),
                (Ok(_), Some(on)) if output != Some(on) => {
                    left_out.push((e.measure.clone(), format!("line {} is for {on}", e.line)));
                }
                (Ok(c), _) => own.push(c),
            }
        }
        if !faults.is_empty() {
            return Err(Faults(faults));
        }
        let at_the_top = |said: String| Faults(vec![Fault { line: 1, said }]);
        let (checks, pack) = match pack {
            Some(p) => {
                let (checks, mut packed) = p.with(&toml::Table::new(), own, WHY).map_err(at_the_top)?;
                packed.left_out.extend(left_out);
                (checks, Some(packed))
            }
            None if own.is_empty() => {
                return Err(at_the_top(
                    "it has no expect lines, and a futz print is held to nothing else".into(),
                ));
            }
            None => (own, None),
        };
        Ok(PrintPlan { name: name.into(), print, checks, pack })
    }
}

impl PrintMeasure {
    /// A line of a recipe that asks for it; `None` for the one a recipe has no words for.
    pub fn in_a_recipe(self) -> Option<&'static str> {
        use PrintMeasure::*;
        Some(match self {
            Finite => "expect finite yes",
            Peak => "expect peak under -1 dBFS",
            TruePeak => "expect true_peak under -1 dBTP",
            Loudness => "expect loudness between -20 LUFS and -16 LUFS",
            Dc => "expect dc under 0.003 FS",
            Level => "expect level under -80 dBFS from 29.5 s",
            Begins => "expect begins under -60 dBFS",
            Ends => "expect ends under -60 dBFS",
            Length => "expect length is 30 s",
            FallsBy => "expect falls_by 60 dB under 2 s from 1 s",
            Pitch => "expect pitch is 110 Hz within 5 cents from 1 s to 2 s",
            Band => "expect band 5 kHz to 20 kHz under -40 dBFS",
            Silences => "expect silences -60 dBFS for 0.5 s is 0",
            Ticks => "expect ticks is 0 down to -50 dBFS",
            StartTicks => "expect start_ticks under -60 dBFS",
            GainAgainst => "expect gain_against is -6 dB within 0.1 dB",
            BandAgainst => "expect band_against 5 kHz to 20 kHz under -20 dB",
            LengthAgainst => "expect length_against is 0 s",
            SameAs => return None,
        })
    }

    /// A count, or as good as one: what can be asked for with no tolerance.
    fn is_exact(self) -> bool {
        use PrintMeasure::*;
        matches!(self, Ticks | Silences | Length | LengthAgainst)
    }
}

/// One line as a check. What it can't be is said in a recipe's words, not a spec's.
fn check(e: &Line, recipe: &Recipe) -> Result<PrintCheck, String> {
    let name = &e.measure;
    let Some(m) = PrintMeasure::named(name) else {
        let all: Vec<String> = PrintMeasure::ALL.iter().map(|m| m.name()).collect();
        return Err(format!("{name} isn't a measure of a print. There's {}", all.join(", ")));
    };
    let Some(like) = m.in_a_recipe() else {
        return Err(format!("{name} is held to another file, and only a spec can name one"));
    };
    if let Some(stage) = e.on.as_ref().and_then(|on| recipe.stage(on)).filter(|s| s.unit != "output") {
        return Err(format!("on wants one of the outputs, and {} is {}", stage.name, stage.unit));
    }

    // What it can't do without, in the order it's written.
    let needs: Vec<&str> = m.needs().iter().copied().filter(|k| *k != "down_to_dbfs").collect();
    if needs.len() != e.needs.len() {
        return Err(match needs.len() {
            0 => format!("{name} takes no figure straight after it, as in: {like}"),
            _ => format!("{name} needs {}, straight after it, as in: {like}", needs.join(" and ")),
        });
    }
    let need = |key: &str, unit: &str| -> Result<Option<f64>, String> {
        let at = needs.iter().position(|k| *k == key);
        at.map(|i| figure(name, &e.needs[i], unit)).transpose()
    };
    let is_ticks = m == PrintMeasure::Ticks;
    if is_ticks && e.down_to.is_none() {
        return Err(format!("{name} needs to know how small a one has to be ruled out, as in: {like}"));
    }
    for (word, there) in [("down to", e.down_to.is_some()), ("counting over", e.counting.is_some())] {
        if there && !is_ticks {
            return Err(format!("{word} is for ticks, not {name}"));
        }
    }
    if e.from.is_some() && !m.takes().contains(&"from_secs") {
        return Err(format!("{name} is of the whole of it, so there's no from"));
    }
    let time = |word: &str, t: &Option<String>| t.as_ref().map(|t| figure(word, t, "s")).transpose();
    let dbfs = |word: &str, t: &Option<String>| t.as_ref().map(|t| figure(word, t, "dBFS")).transpose();
    Ok(PrintCheck {
        measure: m,
        channel: None,
        from_secs: time("from", &e.from)?,
        to_secs: time("to", &e.to)?,
        by_db: need("by_db", "dB")?,
        low_hz: need("low_hz", "Hz")?,
        high_hz: need("high_hz", "Hz")?,
        under_dbfs: need("under_dbfs", "dBFS")?,
        over_secs: need("over_secs", "s")?,
        down_to_dbfs: dbfs("down to", &e.down_to)?,
        over_dbfs: dbfs("counting over", &e.counting)?,
        file: None,
        expect: wanted(m, &e.wanted)?,
        why: e.why.clone(),
        from_pack: false,
    })
}

/// What's wanted of a measure, in its unit.
fn wanted(m: PrintMeasure, w: &Wanted) -> Result<Expect, String> {
    let (name, unit) = (m.name(), m.unit());
    let like = m.in_a_recipe().unwrap_or_default();
    let flag = matches!(w, Wanted::Yes | Wanted::No);
    if flag != unit.is_empty() {
        let what = if flag { "a figure" } else { "yes or no" };
        return Err(format!("{name} is {what}, as in: {like}"));
    }
    let read = |t: &str| match m {
        PrintMeasure::Pitch => quantity(&name, t, Shows::Pitch, 110.0, [1.0, 192_000.0]),
        _ => figure(&name, t, unit),
    };
    let (none, any) = (f64::NEG_INFINITY, f64::INFINITY);
    Ok(match w {
        Wanted::Yes => Expect::Holds(true),
        Wanted::No => Expect::Holds(false),
        // How far off it is, either way: a sound that's all to one side is no less so for being under.
        Wanted::Under(t) if m == PrintMeasure::Dc => {
            let most = read(t)?;
            if most < 0.0 {
                return Err(format!("{name} under {t}: it's how far from 0, either way, so it's over 0"));
            }
            Expect::Range { min: -most, max: most }
        }
        Wanted::Under(t) => Expect::Range { min: none, max: read(t)? },
        Wanted::Over(t) => Expect::Range { min: read(t)?, max: any },
        Wanted::Between(low, high) => {
            let (min, max) = (read(low)?, read(high)?);
            if min > max {
                return Err(format!("{name} can't be between {low} and {high}: the lower comes first"));
            }
            Expect::Range { min, max }
        }
        Wanted::Is { value, within: None } if m.is_exact() => Expect::Near { value: read(value)?, tol: 0.0 },
        Wanted::Is { value, within: None } => {
            return Err(format!(
                "{name} is {value}: how near? is {value} within ..., as only a count goes without"
            ));
        }
        Wanted::Is { value, within: Some(near) } => {
            let value = read(value)?;
            let lower = near.to_lowercase();
            // As far down as up, which in Hz isn't the same.
            if unit == "Hz" && ["cent", "semitone", "octave"].iter().any(|u| lower.contains(u)) {
                let cents = quantity("within", near, Shows::Cents, 5.0, [0.0, 12_000.0])?;
                let by = libm::exp2(cents / 1200.0);
                return Ok(Expect::Range { min: value / by, max: value * by });
            }
            // Between two levels there's only dB.
            let apart = if ["dBFS", "dBTP", "LUFS"].contains(&unit) { "dB" } else { unit };
            let tol = figure("within", near, apart)?;
            if tol < 0.0 {
                return Err(format!("within {near}: it can't be under 0"));
            }
            Expect::Near { value, tol }
        }
    })
}

/// A figure in a measure's unit, which has to be there; a count has none.
fn figure(name: &str, text: &str, unit: &str) -> Result<f64, String> {
    match unit {
        "s" => return quantity(name, text, Shows::Seconds, 1.0, [-DAY, DAY]),
        "Hz" => return quantity(name, text, Shows::Hz, 1000.0, [0.0, 192_000.0]),
        _ => {}
    }
    let counts = ["ticks", "gaps"].contains(&unit);
    let bare = if counts { Some(text) } else { without(text, unit) };
    let number = bare.and_then(|t| number(Unit::Plain, 0.0, [-1e9, 1e9]).read(name, t).ok());
    number.ok_or_else(|| match counts {
        true => format!("{name}: {text} isn't a count, a number with nothing after it"),
        false => format!(
            "{name}: {text} isn't in {unit}, as in {} {unit}",
            if unit == "FS" { "0.003" } else { "-6" }
        ),
    })
}

/// `text` without the unit at its end, whatever its capitals.
fn without<'t>(text: &'t str, unit: &str) -> Option<&'t str> {
    let (number, end) = text.split_at_checked(text.len().checked_sub(unit.len())?)?;
    end.eq_ignore_ascii_case(unit).then(|| number.trim_end())
}

/// A time, a frequency or a step in pitch, by the words the family's controls read.
fn quantity(name: &str, text: &str, shows: Shows, like: f64, ends: [f64; 2]) -> Result<f64, String> {
    // What a dial's face says is no figure here.
    if text.to_lowercase().starts_with("dial") || text.contains('(') {
        return Err(format!("{name}: {text} isn't a figure"));
    }
    number(Unit::itself(shows), like, ends).read(name, text)
}

fn number(unit: Unit, like: f64, [lo, hi]: [f64; 2]) -> Control {
    let kind = Kind::Value { lo, hi, scale: Scale::Linear, fine: 0.001, coarse: 1.0, unit };
    Control { id: "", short: "", long: "", kind, default: like, detent: like }
}

/// [`judge_file`], by the recipe a print was made from and in place of a spec. `against` is the sound that went
/// in, for `gain_against` and the like.
///
/// The print has to say that it's this recipe's: by the tag its tool left in it, which has the start of the
/// recipe's ID, and by its sidecar's if there's one beside it. One of a recipe that has been changed since, but
/// for a comment or an `expect` line, is refused. When the notes start comes from the sidecar, so a recipe that
/// has cables to `recipe.starts` is refused without it.
pub fn judge_recipe(
    recipe: impl AsRef<Path>,
    print: impl AsRef<Path>,
    against: Option<&str>,
) -> io::Result<Report> {
    let (path, print) = (recipe.as_ref(), print.as_ref());
    let file = path.display().to_string();
    let faulty = |f: Faults| io::Error::new(io::ErrorKind::InvalidInput, f.in_file(&file));
    let recipe = Recipe::read(fs::read(path).map_err(|e| named(path, &e))?).map_err(faulty)?;
    let folder = path.parent().unwrap_or(Path::new(""));
    let hashes = recipe.hashes(folder).map_err(faulty)?;
    let id = recipe.id(&hashes).or_else(refused)?.to_string();

    let made = made_by(print, &recipe, &file, &id)?;
    let starts = starts(print, &recipe, &file, &id, &made.tag)?;
    let stem = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let mut plan = PrintPlan::from_recipe(&recipe, &stem, made.output.as_deref(), &starts).map_err(faulty)?;
    plan.print.against = against.map(String::from);
    let needs_it = |c: &&PrintCheck| c.measure.is_against() && against.is_none();
    if let Some(c) = plan.checks.iter().find(needs_it) {
        let line = recipe.expects().iter().find(|e| e.measure == c.measure.name()).map_or(1, |e| e.line);
        return refused(format!(
            "{file}:{line}: {} is read against the sound that went in, and none is given (assay judge's --against)",
            c.measure.name()
        ));
    }
    let mut report = judge_file(&plan, print)?;
    let mut of = json!({ "id": id, "tool": recipe.tool().name() });
    if let Some(output) = made.output {
        of["output"] = output.into();
    }
    report.also.insert("recipe".into(), of);
    Ok(report)
}

/// What a print says of itself.
struct Made {
    tag: String,
    output: Option<String>,
}

/// The tag in a print, if it's this recipe's: the last a tool left, or it's been through something since.
fn made_by(print: &Path, recipe: &Recipe, file: &str, id: &str) -> io::Result<Made> {
    let (tool, shown) = (recipe.tool().name(), print.display());
    let chunks = Reader::open_any(print).and_then(|r| r.chunks()).map_err(|e| named(print, &e))?;
    let bext = chunks.iter().find(|c| &c.id == b"bext").map(|c| Bext::parse(&c.body));
    let history = bext.map(|b| b.history()).unwrap_or_default();
    let Some((line, tag)) = history.iter().rev().find_map(|l| Some((l, Tag::read(l)?))) else {
        return refused(format!("{shown} doesn't say what made it, so it can't be told to be {file}'s"));
    };
    if tag.tool != tool {
        return refused(format!("{shown} is by {}, and {file} is a recipe for {tool}", tag.tool));
    }
    let key = match recipe.tool() {
        Tool::Futz => "chain",
        Tool::Lunchbox => "patch",
    };
    let short = tag.field(key).unwrap_or("nothing it says");
    if !(short.len() == 8 && id.starts_with(short)) {
        return refused(format!(
            "{shown} was printed from {short}, and {file} is {}: it's another recipe's, or this one has changed since",
            &id[..8]
        ));
    }
    Ok(Made { tag: line.trim_end().to_string(), output: tag.field("out").map(String::from) })
}

/// When `recipe.starts` went high, seconds, by the print's sidecar, which has to be the print's own.
fn starts(print: &Path, recipe: &Recipe, file: &str, id: &str, tag: &str) -> io::Result<Vec<f64>> {
    let path = file_provenance::sidecar(print);
    let side = match fs::read(&path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound && recipe.starts().is_empty() => return Ok(vec![]),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            return refused(format!(
                "{file} says where its notes start, and when that was is in the print's sidecar, {}, which isn't there",
                path.display()
            ));
        }
        read => read.map_err(|e| named(&path, &e))?,
    };
    let wrong = |why: &str| refused(format!("{}: {why}", path.display()));
    let Ok(side) = serde_json::from_slice::<Value>(&side) else {
        return wrong("it isn't a sidecar: it can't be read as JSON");
    };
    if side["tag"] != tag || side["recipe"]["id"] != id {
        return wrong(&format!(
            "it isn't {}'s sidecar: they don't say the same of what made them",
            print.display()
        ));
    }
    // The ID leaves those cables out, so a recipe that has others now would be judged by the old ones' times.
    let from = |r: &Recipe| {
        let mut all: Vec<String> = r.starts().iter().map(|s| s.from.to_string()).collect();
        all.sort();
        all
    };
    let then = side["recipe"]["text"].as_str().and_then(|t| Recipe::read(t).ok());
    if then.is_none_or(|then| from(&then) != from(recipe)) {
        return wrong(&format!(
            "{file}'s cables to recipe.starts aren't those it was printed with: print it again"
        ));
    }
    if recipe.starts().is_empty() {
        return Ok(vec![]);
    }
    let at = side["starts"]["at_secs"].as_array();
    let at = at.and_then(|a| a.iter().map(Value::as_f64).collect::<Option<Vec<f64>>>());
    match at.filter(|a| a.iter().all(|s| s.is_finite() && *s >= 0.0)) {
        Some(at) => Ok(at),
        None => wrong("it has no starts.at_secs, a list of seconds"),
    }
}
