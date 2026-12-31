//! The command line, read by hand: `run` and `tap`.

use std::ffi::OsString;
use std::path::PathBuf;

pub const USAGE: &str = "\
Checks an engine against the protocol 5 scripts, or taps a live connection

rec-conformance run (--sock PATH | --spawn CMD) [--record DIR] [--client NAME] SCRIPT...
  --sock PATH    the engine's socket (an engine already running)
  --spawn CMD    start a fresh engine for each script with this shell command; {sock} in it is
                 replaced by a new socket path. XDG_CONFIG_HOME, XDG_STATE_HOME and HOME are set to
                 a scratch directory, so the user's settings don't change the results
  --record DIR   write each script's transcript to DIR/<script>.log
  --client NAME  the engine's JACK client, for {client} in a script (default: dexter)

rec-conformance tap --listen PATH --to PATH [--out FILE]
  --listen PATH  the socket to listen on (point the deck server here)
  --to PATH      the engine's socket
  --out FILE     the log, a new file (default: stdout)";

/// Where a run's engine is.
#[derive(Debug, PartialEq)]
pub enum On {
    /// One already running, at this socket.
    Sock(PathBuf),
    /// A fresh one for each script, by this shell command.
    Spawn(String),
}

#[derive(Debug, PartialEq)]
pub enum Cmd {
    Help,
    Run { on: On, record: Option<PathBuf>, client: Option<String>, scripts: Vec<PathBuf> },
    Tap { listen: PathBuf, to: PathBuf, out: Option<PathBuf> },
}

/// The arguments after the program's name. The error is what's wrong with them.
pub fn command(args: impl Iterator<Item = OsString>) -> Result<Cmd, String> {
    let mut args = args;
    let word = args.next().ok_or("run or tap?")?;
    let known: &[&str] = match word.to_str() {
        Some("run") => &["--sock", "--spawn", "--record", "--client"],
        Some("tap") => &["--listen", "--to", "--out"],
        Some("help" | "--help" | "-h") => return Ok(Cmd::Help),
        _ => return Err(format!("run or tap, not {}", word.display())),
    };
    // Each option's value, in known's order, and what isn't an option.
    let mut given: [Option<OsString>; 4] = [None, None, None, None];
    let mut rest = Vec::new();
    let mut options = true;
    while let Some(a) = args.next() {
        match a.to_str() {
            Some("--") if options => options = false,
            Some("--help" | "-h") if options => return Ok(Cmd::Help),
            Some(s) if options && s.starts_with("--") => {
                let (name, value) = s.split_once('=').map_or((s, None), |(n, v)| (n, Some(v.into())));
                let at = known.iter().position(|k| *k == name).ok_or(format!("no option {name} here"))?;
                let value = value.or_else(|| args.next()).ok_or(format!("{name} wants a value"))?;
                if given[at].replace(value).is_some() {
                    return Err(format!("{name} is given twice"));
                }
            }
            _ => rest.push(PathBuf::from(a)),
        }
    }
    let [first, second, third, fourth] = given;
    if known[0] == "--sock" {
        let on = match (first, second) {
            (Some(s), None) => On::Sock(s.into()),
            (None, Some(c)) => On::Spawn(c.into_string().map_err(|_| "--spawn's command isn't UTF-8")?),
            _ => return Err("--sock or --spawn, one of them".into()),
        };
        if rest.is_empty() {
            return Err("no scripts".into());
        }
        let name = |c: OsString| match c.into_string() {
            Ok(c) if !c.is_empty() && !c.contains(['"', '\\', ' ']) => Ok(c),
            _ => Err("--client is a plain name"),
        };
        let client = fourth.map(name).transpose()?;
        return Ok(Cmd::Run { on, record: third.map(PathBuf::from), client, scripts: rest });
    }
    if let Some(r) = rest.first() {
        return Err(format!("tap doesn't take {}", r.display()));
    }
    let listen = first.ok_or("tap wants --listen")?.into();
    let to = second.ok_or("tap wants --to")?.into();
    Ok(Cmd::Tap { listen, to, out: third.map(PathBuf::from) })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(line: &str) -> Result<Cmd, String> {
        command(line.split_whitespace().map(OsString::from))
    }

    #[test]
    fn a_run() {
        let scripts = vec!["a.dx".into(), "b.dx".into()];
        let on = On::Sock("e.sock".into());
        assert_eq!(
            read("run a.dx --sock e.sock --record out --client capstan b.dx"),
            Ok(Cmd::Run { on, record: Some("out".into()), client: Some("capstan".into()), scripts })
        );
        let spawn = command(["run", "--spawn=eng --sock {sock}", "a.dx"].map(OsString::from).into_iter());
        let on = On::Spawn("eng --sock {sock}".into());
        assert_eq!(spawn, Ok(Cmd::Run { on, record: None, client: None, scripts: vec!["a.dx".into()] }));
    }

    #[test]
    fn a_tap() {
        let tap = Cmd::Tap { listen: "l".into(), to: "t".into(), out: None };
        assert_eq!(read("tap --to t --listen l"), Ok(tap));
        assert_eq!(read("tap --help"), Ok(Cmd::Help));
    }

    #[test]
    fn refusals() {
        for (line, why) in [
            ("", "run or tap?"),
            ("walk", "run or tap, not walk"),
            ("run a.dx", "--sock or --spawn, one of them"),
            ("run --sock s --spawn c a.dx", "--sock or --spawn, one of them"),
            ("run --sock s", "no scripts"),
            ("run --sock", "--sock wants a value"),
            ("run --sock s --client a\"b a.dx", "--client is a plain name"),
            ("run --sock s --sock t a.dx", "--sock is given twice"),
            ("run --listen l a.dx", "no option --listen here"),
            ("tap --listen l", "tap wants --to"),
            ("tap --listen l --to t x", "tap doesn't take x"),
        ] {
            assert_eq!(read(line), Err(why.to_string()), "{line}");
        }
    }
}
