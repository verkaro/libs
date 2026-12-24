//! Reading: a line at a time, going on past a fault, then what can only be asked of the whole file.

use std::ops::Range;

use core_resolve::one_slip;

use crate::{
    Cable, FORMAT, Fault, Faults, Jack, Recipe, Setting, Stage, Start, Tool, Value, expect, items, said,
    unquoted,
};

/// The one name that's taken.
pub(crate) const OWN: &str = "recipe";
const OWN_CONTROLS: [&str; 4] = ["format", "seed", "length", "rate"];

pub(crate) fn read(file: &[u8], tool: Option<Tool>) -> Result<Recipe, Faults> {
    let text = match std::str::from_utf8(file) {
        Ok(text) => text,
        Err(e) => {
            let line = 1 + file[..e.valid_up_to()].iter().filter(|b| **b == b'\n').count();
            return Err(alone(line, "this isn't UTF-8 text"));
        }
    };
    let lines = lines(text);
    if let Some((line, format)) = newer(&lines) {
        let said = format!("this recipe is in format {}, and this reads format {FORMAT}", said(format));
        return Err(alone(line, &said));
    }
    let mut r = Reader { text, ..Reader::default() };
    let first = lines.iter().find(|l| !l.code.is_empty());
    match first.map(|l| (l, l.code.split_once('=').map(|(name, tool)| (name.trim(), tool.trim())))) {
        None => return Err(alone(1, "there's nothing in this recipe")),
        Some((l, Some((OWN, name)))) => {
            r.own_line = l.n;
            r.tool = Tool::ALL.into_iter().find(|t| t.name() == name);
            match (r.tool, tool) {
                (Some(its), Some(wanted)) if its != wanted => {
                    let said = format!("this is a recipe for {}, not {}", its.name(), wanted.name());
                    return Err(alone(l.n, &said));
                }
                (Some(_), _) => {}
                (None, _) => {
                    let near = near(name, Tool::ALL.iter().map(|t| t.name()));
                    r.fault(l.n, format!("{} doesn't print recipes: futz and lunchbox do{near}", said(name)));
                }
            }
        }
        Some((l, _)) => {
            r.own_line = l.n;
            r.fault(l.n, "the first line says which tool prints this: recipe = futz".into());
        }
    }
    for l in &lines {
        r.line(l);
    }
    r.finish()
}

fn alone(line: usize, said: &str) -> Faults {
    Faults(vec![Fault { line, said: said.into() }])
}

/// A line without its ending, cut at its comment.
struct Line<'t> {
    n: usize,
    /// Without the comment or the spaces round it.
    code: &'t str,
    /// Where `code` starts in the file.
    at: usize,
    comment: Option<&'t str>,
    /// What's wrong with it as text.
    wrong: Option<&'static str>,
}

fn lines(text: &str) -> Vec<Line<'_>> {
    let mut at = 0;
    let mut lines = Vec::new();
    for (i, whole) in text.split_inclusive('\n').enumerate() {
        let mut line = whole.strip_suffix('\n').unwrap_or(whole);
        line = line.strip_suffix('\r').unwrap_or(line);
        let mut start = at;
        at += whole.len();
        // The mark some editors put before UTF-8.
        if let (0, Some(rest)) = (i, line.strip_prefix('\u{feff}')) {
            start += line.len() - rest.len();
            line = rest;
        }
        let (code, comment, closed) = cut(line);
        let wrong = if line.contains(|c: char| c.is_control() && c != '\t') {
            Some("there's a character on this line that can't be seen")
        } else if !closed {
            Some("a file's name has no closing quote")
        } else {
            None
        };
        start += code.len() - code.trim_start().len();
        lines.push(Line { n: i + 1, code: code.trim(), at: start, comment, wrong });
    }
    lines
}

/// A line's code, its comment, and whether every quote in the code is closed.
fn cut(line: &str) -> (&str, Option<&str>, bool) {
    let (mut quoted, mut spaced) = (false, true);
    for (i, c) in line.char_indices() {
        if c == '#' && spaced && !quoted {
            return (&line[..i], Some(line[i + 1..].trim()), true);
        }
        quoted ^= c == '"';
        spaced = c.is_whitespace();
    }
    (line, None, !quoted)
}

/// The line saying a format above this one, whatever else is wrong.
fn newer<'t>(lines: &[Line<'t>]) -> Option<(usize, &'t str)> {
    lines.iter().find_map(|l| {
        let (name, format) = l.code.split_once('=')?;
        let format = format.trim();
        // Digits too many to count are newer still.
        let known = format.parse().is_ok_and(|n: u32| n <= FORMAT);
        (name.trim() == "recipe.format" && is_whole(format) && !known).then_some((l.n, format))
    })
}

fn is_whole(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

/// `grit`, `low-cut`: a stage's name, or a unit's.
fn is_name(s: &str) -> bool {
    s.starts_with(|c: char| c.is_ascii_lowercase()) && is_part(s)
}

/// A control's or a jack's, dots and all: `hpf.freq`.
fn is_control(s: &str) -> bool {
    s.split('.').all(|part| !part.is_empty() && is_part(part))
}

fn is_part(s: &str) -> bool {
    s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

const NAMES: &str = "names are lower-case letters, digits and hyphens, a letter first";

/// `. Did you mean grit?`, if a name is a slip away.
fn near<'n>(word: &str, names: impl Iterator<Item = &'n str>) -> String {
    let near: Vec<&str> = names.filter(|n| one_slip(n, word)).collect();
    if near.is_empty() { String::new() } else { format!(". Did you mean {}?", near.join(" or ")) }
}

pub(crate) fn unnamed(name: &str, stages: &[Stage]) -> String {
    format!("no {} is named here{}", said(name), near(name, stages.iter().map(|s| s.name.as_str())))
}

#[derive(Default)]
struct Reader<'t> {
    text: &'t str,
    tool: Option<Tool>,
    own_line: usize,
    faults: Vec<Fault>,
    own: Vec<Setting>,
    stages: Vec<Stage>,
    cables: Vec<Cable>,
    starts: Vec<Start>,
    expects: Vec<expect::Expect>,
    sound: Vec<Range<usize>>,
    /// Names on lines with a fault of their own, so it's said once and not at every use.
    spoilt: Vec<&'t str>,
    /// Names set or cabled that weren't named by then: the line, the name, and whether it had to be.
    unknown: Vec<(usize, &'t str, bool)>,
}

impl<'t> Reader<'t> {
    fn fault(&mut self, line: usize, said: String) {
        self.faults.push(Fault { line, said });
    }

    fn line(&mut self, l: &Line<'t>) {
        if let Some(wrong) = l.wrong {
            self.fault(l.n, wrong.into());
            if let Some((name, _)) = l.code.split_once('=') {
                self.spoilt.push(name.trim());
            }
            return;
        }
        if l.code.is_empty() {
            return;
        }
        let (first, rest) = l.code.split_once(char::is_whitespace).unwrap_or((l.code, ""));
        let rest = rest.trim_start();
        if first == "expect" && !rest.starts_with('=') && !rest.starts_with("->") {
            match expect::read(rest, l.comment, l.n) {
                Ok(e) => self.expects.push(e),
                Err(e) => self.fault(l.n, e),
            }
            return;
        }
        let quote = l.code.find('"').unwrap_or(l.code.len());
        let (sets, joins) = (l.code[..quote].find('='), l.code[..quote].find("->"));
        match (sets, joins) {
            (Some(i), j) if j.is_none_or(|j| i < j) => {
                self.sound.push(l.at..l.at + l.code.len());
                let (left, value) = (l.code[..i].trim(), &l.code[i + 1..]);
                let at = l.at + i + 1 + (value.len() - value.trim_start().len());
                match left.split_once('.') {
                    None => self.name(l.n, left, value.trim()),
                    Some((name, control)) => self.set(l.n, name, control, value.trim(), at),
                }
            }
            (_, Some(_)) => self.join(l),
            _ => self.fault(
                l.n,
                format!(
                    "{} isn't a line a recipe has: they name, set (=), join (->) or expect",
                    said(l.code)
                ),
            ),
        }
    }

    /// `grit = drive`.
    fn name(&mut self, line: usize, name: &'t str, unit: &str) {
        if name == OWN {
            if line != self.own_line {
                self.fault(line, "recipe says which tool prints this, once, on the first line".into());
            }
            return;
        }
        let wrong = if name.is_empty() {
            "there's no name before the =".into()
        } else if !is_name(name) {
            format!("{} can't be a name: {NAMES}", said(name))
        } else if let Some(s) = self.stages.iter().find(|s| s.name == name) {
            format!("{name} is named already, on line {}", s.line)
        } else if unit.is_empty() {
            format!("{name} is what? A unit's name comes after the =")
        } else if !is_name(unit) {
            format!("{} can't be a unit: {NAMES}", said(unit))
        } else {
            let (name, unit) = (name.to_owned(), unit.to_owned());
            self.stages.push(Stage { name, unit, line, settings: Vec::new() });
            return;
        };
        self.fault(line, wrong);
        self.spoilt.push(name);
    }

    /// `grit.drive = 14 dB`.
    fn set(&mut self, line: usize, name: &'t str, control: &str, value: &str, at: usize) {
        let full = said(&format!("{name}.{control}"));
        let stage = self.stages.iter().position(|s| s.name == name);
        if name != OWN && stage.is_none() {
            self.unknown.push((line, name, true));
        }
        let before = match stage {
            Some(i) => &self.stages[i].settings,
            None => &self.own,
        };
        let twice = before.iter().find(|s| (name == OWN || stage.is_some()) && s.control == control);
        let wrong = if !is_control(control) {
            Some(format!("{full} can't be a control: {NAMES}"))
        } else if let Some(s) = twice {
            Some(format!("{full} is set already, on line {}", s.line))
        } else if let Some(wrong) = wrong_value(value) {
            Some(format!("{full} {wrong}"))
        } else if name == OWN {
            self.wrong_own(control, value)
        } else if control == "seed" {
            Some(format!("{full} isn't yours to set: it comes from recipe.seed and the name {}", said(name)))
        } else {
            None
        };
        // Kept even so, so that a second is said to be one, and nothing's said to be missing.
        let value = Value { text: value.to_owned(), at: at..at + value.len() };
        let setting = Setting { control: control.to_owned(), value, line };
        match stage {
            Some(i) => self.stages[i].settings.push(setting),
            None if name == OWN => self.own.push(setting),
            None => {}
        }
        if let Some(wrong) = wrong {
            self.fault(line, wrong);
        }
    }

    fn wrong_own(&self, control: &str, value: &str) -> Option<String> {
        let futz = self.tool == Some(Tool::Futz);
        match control {
            "format" if value.parse() == Ok(FORMAT) && is_whole(value) => None,
            "format" => Some(format!("recipe.format is {FORMAT}, not {}", said(value))),
            "seed" if is_whole(value) && value.parse::<u64>().is_ok() => None,
            "seed" => Some(format!("recipe.seed is a whole number up to {}, not {}", u64::MAX, said(value))),
            "length" if futz => {
                Some("recipe.length isn't for futz: a print is as long as its source, and its tails".into())
            }
            "rate" if futz => Some("recipe.rate isn't for futz: a print is at its source's rate".into()),
            "length" | "rate" if value.contains('"') => {
                Some(format!("recipe.{control} is a figure: only a file is in quotes"))
            }
            "length" | "rate" => None,
            "starts" => Some("recipe.starts takes a cable, as in beat -> recipe.starts".into()),
            _ => Some(format!(
                "no {} in recipe: it has format, seed, length and rate{}",
                said(control),
                near(control, OWN_CONTROLS.into_iter())
            )),
        }
    }

    /// `env -> filter.cutoff by 2 octaves`, or several in a row.
    fn join(&mut self, l: &Line<'t>) {
        if self.tool == Some(Tool::Futz) {
            return self.fault(l.n, "futz has no cables: its stages run in the order they're named".into());
        }
        match row(l.code) {
            Err(e) => self.fault(l.n, e),
            Ok(row) => {
                for (jack, _) in &row {
                    if jack.0 != OWN && !self.stages.iter().any(|s| s.name == jack.0) {
                        self.unknown.push((l.n, jack.0, false));
                    }
                }
                if let [(from, _), ((OWN, _), _)] = row[..] {
                    return self.starts.push(Start { from: owned(from), line: l.n });
                }
                self.sound.push(l.at..l.at + l.code.len());
                self.cables.extend(row.windows(2).map(|two| Cable {
                    from: owned(two[0].0),
                    to: owned(two[1].0),
                    by: two[1].1.map(str::to_owned),
                    line: l.n,
                }));
            }
        }
    }

    fn finish(mut self) -> Result<Recipe, Faults> {
        for (line, name, set) in std::mem::take(&mut self.unknown) {
            if self.spoilt.contains(&name) {
                continue;
            }
            match self.stages.iter().find(|s| s.name == name) {
                Some(s) if set => {
                    self.fault(line, format!("{name} is set before it's named, on line {}", s.line));
                }
                Some(_) => {}
                None => self.fault(line, unnamed(name, &self.stages)),
            }
        }
        let on: Vec<(usize, String)> =
            self.expects.iter().filter_map(|e| Some((e.line, e.on.clone()?))).collect();
        for (line, on) in on {
            if self.tool == Some(Tool::Futz) {
                self.fault(line, "futz prints one file, so there's no on".into());
            } else if !self.stages.iter().any(|s| s.name == on) && !self.spoilt.contains(&on.as_str()) {
                self.fault(line, unnamed(&on, &self.stages));
            }
        }
        let missing = |own: &[Setting], c: &str| !own.iter().any(|s| s.control == c);
        for (control, why) in [("format", "the format it's in, 1"), ("seed", "any whole number")] {
            if missing(&self.own, control) && !self.spoilt_own(control) {
                self.fault(self.own_line, format!("recipe.{control} has to be there: {why}"));
            }
        }
        if self.tool == Some(Tool::Lunchbox) && missing(&self.own, "length") && !self.spoilt_own("length") {
            self.fault(self.own_line, "recipe.length has to be there: how long the print is".into());
        }
        if let (Some(tool), true) = (self.tool, self.faults.is_empty()) {
            let seed = self.own.iter().find(|s| s.control == "seed").and_then(|s| s.value.text.parse().ok());
            return Ok(Recipe {
                text: self.text.to_owned(),
                tool,
                line: self.own_line,
                seed: seed.unwrap_or(0),
                own: self.own,
                stages: self.stages,
                cables: self.cables,
                starts: self.starts,
                expects: self.expects,
                sound: self.sound,
            });
        }
        self.faults.sort_by_key(|f| f.line);
        Err(Faults(self.faults))
    }

    fn spoilt_own(&self, control: &str) -> bool {
        self.spoilt.iter().any(|s| s.strip_prefix("recipe.") == Some(control))
    }
}

/// What's wrong with a value, whatever its control, said after the control's name.
fn wrong_value(value: &str) -> Option<String> {
    let mut quoted = false;
    let bare: String = value
        .chars()
        .filter(|c| {
            quoted ^= *c == '"';
            !quoted
        })
        .collect();
    if value.is_empty() {
        return Some("is set to nothing".into());
    }
    if bare.contains("->") {
        return Some("is set on this line, so it can't have a cable too".into());
    }
    if bare.contains('=') {
        return Some("is set on this line, so it can't have another =".into());
    }
    items(value).find_map(|item| {
        if item.is_empty() {
            Some("has a comma with nothing beside it".into())
        } else if !item.contains('"') {
            None
        } else {
            match unquoted(item).map(|path| (path.trim().is_empty(), path.contains('"'))) {
                Some((false, false)) => None,
                Some((true, _)) => Some("names no file: there's nothing in the quotes".into()),
                _ => Some(format!("is {}: a file is in double quotes, with nothing else", said(item))),
            }
        }
    })
}

type End<'t> = (&'t str, Option<&'t str>);

fn owned((name, jack): End) -> Jack {
    Jack { name: name.to_owned(), jack: jack.map(str::to_owned) }
}

/// A row of cables: each end, and what's after its `by`.
fn row(code: &str) -> Result<Vec<(End<'_>, Option<&str>)>, String> {
    if code.contains('"') || code.contains('=') {
        return Err("a cable sets nothing and names no file, so it has no = or quotes".into());
    }
    let mut row = Vec::new();
    for piece in code.split("->").map(str::trim) {
        let (jack, rest) = piece.split_once(char::is_whitespace).unwrap_or((piece, ""));
        let rest = rest.trim();
        if jack.is_empty() {
            return Err(
                "a cable goes from something to something: there's a -> with nothing beside it".into()
            );
        }
        let by = match rest.split_once(char::is_whitespace).unwrap_or((rest, "")) {
            ("", _) => None,
            ("by", "") => return Err(format!("by how much, into {}?", said(jack))),
            ("by", by) => Some(by.trim()),
            _ => return Err(format!("{} doesn't belong after {}: only by does", said(rest), said(jack))),
        };
        let end = match jack.split_once('.') {
            Some((name, own)) => (name, Some(own)),
            None => (jack, None),
        };
        if !is_name(end.0) || end.1.is_some_and(|own| !is_control(own)) {
            return Err(format!("{} can't be a jack: {NAMES}", said(jack)));
        }
        row.push((end, by));
    }
    let last = row.len() - 1;
    if row[0].1.is_some() {
        return Err("by belongs after what a cable goes into, not what it comes from".into());
    }
    for (i, ((name, jack), _)) in row.iter().enumerate() {
        if *name == OWN {
            if *jack != Some("starts") {
                return Err("the one jack recipe has is recipe.starts, for what starts a note".into());
            }
            if i == 0 {
                return Err("nothing comes out of recipe.starts".into());
            }
            if last != 1 || row[last].1.is_some() {
                return Err("a cable to recipe.starts has a line to itself, with no by".into());
            }
        } else if let (Some(jack), true) = (jack, i > 0 && i < last) {
            return Err(format!(
                "{} is in the middle of a row, so it would be a way in and out: end this line there",
                said(&format!("{name}.{jack}"))
            ));
        }
    }
    Ok(row)
}
