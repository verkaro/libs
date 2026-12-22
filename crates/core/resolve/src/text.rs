//! Words compared: by their letters (`char`s), whatever their case, and nothing else folded.

fn letters(s: &str) -> impl Iterator<Item = char> {
    s.chars().flat_map(char::to_lowercase)
}

/// The first word, and what follows it.
pub fn cut(s: &str) -> (&str, &str) {
    let s = s.trim_start();
    match s.find(char::is_whitespace) {
        Some(i) => (&s[..i], s[i..].trim_start()),
        None => (s, &s[s.len()..]),
    }
}

pub fn same(a: &str, b: &str) -> bool {
    letters(a).eq(letters(b))
}

/// Whether `name` starts with `word`.
pub fn starts(name: &str, word: &str) -> bool {
    let mut name = letters(name);
    letters(word).all(|c| name.next() == Some(c))
}

/// Whether a word starts as a value does, so it's never the start of a name or a slip from one.
pub fn like_a_value(word: &str) -> bool {
    word.starts_with(|c: char| c.is_ascii_digit() || matches!(c, '+' | '-' | '\u{2212}' | '.'))
}

/// Whether a word is a number and nothing more.
pub fn is_number(word: &str) -> bool {
    like_a_value(word)
        && word.contains(|c: char| c.is_ascii_digit())
        && !word.contains(|c: char| c.is_alphabetic() || c == ':' || c == '/')
}

/// One letter added, dropped or changed, or two neighbours swapped. A single letter is no slip
/// from anything, nor anything from it. The work grows only with the shorter of the two.
pub fn one_slip(name: &str, word: &str) -> bool {
    let a: Vec<char> = letters(name).collect();
    let b: Vec<char> = letters(word).take(a.len() + 2).collect();
    if a.len() < 2 || b.len() < 2 || a.len().abs_diff(b.len()) > 1 {
        return false;
    }
    let short = a.len().min(b.len());
    let front = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let back = a.iter().rev().zip(b.iter().rev()).take(short - front).take_while(|(x, y)| x == y).count();
    match (&a[front..a.len() - back], &b[front..b.len() - back]) {
        ([_], [_]) | ([_], []) | ([], [_]) => true,
        ([p, q], [r, s]) => p == s && q == r,
        _ => false,
    }
}
