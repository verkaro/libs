//! The engine's record of what happened: takes, punches, marks, errors. Every event goes to the
//! engine's output and to the project's `dexter.log`, and the latest are kept, numbered, for the
//! engine's clients to read from where each got to. Warnings are marked: the page shows those.
//!
//! Moved in from Dexter's `crates/eventlog` on 2026-12-31 (`VENDORED.md`).

use std::collections::VecDeque;
use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::Path;
use std::sync::Mutex;

use core_time::Local;

/// The most lines kept for clients; older ones are dropped.
const KEPT: usize = 200;

/// One line, as clients read it.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    /// Numbered from 1.
    pub seq: u64,
    /// Local time, `15:04:05`.
    pub time: String,
    pub warn: bool,
    pub text: String,
}

/// The log. It's safe to share between threads (not the audio thread: it locks and writes).
pub struct Log {
    inner: Mutex<Inner>,
}

struct Inner {
    /// The terminal.
    out: Option<Box<dyn Write + Send>>,
    /// dexter.log.
    file: Option<File>,
    /// The latest lines.
    kept: VecDeque<Line>,
    /// The last line's number.
    seq: u64,
}

impl Log {
    /// Logs to out, and appends to `dir/dexter.log` if there's a dir.
    pub fn new(out: Option<Box<dyn Write + Send>>, dir: Option<&Path>) -> io::Result<Log> {
        let file = match dir {
            Some(d) => Some(OpenOptions::new().append(true).create(true).open(d.join("dexter.log"))?),
            None => None,
        };
        Ok(Log { inner: Mutex::new(Inner { out, file, kept: VecDeque::new(), seq: 0 }) })
    }

    /// A log that only keeps its lines for clients.
    pub fn discard() -> Log {
        Log { inner: Mutex::new(Inner { out: None, file: None, kept: VecDeque::new(), seq: 0 }) }
    }

    /// Records an event.
    pub fn print(&self, msg: impl AsRef<str>) {
        self.add(false, msg.as_ref());
    }

    /// Records an event that the people at the deck should see.
    pub fn warn(&self, msg: impl AsRef<str>) {
        self.add(true, msg.as_ref());
    }

    fn add(&self, warn: bool, msg: &str) {
        let now = Local::now();
        let mut l = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        // Best effort: a full disk mustn't stop the engine from logging elsewhere.
        if let Some(out) = &mut l.out {
            let _ = writeln!(out, "{} {msg}", now.time());
            let _ = out.flush();
        }
        if let Some(f) = &mut l.file {
            let _ = writeln!(f, "{} {msg}", now.date_time());
        }
        l.seq += 1;
        let line = Line { seq: l.seq, time: now.time(), warn, text: msg.to_string() };
        l.kept.push_back(line);
        if l.kept.len() > KEPT {
            l.kept.pop_front();
        }
    }

    /// The kept lines after number `after`, and the last line's number.
    pub fn since(&self, after: u64) -> (Vec<Line>, u64) {
        let l = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        (l.kept.iter().filter(|x| x.seq > after).cloned().collect(), l.seq)
    }

    /// The warnings among the kept lines after number `after`.
    pub fn warnings_since(&self, after: u64) -> Vec<String> {
        self.since(after).0.into_iter().filter(|l| l.warn).map(|l| l.text).collect()
    }
}

/// `log!(log, "take{:02}: new take", id)`: an event, formatted.
#[macro_export]
macro_rules! log {
    ($log:expr, $($arg:tt)*) => { $log.print(format!($($arg)*)) };
}

/// `warn!(log, "disk nearly full")`: a warning for the deck, formatted.
#[macro_export]
macro_rules! warn {
    ($log:expr, $($arg:tt)*) => { $log.warn(format!($($arg)*)) };
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    /// A terminal the test can read.
    #[derive(Clone, Default)]
    struct Term(Arc<Mutex<Vec<u8>>>);

    impl Write for Term {
        fn write(&mut self, b: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn events_and_warnings() {
        let dir = std::env::temp_dir().join(format!("dexter-eventlog-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("dexter.log"), "earlier\n").unwrap();
        let term = Term::default();
        let log = Log::new(Some(Box::new(term.clone())), Some(&dir)).unwrap();
        log!(log, "take{:02}: new take", 3);
        warn!(log, "disk nearly full");
        let (lines, last) = log.since(0);
        let got: Vec<(u64, bool, &str)> = lines.iter().map(|l| (l.seq, l.warn, l.text.as_str())).collect();
        assert_eq!(got, [(1, false, "take03: new take"), (2, true, "disk nearly full")]);
        assert_eq!(last, 2);
        assert!(log.since(2).0.is_empty());
        assert_eq!(log.warnings_since(0), ["disk nearly full"]);
        drop(log);

        let t = String::from_utf8(term.0.lock().unwrap().clone()).unwrap();
        let lines: Vec<&str> = t.lines().collect();
        assert_eq!(lines.len(), 2);
        assert!(lines[0].len() == 25 && lines[0].ends_with(" take03: new take"), "{t}");
        let file = std::fs::read_to_string(dir.join("dexter.log")).unwrap();
        let lines: Vec<&str> = file.lines().collect();
        assert_eq!(lines[0], "earlier", "appended, not overwritten");
        assert!(Local::parse_date_time(&lines[1][..19]).is_some(), "{file}");
        assert_eq!(&lines[2][20..], "disk nearly full");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn keeps_the_latest_lines() {
        let log = Log::discard();
        for i in 0..250 {
            log!(log, "l{i}");
        }
        let (l, last) = log.since(0);
        assert_eq!((l.len(), l[0].text.as_str(), l[199].text.as_str(), last), (200, "l50", "l249", 250));
        assert_eq!(log.since(248).0.len(), 2);
    }
}
