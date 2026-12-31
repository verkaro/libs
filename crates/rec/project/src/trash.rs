//! Whole takes in the trash (`docs/utility.md`, "The trash"), and keepers. TRASH moves a take's
//! directory into the project's `trash/`, RESTORE moves it back, and EMPTY TRASH deletes what's
//! there: the one place Dexter deletes audio. `takes.txt` records each of them, and keepers,
//! a line at a time, only appended to. A take's number is never used again: the trash and
//! `takes.txt` keep it taken after the take has gone.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::CString;
use std::fs;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

use core_time::Local;

use crate::{Error, append_lines, take, take_ids_in};

/// Where trashed takes go, in the project directory.
pub const TRASH_DIR: &str = "trash";
/// What happened to the takes: `keep`, `unkeep`, `trash`, `restore`, `delete` and `reel` lines.
pub const TAKES_LOG: &str = "takes.txt";

/// The takes marked as keepers in the project in dir: each take's last `keep` or `unkeep`.
pub fn keepers(dir: &Path) -> BTreeSet<u32> {
    let mut kept = BTreeSet::new();
    for (what, id) in log_lines(dir) {
        match what.as_str() {
            "keep" => kept.insert(id),
            "unkeep" => kept.remove(&id),
            _ => continue,
        };
    }
    kept
}

/// Marks take id as a keeper (on) or not, in `takes.txt`.
pub fn keep(dir: &Path, id: u32, on: bool) -> Result<(), Error> {
    log(dir, if on { "keep" } else { "unkeep" }, id, "")
}

/// The reel each take is on (`docs/reel.md`): its last `reel` line. A take from before reels has
/// none.
pub fn reels(dir: &Path) -> BTreeMap<u32, u32> {
    let text = fs::read_to_string(dir.join(TAKES_LOG)).unwrap_or_default();
    text.lines()
        .filter_map(|l| {
            // `2026-12-26 22:10:00  reel take04  2`
            let mut w = l.split_whitespace().skip(2);
            if w.next()? != "reel" {
                return None;
            }
            let id = w.next()?.strip_prefix("take")?.parse().ok()?;
            Some((id, w.next()?.parse().ok().filter(|&r| r > 0)?))
        })
        .collect()
}

/// Puts take id on reel, in `takes.txt`.
pub fn set_reel(dir: &Path, id: u32, reel: u32) -> Result<(), Error> {
    log(dir, "reel", id, &format!("  {reel}"))
}

/// The takes in the trash, by number.
pub fn trashed(dir: &Path) -> Vec<u32> {
    let trash = dir.join(TRASH_DIR);
    if !trash.is_dir() {
        return Vec::new();
    }
    take_ids_in(&trash).unwrap_or_default()
}

/// Every take number the project has used: its takes, those in the trash, and those
/// `takes.txt` says were deleted.
pub(crate) fn used_ids(dir: &Path) -> BTreeSet<u32> {
    let mut ids: BTreeSet<u32> = take_ids_in(dir).unwrap_or_default().into_iter().collect();
    ids.extend(trashed(dir));
    ids.extend(log_lines(dir).into_iter().filter(|(what, _)| what == "delete").map(|(_, id)| id));
    ids
}

/// Moves take id into the trash, never over anything.
pub fn trash_take(dir: &Path, id: u32) -> Result<(), Error> {
    let from = dir.join(take::dir_name(id));
    if !from.is_dir() {
        return Err(Error(format!("there's no {}", take::dir_name(id))));
    }
    let trash = dir.join(TRASH_DIR);
    match fs::create_dir(&trash) {
        Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(Error::io(&trash, e)),
        _ => {}
    }
    let to = trash.join(take::dir_name(id));
    rename_noreplace(&from, &to).map_err(|e| Error::io(&to, e))?;
    // Only a record: the trash itself keeps the number taken.
    let _ = log(dir, "trash", id, "");
    Ok(())
}

/// Moves take id back out of the trash, never over anything.
pub fn restore_take(dir: &Path, id: u32) -> Result<(), Error> {
    let from = dir.join(TRASH_DIR).join(take::dir_name(id));
    if !from.is_dir() {
        return Err(Error(format!("{} isn't in the trash", take::dir_name(id))));
    }
    let to = dir.join(take::dir_name(id));
    rename_noreplace(&from, &to).map_err(|e| Error::io(&to, e))?;
    let _ = log(dir, "restore", id, "");
    Ok(())
}

/// What EMPTY TRASH deleted: the takes, their files and bytes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Emptied {
    pub takes: Vec<u32>,
    pub files: u64,
    pub bytes: u64,
}

/// Deletes the takes in the trash. Each one's `delete` line is written first, so its number
/// stays taken whatever happens next. Anything else in `trash/` is left alone.
pub fn empty_trash(dir: &Path) -> Result<Emptied, Error> {
    let trash = dir.join(TRASH_DIR);
    let mut done = Emptied::default();
    for id in trashed(dir) {
        let path = trash.join(take::dir_name(id));
        let (files, bytes) = usage(&path);
        log(dir, "delete", id, &format!("  ({files} files, {bytes} bytes)"))?;
        fs::remove_dir_all(&path).map_err(|e| Error::io(&path, e))?;
        done.takes.push(id);
        done.files += files;
        done.bytes += bytes;
    }
    let _ = fs::remove_dir(&trash); // only when nothing else is there
    Ok(done)
}

/// The files under path, and their bytes.
pub fn usage(path: &Path) -> (u64, u64) {
    let (mut files, mut bytes) = (0, 0);
    let Ok(entries) = fs::read_dir(path) else { return (0, 0) };
    for e in entries.flatten() {
        let Ok(t) = e.file_type() else { continue };
        if t.is_dir() {
            let (f, b) = usage(&e.path());
            files += f;
            bytes += b;
        } else if let Ok(m) = e.metadata() {
            files += 1;
            bytes += m.len();
        }
    }
    (files, bytes)
}

/// `takes.txt`'s lines as (what, take number), oldest first.
fn log_lines(dir: &Path) -> Vec<(String, u32)> {
    let text = fs::read_to_string(dir.join(TAKES_LOG)).unwrap_or_default();
    text.lines()
        .filter_map(|l| {
            // `2026-09-30 05:50:01  trash take04`, perhaps with more after.
            let mut w = l.split_whitespace().skip(2);
            let what = w.next()?;
            let id = w.next()?.strip_prefix("take")?.parse().ok()?;
            Some((what.to_string(), id))
        })
        .collect()
}

fn log(dir: &Path, what: &str, id: u32, more: &str) -> Result<(), Error> {
    let line = format!("{}  {what} {}{more}\n", Local::now().date_time(), take::dir_name(id));
    append_lines(&dir.join(TAKES_LOG), &line, true, true)
}

/// Renames from to to, failing if to exists.
fn rename_noreplace(from: &Path, to: &Path) -> io::Result<()> {
    let f = CString::new(from.as_os_str().as_bytes()).map_err(io::Error::other)?;
    let t = CString::new(to.as_os_str().as_bytes()).map_err(io::Error::other)?;
    // SAFETY: renameat2 reads the two C strings it's given.
    let r = unsafe {
        libc::renameat2(libc::AT_FDCWD, f.as_ptr(), libc::AT_FDCWD, t.as_ptr(), libc::RENAME_NOREPLACE)
    };
    if r == 0 {
        return Ok(());
    }
    let e = io::Error::last_os_error();
    if e.raw_os_error() != Some(libc::EINVAL) {
        return Err(e);
    }
    // A file system without RENAME_NOREPLACE: look first.
    if fs::symlink_metadata(to).is_ok() {
        return Err(io::Error::new(io::ErrorKind::AlreadyExists, "already exists"));
    }
    fs::rename(from, to)
}
