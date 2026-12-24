//! Controls as names to be typed (2026-12-24, step 2 of the family's `BRIEF-core-resolve.md`).

use core_resolve::{Kind as Is, Name};

use crate::{Control, Kind, show_position};

/// A place in a tool's table, and what's in it: `(&["2", "drive"], drive::controls())`.
pub type Place<'p> = (&'p [&'p str], &'p [Control]);

/// The names for [`core_resolve::resolve`], from the units' own lists, handed to `f`: each place, with
/// every level above it, each control by its id, and each switch's positions.
///
/// A position is `bare`, reached without its control's name, only where nothing else in its place is
/// called that or starts with it, and it isn't a number: `lopsided`, never `out`, which `output` starts
/// with, nor `4`. One shown another way (`4:1`) can be typed so.
pub fn with_names<R>(places: &[Place], f: impl FnOnce(&[Name]) -> R) -> R {
    // The rows first, since a `Name` only borrows.
    let mut rows: Vec<(Vec<&str>, Option<String>, Is)> = Vec::new();
    for (path, controls) in places {
        for n in 1..=path.len() {
            if !rows.iter().any(|(p, ..)| p == &path[..n]) {
                rows.push((path[..n].to_vec(), None, Is::Place));
            }
        }
        let words =
            || controls.iter().flat_map(|c| std::iter::once(c.id).chain(positions(c).iter().copied()));
        for c in *controls {
            rows.push(([path, &[c.id][..]].concat(), None, Is::Control));
            let Kind::Switch { positions, ratios } = c.kind else { continue };
            for p in positions {
                let number = p.starts_with(|c: char| c.is_ascii_digit());
                let bare = !number && words().filter(|w| starts(w, p)).count() == 1;
                let shown = Some(show_position(p, ratios)).filter(|s| s != p);
                rows.push(([path, &[c.id, p][..]].concat(), shown, Is::Position { bare }));
            }
        }
    }
    let aliases: Vec<Vec<&str>> =
        rows.iter().map(|(_, a, _)| a.iter().map(String::as_str).collect()).collect();
    let names: Vec<Name> = rows
        .iter()
        .zip(&aliases)
        .map(|((path, _, kind), aliases)| Name { path, aliases, kind: *kind })
        .collect();
    f(&names)
}

/// For a unit's tests: whether its names are sound ([`core_resolve::check`]), and which clash, each
/// written `in, input`, so that a new one is seen.
pub fn check_names(unit: &str, controls: &[Control]) -> Result<Vec<String>, String> {
    with_names(&[(&["1", unit], controls)], |names| {
        core_resolve::check(names)?;
        let own = |n: &Name| n.path[2..].join(" ");
        Ok(core_resolve::clashes(names).into_iter().map(|(a, b)| format!("{}, {}", own(a), own(b))).collect())
    })
}

fn positions(c: &Control) -> &'static [&'static str] {
    match c.kind {
        Kind::Switch { positions, .. } => positions,
        Kind::Value { .. } => &[],
    }
}

fn starts(name: &str, word: &str) -> bool {
    name.to_lowercase().starts_with(&word.to_lowercase())
}
