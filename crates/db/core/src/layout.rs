//! A layout: how a record and a list of records look, as structure, never pixels
//! (`docs/files.md`, "A layout"). Sections, rows of cells on a grid of twelve, labels, emphasis;
//! line items as a block. Drawn to any width: here as plain text, for the command line; the panel
//! draws the same structure with the skin's colours and type.

use serde::Deserialize;

use crate::schema::{Schema, Type};
use crate::text::quote;
use crate::view::Sort;

/// The grid a row is laid on.
pub const GRID: u8 = 12;
/// Below this many characters a row's cells stack, in order.
pub const NARROW: usize = 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Label {
    Above,
    Beside,
    None,
}

/// What a cell's value is, which the skin dresses: the record's name, a field, or something
/// that stays back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Emphasis {
    Title,
    Normal,
    Quiet,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Left,
    Right,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cell {
    pub field: String,
    /// Of twelve.
    pub span: u8,
    pub label: Label,
    /// The label's words, when not the field's name.
    pub caption: Option<String>,
    pub emphasis: Emphasis,
    pub align: Align,
    /// A note's lines shown.
    pub lines: Option<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Column {
    pub field: String,
    /// In characters.
    pub width: u16,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Items {
    pub table: String,
    pub columns: Vec<Column>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    pub heading: Option<String>,
    pub rows: Vec<Vec<Cell>>,
    pub items: Option<Items>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    pub columns: Vec<Column>,
    pub sort: Vec<Sort>,
    pub sections: Vec<Section>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Raw {
    list: RawList,
    #[serde(default)]
    section: Vec<RawSection>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawList {
    columns: Vec<RawColumn>,
    #[serde(default)]
    sort: Vec<RawSort>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawSort {
    field: String,
    #[serde(default)]
    down: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawColumn {
    field: String,
    width: u16,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawSection {
    heading: Option<String>,
    #[serde(default)]
    rows: Vec<Vec<RawCell>>,
    items: Option<RawItems>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawItems {
    table: String,
    columns: Vec<RawColumn>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawCell {
    field: String,
    span: u8,
    label: Option<String>,
    caption: Option<String>,
    emphasis: Option<String>,
    align: Option<String>,
    lines: Option<u8>,
}

fn columns(raw: Vec<RawColumn>) -> Vec<Column> {
    raw.into_iter().map(|c| Column { field: c.field, width: c.width }).collect()
}

impl Layout {
    pub fn parse(text: &str) -> Result<Layout, String> {
        let r: Raw = toml::from_str(text).map_err(|e| e.message().to_string())?;
        let mut sections = Vec::new();
        for s in r.section {
            let mut rows = Vec::new();
            for row in s.rows {
                let mut cells = Vec::new();
                for c in row {
                    let label = match c.label.as_deref() {
                        None | Some("above") => Label::Above,
                        Some("beside") => Label::Beside,
                        Some("none") => Label::None,
                        Some(o) => {
                            return Err(format!("{}: a label is above, beside or none, not {o:?}", c.field));
                        }
                    };
                    let emphasis = match c.emphasis.as_deref() {
                        None | Some("normal") => Emphasis::Normal,
                        Some("title") => Emphasis::Title,
                        Some("quiet") => Emphasis::Quiet,
                        Some(o) => {
                            return Err(format!(
                                "{}: emphasis is title, normal or quiet, not {o:?}",
                                c.field
                            ));
                        }
                    };
                    let align = match c.align.as_deref() {
                        None | Some("left") => Align::Left,
                        Some("right") => Align::Right,
                        Some(o) => return Err(format!("{}: align is left or right, not {o:?}", c.field)),
                    };
                    cells.push(Cell {
                        field: c.field,
                        span: c.span,
                        label,
                        caption: c.caption,
                        emphasis,
                        align,
                        lines: c.lines,
                    });
                }
                rows.push(cells);
            }
            let items = s.items.map(|i| Items { table: i.table, columns: columns(i.columns) });
            sections.push(Section { heading: s.heading, rows, items });
        }
        Ok(Layout {
            columns: columns(r.list.columns),
            sort: r.list.sort.into_iter().map(|s| Sort { field: s.field, down: s.down }).collect(),
            sections,
        })
    }

    pub fn write(&self) -> String {
        let col = |c: &Column| format!("{{ field = {}, width = {} }}", quote(&c.field), c.width);
        let mut o = String::from("[list]\ncolumns = [\n");
        for c in &self.columns {
            o.push_str(&format!("  {},\n", col(c)));
        }
        o.push_str("]\n");
        if !self.sort.is_empty() {
            let s: Vec<String> = self
                .sort
                .iter()
                .map(|s| {
                    if s.down {
                        format!("{{ field = {}, down = true }}", quote(&s.field))
                    } else {
                        format!("{{ field = {} }}", quote(&s.field))
                    }
                })
                .collect();
            o.push_str(&format!("sort = [{}]\n", s.join(", ")));
        }
        for s in &self.sections {
            o.push_str("\n[[section]]\n");
            if let Some(h) = &s.heading {
                o.push_str(&format!("heading = {}\n", quote(h)));
            }
            if !s.rows.is_empty() {
                o.push_str("rows = [\n");
                for row in &s.rows {
                    let cells: Vec<String> = row.iter().map(cell_toml).collect();
                    o.push_str(&format!("  [{}],\n", cells.join(", ")));
                }
                o.push_str("]\n");
            }
            if let Some(i) = &s.items {
                let cs: Vec<String> = i.columns.iter().map(col).collect();
                o.push_str(&format!(
                    "items = {{ table = {}, columns = [{}] }}\n",
                    quote(&i.table),
                    cs.join(", ")
                ));
            }
        }
        o
    }

    /// Every way it doesn't fit `schema`, and the line items' tables by `items`.
    pub fn check(&self, schema: &Schema, items: impl Fn(&str) -> Option<Schema>, table: &str) -> Vec<String> {
        let mut bad = Vec::new();
        let col_ok = |c: &Column, s: &Schema, t: &str, bad: &mut Vec<String>| {
            if s.field(&c.field).is_none() {
                bad.push(format!("a column of {t}: there's no field {}", c.field));
            }
            if c.width == 0 || c.width > 200 {
                bad.push(format!("the column {}: a width is 1 to 200 characters", c.field));
            }
        };
        for c in &self.columns {
            col_ok(c, schema, table, &mut bad);
        }
        for s in &self.sort {
            if schema.field(&s.field).is_none() {
                bad.push(format!("the list's sort: there's no field {}", s.field));
            }
        }
        let mut seen: Vec<&str> = Vec::new();
        for (si, s) in self.sections.iter().enumerate() {
            for row in &s.rows {
                let mut sum = 0u32;
                for c in row {
                    match schema.field(&c.field) {
                        None => bad.push(format!("section {}: there's no field {}", si + 1, c.field)),
                        Some(f) => {
                            if c.lines.is_some() && f.ty != Type::Note {
                                bad.push(format!("{}: lines are for a note", c.field));
                            }
                        }
                    }
                    if seen.contains(&c.field.as_str()) {
                        bad.push(format!("{} is in the record twice", c.field));
                    }
                    seen.push(&c.field);
                    if c.span == 0 || c.span > GRID {
                        bad.push(format!("{}: a span is 1 to {GRID}", c.field));
                    }
                    if c.lines == Some(0) {
                        bad.push(format!("{}: a note shows at least one line", c.field));
                    }
                    sum += c.span as u32;
                }
                if sum > GRID as u32 {
                    bad.push(format!(
                        "section {}: a row's spans come to {sum}, past the grid's {GRID}",
                        si + 1
                    ));
                }
            }
            if let Some(i) = &s.items {
                match items(&i.table) {
                    None => bad.push(format!("section {}: {} aren't line items of {table}", si + 1, i.table)),
                    Some(is) => {
                        for c in &i.columns {
                            col_ok(c, &is, &i.table, &mut bad);
                        }
                    }
                }
            }
        }
        bad
    }

    /// A layout to work with on the first day, from the schema alone: the title first, large;
    /// the rest two to a row; notes a row each; each table of line items a block below.
    pub fn default_for(schema: &Schema, items: &[(String, Schema)]) -> Layout {
        let mut columns = Vec::new();
        let title = schema.title.clone();
        if let Some(t) = &title {
            columns.push(Column { field: t.clone(), width: width(&schema.field(t).unwrap().ty) });
        }
        for f in &schema.fields {
            if columns.len() >= 5 {
                break;
            }
            if Some(&f.name) != title.as_ref() && f.ty != Type::Note {
                columns.push(Column { field: f.name.clone(), width: width(&f.ty) });
            }
        }
        let sort = title.iter().map(|t| Sort { field: t.clone(), down: false }).collect();
        let cell = |f: &str, span, emphasis, lines| Cell {
            field: f.into(),
            span,
            label: Label::Above,
            caption: None,
            emphasis,
            align: Align::Left,
            lines,
        };
        let mut rows = Vec::new();
        if let Some(t) = &title {
            rows.push(vec![cell(t, 12, Emphasis::Title, None)]);
        }
        let mut pair: Vec<Cell> = Vec::new();
        for f in &schema.fields {
            if Some(&f.name) == title.as_ref() {
                continue;
            }
            if f.ty == Type::Note {
                if !pair.is_empty() {
                    rows.push(std::mem::take(&mut pair));
                }
                rows.push(vec![cell(&f.name, 12, Emphasis::Normal, Some(4))]);
                continue;
            }
            let quiet = matches!(f.ty, Type::Reference { items: true, .. });
            pair.push(cell(&f.name, 6, if quiet { Emphasis::Quiet } else { Emphasis::Normal }, None));
            if pair.len() == 2 {
                rows.push(std::mem::take(&mut pair));
            }
        }
        if !pair.is_empty() {
            rows.push(pair);
        }
        let mut sections = vec![Section { heading: None, rows, items: None }];
        for (name, s) in items {
            let back = s.items_of().map(|(f, _)| f.name.clone());
            let cols = s
                .fields
                .iter()
                .filter(|f| Some(&f.name) != back.as_ref())
                .map(|f| Column { field: f.name.clone(), width: width(&f.ty) })
                .collect();
            sections.push(Section {
                heading: Some(heading(name)),
                rows: Vec::new(),
                items: Some(Items { table: name.clone(), columns: cols }),
            });
        }
        Layout { columns, sort, sections }
    }
}

fn cell_toml(c: &Cell) -> String {
    let mut p = vec![format!("field = {}", quote(&c.field)), format!("span = {}", c.span)];
    match c.label {
        Label::Above => {}
        Label::Beside => p.push("label = \"beside\"".into()),
        Label::None => p.push("label = \"none\"".into()),
    }
    if let Some(x) = &c.caption {
        p.push(format!("caption = {}", quote(x)));
    }
    match c.emphasis {
        Emphasis::Normal => {}
        Emphasis::Title => p.push("emphasis = \"title\"".into()),
        Emphasis::Quiet => p.push("emphasis = \"quiet\"".into()),
    }
    if c.align == Align::Right {
        p.push("align = \"right\"".into());
    }
    if let Some(l) = c.lines {
        p.push(format!("lines = {l}"));
    }
    format!("{{ {} }}", p.join(", "))
}

/// A column's width for a type, in characters.
fn width(ty: &Type) -> u16 {
    match ty {
        Type::Text | Type::Note => 24,
        Type::Integer => 8,
        Type::Decimal { .. } => 12,
        Type::Date => 10,
        Type::YesNo => 3,
        Type::Choice(c) => c.iter().map(|x| x.chars().count()).max().unwrap_or(4).clamp(4, 24) as u16,
        Type::Reference { .. } => 20,
    }
}

/// `phones` as a heading: `Phones`.
pub fn heading(name: &str) -> String {
    let s = name.replace('_', " ");
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().chain(c).collect(),
        None => s,
    }
}

/// A block's rows of line items, each a row of values as shown, by the block's table and columns.
pub type ItemRows<'a> = &'a dyn Fn(&str, &[Column]) -> Vec<Vec<String>>;

/// A record laid out as plain text, ASCII, `width` characters wide
/// (`../dexter-family/STYLE.md`, "In a terminal"). `value` gives a field's value as it's shown,
/// and `items` a block's rows.
pub fn draw(layout: &Layout, width: usize, value: &dyn Fn(&str) -> String, items: ItemRows) -> String {
    let mut out = String::new();
    let narrow = width < NARROW;
    for s in &layout.sections {
        if let Some(h) = &s.heading {
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(h);
            out.push('\n');
            out.push_str(&"-".repeat(h.chars().count().min(width)));
            out.push('\n');
        }
        for row in &s.rows {
            let cells: Vec<(&Cell, usize)> = if narrow {
                row.iter().map(|c| (c, width)).collect()
            } else {
                row.iter().map(|c| (c, width * c.span as usize / GRID as usize)).collect()
            };
            let blocks: Vec<(usize, Vec<String>)> =
                cells.iter().map(|(c, w)| (*w, cell_lines(c, *w, value))).collect();
            if narrow {
                for (_, b) in &blocks {
                    for l in b {
                        out.push_str(l.trim_end());
                        out.push('\n');
                    }
                }
            } else {
                let tall = blocks.iter().map(|(_, b)| b.len()).max().unwrap_or(0);
                for i in 0..tall {
                    let mut line = String::new();
                    for (w, b) in &blocks {
                        line.push_str(&pad(b.get(i).map(String::as_str).unwrap_or(""), *w));
                    }
                    out.push_str(line.trim_end());
                    out.push('\n');
                }
            }
        }
        if let Some(i) = &s.items {
            let rows = items(&i.table, &i.columns);
            let fit = |w: u16| (w as usize).min(width.saturating_sub(1)).max(1);
            let mut head = String::new();
            for c in &i.columns {
                head.push_str(&pad(&heading(&c.field), fit(c.width) + 1));
            }
            out.push_str(head.trim_end());
            out.push('\n');
            if rows.is_empty() {
                out.push_str("(none)\n");
            }
            for r in rows {
                let mut line = String::new();
                for (c, v) in i.columns.iter().zip(&r) {
                    line.push_str(&pad(&cut(&first_line(v), fit(c.width)), fit(c.width) + 1));
                }
                out.push_str(line.trim_end());
                out.push('\n');
            }
        }
    }
    out
}

fn cell_lines(c: &Cell, w: usize, value: &dyn Fn(&str) -> String) -> Vec<String> {
    let inner = w.saturating_sub(1).max(1);
    let label = c.caption.clone().unwrap_or_else(|| heading(&c.field));
    let v = value(&c.field);
    let mut lines: Vec<String> = Vec::new();
    let mut body: Vec<String> = if c.lines.is_some() || v.contains('\n') {
        let mut b: Vec<String> = v.lines().flat_map(|l| wrap(l, inner)).collect();
        if let Some(n) = c.lines {
            b.truncate(n as usize);
        }
        b
    } else {
        vec![cut(&v, inner)]
    };
    if body.is_empty() {
        body.push(String::new());
    }
    if c.emphasis == Emphasis::Title {
        body = body.into_iter().map(|l| l.to_uppercase()).collect();
    }
    match c.label {
        Label::Above => {
            lines.push(cut(&label, inner));
            lines.extend(body);
        }
        Label::Beside => {
            let first = format!("{label}: {}", body[0]);
            lines.push(cut(&first, inner));
            lines.extend(body.into_iter().skip(1));
        }
        Label::None => lines.extend(body),
    }
    if c.align == Align::Right {
        lines = lines.into_iter().map(|l| format!("{l:>inner$}")).collect();
    }
    lines
}

fn first_line(s: &str) -> String {
    s.lines().next().unwrap_or("").to_string()
}

fn pad(s: &str, w: usize) -> String {
    let n = s.chars().count();
    if n >= w { s.chars().take(w).collect() } else { format!("{s}{}", " ".repeat(w - n)) }
}

/// Cut to `w` characters, the last one `~` when something was left out.
fn cut(s: &str, w: usize) -> String {
    if s.chars().count() <= w {
        return s.into();
    }
    let mut o: String = s.chars().take(w.saturating_sub(1)).collect();
    o.push('~');
    o
}

fn wrap(s: &str, w: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut line = String::new();
    for word in s.split_whitespace() {
        if !line.is_empty() && line.chars().count() + 1 + word.chars().count() > w {
            out.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(word);
        while line.chars().count() > w {
            let head: String = line.chars().take(w).collect();
            line = line.chars().skip(w).collect();
            out.push(head);
        }
    }
    if !line.is_empty() || out.is_empty() {
        out.push(line);
    }
    out
}
