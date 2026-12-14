//! A field's value: read from what a person typed or a file held, checked against its type, and
//! written one way (`docs/files.md`, "Values"). Empty is always none.

use std::str::FromStr;

use rust_decimal::Decimal;

use crate::id::Id;
use crate::schema::Type;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    /// Text, a note or a choice, as kept.
    Text(String),
    Integer(i64),
    /// Held with exactly its field's places.
    Decimal(Decimal),
    Date {
        y: u16,
        m: u8,
        d: u8,
    },
    YesNo(bool),
    Ref(Id),
}

impl Value {
    /// What `s` is as a value of `ty`: none when empty, or why it isn't one. Lenient as a person
    /// types (`Yes`, `actor` for `Actor`, a decimal short of its places); [`Value::text`] is then
    /// the one way it's kept.
    pub fn parse(ty: &Type, s: &str) -> Result<Option<Value>, String> {
        let t = match ty {
            Type::Note => s.replace("\r\n", "\n").replace('\r', "\n").trim_end().to_string(),
            _ => s.trim().to_string(),
        };
        if t.is_empty() {
            return Ok(None);
        }
        let v = match ty {
            Type::Text => {
                if t.contains(['\n', '\r']) {
                    return Err("a line break: this field is text, one line; a note keeps lines".into());
                }
                Value::Text(t)
            }
            Type::Note => Value::Text(t),
            Type::Integer => {
                Value::Integer(t.parse::<i64>().map_err(|_| format!("{t:?} isn't a whole number"))?)
            }
            Type::Decimal { places } => Value::Decimal(decimal(&t, *places)?),
            Type::Date => date(&t)?,
            Type::YesNo => Value::YesNo(match t.to_lowercase().as_str() {
                "yes" | "y" | "true" => true,
                "no" | "n" | "false" => false,
                _ => return Err(format!("{t:?} isn't yes or no")),
            }),
            Type::Choice(c) => match c.iter().find(|x| x.to_lowercase() == t.to_lowercase()) {
                Some(x) => Value::Text(x.clone()),
                None => return Err(format!("{t:?} isn't one of the choices: {}", c.join(", "))),
            },
            Type::Reference { .. } => Value::Ref(Id::parse(&t)?),
        };
        Ok(Some(v))
    }

    /// The one way it's written.
    pub fn text(&self) -> String {
        match self {
            Value::Text(s) => s.clone(),
            Value::Integer(n) => n.to_string(),
            Value::Decimal(d) => d.to_string(),
            Value::Date { y, m, d } => format!("{y:04}-{m:02}-{d:02}"),
            Value::YesNo(b) => if *b { "yes" } else { "no" }.into(),
            Value::Ref(id) => id.to_string(),
        }
    }
}

/// A decimal kept to exactly `places`, and in 64 bits once scaled, for the engine.
fn decimal(t: &str, places: u32) -> Result<Decimal, String> {
    if t.contains(',') {
        return Err(format!("{t:?}: no commas in a number; 1250.50, not 1,250.50"));
    }
    if t.contains(['e', 'E']) {
        return Err(format!("{t:?}: written out in full, please, not with an exponent"));
    }
    let mut d = Decimal::from_str(t).map_err(|_| format!("{t:?} isn't a number"))?;
    if d.scale() > places {
        let r = d.round_dp(places);
        if r != d {
            return Err(format!("{t:?} has more than {places} places"));
        }
        d = r;
    }
    d.rescale(places);
    if d.scale() != places {
        return Err(format!("{t:?} is too big"));
    }
    if scaled(&d).is_none() {
        return Err(format!("{t:?} is too big for {places} places"));
    }
    if d.is_zero() {
        d.set_sign_positive(true);
    }
    Ok(d)
}

/// A decimal as a whole number of its smallest part, as the engine holds it.
pub fn scaled(d: &Decimal) -> Option<i64> {
    i64::try_from(d.mantissa()).ok()
}

/// A decimal back from the engine's whole number.
pub fn unscaled(n: i64, places: u32) -> Decimal {
    Decimal::new(n, places)
}

fn date(t: &str) -> Result<Value, String> {
    let bad = || format!("{t:?} isn't a date: year, month, day, as 2026-11-28");
    let p: Vec<&str> = t.split('-').collect();
    if p.len() != 3
        || p[0].len() != 4
        || p[1].is_empty()
        || p[1].len() > 2
        || p[2].is_empty()
        || p[2].len() > 2
    {
        return Err(bad());
    }
    if !p.iter().all(|x| x.bytes().all(|b| b.is_ascii_digit())) {
        return Err(bad());
    }
    let (y, m, d): (u16, u8, u8) = (p[0].parse().unwrap(), p[1].parse().unwrap(), p[2].parse().unwrap());
    let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
    let days = match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return Err(format!("{t:?}: there's no month {m}")),
    };
    if d == 0 || d > days {
        return Err(format!("{t:?}: that month has {days} days"));
    }
    Ok(Value::Date { y, m, d })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kept(ty: &Type, s: &str) -> String {
        Value::parse(ty, s).unwrap().map(|v| v.text()).unwrap_or_default()
    }

    #[test]
    fn every_type_kept_one_way() {
        assert_eq!(kept(&Type::Text, "  Ada  "), "Ada");
        assert_eq!(kept(&Type::Note, "one\r\ntwo\n\n"), "one\ntwo");
        assert_eq!(kept(&Type::Integer, " 42 "), "42");
        assert_eq!(kept(&Type::Integer, "-0"), "0");
        let d2 = Type::Decimal { places: 2 };
        assert_eq!(kept(&d2, "1250"), "1250.00");
        assert_eq!(kept(&d2, "3.5"), "3.50");
        assert_eq!(kept(&d2, "3.500"), "3.50");
        assert_eq!(kept(&d2, "-0.00"), "0.00");
        assert_eq!(kept(&Type::Decimal { places: 0 }, "7"), "7");
        assert_eq!(kept(&Type::Date, "2028-2-29"), "2028-02-29");
        assert_eq!(kept(&Type::YesNo, "Y"), "yes");
        assert_eq!(kept(&Type::YesNo, "false"), "no");
        let c = Type::Choice(vec!["Actor".into(), "Crew".into()]);
        assert_eq!(kept(&c, "actor"), "Actor");
        let r = Type::Reference { table: "people".into(), items: false };
        assert_eq!(kept(&r, "ab23cd45"), "ab23cd45");
        assert_eq!(Value::parse(&Type::Integer, "   ").unwrap(), None);
    }

    #[test]
    fn every_type_refuses_what_it_isnt() {
        let no = |ty: &Type, s: &str| Value::parse(ty, s).unwrap_err();
        assert!(no(&Type::Text, "a\nb").contains("line break"));
        assert!(no(&Type::Integer, "4.5").contains("whole number"));
        assert!(no(&Type::Integer, "99999999999999999999").contains("whole number"));
        let d2 = Type::Decimal { places: 2 };
        assert!(no(&d2, "1.234").contains("more than 2 places"));
        assert!(no(&d2, "1,250.00").contains("commas"));
        assert!(no(&d2, "1e3").contains("exponent"));
        assert!(no(&d2, "abc").contains("isn't a number"));
        assert!(no(&d2, "999999999999999999").contains("too big"));
        assert!(no(&Type::Date, "2027-02-29").contains("28 days"));
        assert!(no(&Type::Date, "2027-13-01").contains("no month 13"));
        assert!(no(&Type::Date, "28/11/2026").contains("isn't a date"));
        assert!(no(&Type::YesNo, "maybe").contains("yes or no"));
        assert!(no(&Type::Choice(vec!["a".into()]), "b").contains("choices: a"));
        let r = Type::Reference { table: "people".into(), items: false };
        assert!(no(&r, "AB23CD45").contains("never in one"));
        assert!(no(&r, "ab").contains("isn't an id"));
    }

    #[test]
    fn decimals_scale_for_the_engine() {
        let Some(Value::Decimal(d)) = Value::parse(&Type::Decimal { places: 2 }, "12.34").unwrap() else {
            panic!()
        };
        assert_eq!(scaled(&d), Some(1234));
        assert_eq!(unscaled(1234, 2).to_string(), "12.34");
        assert_eq!(unscaled(-5, 2).to_string(), "-0.05");
    }
}
