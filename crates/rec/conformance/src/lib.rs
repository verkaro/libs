//! Checks an engine against the protocol scripts: the script language and runner
//! ([`script`]), and [`Engine`], a fresh engine for each script. The `rec-conformance`
//! binary runs them from the command line; an engine's own tests run them too, from [`scripts`].
//!
//! Moved in from Dexter's `crates/conformance`, scripts and all, on 2026-12-31 (`VENDORED.md`).

pub mod script;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::thread;
use std::time::{Duration, Instant};

/// The folder of scripts: those in it are for an engine as it starts, `winding/`'s for one whose
/// jumps wind and `reel/`'s for one on short reels (`scripts/README.md`). It's in this crate's source,
/// which a build has, wherever cargo keeps it.
pub fn scripts() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/scripts"))
}

/// An engine started for one script, in a scratch directory that goes with it.
pub struct Engine {
    child: Child,
    dir: PathBuf,
    pub sock: PathBuf,
}

impl Engine {
    /// Starts cmd with a shell, with `{sock}` in it replaced by a new socket path, and waits
    /// until it listens.
    pub fn spawn(cmd: &str) -> io::Result<Engine> {
        let said = |what: String| move |e: io::Error| io::Error::new(e.kind(), format!("{what}: {e}"));
        static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("dexter-conformance-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        for sub in ["config", "state", "home"] {
            fs::create_dir_all(dir.join(sub)).map_err(said(dir.display().to_string()))?;
        }
        let sock = dir.join("engine.sock");
        let line = cmd.replace("{sock}", &sock.to_string_lossy());
        let child = Command::new("sh")
            .arg("-c")
            .arg(format!("exec {line}"))
            .env("XDG_CONFIG_HOME", dir.join("config"))
            .env("XDG_STATE_HOME", dir.join("state"))
            .env("HOME", dir.join("home"))
            .stdout(fs::File::create(dir.join("engine.out"))?)
            .stderr(fs::File::create(dir.join("engine.err"))?)
            .spawn()
            .map_err(said(line.clone()))?;
        let mut e = Engine { child, dir, sock };
        let start = Instant::now();
        // Wait until the engine answers, without connecting: a connection would count as a
        // client. The socket file appears once it listens.
        while !e.sock.exists() {
            if let Ok(Some(status)) = e.child.try_wait() {
                let err = fs::read_to_string(e.dir.join("engine.err")).unwrap_or_default();
                return Err(io::Error::other(format!("{line}: exited ({status}) before listening\n{err}")));
            }
            if start.elapsed() > Duration::from_secs(20) {
                return Err(io::Error::new(io::ErrorKind::TimedOut, format!("{line}: no socket after 20 s")));
            }
            thread::sleep(Duration::from_millis(20));
        }
        Ok(e)
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        // SIGTERM, so the engine closes its files as it does for the user.
        let _ = Command::new("kill").arg("-TERM").arg(self.child.id().to_string()).status();
        let start = Instant::now();
        while let Ok(None) = self.child.try_wait() {
            if start.elapsed() > Duration::from_secs(5) {
                let _ = self.child.kill();
                let _ = self.child.wait();
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        let _ = fs::remove_dir_all(&self.dir);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every script is where [`scripts`] says, and reads. That an engine passes them is the
    /// engine's to test.
    #[test]
    fn the_scripts_read() {
        let count = |dir: &str| {
            let paths = fs::read_dir(scripts().join(dir)).unwrap().map(|e| e.unwrap().path());
            let all: Vec<_> = paths.filter(|p| p.extension().is_some_and(|x| x == "dx")).collect();
            for p in &all {
                let steps = script::parse(&fs::read_to_string(p).unwrap());
                assert!(!steps.unwrap_or_else(|e| panic!("{}:{e}", p.display())).is_empty());
            }
            all.len()
        };
        assert_eq!([count(""), count("winding"), count("reel")], [40, 1, 2]);
    }

    #[test]
    fn an_engine_that_ends_is_said() {
        let e = Engine::spawn("sh -c 'echo no such flag >&2; exit 3'").err().unwrap().to_string();
        assert!(e.contains("before listening") && e.contains("no such flag"), "{e}");
    }
}
