//! A test's own folder, removed when the test passes and kept when it fails, to be looked at.
//! For tests only: name it under `[dev-dependencies]`. Written here, not moved (2026-12-14,
//! Warren), after the family's tests filled `/tmp` with folders they never took away.
//!
//! ```
//! let d = core_scratch::Scratch::new("mycrate-save");
//! std::fs::write(d.join("a.txt"), b"x").unwrap();
//! ```
//!
//! Hold the guard for as long as the folder is used. `Scratch::new("x").join("y")` removes the
//! folder at the end of that line, and a server under test must not outlive it.

use std::ffi::OsStr;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::{fs, io};

/// A folder of a test's own, used as the `&Path` it is.
#[derive(Debug)]
pub struct Scratch(PathBuf);

impl Scratch {
    /// A new, empty folder `<name>-<process id>` in the system's temporary folder (`TMPDIR`).
    /// The name says whose it is and which test's, and two tests never share one.
    pub fn new(name: impl AsRef<OsStr>) -> Scratch {
        Scratch::under(std::env::temp_dir(), name)
    }

    /// The same, in `base`: cargo's `CARGO_TARGET_TMPDIR`, say.
    pub fn under(base: impl AsRef<Path>, name: impl AsRef<OsStr>) -> Scratch {
        let mut file = name.as_ref().to_os_string();
        file.push(format!("-{}", std::process::id()));
        let dir = base.as_ref().join(file);
        // One left by a failed run, its process id come round again.
        if let Err(e) = remove(&dir) {
            panic!("clearing {}: {e}", dir.display());
        }
        if let Err(e) = fs::create_dir_all(&dir) {
            panic!("making {}: {e}", dir.display());
        }
        Scratch(dir)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl std::ops::Deref for Scratch {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.0
    }
}

impl AsRef<Path> for Scratch {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

impl AsRef<OsStr> for Scratch {
    fn as_ref(&self) -> &OsStr {
        self.0.as_os_str()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!("kept, to be looked at: {}", self.0.display());
        } else if let Err(e) = remove(&self.0) {
            // Said, not swallowed, and no panic in a drop.
            eprintln!("left behind: {}: {e}", self.0.display());
        }
    }
}

/// Removes a tree that may hold read-only folders (what's taken off a disc is), following no
/// link. Nothing there is no error.
fn remove(dir: &Path) -> io::Result<()> {
    match writable(dir).and_then(|()| fs::remove_dir_all(dir)) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        done => done,
    }
}

/// Lets the owner list and empty every folder in the tree.
fn writable(dir: &Path) -> io::Result<()> {
    let meta = fs::symlink_metadata(dir)?;
    if !meta.is_dir() {
        return Ok(());
    }
    let mut p = meta.permissions();
    if p.mode() & 0o700 != 0o700 {
        p.set_mode(p.mode() | 0o700);
        fs::set_permissions(dir, p)?;
    }
    for entry in fs::read_dir(dir)? {
        writable(&entry?.path())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
