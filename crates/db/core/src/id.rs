//! A record's id: given by the server, never a row number, eight letters and digits that read
//! aloud without doubt (`docs/files.md`, "Ids").

use std::fmt;

/// The 31 characters an id is made of: lowercase, no `0` or `o`, no `1`, `l` or `i`.
pub const ALPHABET: &[u8; 31] = b"23456789abcdefghjkmnpqrstuvwxyz";
/// An id's length.
pub const LEN: usize = 8;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Id([u8; LEN]);

impl Id {
    /// An id read from text, or why it isn't one.
    pub fn parse(s: &str) -> Result<Id, String> {
        let b = s.as_bytes();
        if b.len() != LEN {
            return Err(format!("{s:?} isn't an id: an id is {LEN} letters and digits"));
        }
        if let Some(c) = s.chars().find(|c| !c.is_ascii() || !ALPHABET.contains(&(*c as u8))) {
            return Err(format!(
                "{s:?} isn't an id: {c:?} is never in one (ids are lowercase, with no 0, o, 1, l or i)"
            ));
        }
        let mut a = [0; LEN];
        a.copy_from_slice(b);
        Ok(Id(a))
    }

    /// A new id from the system's randomness, none of `taken`.
    pub fn new(taken: impl Fn(&Id) -> bool) -> Id {
        loop {
            let mut raw = [0u8; LEN];
            // 248 is the largest multiple of 31 under 256: bytes at or past it are drawn again, so
            // every character is as likely as every other.
            let mut out = [0u8; LEN];
            let mut n = 0;
            while n < LEN {
                getrandom::fill(&mut raw).expect("the system's randomness");
                for &r in &raw {
                    if r < 248 && n < LEN {
                        out[n] = ALPHABET[(r % 31) as usize];
                        n += 1;
                    }
                }
            }
            let id = Id(out);
            if !taken(&id) {
                return id;
            }
        }
    }

    pub fn as_str(&self) -> &str {
        // Only ALPHABET's ASCII is ever put in.
        std::str::from_utf8(&self.0).expect("ascii")
    }
}

impl fmt::Display for Id {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl fmt::Debug for Id {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "Id({})", self.as_str())
    }
}
