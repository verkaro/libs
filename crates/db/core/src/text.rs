//! TOML written one way, so the same schema, layout or view is the same bytes. Read with the
//! `toml` crate; written here, by hand, since its layout of a file may change between versions
//! and debi's bytes may not.

/// A TOML basic string, quoted, with its escapes.
pub fn quote(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\t' => o.push_str("\\t"),
            '\r' => o.push_str("\\r"),
            c if (c as u32) < 0x20 || c as u32 == 0x7f => o.push_str(&format!("\\u{:04X}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

/// A list of strings on one line: `["a", "b"]`.
pub fn list<S: AsRef<str>>(items: &[S]) -> String {
    let parts: Vec<String> = items.iter().map(|s| quote(s.as_ref())).collect();
    format!("[{}]", parts.join(", "))
}

/// A view's name: as a table's, and `-` too, since it's only ever a file's name, never SQL's.
pub fn check_view_name(s: &str) -> Result<(), String> {
    let ok = !s.is_empty()
        && s.len() <= 40
        && s.as_bytes()[0].is_ascii_lowercase()
        && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-');
    if ok {
        Ok(())
    } else {
        Err(format!(
            "{s:?} can't be a view's name: a lowercase letter first, then lowercase letters, digits, _ and -, 40 at most"
        ))
    }
}

/// A name a table or field may have: a lowercase letter, then lowercase letters, digits and
/// `_`, at most 40, so it's a file name, a CSV header and an SQL name without quoting surprises.
pub fn check_name(what: &str, s: &str) -> Result<(), String> {
    let ok = !s.is_empty()
        && s.len() <= 40
        && s.as_bytes()[0].is_ascii_lowercase()
        && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
    if ok {
        Ok(())
    } else {
        Err(format!(
            "{s:?} can't be a {what}'s name: a lowercase letter first, then lowercase letters, digits and _, 40 at most"
        ))
    }
}

/// An SQL name, quoted. Names are already held to [`check_name`]; the quotes are for words SQL
/// keeps for itself (`order`, `group`).
pub fn sql_name(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\"\""))
}
