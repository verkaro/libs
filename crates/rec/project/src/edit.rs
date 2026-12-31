//! Changing a project's `dexter.yaml`: measured latencies (`docs/latency.md`), and the settings
//! the page's PROJECT tab edits (`docs/utility.md`). Only the lines concerned change, so
//! comments and layout stay as the user left them. The edited text must load strictly, with exactly the new values,
//! before anything is touched; then the old file is kept under a name that's never reused, and
//! the new one is renamed into place.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use core_time::Local;

use crate::Error;
use crate::config::{CONFIG_NAME, FocusriteConfig, MixConfig, ModePeriod, Modes, SessionMode, load_config};

/// What to write: the JACK latencies, and offsets for some tracks (0-based index → frames).
#[derive(Clone, Debug, PartialEq)]
pub struct Latencies {
    pub input_latency: i64,
    pub output_latency: i64,
    pub offsets: Vec<(usize, i64)>,
}

/// Writes l into dir's dexter.yaml. Returns where the old file was kept.
pub fn write_latencies(dir: &Path, l: &Latencies) -> Result<PathBuf, Error> {
    rewrite(
        dir,
        |old| edit(old, l),
        |c| {
            c.jack.input_latency == l.input_latency
                && c.jack.output_latency == l.output_latency
                && l.offsets.iter().all(|&(t, o)| c.tracks.get(t).is_some_and(|tc| tc.offset == o))
        },
    )
}

/// Settings the page's PROJECT tab changes: each one given is written.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProjectSet {
    pub crossfade_ms: Option<f64>,
    pub buffer: Option<f64>,
    /// Left, right.
    pub monitor: Option<Vec<String>>,
    pub mix_db: Option<f64>,
    pub auto_input: Option<bool>,
    /// A Focusrite's `focusrite:` (`docs/monitor.md`).
    pub focusrite: Option<crate::FocusriteConfig>,
}

/// Writes s into dir's dexter.yaml. Returns where the old file was kept.
pub fn write_settings(dir: &Path, s: &ProjectSet) -> Result<PathBuf, Error> {
    rewrite(
        dir,
        |old| edit_settings(old, s),
        |c| {
            s.crossfade_ms.is_none_or(|v| c.crossfade_ms == v)
                && s.buffer.is_none_or(|v| c.buffer == v)
                && s.monitor.as_ref().is_none_or(|v| c.monitor == *v)
                && s.mix_db.is_none_or(|v| c.mix_db == v)
                && s.auto_input.is_none_or(|v| c.auto_input == v)
                && s.focusrite.is_none_or(|v| c.focusrite == v)
        },
    )
}

/// Writes a rig's interface and its modes' periods into dir's dexter.yaml (RIG's USE FOR: the
/// project runs on that interface from its next start of JACK): the `jack` section gets the
/// period of the mode the project is in, with its latencies when the rig has them measured, and
/// `modes:` both; and the rig's mixes and `focusrite:`, when it has them (`docs/monitor.md`).
/// Returns where the old file was kept.
pub fn write_interface(
    dir: &Path,
    interface: &str,
    modes: Modes,
    mixes: &[MixConfig],
    focusrite: FocusriteConfig,
) -> Result<PathBuf, Error> {
    let cfg = load_config(&dir.join(CONFIG_NAME))?;
    let now = modes.get(cfg.mode).unwrap_or(cfg.mode.default_period());
    rewrite(
        dir,
        |old| {
            let mut text = edit_period(old, now)?;
            if !mixes.is_empty() {
                let list = mixes.iter().map(|m| format!("  {}", m.yaml_item())).collect();
                text = edit_list(&text, "mixes", list, &MIXES_NOTE);
            }
            let mut lines: Vec<String> = text.lines().map(String::from).collect();
            set_top(&mut lines, "interface", &quoted(interface));
            set_top(&mut lines, "modes", &modes.yaml());
            if !focusrite.is_empty() {
                set_top(&mut lines, "focusrite", &focusrite.yaml());
            }
            Ok(rejoin(lines, old))
        },
        |c| {
            c.interface.as_deref() == Some(interface)
                && (c.jack.period, c.jack.periods) == (now.period, now.periods)
                && c.modes == modes
                && (mixes.is_empty() || c.mixes == mixes)
                && (focusrite.is_empty() || c.focusrite == focusrite)
        },
    )
}

/// The comment over a `mixes:` list added to a file.
const MIXES_NOTE: [&str; 3] = [
    "",
    "# The monitor mixes (docs/monitor.md): each a name and the two ports its tape return goes",
    "# to; control: true marks the control room's, which SOLO is heard in.",
];

/// Switches dir's dexter.yaml to mode `to`, running JACK at `target` (the page's MODE,
/// `docs/monitor.md`): the mode it was in keeps its period and latencies in `modes:`, and the
/// `jack` section gets target's (its latencies only when they're known: else they stay as they
/// were). Returns where the old file was kept.
pub fn write_mode(dir: &Path, to: SessionMode, target: ModePeriod) -> Result<PathBuf, Error> {
    let cfg = load_config(&dir.join(CONFIG_NAME))?;
    let mut modes = cfg.modes;
    modes.set(cfg.mode, cfg.mode_period(cfg.mode));
    modes.set(to, target);
    let latency = target.latency.unwrap_or((cfg.jack.input_latency, cfg.jack.output_latency));
    rewrite(
        dir,
        |old| {
            let text = edit_period(old, target)?;
            let mut lines: Vec<String> = text.lines().map(String::from).collect();
            set_top(&mut lines, "mode", to.name());
            set_top(&mut lines, "modes", &modes.yaml());
            Ok(rejoin(lines, old))
        },
        |c| {
            c.mode == to
                && (c.jack.period, c.jack.periods) == (target.period, target.periods)
                && (c.jack.input_latency, c.jack.output_latency) == latency
                && c.modes == modes
        },
    )
}

/// The text with JACK's period and periods, and its latencies when p has them.
fn edit_period(text: &str, p: ModePeriod) -> Result<String, String> {
    let mut lines: Vec<String> = text.lines().map(String::from).collect();
    let mut keys = vec![("period", p.period), ("periods", p.periods)];
    if let Some((i, o)) = p.latency {
        keys.extend([("input_latency", i), ("output_latency", o)]);
    }
    let j = lines.iter().position(|s| top_key(s) == Some("jack")).ok_or("no jack: section")?;
    for (key, v) in keys {
        if lines[j].contains('{') {
            lines[j] = set_in_flow(&lines[j], key, v)?;
        } else {
            set_in_block(&mut lines, j, key, v)?;
        }
    }
    Ok(rejoin(lines, text))
}

/// Lines back into text, ending as the old text did.
fn rejoin(lines: Vec<String>, old: &str) -> String {
    let mut out = lines.join("\n");
    if old.ends_with('\n') {
        out.push('\n');
    }
    out
}

/// Writes the track list into dir's dexter.yaml, as the page's TRACKS tab saves it: the list is
/// rewritten, one track a line; what's above and below it stays. Returns where the old file was
/// kept.
pub fn write_tracks(dir: &Path, tracks: &[crate::TrackConfig]) -> Result<PathBuf, Error> {
    rewrite(dir, |old| edit_tracks(old, tracks), |c| c.tracks == tracks)
}

/// The text with the track list replaced.
pub(crate) fn edit_tracks(text: &str, tracks: &[crate::TrackConfig]) -> Result<String, String> {
    let list: Vec<String> = tracks.iter().map(|t| format!("  {}", t.yaml_item())).collect();
    Ok(edit_list(text, "tracks", list, &[]))
}

/// Writes the monitor mixes into dir's dexter.yaml (the PROJECT tab, and PATCH keeping where
/// each is patched): the list is rewritten, one mix a line. Returns where the old file was
/// kept.
pub fn write_mixes(dir: &Path, mixes: &[crate::MixConfig]) -> Result<PathBuf, Error> {
    let list: Vec<String> = mixes.iter().map(|m| format!("  {}", m.yaml_item())).collect();
    rewrite(dir, |old| Ok(edit_list(old, "mixes", list, &MIXES_NOTE)), |c| c.mixes == mixes)
}

/// The text with the block list under a top-level key replaced by items (`  - …` lines; none:
/// `  []`), or added at the end after note's lines.
fn edit_list(text: &str, key: &str, list: Vec<String>, note: &[&str]) -> String {
    let mut lines: Vec<String> = text.lines().map(String::from).collect();
    let items = if list.is_empty() { vec!["  []".to_string()] } else { list };
    match lines.iter().position(|l| top_key(l) == Some(key)) {
        None => {
            while lines.last().is_some_and(|l| l.trim().is_empty()) {
                lines.pop();
            }
            lines.extend(note.iter().map(|l| l.to_string()));
            lines.push(format!("{key}:"));
            lines.extend(items);
        }
        Some(i) => {
            // The old list: on the key's line, and the indented or `-` lines under it (past
            // blank lines only when the list goes on after them).
            let mut end = i + 1;
            let mut j = i + 1;
            while j < lines.len() {
                let l = &lines[j];
                if l.trim().is_empty() {
                    j += 1;
                    continue;
                }
                if !l.starts_with([' ', '\t', '-']) {
                    break;
                }
                j += 1;
                end = j;
            }
            lines.splice(i..end, std::iter::once(format!("{key}:")).chain(items));
        }
    }
    let mut out = lines.join("\n");
    out.push('\n');
    out
}

/// Rewrites dir's dexter.yaml with edit, if the result loads strictly and `holds` says it has
/// the new values. Returns where the old file was kept.
fn rewrite(
    dir: &Path,
    edit: impl FnOnce(&str) -> Result<String, String>,
    holds: impl FnOnce(&crate::Config) -> bool,
) -> Result<PathBuf, Error> {
    let path = dir.join(CONFIG_NAME);
    let old = fs::read_to_string(&path).map_err(|e| Error::io(&path, e))?;
    let new = edit(&old).map_err(|e| Error(format!("{}: {e}; set the values by hand", path.display())))?;

    // Check it: written beside the file, loaded strictly, with the values asked for.
    let tmp = dir.join(format!(".{CONFIG_NAME}.{}.new", std::process::id()));
    let _ = fs::remove_file(&tmp);
    write_new(&tmp, &new)?;
    let check = load_config(&tmp).and_then(|c| {
        if holds(&c) { Ok(()) } else { Err(Error("the edited file doesn't hold the new values".into())) }
    });
    if let Err(e) = check {
        let _ = fs::remove_file(&tmp);
        return Err(Error(format!("{}: {e}; set the values by hand", path.display())));
    }

    // Keep the old file under a new name, then put the new one in place.
    let stamp = Local::now();
    let base = format!(
        "{CONFIG_NAME}.{:04}-{:02}-{:02}-{:02}{:02}",
        stamp.year, stamp.month, stamp.day, stamp.hour, stamp.min
    );
    let mut kept = None;
    for n in 1.. {
        let name = if n == 1 { base.clone() } else { format!("{base}.{n}") };
        match fs::File::create_new(dir.join(&name)) {
            Ok(mut f) => {
                f.write_all(old.as_bytes())
                    .and_then(|_| f.sync_all())
                    .map_err(|e| Error::io(&dir.join(&name), e))?;
                kept = Some(dir.join(name));
                break;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => {
                let _ = fs::remove_file(&tmp);
                return Err(Error::io(&dir.join(&name), e));
            }
        }
    }
    fs::rename(&tmp, &path).map_err(|e| Error::io(&path, e))?;
    Ok(kept.unwrap())
}

fn write_new(path: &Path, text: &str) -> Result<(), Error> {
    let mut f = fs::File::create_new(path).map_err(|e| Error::io(path, e))?;
    f.write_all(text.as_bytes()).and_then(|_| f.sync_all()).map_err(|e| Error::io(path, e))
}

/// The text with the new values. The error says what couldn't be found.
pub(crate) fn edit(text: &str, l: &Latencies) -> Result<String, String> {
    let mut lines: Vec<String> = text.lines().map(String::from).collect();

    // The jack section: a block (`jack:` then indented keys) or a flow map (`jack: {…}`).
    let j = lines.iter().position(|s| top_key(s) == Some("jack")).ok_or("no jack: section")?;
    if lines[j].contains('{') {
        let mut s = lines[j].clone();
        s = set_in_flow(&s, "input_latency", l.input_latency)?;
        s = set_in_flow(&s, "output_latency", l.output_latency)?;
        lines[j] = s;
    } else {
        for (key, v) in [("input_latency", l.input_latency), ("output_latency", l.output_latency)] {
            set_in_block(&mut lines, j, key, v)?;
        }
    }

    // The tracks, in order.
    let t = lines.iter().position(|s| top_key(s) == Some("tracks")).ok_or("no tracks: section")?;
    if lines[t].contains('[') {
        return Err("the track list is written inline ([...])".into());
    }
    let items = list_items(&lines, t);
    for &(track, v) in &l.offsets {
        let &(start, end) = items.get(track).ok_or_else(|| format!("no track {}", track + 1))?;
        if lines[start].contains('{') {
            lines[start] = set_in_flow(&lines[start], "offset", v)?;
        } else {
            set_in_item(&mut lines, start, end, "offset", v);
        }
    }
    let mut out = lines.join("\n");
    if text.ends_with('\n') {
        out.push('\n');
    }
    Ok(out)
}

/// The text with the PROJECT tab's settings: each top-level key's value replaced where it is
/// (its comment kept), or added at the end.
pub(crate) fn edit_settings(text: &str, s: &ProjectSet) -> Result<String, String> {
    let mut lines: Vec<String> = text.lines().map(String::from).collect();
    let num = |v: f64| if v.fract() == 0.0 { format!("{}", v as i64) } else { format!("{v}") };
    if let Some(v) = s.crossfade_ms {
        set_top(&mut lines, "crossfade_ms", &num(v));
    }
    if let Some(v) = s.buffer {
        set_top(&mut lines, "buffer", &num(v));
    }
    if let Some(v) = s.mix_db {
        set_top(&mut lines, "mix_db", &num(v));
    }
    if let Some(v) = s.auto_input {
        set_top(&mut lines, "auto_input", &v.to_string());
    }
    if let Some(v) = s.focusrite {
        set_top(&mut lines, "focusrite", &v.yaml());
    }
    if let Some(ports) = &s.monitor {
        let flow: Vec<String> = ports.iter().map(|p| quoted(p)).collect();
        set_top(&mut lines, "monitor", &format!("[{}]", flow.join(", ")));
    }
    let mut out = lines.join("\n");
    if text.ends_with('\n') || text.is_empty() {
        out.push('\n');
    }
    Ok(out)
}

/// A string as YAML: plain when it's safe to be, else double-quoted.
fn quoted(v: &str) -> String {
    let plain = !v.is_empty()
        && v.chars().all(|c| c.is_ascii_alphanumeric() || "_-.:/".contains(c))
        && !v.contains(": ")
        && !v.starts_with(['-', ':']);
    if plain { v.to_string() } else { format!("\"{}\"", v.replace('\\', "\\\\").replace('"', "\\\"")) }
}

/// Sets a top-level key to value: on its line, keeping a comment after it (and dropping a
/// block list under it, for a flow value), or as a new line at the end.
fn set_top(lines: &mut Vec<String>, key: &str, value: &str) {
    let Some(i) = lines.iter().position(|l| top_key(l) == Some(key)) else {
        while lines.last().is_some_and(|l| l.trim().is_empty()) {
            lines.pop();
        }
        lines.push(format!("{key}: {value}"));
        return;
    };
    let line = lines[i].clone();
    let k = line.find(':').unwrap() + 1;
    let rest = &line[k..];
    // A comment starts at " #" outside quotes and brackets.
    let (mut quote, mut depth, mut cut) = (None, 0i32, rest.len());
    for (j, c) in rest.char_indices() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '[' | '{') => depth += 1,
            (None, ']' | '}') => depth -= 1,
            (None, '#') if depth <= 0 && (j == 0 || rest[..j].ends_with(' ')) => {
                cut = j;
                break;
            }
            _ => {}
        }
    }
    let (old, comment) = rest.split_at(cut);
    let pad = old.len().saturating_sub(1 + value.len()).max(if comment.is_empty() { 0 } else { 1 });
    lines[i] = format!(
        "{key}: {value}{}{comment}",
        if comment.is_empty() { String::new() } else { " ".repeat(pad) }
    );
    // A block value under it (`monitor:` then `  - port` lines) goes: the value is on its line.
    if old.trim().is_empty() {
        while lines.get(i + 1).is_some_and(|l| l.starts_with([' ', '\t', '-']) && !l.trim().is_empty()) {
            lines.remove(i + 1);
        }
    }
}

/// A top-level key's name, e.g. "jack" for `jack:` or `jack: {…}`.
fn top_key(line: &str) -> Option<&str> {
    if line.starts_with([' ', '\t', '#', '-']) {
        return None;
    }
    let (k, _) = line.split_once(':')?;
    Some(k.trim())
}

/// Sets `key: v` inside the line's `{…}`, adding it before the `}` if it isn't there.
fn set_in_flow(line: &str, key: &str, v: i64) -> Result<String, String> {
    let open = line.find('{').ok_or("no {")?;
    let close = line.rfind('}').ok_or("no }")?;
    let inner = &line[open + 1..close];
    let pat = format!("{key}:");
    let at =
        inner.match_indices(&pat).map(|(i, _)| i).find(|&i| i == 0 || inner[..i].ends_with([' ', ',', '{']));
    Ok(match at {
        Some(i) => {
            let vstart = open + 1 + i + pat.len();
            let rest = &line[vstart..];
            let vlen = rest.find([',', '}']).unwrap_or(rest.len());
            let lead = rest.len() - rest.trim_start().len();
            let lead = lead.min(vlen);
            let trail = &rest[vlen..];
            let old_v = &rest[lead..vlen];
            let pad = old_v.len() - old_v.trim_end().len();
            format!(
                "{}{}{v}{}{}",
                &line[..vstart],
                rest[..lead.max(1)].replace(|c: char| c != ' ', " "),
                " ".repeat(pad),
                trail
            )
        }
        None => {
            let body = inner.trim_end();
            let sep = if body.is_empty() { "" } else { ", " };
            format!("{}{{{body}{sep}{key}: {v}}}{}", &line[..open], &line[close + 1..])
        }
    })
}

/// Sets `key: v` among the indented lines after the block key at line j, keeping any comment;
/// adds it after the block's last key if it isn't there.
fn set_in_block(lines: &mut Vec<String>, j: usize, key: &str, v: i64) -> Result<(), String> {
    let mut last = j;
    let mut indent = "  ".to_string();
    for (i, s) in lines.iter_mut().enumerate().skip(j + 1) {
        if s.trim().is_empty() || s.trim_start().starts_with('#') {
            continue;
        }
        if !s.starts_with([' ', '\t']) {
            break;
        }
        last = i;
        indent = s[..s.len() - s.trim_start().len()].to_string();
        if s.trim_start().starts_with(&format!("{key}:")) {
            *s = replace_value(s, key, v);
            return Ok(());
        }
    }
    if last == j {
        return Err("the jack: section is empty".into());
    }
    lines.insert(last + 1, format!("{indent}{key}: {v}"));
    Ok(())
}

/// A block line `  key: old   # note` with v for old, the spacing and the note kept.
fn replace_value(line: &str, key: &str, v: i64) -> String {
    let k = line.find(&format!("{key}:")).unwrap() + key.len() + 1;
    let rest = &line[k..];
    let (value, comment) = match rest.find(" #") {
        Some(c) => (&rest[..c], &rest[c..]),
        None => (rest, ""),
    };
    let lead = &value[..value.len() - value.trim_start().len()];
    let new_v = v.to_string();
    // Keep the comment's column where the old value's padding allows.
    let old_len = value.trim_start().len();
    let pad = " ".repeat((lead.len() + old_len).saturating_sub(lead.len().max(1) + new_v.len()).min(64));
    let lead = if lead.is_empty() { " " } else { lead };
    format!("{}{lead}{new_v}{pad}{comment}", &line[..k])
}

/// The items of the list under the key at line t: (first line, last line) of each.
fn list_items(lines: &[String], t: usize) -> Vec<(usize, usize)> {
    let mut items: Vec<(usize, usize)> = Vec::new();
    let mut item_indent = None;
    for (i, s) in lines.iter().enumerate().skip(t + 1) {
        if s.trim().is_empty() || s.trim_start().starts_with('#') {
            continue;
        }
        let ind = s.len() - s.trim_start().len();
        if ind == 0 && !s.starts_with('-') {
            break;
        }
        let is_item = s.trim_start().starts_with("- ") || s.trim_start() == "-";
        if is_item && item_indent.is_none_or(|w| w == ind) {
            item_indent = Some(ind);
            items.push((i, i));
        } else if let Some(last) = items.last_mut() {
            last.1 = i;
        }
    }
    items
}

/// Sets `key: v` in a block item (`- name: …` with more keys under it), adding it at the end.
fn set_in_item(lines: &mut Vec<String>, start: usize, end: usize, key: &str, v: i64) {
    for line in &mut lines[start..=end] {
        if line.trim_start().trim_start_matches("- ").starts_with(&format!("{key}:")) {
            *line = replace_value(line, key, v);
            return;
        }
    }
    // The column of the item's keys: after "- " on its first line.
    let first = &lines[start];
    let col = first.len() - first.trim_start().len() + 2;
    lines.insert(end + 1, format!("{}{key}: {v}", " ".repeat(col)));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lat(i: i64, o: i64, offsets: &[(usize, i64)]) -> Latencies {
        Latencies { input_latency: i, output_latency: o, offsets: offsets.to_vec() }
    }

    #[test]
    fn block_jack_and_flow_tracks() {
        let text = "# settings\njack:\n  driver: alsa\n  input_latency: 46     # alsa only: measured\n  output_latency: 46     # alsa only\n  realtime: true\n\ntracks:\n  - {name: Click, input: \"dxmetro:240_bpm\", out: system:playback_1}\n  - {name: Loop, input: 1, offset: 5}\nmonitor: []\n";
        let out = edit(text, &lat(28, 29, &[(0, -3), (1, 0)])).unwrap();
        assert_eq!(
            out,
            "# settings\njack:\n  driver: alsa\n  input_latency: 28     # alsa only: measured\n  output_latency: 29     # alsa only\n  realtime: true\n\ntracks:\n  - {name: Click, input: \"dxmetro:240_bpm\", out: system:playback_1, offset: -3}\n  - {name: Loop, input: 1, offset: 0}\nmonitor: []\n"
        );
    }

    #[test]
    fn missing_keys_are_added() {
        let text = "jack:\n  driver: dummy\n  rate: 48000\ntracks:\n  - name: A\n    input: 1\n  - {name: B, input: 2}\n";
        let out = edit(text, &lat(5, 6, &[(0, 7)])).unwrap();
        assert_eq!(
            out,
            "jack:\n  driver: dummy\n  rate: 48000\n  input_latency: 5\n  output_latency: 6\ntracks:\n  - name: A\n    input: 1\n    offset: 7\n  - {name: B, input: 2}\n"
        );
    }

    #[test]
    fn edits_the_period() {
        let p = |period, periods, latency| ModePeriod { period, periods, latency };
        let text = "jack:\n  driver: alsa\n  rate: 48000\n  period: 256   # frames\n  periods: 2\n  input_latency: 49\ntracks: []\n";
        assert_eq!(
            edit_period(text, p(128, 3, None)).unwrap(),
            "jack:\n  driver: alsa\n  rate: 48000\n  period: 128   # frames\n  periods: 3\n  input_latency: 49\ntracks: []\n"
        );
        // With latencies, and JACK's settings in a flow map.
        let text = "jack: {driver: alsa, device: hw:USB, rate: 44100, period: 512}\ntracks: []\n";
        assert_eq!(
            edit_period(text, p(64, 2, Some((20, 21)))).unwrap(),
            "jack: {driver: alsa, device: hw:USB, rate: 44100, period: 64, periods: 2, input_latency: 20, output_latency: 21}\ntracks: []\n"
        );
    }

    #[test]
    fn edits_the_page_settings() {
        let set = |c, b, m: Option<[&str; 2]>| ProjectSet {
            crossfade_ms: c,
            buffer: b,
            monitor: m.map(|m| m.iter().map(|s| s.to_string()).collect()),
            mix_db: None,
            auto_input: None,
            focusrite: None,
        };
        // As --init writes them: values replaced, the comments kept where they were.
        let text = "monitor: [system:playback_1, system:playback_2]\n\nbuffer: 10   # seconds\ncrossfade_ms: 5   # the fade\n";
        let out =
            edit_settings(text, &set(Some(12.5), Some(4.0), Some(["system:playback_3", "a b:c"]))).unwrap();
        assert_eq!(
            out,
            "monitor: [system:playback_3, \"a b:c\"]\n\nbuffer: 4    # seconds\ncrossfade_ms: 12.5 # the fade\n"
        );
        // A block list becomes a flow one; a key that isn't there goes at the end.
        let text = "tracks: []\nmonitor:\n  - x:1\n  - x:2\n# the end\n\n";
        let out = edit_settings(text, &set(Some(0.0), None, Some(["y:1", "y:2"]))).unwrap();
        assert_eq!(out, "tracks: []\nmonitor: [y:1, y:2]\n# the end\ncrossfade_ms: 0\n");
        // Nothing asked: nothing changes.
        assert_eq!(edit_settings(text, &ProjectSet::default()).unwrap(), text);
    }

    #[test]
    fn writes_the_page_settings_or_nothing() {
        let dir = std::env::temp_dir().join(format!("dexter-edit-set-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let text = "jack: {driver: dummy, rate: 48000, period: 512}\ntracks:\n  - {name: A, input: 1}\ncrossfade_ms: 5\n";
        fs::write(dir.join(CONFIG_NAME), text).unwrap();
        let kept =
            write_settings(&dir, &ProjectSet { crossfade_ms: Some(20.0), ..Default::default() }).unwrap();
        assert_eq!(fs::read_to_string(&kept).unwrap(), text, "the old file, kept");
        let c = load_config(&dir.join(CONFIG_NAME)).unwrap();
        assert_eq!(c.crossfade_ms, 20.0);
        // A value the settings refuse: nothing is written.
        let now = fs::read_to_string(dir.join(CONFIG_NAME)).unwrap();
        let err = write_settings(&dir, &ProjectSet { crossfade_ms: Some(500.0), ..Default::default() })
            .unwrap_err();
        assert!(err.0.contains("crossfade_ms"), "{err}");
        assert_eq!(fs::read_to_string(dir.join(CONFIG_NAME)).unwrap(), now);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn edits_the_track_list() {
        use crate::TrackConfig;
        let t = |name: &str, input: &str, hidden| TrackConfig {
            name: name.into(),
            input: input.into(),
            hidden,
            ..TrackConfig::default()
        };
        let text = "jack: {rate: 48000}\n# the tracks\ntracks:\n  - {name: A, input: 1}\n  - name: B\n    input: 2\n\n# the monitor\nmonitor: [x:1, x:2]\n";
        let out =
            edit_tracks(text, &[t("A", "1", false), t("B", "2", true), t("C 3", "none", false)]).unwrap();
        assert_eq!(
            out,
            "jack: {rate: 48000}\n# the tracks\ntracks:\n  - {name: A, input: \"1\"}\n  - {name: B, input: \"2\", hidden: true}\n  - {name: C 3, input: none}\n\n# the monitor\nmonitor: [x:1, x:2]\n"
        );
        let inline = edit_tracks("tracks: []\nformat: s24\n", &[t("A", "1", false)]).unwrap();
        assert_eq!(inline, "tracks:\n  - {name: A, input: \"1\"}\nformat: s24\n");
    }

    #[test]
    fn flow_jack() {
        let text = "jack: {driver: dummy, rate: 48000, input_latency: 3}  # the dummy\ntracks:\n  - {name: A, input: 1}\n";
        let out = edit(text, &lat(10, 12, &[])).unwrap();
        assert_eq!(
            out,
            "jack: {driver: dummy, rate: 48000, input_latency: 10, output_latency: 12}  # the dummy\ntracks:\n  - {name: A, input: 1}\n"
        );
    }

    #[test]
    fn refuses_what_it_cant_edit() {
        assert!(edit("tracks: []\n", &lat(1, 1, &[])).unwrap_err().contains("jack"));
        assert!(
            edit("jack:\n  rate: 1\ntracks: [{name: A, input: 1}]\n", &lat(1, 1, &[]))
                .unwrap_err()
                .contains("inline")
        );
        assert!(
            edit("jack:\n  rate: 1\ntracks:\n  - {name: A, input: 1}\n", &lat(1, 1, &[(3, 1)]))
                .unwrap_err()
                .contains("no track 4")
        );
    }

    #[test]
    fn writes_and_keeps_the_old_file() {
        let dir = std::env::temp_dir().join(format!("dexter-edit-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let text = "jack:\n  driver: dummy\n  rate: 48000\n  period: 512\n  input_latency: 46\n  output_latency: 46\ntracks:\n  - {name: A, input: 1}\n  - {name: B, input: 2}\n";
        fs::write(dir.join(CONFIG_NAME), text).unwrap();
        let kept = write_latencies(&dir, &lat(28, 28, &[(1, 5)])).unwrap();
        assert_eq!(fs::read_to_string(&kept).unwrap(), text, "the old file, as it was");
        let c = load_config(&dir.join(CONFIG_NAME)).unwrap();
        assert_eq!(
            (c.jack.input_latency, c.jack.output_latency, c.tracks[1].offset, c.tracks[0].offset),
            (28, 28, 5, 0)
        );
        // Again within the same minute: the old file gets a name of its own.
        let kept2 = write_latencies(&dir, &lat(30, 30, &[])).unwrap();
        assert_ne!(kept, kept2);
        assert!(kept2.to_string_lossy().ends_with(".2"), "{}", kept2.display());
        // Nothing left over.
        let names: Vec<String> = fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert!(names.iter().all(|n| !n.ends_with(".new")), "{names:?}");
        fs::remove_dir_all(&dir).unwrap();
    }
}
