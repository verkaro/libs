//! `expect` lines: what assay should find on the print. The measures and what they mean are
//! assay's; here a line is only taken apart.

use crate::said;

/// `expect MEASURE`, what's wanted, and where to look. Figures are text, as they're written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Expect {
    /// assay's name for it: `true_peak`. Whether there's such a measure is assay's to say.
    pub measure: String,
    /// The figure or two straight after the measure: `60 dB`; `5 kHz to 20 kHz`; `-60 dBFS for 0.5 s`. Often
    /// none.
    pub needs: Vec<String>,
    pub wanted: Wanted,
    /// `from 1 s to 2 s`. No `to` is the end.
    pub from: Option<String>,
    pub to: Option<String>,
    /// `on bass`: that output only. It's named in the recipe.
    pub on: Option<String>,
    /// `down to -50 dBFS`.
    pub down_to: Option<String>,
    /// `counting over -46 dBFS`: what's smaller is the sound's own, and isn't counted.
    pub counting: Option<String>,
    /// The comment on the line, for assay's report.
    pub why: Option<String>,
    pub line: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Wanted {
    Under(String),
    Over(String),
    Between(String, String),
    Is { value: String, within: Option<String> },
    Yes,
    No,
}

const WANTED: [&str; 6] = ["under", "over", "between", "is", "yes", "no"];
const WHERE: [&str; 4] = ["from", "on", "down", "counting"];

/// Reads what follows `expect`.
pub(crate) fn read(words: &str, why: Option<&str>, line: usize) -> Result<Expect, String> {
    let mut words = Words(words.split_whitespace().collect());
    let measure =
        words.next().ok_or("expect what? A measure comes next, as in expect true_peak under -1 dBTP")?;
    let named = measure.starts_with(|c: char| c.is_ascii_lowercase())
        && measure.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
    if !named {
        return Err(format!("{} isn't a measure's name", said(measure)));
    }
    let needs = match words.0.first() {
        Some(w) if !WANTED.contains(w) => {
            let first = words.figure(measure, &[&WANTED[..], &["to", "for"]].concat())?;
            let join = ["to", "for"].into_iter().find(|w| words.take(w));
            let second = join.map(|w| words.figure(w, &WANTED)).transpose()?;
            [Some(first), second].into_iter().flatten().collect()
        }
        _ => Vec::new(),
    };
    let wanted = match words.next() {
        Some("under") => Wanted::Under(words.figure("under", &WHERE)?),
        Some("over") => Wanted::Over(words.figure("over", &WHERE)?),
        Some("between") => {
            let low = words.figure("between", &["and"])?;
            if !words.take("and") {
                return Err("between wants two figures, with and in the middle".into());
            }
            Wanted::Between(low, words.figure("and", &WHERE)?)
        }
        Some("is") => {
            let value = words.figure("is", &[&WHERE[..], &["within"]].concat())?;
            let within = words.take("within").then(|| words.figure("within", &WHERE)).transpose()?;
            Wanted::Is { value, within }
        }
        Some("yes") => Wanted::Yes,
        Some("no") => Wanted::No,
        _ => {
            return Err(format!(
                "expect {} doesn't say what's wanted: under, over, between, is, yes or no",
                said(measure)
            ));
        }
    };
    let mut e = Expect {
        measure: measure.to_owned(),
        needs,
        wanted,
        from: None,
        to: None,
        on: None,
        down_to: None,
        counting: None,
        why: why.filter(|w| !w.is_empty()).map(str::to_owned),
        line,
    };
    while let Some(word) = words.next() {
        let twice = match word {
            "from" => {
                let from = e.from.replace(words.figure("from", &[&WHERE[..], &["to"]].concat())?);
                if words.take("to") {
                    e.to = Some(words.figure("to", &WHERE)?);
                }
                from
            }
            "on" => e.on.replace(words.next().ok_or("on what? An output's name comes next")?.to_owned()),
            "down" if words.take("to") => e.down_to.replace(words.figure("down to", &WHERE)?),
            "counting" if words.take("over") => e.counting.replace(words.figure("counting over", &WHERE)?),
            _ => {
                return Err(format!(
                    "{} doesn't belong there: from, on, down to or counting over might",
                    said(word)
                ));
            }
        };
        if twice.is_some() {
            return Err(format!("{word} is there twice"));
        }
    }
    Ok(e)
}

struct Words<'w>(Vec<&'w str>);

impl<'w> Words<'w> {
    fn next(&mut self) -> Option<&'w str> {
        (!self.0.is_empty()).then(|| self.0.remove(0))
    }

    /// Takes `word` if it's next.
    fn take(&mut self, word: &str) -> bool {
        let there = self.0.first() == Some(&word);
        if there {
            self.0.remove(0);
        }
        there
    }

    /// The figure after `after`, up to one of `until`. Its number and its unit are assay's to read, but
    /// it has a digit in it, and no word of the line's own.
    fn figure(&mut self, after: &str, until: &[&str]) -> Result<String, String> {
        let n = self.0.iter().position(|w| until.contains(w)).unwrap_or(self.0.len());
        let words: Vec<&str> = self.0.drain(..n).collect();
        if let Some(w) = words
            .iter()
            .find(|w| WANTED.contains(w) || WHERE.contains(w) || ["to", "for", "and", "within"].contains(w))
        {
            return Err(format!("{w} doesn't belong after {}", said(after)));
        }
        let figure = words.join(" ");
        if figure.is_empty() {
            return Err(format!("a figure is missing after {}", said(after)));
        }
        if !figure.contains(|c: char| c.is_ascii_digit()) {
            return Err(format!("{} isn't a figure", said(&figure)));
        }
        Ok(figure)
    }
}
