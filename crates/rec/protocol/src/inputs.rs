//! What each track records, in the words a strip says it (`docs/repatch.md`, "On the strips"),
//! and a Focusrite's inputs by number.

use serde::{Deserialize, Serialize};

/// One track's input as its strip says it ([`Control::Inputs`](crate::Control::Inputs)).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TrackInput {
    /// The track's number.
    pub track: u32,
    /// The first line: `← AD 16`, `← capture_3`, `no input`, `ch 3 off`, `← AD 1 +1`.
    pub from: String,
    /// The second line, or empty: `session` (patched, not as the engine started), `print` (a
    /// capture that records what the interface is playing, through a cable).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub under: String,
}

/// A port a track records, as a strip says it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PortSaid {
    pub words: String,
    /// Something comes from it: the line points back at it.
    pub arrow: bool,
    /// What's worth a second line, or empty.
    pub under: &'static str,
}

impl PortSaid {
    pub fn from(words: impl Into<String>) -> PortSaid {
        PortSaid { words: words.into(), arrow: true, under: "" }
    }
}

/// Track `track`'s strip: the ports it records, and whether that was patched this session.
pub fn track_input(track: u32, ports: &[PortSaid], session: bool) -> TrackInput {
    let from = match ports.first() {
        None => "no input".to_string(),
        Some(p) => {
            let arrow = if p.arrow { "← " } else { "" };
            let more = match ports.len() {
                1 => String::new(),
                n => format!(" +{}", n - 1),
            };
            format!("{arrow}{}{more}", p.words)
        }
    };
    let under = if session { "session" } else { ports.first().map_or("", |p| p.under) };
    TrackInput { track, from, under: under.to_string() }
}

/// A mix's name, short, as TALKBACK's dots say it: CR, A1…
pub fn short_mix(name: &str) -> String {
    let n = name.trim().to_uppercase();
    if n == "CONTROL ROOM" {
        return "CR".into();
    }
    if let Some(k) = n.strip_prefix("AUX").map(str::trim_start)
        && !k.is_empty()
        && k.bytes().all(|b| b.is_ascii_digit())
    {
        return format!("A{k}");
    }
    let words: Vec<&str> = n.split_whitespace().collect();
    match words.len() {
        0 | 1 => n.chars().take(3).collect(),
        _ => words.iter().filter_map(|w| w.chars().next()).take(3).collect(),
    }
}

/// **AD n** counts a Focusrite's A/D inputs in order, the analogue ones and then ADAT's, so the
/// S/PDIF pair that sits between them in the interface's own list keeps its names and takes no
/// number (Warren, 2026-12-03). The analogue ones come in pairs: an odd one out is the 18i20's
/// talkback mic (`Analogue 9`), which isn't counted. So AD 16 on an 18i20 with an OctoPre is
/// ADAT 8. `sources` are the interface's, by name.
pub mod ad {
    /// How many analogue and ADAT inputs there are.
    pub fn counts<'a>(sources: impl Iterator<Item = &'a str>) -> (usize, usize) {
        let (mut analogue, mut adat) = (0, 0);
        for s in sources {
            analogue += usize::from(s.starts_with("Analogue "));
            adat += usize::from(s.starts_with("ADAT "));
        }
        (analogue - analogue % 2, adat)
    }

    /// AD n by the interface's name for it.
    pub fn source((analogue, adat): (usize, usize), n: usize) -> Option<String> {
        match n {
            0 => None,
            _ if n <= analogue => Some(format!("Analogue {n}")),
            _ if n <= analogue + adat => Some(format!("ADAT {}", n - analogue)),
            _ => None,
        }
    }

    /// The AD number of the interface's name, if it has one.
    pub fn of((analogue, adat): (usize, usize), name: &str) -> Option<usize> {
        if let Some(k) = name.strip_prefix("Analogue ").and_then(|k| k.parse::<usize>().ok()) {
            return (1..=analogue).contains(&k).then_some(k);
        }
        let k = name.strip_prefix("ADAT ")?.parse::<usize>().ok()?;
        (1..=adat).contains(&k).then_some(analogue + k)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sources(analogue: usize) -> Vec<String> {
        let mut s = vec!["Off".to_string()];
        s.extend((1..=analogue).map(|n| format!("Analogue {n}")));
        s.extend(["S/PDIF 1".into(), "S/PDIF 2".into()]);
        s.extend((1..=8).map(|n| format!("ADAT {n}")));
        s.push("Mix A".into());
        s
    }

    /// AD counts the analogue inputs and then ADAT's, past the S/PDIF pair; the 18i20's
    /// talkback mic, its ninth analogue source, isn't one.
    #[test]
    fn ad_counts_past_the_spdif_pair() {
        let two = ad::counts(sources(2).iter().map(String::as_str));
        let named: Vec<_> = [1, 2, 3, 10, 11].map(|n| ad::source(two, n)).into();
        let want = [Some("Analogue 1"), Some("Analogue 2"), Some("ADAT 1"), Some("ADAT 8"), None];
        assert_eq!(named, want.map(|w| w.map(String::from)));
        let big = ad::counts(sources(9).iter().map(String::as_str));
        let named: Vec<_> = [0, 8, 9, 16, 17].map(|n| ad::source(big, n)).into();
        let want = [None, Some("Analogue 8"), Some("ADAT 1"), Some("ADAT 8"), None];
        assert_eq!(named, want.map(|w| w.map(String::from)));
        for name in ["Analogue 9", "S/PDIF 1", "Mix A", "ADAT 9"] {
            assert_eq!(ad::of(big, name), None, "{name}");
        }
        for n in 1..=16 {
            assert_eq!(ad::of(big, &ad::source(big, n).unwrap()), Some(n));
        }
    }

    #[test]
    fn a_strip_says_what_its_track_records() {
        let said = |ports: &[PortSaid], session| {
            let t = track_input(3, ports, session);
            (t.from, t.under)
        };
        let want = |from: &str, under: &str| (from.to_string(), under.to_string());
        let (a, b) = (PortSaid::from("AD 1"), PortSaid::from("AD 2"));
        let off = PortSaid { words: "ch 3 off".into(), arrow: false, under: "" };
        let print = PortSaid { words: "AUX 1 L".into(), arrow: true, under: "print" };
        assert_eq!(said(std::slice::from_ref(&a), false), want("← AD 1", ""));
        assert_eq!(said(&[a, b], true), want("← AD 1 +1", "session"));
        assert_eq!(said(&[], false), want("no input", ""));
        assert_eq!(said(&[], true), want("no input", "session"));
        assert_eq!(said(&[off], false), want("ch 3 off", ""));
        assert_eq!(said(std::slice::from_ref(&print), false), want("← AUX 1 L", "print"));
        assert_eq!(said(&[print], true), want("← AUX 1 L", "session"));
    }

    #[test]
    fn a_mix_is_named_short() {
        let named = ["CONTROL ROOM", "AUX 1", "aux12", "Cans", "Drum Fill", "MAIN"].map(short_mix);
        assert_eq!(named, ["CR", "A1", "A12", "CAN", "DF", "MAI"]);
    }
}
