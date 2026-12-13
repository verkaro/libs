//! Files changed under a server: a `git pull`, the command line, a hand
//! (`RFC-serve-contract.md`, 11; written for the suite, 2026-12-01).
//!
//! It looks when asked, on the tool's tick: each file's size, modified time and inode, under a
//! folder, past the names it's told to pass over. No inotify (Warren, 2026-12-01): nothing to
//! depend on, any filesystem, a tick's delay at most, and the tools' folders are small.
//!
//! The tool says what it wrote itself, with [`Watch::wrote`], so its own writes don't come back
//! as news. It does so holding its state, as it looks: something changed by hand in the moment
//! between a tool's write and its `wrote` is taken for the tool's.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

/// What a file was when last seen.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Seen {
    len: u64,
    mtime: (i64, i64),
    ino: u64,
}

impl Seen {
    fn of(m: &fs::Metadata) -> Seen {
        Seen { len: m.len(), mtime: (m.mtime(), m.mtime_nsec()), ino: m.ino() }
    }
}

/// A folder's files, as last seen.
pub struct Watch {
    dir: PathBuf,
    pass: Vec<String>,
    seen: BTreeMap<PathBuf, Seen>,
}

impl Watch {
    /// Watches `dir` and every folder under it, passing over any file or folder named in `pass`
    /// (`.git`). Takes its first look now, so what's there already isn't news.
    pub fn new(dir: &Path, pass: &[&str]) -> io::Result<Watch> {
        fs::read_dir(dir)?;
        let mut w = Watch {
            dir: dir.to_path_buf(),
            pass: pass.iter().map(|s| s.to_string()).collect(),
            seen: BTreeMap::new(),
        };
        w.seen = w.scan();
        Ok(w)
    }

    /// The files made, changed or gone since the last look, relative to the folder, in order.
    pub fn look(&mut self) -> Vec<PathBuf> {
        let now = self.scan();
        let mut changed: Vec<PathBuf> =
            now.iter().filter(|(p, s)| self.seen.get(*p) != Some(s)).map(|(p, _)| p.clone()).collect();
        changed.extend(self.seen.keys().filter(|p| !now.contains_key(*p)).cloned());
        changed.sort();
        self.seen = now;
        changed
    }

    /// The tool wrote `path` (relative to the folder, or under it), or took it away: seen as it
    /// is now, so the next look passes over it.
    pub fn wrote(&mut self, path: &Path) {
        let rel = path.strip_prefix(&self.dir).unwrap_or(path).to_path_buf();
        match fs::symlink_metadata(self.dir.join(&rel)) {
            Ok(m) if m.is_file() => {
                self.seen.insert(rel, Seen::of(&m));
            }
            _ => {
                self.seen.remove(&rel);
            }
        }
    }

    fn scan(&self) -> BTreeMap<PathBuf, Seen> {
        let mut out = BTreeMap::new();
        let mut dirs = vec![PathBuf::new()];
        while let Some(rel) = dirs.pop() {
            // A folder that can't be read, or went while looking, is passed over this time.
            let Ok(entries) = fs::read_dir(self.dir.join(&rel)) else { continue };
            for e in entries.flatten() {
                let name = e.file_name();
                if self.pass.iter().any(|p| name.as_os_str() == p.as_str()) {
                    continue;
                }
                // Links aren't followed: a file is the folder's own.
                let Ok(m) = e.metadata() else { continue };
                let path = rel.join(&name);
                if m.is_dir() {
                    dirs.push(path);
                } else if m.is_file() {
                    out.insert(path, Seen::of(&m));
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("as-serve-watch-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn paths(l: &[&str]) -> Vec<PathBuf> {
        l.iter().map(PathBuf::from).collect()
    }

    #[test]
    fn a_change_by_hand_is_found_and_the_tools_own_passed_over() {
        let d = scratch("hand");
        fs::write(d.join("a.csv"), "id\n").unwrap();
        fs::create_dir_all(d.join("views")).unwrap();
        fs::create_dir_all(d.join(".git/objects")).unwrap();
        let mut w = Watch::new(&d, &[".git"]).unwrap();
        assert!(w.look().is_empty(), "what was there isn't news");

        // By hand: a file changed, one made in a folder, git's own passed over.
        fs::write(d.join("a.csv"), "id\n1\n").unwrap();
        fs::write(d.join("views/all.txt"), "x").unwrap();
        fs::write(d.join(".git/objects/ab"), "x").unwrap();
        assert_eq!(w.look(), paths(&["a.csv", "views/all.txt"]));
        assert!(w.look().is_empty(), "once");

        // The tool's own: a write and a rename over, both said.
        fs::write(d.join("b.csv"), "id\n").unwrap();
        w.wrote(Path::new("b.csv"));
        fs::write(d.join("a.tmp"), "id\n2\n").unwrap();
        fs::rename(d.join("a.tmp"), d.join("a.csv")).unwrap();
        w.wrote(&d.join("a.csv"));
        assert!(w.look().is_empty(), "{:?}", w.look());

        // Gone: by hand found, the tool's own passed over.
        fs::remove_file(d.join("views/all.txt")).unwrap();
        fs::remove_file(d.join("b.csv")).unwrap();
        w.wrote(Path::new("b.csv"));
        assert_eq!(w.look(), paths(&["views/all.txt"]));

        // The same size, written again: the time tells.
        std::thread::sleep(std::time::Duration::from_millis(20));
        fs::write(d.join("a.csv"), "id\n3\n").unwrap();
        assert_eq!(w.look(), paths(&["a.csv"]));
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_folder_that_isnt_there_is_refused() {
        assert!(Watch::new(Path::new("/nonexistent/web-serve"), &[]).is_err());
    }
}
