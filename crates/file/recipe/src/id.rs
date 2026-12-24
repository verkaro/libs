//! A recipe's ID, and the hashes that go into it.

use std::collections::BTreeMap;
use std::fmt;
use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

use sha2::{Digest, Sha256};

use crate::{Fault, Faults, Recipe, said, unquoted};

/// Each quoted file's SHA-256 in hex, by its path as the recipe writes it. A print's sidecar holds
/// them, so a print can be matched to its recipe when a file has gone.
pub type Hashes = BTreeMap<String, String>;

/// A recipe's ID: a SHA-256 in hex.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Id(String);

impl Id {
    /// Its first 8 digits, as a print's name carries it.
    pub fn short(&self) -> &str {
        &self.0[..8]
    }
}

impl fmt::Display for Id {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Recipe {
    /// The files it quotes, each once, and the first line each is on.
    pub fn files(&self) -> Vec<(&str, usize)> {
        let mut files: Vec<(&str, usize)> = Vec::new();
        for s in self.stages.iter().flat_map(|s| &s.settings) {
            for path in s.value.items().into_iter().filter_map(unquoted) {
                if !files.iter().any(|(p, _)| *p == path) {
                    files.push((path, s.line));
                }
            }
        }
        files.sort_by_key(|f| f.1);
        files
    }

    /// Hashes them. `folder` is the recipe's own, where their paths start. One that's missing or
    /// won't read is a fault, with its line.
    pub fn hashes(&self, folder: &Path) -> Result<Hashes, Faults> {
        let mut hashes = Hashes::new();
        let mut faults = Vec::new();
        for (path, line) in self.files() {
            match hash(&folder.join(path)) {
                Ok(h) => drop(hashes.insert(path.to_owned(), h)),
                Err(e) if e.kind() == io::ErrorKind::NotFound => {
                    faults.push(Fault { line, said: format!("there's no file \"{}\"", said(path)) });
                }
                Err(e) => {
                    faults.push(Fault { line, said: format!("\"{}\" can't be read: {e}", said(path)) });
                }
            }
        }
        if faults.is_empty() { Ok(hashes) } else { Err(Faults(faults)) }
    }

    /// Its ID, which a changed comment, space or `expect` keeps and any other change moves. Refused
    /// if a file it quotes isn't in `hashes`.
    pub fn id(&self, hashes: &Hashes) -> Result<Id, String> {
        Ok(Id(hex(&Sha256::digest(self.sound(hashes)?))))
    }

    /// What the ID is the hash of: the lines that make the sound, in the file's order, each ended
    /// with `\n`. Comments, blank lines, `expect` lines and cables to `recipe.starts` are left out.
    /// There's one space round `=` and `->`, one after a comma and none before it, none between a
    /// number and its unit, and one anywhere else there are any. A quoted file is its hash, quoted.
    pub fn sound(&self, hashes: &Hashes) -> Result<String, String> {
        let mut out = String::new();
        for at in &self.sound {
            even(&self.text[at.clone()], hashes, &mut out)?;
            out.push('\n');
        }
        Ok(out)
    }
}

/// One line, evenly spaced, put on the end of `out`.
fn even(line: &str, hashes: &Hashes, out: &mut String) -> Result<(), String> {
    let mut rest = line.trim();
    let mut before = "";
    while !rest.is_empty() {
        let len = match rest.chars().next() {
            Some('"') => rest[1..].find('"').map_or(rest.len(), |i| i + 2),
            Some('=' | ',') => 1,
            _ if rest.starts_with("->") => 2,
            _ => {
                let ends = |c: char| c.is_whitespace() || matches!(c, '=' | ',' | '"');
                let word = rest.find(ends).unwrap_or(rest.len());
                rest.find("->").map_or(word, |arrow| arrow.min(word))
            }
        };
        let (piece, after) = rest.split_at(len);
        let its_unit = is_number(before)
            && piece.starts_with(|c: char| c.is_alphabetic() || matches!(c, '%' | '\u{b0}'));
        if !(before.is_empty() || piece == "," || its_unit) {
            out.push(' ');
        }
        match unquoted(piece) {
            Some(path) => {
                let hash = hashes.get(path).ok_or_else(|| format!("no hash for \"{}\"", said(path)))?;
                out.push('"');
                out.push_str(&hash.to_lowercase());
                out.push('"');
            }
            None => out.push_str(piece),
        }
        before = piece;
        rest = after.trim_start();
    }
    Ok(())
}

/// A number with nothing after it. One in brackets counts, as in `3 (234 us)`.
fn is_number(word: &str) -> bool {
    let bare = word.strip_prefix('(').unwrap_or(word);
    let bare = bare.strip_prefix(['+', '-', '\u{2212}']).unwrap_or(bare);
    bare.starts_with(|c: char| c.is_ascii_digit() || c == '.') && bare.parse::<f64>().is_ok()
}

fn hash(path: &Path) -> io::Result<String> {
    // Asked first, since opening a pipe would wait for ever.
    if !std::fs::metadata(path)?.is_file() {
        return Err(io::Error::other("it isn't a file"));
    }
    let mut file = File::open(path)?;
    let mut sha = Sha256::new();
    let mut some = vec![0; 1 << 16];
    loop {
        match file.read(&mut some) {
            Ok(0) => return Ok(hex(&sha.finalize())),
            Ok(n) => sha.update(&some[..n]),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
}

/// A name as a number, for its chance.
pub(crate) fn of_name(name: &str) -> u64 {
    let sha = Sha256::digest(name.as_bytes());
    sha.iter().take(8).rev().fold(0, |n, b| n << 8 | u64::from(*b))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
