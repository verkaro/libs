//! Every SFZ header and opcode the documentation knows (2026-12-21, for sfztidy and belinda;
//! sfztidy's `BRIEF-sfztidy.md`, step 2): its other names, what it takes, and the dialect that
//! brought it in. It says what's documented, not what a player does with it, and judges nothing.
//!
//! The table is made from `data/syntax.yml`, sfzformat.com's own (CC0), pinned and never edited,
//! and `data/overlay.txt`, which puts right what that has wrong, a reason to a line. Both are read
//! by `tests/opcode_table.rs` alone, so nothing that uses this crate reads YAML. After a change to
//! either, `BLESS=1 cargo test -p file-sfz --test opcode_table` writes `table.rs` again.
//!
//! # Names with numbers in them
//!
//! `N`, `X` and `Y` in a name stand for a number, as the documentation has it: `ampeg_attack_onccN`
//! is `ampeg_attack_oncc73`, and `egN_timeX` is `eg01_time2`. [`find`] matches them. `vNNN` and
//! `varNN` say how many digits are usual, and any will do. A last `*` is any ending.

#[rustfmt::skip]
mod table;
#[cfg(test)]
mod tests;

pub use table::{HEADERS, OPCODES};

/// Who brought a name in. It isn't who plays it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Dialect {
    SfzV1,
    /// Cakewalk's.
    SfzV2,
    Aria,
    LinuxSampler,
    Calfbox,
    Sfizz,
}

/// A header, by its name with no `<` or `>`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    pub name: &'static str,
    pub dialect: Dialect,
    pub deprecated: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Opcode {
    /// As documented, numbers as `N`, `X` and `Y`.
    pub name: &'static str,
    /// The opcode it's another word for: `loopend` is `loop_end`. What's said of that one is said
    /// here too, but for the dialect.
    pub of: Option<&'static str>,
    /// Its own, or where none is given, that of the opcode it's listed under.
    pub dialect: Dialect,
    pub deprecated: bool,
    /// The lowest and highest the number in its name may be, where that's documented.
    pub index: Option<(u32, u32)>,
    pub value: Value,
}

/// What an opcode takes, as far as it's documented: for many, not at all.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Value {
    pub kind: Option<Type>,
    /// The least it may be, itself included.
    pub min: Option<Bound>,
    /// The most, itself included.
    pub max: Option<Bound>,
    /// What it is when it isn't written. For a key or a controller's bound it may be -1, outside
    /// `min` and `max`: there isn't one.
    pub default: Option<Preset>,
    pub unit: Option<&'static str>,
    /// The only values it takes, unless there are none here.
    pub options: &'static [Choice],
    /// Words it takes beside its kind: `pitch_keycenter=sample`.
    pub also: &'static [&'static str],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Type {
    Integer,
    Float,
    Text,
    /// A number, or a note's name: `60`, `c4`, `C#4`, `db4`.
    Key,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Bound {
    Number(f64),
    /// Half the sample rate, whatever that is.
    HalfRate,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Preset {
    Number(f64),
    Word(&'static str),
    /// One for each number in the name, from 1: `eq1_freq`, `eq2_freq`, `eq3_freq`.
    Each(&'static [f64]),
    /// Not one value. What it is, in words for a person.
    Depends(&'static str),
}

/// One of a fixed list of values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Choice {
    pub name: &'static str,
    /// Where it came in later than its opcode did.
    pub dialect: Option<Dialect>,
}

/// An opcode found by a name as written.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Found {
    pub opcode: &'static Opcode,
    /// The numbers in the name, in order: 1, 3 and 7 in `eg01_time3_oncc7`.
    pub numbers: [Option<u32>; 3],
}

impl Opcode {
    /// The opcode this is another word for, or this one.
    pub fn main(&'static self) -> &'static Opcode {
        self.of.and_then(row).unwrap_or(self)
    }
}

pub fn header(name: &str) -> Option<&'static Header> {
    HEADERS.iter().find(|h| h.name == name)
}

/// The opcode a name as written is, or `None` if nobody's documented it.
pub fn find(name: &str) -> Option<Found> {
    // An `N` or a `*` as written stands for nothing, and no name has either.
    if !name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_') {
        return None;
    }
    let plain = |opcode| Found { opcode, numbers: [None; 3] };
    let known = match name.bytes().position(|b| b.is_ascii_digit()) {
        None => row(name).map(plain),
        Some(digit) => {
            // Whatever it is starts as this does, up to the first digit; and the table's in order.
            let start = &name[..digit];
            let from = OPCODES.partition_point(|o| o.name < start);
            OPCODES[from..]
                .iter()
                .take_while(|o| o.name.starts_with(start))
                .find_map(|opcode| Some(Found { opcode, numbers: numbers(opcode.name, name)? }))
        }
    };
    known.or_else(|| {
        let any = |o: &&Opcode| {
            o.name
                .strip_suffix('*')
                .is_some_and(|p| name.strip_prefix(p).is_some_and(|rest| !rest.is_empty()))
        };
        OPCODES.iter().find(any).map(plain)
    })
}

/// A row by its name in the table.
fn row(name: &str) -> Option<&'static Opcode> {
    OPCODES.binary_search_by(|o| o.name.cmp(name)).ok().map(|i| &OPCODES[i])
}

/// The numbers in a name, if it's this one of the table's.
fn numbers(pattern: &str, name: &str) -> Option<[Option<u32>; 3]> {
    let (mut pattern, mut name) = (pattern.as_bytes(), name.as_bytes());
    let mut found = [None; 3];
    let mut n = 0;
    while let Some(&p) = pattern.first() {
        if p.is_ascii_uppercase() {
            let digits = name.iter().take_while(|b| b.is_ascii_digit()).count();
            // None for no digits, and for a number past any that means something.
            found[n] = Some(std::str::from_utf8(&name[..digits]).ok()?.parse().ok()?);
            n += 1;
            pattern = &pattern[pattern.iter().take_while(|&&b| b == p).count()..];
            name = &name[digits..];
        } else {
            name = name.strip_prefix(&[p])?;
            pattern = &pattern[1..];
        }
    }
    name.is_empty().then_some(found)
}
