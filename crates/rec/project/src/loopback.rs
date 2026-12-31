//! `loopback:`, as a project's `dexter.yaml` and Dexter's own settings have it: which cable is measured
//! at each start of JACK (Dexter's `docs/loopback.md`).

use serde::Deserialize;

/// The loopback measured at each start of JACK (`docs/loopback.md`).
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum Loopback {
    /// The first physical output into the first physical input.
    #[default]
    FirstPorts,
    Off,
    Ports {
        out: String,
        input: String,
    },
}

/// `loopback:` as written, in `engine.yaml`, a project's `dexter.yaml` or a rig.
#[derive(Deserialize)]
#[serde(untagged)]
pub enum RawLoopback {
    /// `off` (YAML 1.1 reads a bare `off` as false).
    Flag(bool),
    Word(String),
    Ports(RawPorts),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RawPorts {
    out: String,
    #[serde(rename = "in")]
    input: String,
}

impl RawLoopback {
    /// The setting: `off`, `first` (the first output into the first input), or the two ports.
    pub fn parse(self) -> Result<Loopback, String> {
        match self {
            RawLoopback::Flag(false) => Ok(Loopback::Off),
            RawLoopback::Word(w) if w == "off" => Ok(Loopback::Off),
            RawLoopback::Word(w) if w == "first" => Ok(Loopback::FirstPorts),
            RawLoopback::Ports(r) if !r.out.trim().is_empty() && !r.input.trim().is_empty() => {
                Ok(Loopback::Ports { out: r.out.trim().into(), input: r.input.trim().into() })
            }
            _ => Err("loopback must be off, first, or {out: PORT, in: PORT}".into()),
        }
    }
}

impl Loopback {
    /// As YAML reads it back: `off`, `first`, or `{out: …, in: …}` (ports as JSON strings).
    pub fn yaml(&self) -> String {
        let q = |s: &str| {
            let mut o = String::from("\"");
            for c in s.chars() {
                match c {
                    '"' | '\\' => {
                        o.push('\\');
                        o.push(c);
                    }
                    c if c.is_control() => o.push_str(&format!("\\u{:04x}", c as u32)),
                    c => o.push(c),
                }
            }
            o.push('"');
            o
        };
        match self {
            Loopback::Off => "off".into(),
            Loopback::FirstPorts => "first".into(),
            Loopback::Ports { out, input } => format!("{{out: {}, in: {}}}", q(out), q(input)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_back_as_written() {
        let ports = Loopback::Ports { out: "a:\"x\" 1".into(), input: "system:capture_2".into() };
        for l in [Loopback::Off, Loopback::FirstPorts, ports] {
            let raw: RawLoopback = serde_saphyr::from_str(&l.yaml()).unwrap();
            assert_eq!(raw.parse().unwrap(), l, "{}", l.yaml());
        }
        let raw: RawLoopback = serde_saphyr::from_str("sometimes").unwrap();
        assert!(raw.parse().unwrap_err().starts_with("loopback must be off"));
    }
}
