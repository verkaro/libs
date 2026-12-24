//! A recipe: the one text file futz and lunchbox print a sound from, and assay judges the print by
//! (written here 2026-12-24, step R1 of the family's `RFC-recipe.md`, which is the format). It's
//! read, every fault in it said at once, given its ID, and written back with every byte as it was.
//!
//! It knows the lines and nothing about units. A value is text here: each tool reads it by its own
//! units' controls, and says what's out of range, or a unit or a control that isn't.
//!
//! ```
//! use file_recipe::{Hashes, Recipe, Tool};
//!
//! let mut phone = Recipe::read_for(
//!     "recipe = futz\nrecipe.format = 1\nrecipe.seed = 1\n\ngrit = drive\ngrit.drive = 14 dB   # a lot\n",
//!     Tool::Futz,
//! )
//! .unwrap();
//! let grit = &phone.stages()[0];
//! assert_eq!((grit.unit.as_str(), grit.settings[0].value.text()), ("drive", "14 dB"));
//!
//! let before = phone.id(&Hashes::new()).unwrap();
//! phone.set("grit", "drive", "12 dB").unwrap();
//! assert!(phone.text().ends_with("grit.drive = 12 dB   # a lot\n"));
//! assert_ne!(phone.id(&Hashes::new()).unwrap(), before);
//!
//! let faults = Recipe::read("recipe = futz\nrecipe.format = 1\nrecipe.seed = 1\ngrit = drive\ngrti.drive = 14 dB").unwrap_err();
//! assert_eq!(faults.in_file("phone.recipe"), "phone.recipe:5: no grti is named here. Did you mean grit?");
//! ```
//!
//! # The lines
//!
//! | Line | Is |
//! |---|---|
//! | `grit = drive` | a [`Stage`]: a futz stage, or a lunchbox module |
//! | `grit.drive = 14 dB` | a [`Setting`] of it, once each, after it's named |
//! | `env -> filter.cutoff by 2 octaves` | a [`Cable`], or several in a row. lunchbox only |
//! | `expect true_peak under -1 dBTP` | an [`Expect`], for assay |
//!
//! A comment is a `#` that starts the line or follows a space, to the line's end, but not one in
//! quotes. `recipe` is the one name that's taken, and what's set on it is the file's own.
//!
//! # What the RFC doesn't say, and is refused
//!
//! - A named jack in the middle of a row of cables, `a -> b.cutoff -> c`, since it would be a way in
//!   and a way out at once.
//! - A character that can't be seen, but for a tab: a stray carriage return would hide a line.
//! - A `"` in a file's name, there being no way to write one.
//!
//! # The ID
//!
//! The SHA-256 of the lines that make the sound, each ended with a newline, spaced as
//! [`Recipe::sound`] has them. So it can be worked out by any program from the text and the files'
//! hashes, knowing no unit.

mod expect;
mod id;
mod read;
#[cfg(test)]
mod tests;

use std::fmt;
use std::ops::Range;

pub use expect::{Expect, Wanted};
pub use id::{Hashes, Id};

/// The format this reads, `recipe.format`.
pub const FORMAT: u32 = 1;

/// Which tool prints it: what `recipe =` says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    /// A list of stages, run in their order.
    Futz,
    /// A patch: modules, and cables between them.
    Lunchbox,
}

impl Tool {
    const ALL: [Tool; 2] = [Tool::Futz, Tool::Lunchbox];

    pub fn name(self) -> &'static str {
        match self {
            Tool::Futz => "futz",
            Tool::Lunchbox => "lunchbox",
        }
    }
}

/// A recipe that read with no fault. Lines count from 1.
#[derive(Clone, Debug)]
pub struct Recipe {
    text: String,
    tool: Tool,
    /// The line `recipe = …` is on.
    line: usize,
    seed: u64,
    own: Vec<Setting>,
    stages: Vec<Stage>,
    cables: Vec<Cable>,
    starts: Vec<Start>,
    expects: Vec<Expect>,
    /// The lines that make the sound, without their comments, as places in `text`.
    sound: Vec<Range<usize>>,
}

/// A stage of a chain, or a module of a patch: `grit = drive`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stage {
    /// The recipe's own name for it: `grit`.
    pub name: String,
    /// `drive`. Whether there's such a unit is the tool's to say.
    pub unit: String,
    pub line: usize,
    /// In the file's order, no control twice.
    pub settings: Vec<Setting>,
}

impl Stage {
    pub fn setting(&self, control: &str) -> Option<&Setting> {
        self.settings.iter().find(|s| s.control == control)
    }
}

/// `grit.drive = 14 dB`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Setting {
    /// After the stage's name, dots and all: `drive`, `hpf.freq`.
    pub control: String,
    pub value: Value,
    pub line: usize,
}

/// A value as it's written, without the spaces round it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Value {
    text: String,
    /// Where it is in the file, in bytes.
    at: Range<usize>,
}

impl Value {
    /// All of it, a file's quotes too.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The path in the quotes, if it's one file.
    pub fn file(&self) -> Option<&str> {
        match self.items()[..] {
            [one] => unquoted(one),
            _ => None,
        }
    }

    /// What's between its commas; one, if there are none. Never none, and none is empty.
    pub fn items(&self) -> Vec<&str> {
        items(&self.text).collect()
    }
}

/// One end of a cable: `gate`, its main jack, or `gate.level`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Jack {
    pub name: String,
    pub jack: Option<String>,
}

impl fmt::Display for Jack {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match &self.jack {
            Some(jack) => write!(f, "{}.{jack}", self.name),
            None => f.write_str(&self.name),
        }
    }
}

/// One cable. `a -> b -> c` is two, on one line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cable {
    pub from: Jack,
    pub to: Jack,
    /// What follows `by`, as it's written: `2 octaves`.
    pub by: Option<String>,
    pub line: usize,
}

/// A cable to `recipe.starts`: each time `from` goes high, something starts, so it isn't a tick.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Start {
    pub from: Jack,
    pub line: usize,
}

/// Something wrong, and where. The words are for a person, and in ASCII.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fault {
    pub line: usize,
    pub said: String,
}

/// All that's wrong with a recipe, in the file's order. Never empty.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Faults(pub Vec<Fault>);

impl Faults {
    /// A line for each: `phone.recipe:17: no grti is named here. Did you mean grit?`
    pub fn in_file(&self, file: &str) -> String {
        self.lines(|f| format!("{file}:{}: {}", f.line, f.said))
    }

    fn lines(&self, said: impl Fn(&Fault) -> String) -> String {
        self.0.iter().map(said).collect::<Vec<_>>().join("\n")
    }
}

impl fmt::Display for Faults {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.lines(|f| format!("line {}: {}", f.line, f.said)))
    }
}

impl std::error::Error for Faults {}

impl Recipe {
    /// Reads a recipe of either tool, as assay does. A newer format is said alone, since nothing
    /// else can be trusted; otherwise every fault is.
    pub fn read(file: impl AsRef<[u8]>) -> Result<Recipe, Faults> {
        read::read(file.as_ref(), None)
    }

    /// Reads a recipe for one tool. The other's is refused by its first line, and by nothing else.
    pub fn read_for(file: impl AsRef<[u8]>, tool: Tool) -> Result<Recipe, Faults> {
        read::read(file.as_ref(), Some(tool))
    }

    /// The whole file, as it was read but for what [`Recipe::set`] changed.
    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn tool(&self) -> Tool {
        self.tool
    }

    pub fn seed(&self) -> u64 {
        self.seed
    }

    /// `recipe.length`: always there for lunchbox, never for futz.
    pub fn length(&self) -> Option<&Setting> {
        self.own("length")
    }

    /// `recipe.rate`, lunchbox's, if it's said.
    pub fn rate(&self) -> Option<&Setting> {
        self.own("rate")
    }

    fn own(&self, control: &str) -> Option<&Setting> {
        self.own.iter().find(|s| s.control == control)
    }

    /// The stages or modules, in the file's order. There may be none.
    pub fn stages(&self) -> &[Stage] {
        &self.stages
    }

    pub fn stage(&self, name: &str) -> Option<&Stage> {
        self.stages.iter().find(|s| s.name == name)
    }

    /// The cables, in the file's order, without those to `recipe.starts`. Both ends are named.
    pub fn cables(&self) -> &[Cable] {
        &self.cables
    }

    pub fn starts(&self) -> &[Start] {
        &self.starts
    }

    pub fn expects(&self) -> &[Expect] {
        &self.expects
    }

    /// The seed a stage or a module draws from: the recipe's and its name's, so another added above
    /// it changes nothing. (The first 8 bytes of the name's SHA-256, low byte first, into
    /// [`core_rng::own_seed`].)
    pub fn seed_of(&self, name: &str) -> u64 {
        core_rng::own_seed(self.seed, id::of_name(name))
    }

    /// Changes a control's value, and no other byte. One that isn't in the file yet gets a line of
    /// its own after the last of its stage's. `name` may be `recipe`.
    ///
    /// What wouldn't read is refused with why, and the recipe is left as it was.
    pub fn set(&mut self, name: &str, control: &str, value: &str) -> Result<(), String> {
        let value = value.trim();
        let (line, settings) = if name == read::OWN {
            (self.line, &self.own)
        } else {
            let stage = self.stage(name).ok_or_else(|| read::unnamed(name, &self.stages))?;
            (stage.line, &stage.settings)
        };
        let mut text = self.text.clone();
        match settings.iter().find(|s| s.control == control) {
            Some(s) => text.replace_range(s.value.at.clone(), value),
            None => {
                let last = settings.iter().map(|s| s.line).fold(line, usize::max);
                add_after(&mut text, last, &format!("{name}.{control} = {value}"));
            }
        }
        let new = Recipe::read_for(&text, self.tool).map_err(|f| f.0[0].said.clone())?;
        let settings = if name == read::OWN { Some(&new.own) } else { new.stage(name).map(|s| &s.settings) };
        // A `#` or a line's end in the value would read, as less than was asked for.
        let whole = settings.is_some_and(|s| s.iter().any(|s| s.control == control && s.value.text == value));
        if !whole {
            return Err(format!("{} isn't one value", said(value)));
        }
        *self = new;
        Ok(())
    }
}

/// Puts `new` on a line of its own after line `n`, ended as the file's lines are.
fn add_after(text: &mut String, n: usize, new: &str) {
    let ending = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let end: usize = text.split_inclusive('\n').take(n).map(str::len).sum();
    if text[..end].ends_with('\n') {
        text.insert_str(end, &format!("{new}{ending}"));
    } else {
        text.insert_str(end, &format!("{ending}{new}"));
    }
}

/// What's between the commas that aren't in quotes, trimmed.
fn items(value: &str) -> impl Iterator<Item = &str> {
    let mut quoted = false;
    value
        .split(move |c| {
            quoted ^= c == '"';
            c == ',' && !quoted
        })
        .map(str::trim)
}

fn unquoted(item: &str) -> Option<&str> {
    item.strip_prefix('"')?.strip_suffix('"')
}

/// Something from the file, fit to be said back: in ASCII, and not too long.
fn said(word: &str) -> String {
    const MOST: usize = 40;
    let mut s: String = word
        .chars()
        .take(MOST)
        .map(|c| if c.is_ascii() && !c.is_ascii_control() { c } else { '?' })
        .collect();
    if word.chars().nth(MOST).is_some() {
        s += "...";
    }
    s
}
