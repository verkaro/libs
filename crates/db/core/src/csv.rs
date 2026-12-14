//! CSV as RFC 4180 has it, read leniently and written one way (`docs/files.md`, "A table").
//!
//! Read: fields quoted or not, CRLF or LF, a last line with or without its end. Written: a field
//! quoted only when it holds a comma, a quote, a CR or an LF, a quote doubled inside, every line
//! ended by LF. So the same rows are the same bytes.

/// One line of a file as read: where it started, and its fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    /// The line of the file it starts on, from 1.
    pub at: usize,
    pub fields: Vec<String>,
}

/// Every record in `text`, or the line and why it doesn't read.
pub fn read(text: &str) -> Result<Vec<Line>, String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut out = Vec::new();
    let mut chars = text.chars().peekable();
    let mut line = 1;
    while chars.peek().is_some() {
        let at = line;
        let mut fields = Vec::new();
        loop {
            let mut field = String::new();
            if chars.peek() == Some(&'"') {
                chars.next();
                loop {
                    match chars.next() {
                        None => return Err(format!("line {at}: a quote opened and never closed")),
                        Some('"') if chars.peek() == Some(&'"') => {
                            chars.next();
                            field.push('"');
                        }
                        Some('"') => break,
                        Some('\r') if chars.peek() == Some(&'\n') => {}
                        Some(c) => {
                            if c == '\n' {
                                line += 1;
                            }
                            field.push(c);
                        }
                    }
                }
                match chars.peek() {
                    None | Some(',') | Some('\n') | Some('\r') => {}
                    Some(_) => {
                        return Err(format!(
                            "line {line}: something after a closing quote, before the comma"
                        ));
                    }
                }
            } else {
                while let Some(&c) = chars.peek() {
                    if matches!(c, ',' | '\n' | '\r') {
                        break;
                    }
                    if c == '"' {
                        return Err(format!("line {line}: a quote inside a field that isn't quoted"));
                    }
                    field.push(c);
                    chars.next();
                }
            }
            fields.push(field);
            match chars.next() {
                Some(',') => continue,
                Some('\r') => {
                    if chars.peek() == Some(&'\n') {
                        chars.next();
                    }
                    line += 1;
                    break;
                }
                Some('\n') => {
                    line += 1;
                    break;
                }
                None => break,
                Some(_) => unreachable!("a field stops only at a comma or a line's end"),
            }
        }
        out.push(Line { at, fields });
    }
    Ok(out)
}

/// One field, quoted if it has to be.
pub fn field(s: &str, out: &mut String) {
    if s.contains([',', '"', '\r', '\n']) {
        out.push('"');
        for c in s.chars() {
            if c == '"' {
                out.push('"');
            }
            out.push(c);
        }
        out.push('"');
    } else {
        out.push_str(s);
    }
}

/// One line of fields, ended by LF.
pub fn line<S: AsRef<str>>(fields: &[S], out: &mut String) {
    for (i, f) in fields.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        field(f.as_ref(), out);
    }
    out.push('\n');
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoted_notes_and_crlf() {
        let t = "id,note\r\nab,\"two\r\nlines, \"\"quoted\"\"\"\r\ncd,\n";
        let l = read(t).unwrap();
        assert_eq!(l.len(), 3);
        assert_eq!(l[1].fields, ["ab", "two\nlines, \"quoted\""]);
        assert_eq!(l[2].at, 4);
        assert_eq!(l[2].fields, ["cd", ""]);
        let mut out = String::new();
        for x in &l {
            line(&x.fields, &mut out);
        }
        assert_eq!(out, "id,note\nab,\"two\nlines, \"\"quoted\"\"\"\ncd,\n");
    }

    #[test]
    fn refusals_say_the_line() {
        assert!(read("a\n\"b\n").unwrap_err().starts_with("line 2"));
        assert!(read("a\nb\"c\n").unwrap_err().starts_with("line 2"));
        assert!(read("a\n\"b\"c\n").unwrap_err().starts_with("line 2"));
    }

    #[test]
    fn no_last_newline() {
        assert_eq!(read("a,b").unwrap()[0].fields, ["a", "b"]);
    }
}
