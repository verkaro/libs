//! The usual sentence for each answer, in the words the family has already: the command bar's
//! `no X here`, and `jack-bay`'s `matches several`. A tool may write its own.

use crate::{Answer, At, Kind, Name, text};

/// A word is said back up to this many letters.
const SAID: usize = 40;

impl Answer<'_, '_> {
    /// At a prompt or a command bar. `None` for a name found, and for nothing typed.
    ///
    /// A path that begins with a number is said as a stage's: `lopsided, stage 2's voicing`.
    pub fn say(&self) -> Option<String> {
        match self {
            Answer::Is { .. } => None,
            Answer::No(at) if at.word.is_empty() => None,
            Answer::No(at) => Some(format!("no {} here", short(at.word))),
            Answer::Mean(at, names) => {
                let names: Vec<String> = names.iter().map(|n| placed(n)).collect();
                Some(format!("no {}. {}?", short(at.word), names.join(", or ")))
            }
            Answer::Which(at, names) => Some(several(at, names)),
        }
    }

    /// From a file, a script or an argument, resolved strictly. The tool puts the file and the line
    /// before it. `None` as [`Answer::say`] has it.
    ///
    /// Places are joined with dots, their numbers left out: `drive.voicing`.
    pub fn say_in_file(&self) -> Option<String> {
        match self {
            Answer::Is { .. } => None,
            Answer::No(at) if at.word.is_empty() => None,
            Answer::No(at) => Some(missing(at)),
            Answer::Mean(at, names) => {
                let depth = at.before.split_whitespace().count();
                let mut said: Vec<String> = Vec::new();
                for n in names {
                    let name = if n.path.len() == depth + 1 {
                        n.typed().to_owned()
                    } else {
                        dotted(n.above(), n.typed())
                    };
                    if !said.contains(&name) {
                        said.push(name);
                    }
                }
                Some(format!("{}. Did you mean {}?", missing(at), said.join(" or ")))
            }
            Answer::Which(at, names) => Some(several(at, names)),
        }
    }
}

fn short(word: &str) -> String {
    match word.char_indices().nth(SAID) {
        Some((i, _)) => format!("{}...", &word[..i]),
        None => word.to_owned(),
    }
}

fn dotted(above: &[&str], own: &str) -> String {
    let mut words: Vec<&str> = above.iter().copied().filter(|w| !text::is_number(w)).collect();
    words.push(own);
    words.join(".")
}

fn missing(at: &At) -> String {
    let before: Vec<&str> = at.before.split_whitespace().filter(|w| !text::is_number(w)).collect();
    if before.is_empty() {
        format!("no {}", short(at.word))
    } else {
        format!("no {} in {}", short(at.word), before.join("."))
    }
}

/// A name and where it is, so a short word's answer is never a surprise.
fn placed(n: &Name) -> String {
    let (own, above) = (n.typed(), n.above());
    let numbered = above.first().is_some_and(|w| text::is_number(w));
    match (n.kind, above) {
        (_, []) => own.to_owned(),
        (Kind::Position { .. }, [first, .., control]) if numbered => {
            format!("{own}, stage {first}'s {control}")
        }
        (Kind::Position { .. }, [.., place, control]) => format!("{own}, {place}'s {control}"),
        (_, [first]) if numbered => format!("{own}, stage {first}"),
        _ => format!("{own}, in {}{}", if numbered { "stage " } else { "" }, above.join(" ")),
    }
}

/// Names of one word are told apart by where they are, others by their own.
fn several(at: &At, names: &[&Name]) -> String {
    let one_word = names.iter().all(|n| text::same(n.own(), names[0].own()));
    let one_level = names.iter().all(|n| n.above() == names[0].above());
    let named = names.iter().map(|n| {
        if one_level {
            n.typed().to_owned()
        } else if one_word && n.kind != Kind::Place && !n.above().is_empty() {
            n.above().join(" ")
        } else {
            [n.above(), &[n.typed()]].concat().join(" ")
        }
    });
    format!("{} matches several: {}", short(at.word), named.collect::<Vec<_>>().join(", "))
}
