//! An answer written out: CSV, JSON, Markdown, or a record a block (`vertical`), as trdsql's
//! writers do; and lined up in columns for a terminal.

use crate::csv;
use crate::engine::Answer;
use crate::schema::Type;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Csv,
    Json,
    Markdown,
    Vertical,
}

impl Format {
    pub fn parse(s: &str) -> Result<Format, String> {
        match s {
            "csv" => Ok(Format::Csv),
            "json" => Ok(Format::Json),
            "md" | "markdown" => Ok(Format::Markdown),
            "vertical" => Ok(Format::Vertical),
            _ => Err(format!("no format {s:?}; there's csv, json, md and vertical")),
        }
    }
}

pub fn write(a: &Answer, f: Format) -> String {
    match f {
        Format::Csv => {
            let mut o = String::new();
            csv::line(&a.columns, &mut o);
            for r in &a.rows {
                csv::line(r, &mut o);
            }
            o
        }
        Format::Json => json(a),
        Format::Markdown => markdown(a),
        Format::Vertical => vertical(a),
    }
}

/// An array of objects. Numbers are written as they're kept, so a decimal stays exact; yes or
/// no is `true` or `false`; empty is `null`.
fn json(a: &Answer) -> String {
    let q = |s: &str| serde_json::to_string(s).expect("a string");
    let mut o = String::from("[");
    for (n, r) in a.rows.iter().enumerate() {
        o.push_str(if n == 0 { "\n  {" } else { ",\n  {" });
        for (i, (c, v)) in a.columns.iter().zip(r).enumerate() {
            if i > 0 {
                o.push_str(", ");
            }
            let val = match a.types[i] {
                _ if v.is_empty() => "null".to_string(),
                Some(Type::Integer | Type::Decimal { .. }) => v.clone(),
                Some(Type::YesNo) => (v == "yes").to_string(),
                _ => q(v),
            };
            o.push_str(&format!("{}: {val}", q(c)));
        }
        o.push('}');
    }
    o.push_str(if a.rows.is_empty() { "]\n" } else { "\n]\n" });
    o
}

fn markdown(a: &Answer) -> String {
    let cell = |s: &str| s.replace('\\', "\\\\").replace('|', "\\|").replace('\n', "<br>");
    let mut o = format!("| {} |\n", a.columns.iter().map(|c| cell(c)).collect::<Vec<_>>().join(" | "));
    let rule: Vec<&str> = a
        .types
        .iter()
        .map(|t| if matches!(t, Some(Type::Integer | Type::Decimal { .. })) { "---:" } else { "---" })
        .collect();
    o.push_str(&format!("| {} |\n", rule.join(" | ")));
    for r in &a.rows {
        o.push_str(&format!("| {} |\n", r.iter().map(|v| cell(v)).collect::<Vec<_>>().join(" | ")));
    }
    o
}

fn vertical(a: &Answer) -> String {
    let w = a.columns.iter().map(|c| c.chars().count()).max().unwrap_or(0);
    let mut o = String::new();
    for (n, r) in a.rows.iter().enumerate() {
        o.push_str(&format!("-[ {} ]-\n", n + 1));
        for (c, v) in a.columns.iter().zip(r) {
            let mut lines = v.split('\n');
            o.push_str(&format!("{c:>w$} | {}\n", lines.next().unwrap_or("")));
            for l in lines {
                o.push_str(&format!("{:>w$} | {l}\n", ""));
            }
        }
    }
    o
}

/// Lined up for a terminal, ASCII rules, each column as wide as it needs up to `most`
/// characters; a note shows its first line. Numbers to the right.
pub fn columns(a: &Answer, most: usize) -> String {
    let first = |s: &str| {
        let l = s.split('\n').next().unwrap_or("");
        let l = if s.contains('\n') { format!("{l} ...") } else { l.to_string() };
        if l.chars().count() > most {
            let mut c: String = l.chars().take(most.saturating_sub(1)).collect();
            c.push('~');
            c
        } else {
            l
        }
    };
    let cells: Vec<Vec<String>> = a.rows.iter().map(|r| r.iter().map(|v| first(v)).collect()).collect();
    let mut w: Vec<usize> = a.columns.iter().map(|c| c.chars().count().min(most)).collect();
    for r in &cells {
        for (i, v) in r.iter().enumerate() {
            w[i] = w[i].max(v.chars().count());
        }
    }
    let right: Vec<bool> =
        a.types.iter().map(|t| matches!(t, Some(Type::Integer | Type::Decimal { .. }))).collect();
    let line = |vals: &[String]| {
        let mut o = String::new();
        for (i, v) in vals.iter().enumerate() {
            if i > 0 {
                o.push_str("  ");
            }
            let pad = w[i].saturating_sub(v.chars().count());
            if right[i] {
                o.push_str(&" ".repeat(pad));
                o.push_str(v);
            } else {
                o.push_str(v);
                o.push_str(&" ".repeat(pad));
            }
        }
        format!("{}\n", o.trim_end())
    };
    let heads: Vec<String> = a.columns.iter().map(|c| first(c)).collect();
    let mut o = line(&heads);
    o.push_str(&line(&w.iter().map(|n| "-".repeat(*n)).collect::<Vec<_>>()));
    for r in &cells {
        o.push_str(&line(r));
    }
    o
}
