//! The script language. One step per line; `#` starts a comment.
//!
//! ```text
//! connect a              open connection a (the engine's hello is then its first line)
//! a => {"op":"state"}    send a line on a
//! a <= PATTERN           read a line on a and match it against PATTERN
//! a <== JSON             read a line on a; it must equal JSON exactly
//! a <~ PATTERN           read lines on a until one matches PATTERN (past pushes)
//! a eof                  a must be closed by the engine
//! close a                close a
//! sleep 300              wait 300 ms
//! ```
//!
//! `{client}` anywhere in a step is the name of the engine's JACK client, whose ports its mixes' are:
//! `dexter`, unless whoever runs the script says another ([`parse_for`]).
//!
//! A PATTERN is JSON in which an object matches any object that has at least its keys (with
//! matching values), numbers match by value (`-120` matches `-120.0`), and these strings match
//! a kind of value:
//!
//! | pattern     | matches                                           |
//! | ----------- | ------------------------------------------------- |
//! | `"$any"`    | anything                                          |
//! | `"$absent"` | the key is missing (in an object only)            |
//! | `"$int"`    | an integer                                        |
//! | `"$pos"`    | an integer above zero                             |
//! | `"$number"` | a number                                          |
//! | `"$string"` | a string                                          |
//! | `"$bool"`   | true or false                                     |
//! | `"$list"`   | an array                                          |
//! | `"$empty"`  | an empty array                                    |
//! | `"$$x"`     | the string `"$x"`                                 |
//!
//! | `"$starts x"` | a string that starts with `x`                   |
//!
//! An object pattern matched against an array (or null) takes an array's length (`"$len"`), a
//! pattern for each item (`"$each"`), and patterns by index: `{"$len": 32, "2": {"Armed": true}}`.
//! An array pattern must match element by element.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, ErrorKind, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::thread;
use std::time::Duration;

use rec_protocol::by_name;
use serde_json::Value;

/// How long a response may take: the deck server's call timeout.
const TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Debug, PartialEq)]
pub enum Step {
    Connect(String),
    Send(String, String),
    Expect(String, Value),
    ExpectExact(String, Value),
    ExpectSoon(String, Value),
    Eof(String),
    Close(String),
    Sleep(u64),
}

/// A step and the script line it came from.
#[derive(Debug)]
pub struct Line {
    pub no: usize,
    pub step: Step,
}

/// The client's name in a script, unless another's said: Dexter's.
pub const CLIENT: &str = "dexter";

/// Parses a script, for an engine whose client is [`CLIENT`]. The error is "LINE: message".
pub fn parse(text: &str) -> Result<Vec<Line>, String> {
    parse_for(text, CLIENT)
}

/// Parses a script for an engine whose client is `client`, a plain name (no quotes or spaces).
pub fn parse_for(text: &str, client: &str) -> Result<Vec<Line>, String> {
    let mut steps = Vec::new();
    for (i, raw) in text.lines().enumerate() {
        let no = i + 1;
        let line = strip_comment(raw).trim().replace("{client}", client);
        let line = line.as_str();
        if line.is_empty() {
            continue;
        }
        let err = |m: &str| format!("{no}: {m}: {line}");
        let (word, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        let rest = rest.trim();
        let json = |s: &str| serde_json::from_str::<Value>(s).map_err(|e| err(&format!("bad JSON ({e})")));
        let step = match word {
            "connect" if !rest.is_empty() => Step::Connect(rest.into()),
            "close" if !rest.is_empty() => Step::Close(rest.into()),
            "sleep" => Step::Sleep(rest.parse().map_err(|_| err("sleep wants milliseconds"))?),
            name => {
                let (op, arg) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
                let arg = arg.trim();
                match op {
                    "=>" => {
                        json(arg)?; // check it, but send it as written
                        Step::Send(name.into(), arg.into())
                    }
                    "<=" => Step::Expect(name.into(), json(arg)?),
                    "<==" => Step::ExpectExact(name.into(), json(arg)?),
                    "<~" => Step::ExpectSoon(name.into(), json(arg)?),
                    "eof" if arg.is_empty() => Step::Eof(name.into()),
                    _ => return Err(err("not a step")),
                }
            }
        };
        steps.push(Line { no, step });
    }
    Ok(steps)
}

/// Cuts a `#` comment, but not a `#` inside a JSON string.
fn strip_comment(line: &str) -> &str {
    let mut in_str = false;
    let mut escaped = false;
    for (i, c) in line.char_indices() {
        match c {
            _ if escaped => escaped = false,
            '\\' if in_str => escaped = true,
            '"' => in_str = !in_str,
            '#' if !in_str => return &line[..i],
            _ => {}
        }
    }
    line
}

struct Conn {
    r: BufReader<UnixStream>,
    w: UnixStream,
}

/// Runs the steps against the engine at sock. Every line sent and received goes to transcript.
/// The error is "LINE: message".
pub fn run(steps: &[Line], sock: &Path, transcript: &mut Vec<String>) -> Result<(), String> {
    let mut conns: HashMap<String, Conn> = HashMap::new();
    for Line { no, step } in steps {
        let fail = |m: String| format!("{no}: {m}");
        match step {
            Step::Connect(name) => {
                let s = UnixStream::connect(sock).map_err(|e| fail(format!("{}: {e}", sock.display())))?;
                s.set_read_timeout(Some(TIMEOUT)).map_err(|e| fail(e.to_string()))?;
                let w = s.try_clone().map_err(|e| fail(e.to_string()))?;
                conns.insert(name.clone(), Conn { r: BufReader::new(s), w });
                transcript.push(format!("{name}+ connect"));
            }
            Step::Close(name) => {
                conns.remove(name).ok_or_else(|| fail(format!("no connection {name}")))?;
                transcript.push(format!("{name}- close"));
            }
            Step::Sleep(ms) => {
                thread::sleep(Duration::from_millis(*ms));
                transcript.push(format!(". sleep {ms}"));
            }
            Step::Send(name, line) => {
                let c = conn(&mut conns, name, *no)?;
                transcript.push(format!("{name}> {line}"));
                c.w.write_all(format!("{line}\n").as_bytes()).map_err(|e| fail(format!("send: {e}")))?;
            }
            Step::Expect(name, want) | Step::ExpectExact(name, want) => {
                let c = conn(&mut conns, name, *no)?;
                let got = read_line(c).map_err(fail)?;
                transcript.push(format!("{name}< {got}"));
                let v: Value =
                    serde_json::from_str(&got).map_err(|e| fail(format!("not JSON ({e}): {got}")))?;
                let exact = matches!(step, Step::ExpectExact(..));
                let result = if exact { equal("", want, &v) } else { matches("", want, &v) };
                result.map_err(|e| fail(format!("{e}\n      got: {got}")))?;
            }
            Step::ExpectSoon(name, want) => {
                let c = conn(&mut conns, name, *no)?;
                let start = std::time::Instant::now();
                loop {
                    if start.elapsed() > TIMEOUT {
                        return Err(fail(format!(
                            "no line matching {} within {} s",
                            by_name(want),
                            TIMEOUT.as_secs()
                        )));
                    }
                    let got = read_line(c)
                        .map_err(|e| fail(format!("{e}, before a line matching {}", by_name(want))))?;
                    transcript.push(format!("{name}< {got}"));
                    let v: Value =
                        serde_json::from_str(&got).map_err(|e| fail(format!("not JSON ({e}): {got}")))?;
                    if matches("", want, &v).is_ok() {
                        break;
                    }
                }
            }
            Step::Eof(name) => {
                let c = conn(&mut conns, name, *no)?;
                let mut line = String::new();
                match c.r.read_line(&mut line) {
                    Ok(0) => transcript.push(format!("{name}< eof")),
                    Ok(_) => {
                        return Err(fail(format!("wanted the engine to close, got: {}", line.trim_end())));
                    }
                    Err(e) if e.kind() == ErrorKind::ConnectionReset => {
                        transcript.push(format!("{name}< eof"))
                    }
                    Err(e) => return Err(fail(format!("wanted the engine to close: {e}"))),
                }
            }
        }
    }
    Ok(())
}

fn conn<'a>(conns: &'a mut HashMap<String, Conn>, name: &str, no: usize) -> Result<&'a mut Conn, String> {
    conns.get_mut(name).ok_or_else(|| format!("{no}: no connection {name}"))
}

fn read_line(c: &mut Conn) -> Result<String, String> {
    let mut line = String::new();
    match c.r.read_line(&mut line) {
        Ok(0) => Err("the engine closed the connection".into()),
        Ok(_) if !line.ends_with('\n') => Err(format!("no newline after: {line}")),
        Ok(_) => Ok(line.trim_end_matches('\n').to_string()),
        Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
            Err(format!("no response within {} s", TIMEOUT.as_secs()))
        }
        Err(e) => Err(e.to_string()),
    }
}

/// Matches got against a pattern (see the module's doc). The error says where they differ.
pub fn matches(at: &str, want: &Value, got: &Value) -> Result<(), String> {
    let here = || if at.is_empty() { "the response".to_string() } else { at.to_string() };
    let no = |what: &str| Err(format!("{}: wanted {what}, got {}", here(), by_name(got)));
    match want {
        Value::String(s) if s.starts_with("$$") => {
            if got.as_str() == Some(&s[1..]) {
                Ok(())
            } else {
                no(&format!("{:?}", &s[1..]))
            }
        }
        Value::String(s) if s.starts_with("$starts ") => {
            let prefix = &s["$starts ".len()..];
            if got.as_str().is_some_and(|g| g.starts_with(prefix)) { Ok(()) } else { no(s) }
        }
        Value::String(s) if s.starts_with('$') => {
            let ok = match s.as_str() {
                "$any" => true,
                "$int" => got.as_i64().is_some() || got.as_u64().is_some(),
                "$pos" => got.as_i64().is_some_and(|n| n > 0) || got.as_u64().is_some(),
                "$number" => got.is_number(),
                "$string" => got.is_string(),
                "$bool" => got.is_boolean(),
                "$list" => got.is_array(),
                "$empty" => got.as_array().is_some_and(Vec::is_empty),
                "$absent" => return Err(format!("{}: $absent only works for an object's key", here())),
                _ => return Err(format!("{}: unknown pattern {s}", here())),
            };
            if ok { Ok(()) } else { no(s) }
        }
        Value::Object(w) if got.is_array() => {
            let items: &[Value] = match got {
                Value::Array(a) => a,
                _ => return no("an array"),
            };
            if let Some(n) = w.get("$len")
                && n.as_u64() != Some(items.len() as u64)
            {
                return no(&format!("{n} items"));
            }
            for (k, wv) in w {
                match k.as_str() {
                    "$len" => {}
                    "$each" => {
                        for (i, v) in items.iter().enumerate() {
                            matches(&format!("{}[{i}]", here()), wv, v)?;
                        }
                    }
                    k => {
                        let Ok(i) = k.parse::<usize>() else {
                            return Err(format!("{}: {k:?} is not an index", here()));
                        };
                        let v = items.get(i).ok_or_else(|| format!("{}[{i}]: missing", here()))?;
                        matches(&format!("{}[{i}]", here()), wv, v)?;
                    }
                }
            }
            Ok(())
        }
        Value::Object(w) => {
            let Some(g) = got.as_object() else { return no("an object") };
            for (k, wv) in w {
                let at = if at.is_empty() { k.clone() } else { format!("{at}.{k}") };
                match (wv.as_str(), g.get(k)) {
                    (Some("$absent"), None) => {}
                    (Some("$absent"), Some(v)) => {
                        return Err(format!("{at}: wanted no such key, got {}", by_name(v)));
                    }
                    (_, None) => return Err(format!("{at}: missing")),
                    (_, Some(gv)) => matches(&at, wv, gv)?,
                }
            }
            Ok(())
        }
        Value::Array(w) => {
            let Some(g) = got.as_array() else { return no("an array") };
            if w.len() != g.len() {
                return no(&format!("{} items", w.len()));
            }
            for (i, (wv, gv)) in w.iter().zip(g).enumerate() {
                matches(&format!("{}[{i}]", here()), wv, gv)?;
            }
            Ok(())
        }
        _ => equal(at, want, got),
    }
}

/// Deep equality, with numbers compared by value.
pub fn equal(at: &str, want: &Value, got: &Value) -> Result<(), String> {
    let here = || if at.is_empty() { "the response".to_string() } else { at.to_string() };
    let same = match (want, got) {
        (Value::Number(a), Value::Number(b)) => a.as_f64() == b.as_f64(),
        (Value::Object(a), Value::Object(b)) => {
            if a.len() != b.len() || a.keys().any(|k| !b.contains_key(k)) {
                false
            } else {
                for (k, v) in a {
                    let at = if at.is_empty() { k.clone() } else { format!("{at}.{k}") };
                    equal(&at, v, &b[k])?;
                }
                true
            }
        }
        (Value::Array(a), Value::Array(b)) if a.len() == b.len() => {
            for (i, (x, y)) in a.iter().zip(b).enumerate() {
                equal(&format!("{}[{i}]", here()), x, y)?;
            }
            true
        }
        _ => want == got,
    };
    if same { Ok(()) } else { Err(format!("{}: wanted {}, got {}", here(), by_name(want), by_name(got))) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_steps() {
        let s = parse(
            "# a comment\nconnect a\na => {\"op\":\"x#y\"}  # sent\na <= {\"err\":\"$string\"}\na <== {}\na eof\nsleep 5\nclose a\na <~ {\"ok\":true}\n",
        )
        .unwrap();
        let steps: Vec<_> = s.into_iter().map(|l| (l.no, l.step)).collect();
        assert_eq!(
            steps,
            vec![
                (2, Step::Connect("a".into())),
                (3, Step::Send("a".into(), "{\"op\":\"x#y\"}".into())),
                (4, Step::Expect("a".into(), json!({"err": "$string"}))),
                (5, Step::ExpectExact("a".into(), json!({}))),
                (6, Step::Eof("a".into())),
                (7, Step::Sleep(5)),
                (8, Step::Close("a".into())),
                (9, Step::ExpectSoon("a".into(), json!({"ok": true}))),
            ]
        );
        assert!(parse("a => {bad").unwrap_err().starts_with("1: bad JSON"));
        assert!(parse("a <> {}").unwrap_err().starts_with("1: not a step"));
    }

    /// Whose ports a script expects: Dexter's, or the client's it's told.
    #[test]
    fn the_client_is_named() {
        let line = r#"a <= {"ports":["{client}:monitor_L"]}"#;
        let wants = |steps: Vec<Line>| match &steps[0].step {
            Step::Expect(_, v) => v["ports"][0].as_str().unwrap().to_string(),
            s => panic!("{s:?}"),
        };
        assert_eq!(wants(parse(line).unwrap()), "dexter:monitor_L");
        assert_eq!(wants(parse_for(line, "capstan").unwrap()), "capstan:monitor_L");
    }

    #[test]
    fn patterns() {
        let got = json!({"state": {"mode": 0, "position": 5, "marks": [], "tracks": [{"peak_db": -120.0}, {"peak_db": -3.5}]}});
        let ok = |p: Value| matches("", &p, &got).unwrap();
        let bad = |p: Value| matches("", &p, &got).unwrap_err();
        ok(json!({}));
        ok(json!({"state": {"mode": 0, "position": "$pos", "marks": "$empty"}}));
        ok(json!({"state": {"tracks": {"$len": 2, "$each": {"peak_db": "$number"}}}}));
        ok(json!({"state": {"tracks": [{"peak_db": -120}, {"peak_db": -3.5}]}}));
        ok(json!({"err": "$absent"}));
        ok(json!({"state": {"tracks": {"1": {"peak_db": -3.5}}, "marks": {"$len": 0}}}));
        matches("", &json!("$starts bad Arm: "), &json!("bad Arm: json")).unwrap();
        assert_eq!(bad(json!({"state": {"tracks": {"2": {}}}})), "state.tracks[2]: missing");
        assert_eq!(bad(json!({"state": {"mode": 1}})), "state.mode: wanted 1, got 0");
        assert_eq!(
            bad(json!({"state": {"tracks": {"$len": 3}}})),
            "state.tracks: wanted 3 items, got [{\"peak_db\":-120.0},{\"peak_db\":-3.5}]"
        );
        assert_eq!(bad(json!({"takes": "$list"})), "takes: missing");
        assert_eq!(
            bad(json!({"state": "$absent"})),
            "state: wanted no such key, got {\"marks\":[],\"mode\":0,\"position\":5,\"tracks\":[{\"peak_db\":-120.0},{\"peak_db\":-3.5}]}"
        );
        matches("", &json!("$$x"), &json!("$x")).unwrap();
    }

    #[test]
    fn exact() {
        equal("", &json!({"a": [1, -120]}), &json!({"a": [1.0, -120.0]})).unwrap();
        assert_eq!(
            equal("", &json!({}), &json!({"err": "x"})).unwrap_err(),
            "the response: wanted {}, got {\"err\":\"x\"}"
        );
        assert!(equal("", &json!([1]), &json!([1, 2])).is_err());
    }
}
