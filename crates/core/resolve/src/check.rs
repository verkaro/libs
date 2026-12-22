//! A table looked over, in a tool's tests.

use crate::{Kind, Name, text};

/// Whether two names can be asked for from one level.
fn share_a_level(a: &Name, b: &Name) -> bool {
    a.is_at(b.above()) || b.is_at(a.above()) || (a.bare_at().is_some() && a.bare_at() == b.bare_at())
}

/// Every name that is also the start of another at the same level (`out`, and `output`), and every
/// one given twice there: the shorter first. An alias counts as its name. Which way each should go is
/// the tool's to say; a position that clashes is usually made not `bare`.
pub fn clashes<'t>(table: &'t [Name<'t>]) -> Vec<(&'t Name<'t>, &'t Name<'t>)> {
    let mut out = Vec::new();
    for (i, a) in table.iter().enumerate() {
        for (j, b) in table.iter().enumerate() {
            if i == j || !share_a_level(a, b) {
                continue;
            }
            let twice = a.written().any(|w| b.whole(w).is_some());
            let start = a
                .written()
                .any(|w| !w.is_empty() && !text::like_a_value(w) && b.written().any(|l| text::starts(l, w)));
            // The same word twice is one clash, not one each way.
            if (twice && i < j) || (start && !twice) {
                out.push((a, b));
            }
        }
    }
    out
}

/// What's wrong with a table, if anything: a name that's empty, that's there twice, that can't be
/// typed in ASCII, that holds a space, that would be taken for a value, or that can't be reached.
pub fn check(table: &[Name]) -> Result<(), String> {
    for (i, n) in table.iter().enumerate() {
        let path = n.path.join(" ");
        if n.path.is_empty() || n.path.iter().any(|w| w.is_empty()) || n.aliases.iter().any(|w| w.is_empty())
        {
            return Err(format!("an empty name, at \"{path}\""));
        }
        if let Some(w) = n.path.iter().chain(n.aliases).find(|w| w.contains(char::is_whitespace)) {
            return Err(format!("{path}: \"{w}\" holds a space"));
        }
        if !n.typed().is_ascii() {
            return Err(format!("{path}: no way to type it in ASCII; it needs an alias"));
        }
        if let Some(a) = n.aliases.iter().find(|a| text::is_number(a)) {
            return Err(format!("{path}: the alias {a} is a number"));
        }
        if text::is_number(n.own()) && !matches!(n.kind, Kind::Place | Kind::Position { bare: false }) {
            return Err(format!("{path}: a number alone is a stage's or a value"));
        }
        let holder = table.iter().find(|h| !n.above().is_empty() && h.path == n.above()).map(|h| h.kind);
        let held = match n.kind {
            Kind::Position { .. } => holder == Some(Kind::Control),
            _ => n.above().is_empty() || holder == Some(Kind::Place),
        };
        if !held {
            let what =
                if matches!(n.kind, Kind::Position { .. }) { "its control" } else { "the place it's in" };
            return Err(format!("{path}: {what} isn't in the table"));
        }
        for other in &table[i + 1..] {
            if share_a_level(n, other)
                && let Some(w) = n.written().find(|w| other.whole(w).is_some())
            {
                return Err(format!("{w} is both {path} and {}", other.path.join(" ")));
            }
        }
    }
    Ok(())
}
