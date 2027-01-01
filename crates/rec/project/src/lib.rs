//! A recording project on disk: its settings, its tracks, and its takes. A project is a
//! directory with a `dexter.yaml` and one `takeNN` directory per take:
//!
//! ```text
//! Chamber_Music/
//!   dexter.yaml       settings and track list
//!   notes.md          the user's; never read
//!   dexter.log        what happened (rec-log)
//!   mutes.txt         mute and unmute lines, by track number: the last one for a track holds
//!   phase.txt         flip and unflip lines, by track number: the last one for a track holds
//!                     (a track played with its polarity inverted; never what's recorded)
//!   names.txt         each track's name, by track number: the last one holds, and wins over
//!                     the name in dexter.yaml (which a track starts with)
//!   mixes.txt         each track's level and pan in each mix (docs/monitor.md): the last holds
//!   takes.txt         keep, unkeep, trash, restore, delete and reel lines, by take
//!   take01/
//!     01.wav          one mono WAV per track per recorded segment, by the track's number
//!     01.2.wav        a later segment of track 1 (a punch-in, or a new pass)
//!                     (takes recorded before names went into names.txt have 01-Vln_1.wav:
//!                     the index says which file is where, and the names are as it left them)
//!     segments.txt    which segment is where, oldest first; later ones win; reverted lines
//!                     leave a segment out (its file is kept)
//!     markers.txt     marks, and unmark lines that remove them
//!     info.txt        a description of the take, for people
//!   trash/
//!     take02/         a take in the trash, as it was; RESTORE moves it back
//! ```
//!
//! Nothing recorded is ever overwritten: every audio file is created new, and the index and
//! markers are only appended to. (`info.txt` and the lock are rewritten; `dexter.yaml` is
//! rewritten only after keeping the old one.) Projects recorded by earlier versions open unchanged (`testdata/rec` is one).
//! Dexter doesn't read ekatrk projects (`ekatrk.yaml`), or takes without a `segments.txt`.
//!
//! Moved in from Dexter's `crates/project` on 2026-12-31 (`VENDORED.md`), so vkro's recorder keeps the
//! same projects. The format is Dexter's, and so are its words and the documents named as `docs/…`.
//! All of `dexter.yaml` is read here, strictly, since each recorder opens the other's projects: a
//! tool keeps the lines it has no use for. Rigs, `--init` and where a user's own settings are stay in
//! Dexter. An [`Error`] is words, not an `io::Error`: it's what the person at the deck is told.

mod config;
mod edit;
mod loopback;
mod take;
mod trash;

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub use config::LocateConfig;
pub use config::{
    BANK, Config, FocusriteConfig, JackConfig, MAX_MIX_HW, MAX_MIXES, MixConfig, ModePeriod, Modes,
    SessionMode, TrackConfig, UNPATCHED, bank_input, check_mixes, every_input, input_number, settings_or,
    whole_banks, write_new,
};
pub use config::{CONFIG_NAME, MAX_BUFFER, MIN_RATE, check_rate};
pub use edit::{
    Latencies, ProjectSet, write_interface, write_latencies, write_mixes, write_mode, write_settings,
    write_tracks,
};
pub use file_wav::Format;
pub use loopback::{Loopback, RawLoopback};
pub use take::{Segment, Take};
pub use trash::{
    Emptied, TAKES_LOG, TRASH_DIR, empty_trash, keep, keepers, reels, restore_take, set_reel, trash_take,
    trashed, usage,
};

/// The pieces of `dexter.yaml`'s reader and writer, for a file with the same sections in it: Dexter's
/// rigs.
pub mod parts {
    pub use crate::config::{RawJack, RawMix, RawTrack, create_new, jack_lines, list, load_config, quote};
}

/// The most tracks a project has: three machines of eight (Warren, 2026-12-27; `docs/reel.md`).
pub const MAX_TRACKS: usize = 24;

/// A project error: what went wrong, naming the file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error(pub String);

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

/// One track of the project, resolved against the physical inputs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Track {
    pub name: String,
    /// The JACK port it records.
    pub input: String,
    /// The JACK port its direct out is connected to at the start, or empty.
    pub out: String,
    /// In the monitor mix.
    pub mix: bool,
    /// Frames the input arrives later than JACK reports.
    pub offset: i64,
    /// The file name base, its number: `01`. A name never goes into a file name, so it can be
    /// changed at any time (the export names files from the names as they are then).
    pub file: String,
    /// Its number, from 1: its place in the track list, which hidden tracks keep. Files and
    /// `segments.txt` go by it; the engine counts only the tracks it has.
    pub number: usize,
}

/// What takes need of their project. Shared, so a take can outlive the borrow of its project
/// (the recording side and the playback side each hold their own).
#[derive(Debug)]
pub(crate) struct Shared {
    dir: PathBuf,
    config: Config,
    tracks: Vec<Track>,
    /// What the page can change while the engine runs ([`Live`]): the crossfade (f64 bits).
    crossfade: AtomicU64,
}

impl Shared {
    fn new(dir: &Path, config: Config, tracks: Vec<Track>) -> Shared {
        Shared {
            dir: dir.to_path_buf(),
            crossfade: AtomicU64::new(config.crossfade_ms.to_bits()),
            config,
            tracks,
        }
    }

    fn rate(&self) -> u32 {
        self.config.jack.rate as u32 // validated when the settings load
    }

    pub(crate) fn crossfade_ms(&self) -> f64 {
        f64::from_bits(self.crossfade.load(Ordering::Relaxed))
    }
}

/// What takes are recorded in, always (Warren, 2026-12-26).
pub const FORMAT: Format = Format::S24;

/// The settings a running engine changes when the page saves them: the crossfade, from the next
/// read of a take.
#[derive(Clone)]
pub struct Live(Arc<Shared>);

impl Live {
    pub fn set_crossfade_ms(&self, ms: f64) {
        self.0.crossfade.store(ms.to_bits(), Ordering::Relaxed);
    }
}

/// An open project. Only one process can have a project open.
pub struct Project {
    shared: Arc<Shared>,
    /// Held while the project is open; the lock goes with the process, however it ends.
    _lock: File,
    disk: Arc<Mutex<(u64, Option<Instant>)>>,
}

impl Project {
    /// Opens the project in dir and locks it. inputs are the physical inputs the track list
    /// refers to: JACK's capture ports, or the simulation's.
    pub fn open(dir: impl AsRef<Path>, inputs: &[String]) -> Result<Project, Error> {
        let dir = dir.as_ref();
        let path = dir.join(CONFIG_NAME);
        if !exists(&path) {
            return Err(Error(format!(
                "no {CONFIG_NAME} in {}: run dexter-engine --init there first",
                dir.display()
            )));
        }
        let config = config::load_config(&path)?;
        let tracks = resolve_tracks(inputs, &config.tracks, &read_names(dir))
            .map_err(|e| Error(format!("{}: {e}", path.display())))?;
        let lock = lock_dir(dir)?;
        Ok(Project {
            shared: Arc::new(Shared::new(dir, config, tracks)),
            _lock: lock,
            disk: Arc::new(Mutex::new((0, None))),
        })
    }

    pub fn dir(&self) -> &Path {
        &self.shared.dir
    }

    /// The settings as loaded; [`Project::live`] changes the crossfade after.
    pub fn config(&self) -> &Config {
        &self.shared.config
    }

    /// A handle to change the crossfade while the project is open.
    pub fn live(&self) -> Live {
        Live(self.shared.clone())
    }

    pub fn tracks(&self) -> &[Track] {
        &self.shared.tracks
    }

    /// Each track's slot in the takes (its number less 1), in the engine's order: the tracks'
    /// positions when none is hidden.
    pub fn slots(&self) -> Vec<usize> {
        self.shared.tracks.iter().map(|t| t.number - 1).collect()
    }

    /// The project's sample rate.
    pub fn rate(&self) -> u32 {
        self.shared.rate()
    }

    /// The disk space one track takes per second.
    pub fn bytes_per_track_second(&self) -> u64 {
        self.rate() as u64 * FORMAT.bytes()
    }

    /// The space left on the project's disk, checked at most once a second.
    pub fn disk_free(&self) -> u64 {
        cached_free(&self.shared.dir, &self.disk)
    }

    /// [`Project::disk_free`], for a backend that doesn't keep the project.
    pub fn disk_free_reader(&self) -> impl Fn() -> u64 + Send + Sync + 'static {
        let (dir, cache) = (self.shared.dir.clone(), self.disk.clone());
        move || cached_free(&dir, &cache)
    }

    /// Loads every take in the project, by number. Numbers can have gaps.
    pub fn takes(&self) -> Result<Vec<Take>, Error> {
        self.take_ids()?.into_iter().map(|id| Take::load(self.shared.clone(), id)).collect()
    }

    /// The take directories' numbers, in order.
    fn take_ids(&self) -> Result<Vec<u32>, Error> {
        take_ids_in(&self.shared.dir)
    }

    /// The number after the highest take the project has had: its take directories, the
    /// trash's, and those `takes.txt` names, so a number is never used twice.
    pub fn next_take_id(&self) -> u32 {
        trash::used_ids(&self.shared.dir).last().map_or(1, |n| n + 1)
    }

    /// Loads take id afresh from the disk, as a separate reader: for playback while the take
    /// may be recorded into.
    pub fn load_take(&self, id: u32) -> Result<Take, Error> {
        if self.shared.dir.join(take::dir_name(id)).is_dir() {
            Take::load(self.shared.clone(), id)
        } else {
            Ok(self.new_take(id))
        }
    }

    /// Makes new takes as [`Project::new_take`] does, without borrowing the project: for a
    /// backend that keeps its takes apart from it.
    pub fn take_maker(&self) -> impl Fn(u32) -> Take + Send + Sync + 'static {
        let shared = self.shared.clone();
        move |id| Take::new(shared.clone(), id)
    }

    /// Loads takes afresh as [`Project::load_take`] does, without borrowing the project: for a
    /// playback feeder that keeps its reader apart from the recording side.
    pub fn take_loader(&self) -> impl Fn(u32) -> Result<Take, Error> + Send + Sync + 'static {
        let shared = self.shared.clone();
        move |id| {
            if shared.dir.join(take::dir_name(id)).is_dir() {
                Take::load(shared.clone(), id)
            } else {
                Ok(Take::new(shared.clone(), id))
            }
        }
    }

    /// Take id, which has nothing on disk yet. Its directory is made when something is first
    /// written to it.
    pub fn new_take(&self, id: u32) -> Take {
        Take::new(self.shared.clone(), id)
    }
}

/// Stops two processes using one project at the same time.
fn lock_dir(dir: &Path) -> Result<File, Error> {
    let path = dir.join(".dexter.lock");
    let mut f = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)
        .map_err(|e| Error::io(&path, e))?;
    // A lock this process let go of can be held a moment longer: a child forked by another thread
    // (for `flac`, `sox`) has a copy of the file until it execs, and the lock goes with the copy.
    // So a lock that names this process is waited on briefly before it's called a second Dexter.
    let me = format!("{}", std::process::id());
    let until = Instant::now() + Duration::from_millis(300);
    while f.try_lock().is_err() {
        let pid = fs::read_to_string(&path).unwrap_or_default();
        if pid.trim() != me || Instant::now() >= until {
            return Err(Error(format!(
                "this project is already open in another dexter (pid {})",
                pid.trim()
            )));
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let _ = f.set_len(0);
    let _ = f.write_all(format!("{}\n", std::process::id()).as_bytes());
    Ok(f)
}

fn cached_free(dir: &Path, cache: &Mutex<(u64, Option<Instant>)>) -> u64 {
    let mut d = cache.lock().unwrap_or_else(|e| e.into_inner());
    if d.1.is_none_or(|at| at.elapsed().as_secs() >= 1) {
        if let Some(free) = free_space(dir) {
            d.0 = free;
        }
        d.1 = Some(Instant::now());
    }
    d.0
}

/// The space available to this user on the file system holding dir.
pub fn free_space(dir: &Path) -> Option<u64> {
    let c = std::ffi::CString::new(dir.as_os_str().as_bytes()).ok()?;
    // SAFETY: statvfs only writes the struct it's given.
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(c.as_ptr(), &mut st) } != 0 {
        return None;
    }
    Some(st.f_bavail as u64 * st.f_frsize as u64)
}

/// The project directory's name, even when dir is ".".
pub fn name(dir: &Path) -> String {
    let abs = std::path::absolute(dir).unwrap_or_else(|_| dir.to_path_buf());
    // absolute() keeps "..", which file_name() doesn't see past.
    let abs: PathBuf = abs.components().fold(PathBuf::new(), |mut p, c| {
        match c {
            std::path::Component::ParentDir => {
                p.pop();
            }
            std::path::Component::CurDir => {}
            c => p.push(c),
        }
        p
    });
    abs.file_name().map_or_else(|| "/".to_string(), |n| n.to_string_lossy().into_owned())
}

/// The takes' numbers in the project in dir, in order, without opening it.
pub fn take_ids(dir: &Path) -> Vec<u32> {
    take_ids_in(dir).unwrap_or_default()
}

/// How many takes the project in dir has, without opening it.
pub fn take_count(dir: &Path) -> usize {
    take_ids_in(dir).map_or(0, |ids| ids.len())
}

/// The takes' numbers in dir, in order.
fn take_ids_in(dir: &Path) -> Result<Vec<u32>, Error> {
    let mut ids = Vec::new();
    for e in fs::read_dir(dir).map_err(|e| Error::io(dir, e))? {
        let e = e.map_err(|e| Error::io(dir, e))?;
        let name = e.file_name();
        let Some(n) = name.as_bytes().strip_prefix(b"take") else { continue };
        if n.is_empty() || !n.iter().all(u8::is_ascii_digit) || !e.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        // A number too big to be a take's isn't one.
        if let Ok(id) = std::str::from_utf8(n).unwrap().parse() {
            ids.push(id);
        }
    }
    ids.sort_unstable();
    Ok(ids)
}

const MUTES_NAME: &str = "mutes.txt";

/// The tracks muted in the project in dir, by number: each track's last line in `mutes.txt`.
pub fn read_mutes(dir: &Path) -> std::collections::BTreeSet<usize> {
    let mut muted = std::collections::BTreeSet::new();
    for line in fs::read_to_string(dir.join(MUTES_NAME)).unwrap_or_default().lines() {
        let words: Vec<&str> = line.split_whitespace().collect();
        let (Some(what), Some(n)) = (words.iter().rev().nth(1), words.last().and_then(|n| n.parse().ok()))
        else {
            continue;
        };
        match *what {
            "mute" => muted.insert(n),
            "unmute" => muted.remove(&n),
            _ => continue,
        };
    }
    muted
}

/// The tracks REMUTE brings back in the project in dir, by number: the last `remember` line in
/// `mutes.txt` (none: nothing).
pub fn read_mute_memory(dir: &Path) -> Vec<usize> {
    let text = fs::read_to_string(dir.join(MUTES_NAME)).unwrap_or_default();
    let Some(line) = text.lines().rev().find(|l| l.split_whitespace().nth(2) == Some("remember")) else {
        return Vec::new();
    };
    line.split_whitespace().skip(3).filter_map(|n| n.parse().ok()).collect()
}

/// Appends text, whole lines, to path in one write, and makes it durable when sync. If a crash
/// or a full disk left the file's last line unfinished, a newline ends it first, so the new
/// line is never glued onto the torn one (and lost to the reader with it).
pub(crate) fn append_lines(path: &Path, text: &str, create: bool, sync: bool) -> Result<(), Error> {
    use std::os::unix::fs::FileExt;
    let io = |e| Error::io(path, e);
    let f = OpenOptions::new().read(true).append(true).create(create).open(path).map_err(io)?;
    let len = f.metadata().map_err(io)?.len();
    let mut last = *b"\n";
    if len > 0 {
        f.read_exact_at(&mut last, len - 1).map_err(io)?;
    }
    let b = if last[0] == b'\n' { text.to_string() } else { format!("\n{text}") };
    (&f).write_all(b.as_bytes()).map_err(io)?;
    if sync {
        f.sync_all().map_err(io)?;
    }
    Ok(())
}

/// Appends what REMUTE brings back (track numbers; none: nothing) to `mutes.txt` in dir.
pub fn log_mute_memory(dir: &Path, numbers: &[usize]) -> Result<(), Error> {
    let n: Vec<String> = numbers.iter().map(|n| n.to_string()).collect();
    let line = format!("{}  remember {}", core_time::Local::now().date_time(), n.join(" "));
    append_lines(&dir.join(MUTES_NAME), &format!("{}\n", line.trim_end()), true, false)
}

/// Appends a track's mute (on) or unmute to `mutes.txt` in dir, with the time.
pub fn log_mute(dir: &Path, number: usize, on: bool) -> Result<(), Error> {
    let what = if on { "mute" } else { "unmute" };
    let line = format!("{}  {what} {number}\n", core_time::Local::now().date_time());
    append_lines(&dir.join(MUTES_NAME), &line, true, false)
}

const PHASE_NAME: &str = "phase.txt";

/// The tracks played with their polarity flipped in the project in dir, by number: each track's
/// last line in `phase.txt`. A polarity is a monitoring choice (what Dexter plays and exports),
/// never in the recorded files.
pub fn read_phase(dir: &Path) -> std::collections::BTreeSet<usize> {
    let mut flipped = std::collections::BTreeSet::new();
    for line in fs::read_to_string(dir.join(PHASE_NAME)).unwrap_or_default().lines() {
        let words: Vec<&str> = line.split_whitespace().collect();
        let (Some(what), Some(n)) = (words.iter().rev().nth(1), words.last().and_then(|n| n.parse().ok()))
        else {
            continue;
        };
        match *what {
            "flip" => flipped.insert(n),
            "unflip" => flipped.remove(&n),
            _ => continue,
        };
    }
    flipped
}

/// Appends a track's flip (on) or unflip to `phase.txt` in dir, with the time.
pub fn log_phase(dir: &Path, number: usize, on: bool) -> Result<(), Error> {
    let what = if on { "flip" } else { "unflip" };
    let line = format!("{}  {what} {number}\n", core_time::Local::now().date_time());
    append_lines(&dir.join(PHASE_NAME), &line, true, false)
}

const NAMES_NAME: &str = "names.txt";

/// The longest a track's name is, in characters.
pub const MAX_NAME: usize = 40;

/// A name as it's kept: control characters and runs of spaces become one space, the ends are
/// trimmed, and it's cut to [`MAX_NAME`] characters.
pub fn clean_name(name: &str) -> String {
    let one: Vec<&str> =
        name.split(|c: char| c.is_whitespace() || c.is_control()).filter(|w| !w.is_empty()).collect();
    one.join(" ").chars().take(MAX_NAME).collect::<String>().trim_end().to_string()
}

/// The tracks' names in the project in dir, by number: each track's last line in `names.txt`.
/// They win over the names in `dexter.yaml`.
pub fn read_names(dir: &Path) -> BTreeMap<usize, String> {
    let mut names = BTreeMap::new();
    for line in fs::read_to_string(dir.join(NAMES_NAME)).unwrap_or_default().lines() {
        let Some((_, said)) = line.split_once("  ") else { continue };
        let Some(rest) = said.strip_prefix("name ") else { continue };
        let (n, name) = rest.split_once(' ').unwrap_or((rest, ""));
        if let Ok(n) = n.parse() {
            names.insert(n, clean_name(name));
        }
    }
    names
}

/// Appends a track's name to `names.txt` in dir, with the time. Safe to do while recording:
/// it's one line appended to a file nothing else in a take depends on.
pub fn log_name(dir: &Path, number: usize, name: &str) -> Result<(), Error> {
    let line = format!("{}  name {number} {}\n", core_time::Local::now().date_time(), clean_name(name));
    append_lines(&dir.join(NAMES_NAME), &line, true, false)
}

const MIXES_NAME: &str = "mixes.txt";

/// Where a track starts in a mix: hard to the side its name ends in (" L", "_L", "-L", "left";
/// " R"…), else in the middle.
pub fn default_pan(name: &str) -> f64 {
    let n = name.trim().to_ascii_lowercase();
    let ends = |side: &str, word: &str| {
        n.ends_with(word) || [" ", "_", "-"].iter().any(|sep| n.ends_with(&format!("{sep}{side}")))
    };
    if ends("l", "left") {
        -1.0
    } else if ends("r", "right") {
        1.0
    } else {
        0.0
    }
}

/// A track's level (dB; −80 and below is off) and pan (−1 left to 1 right) in a mix.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MixLevel {
    pub db: f64,
    pub pan: f64,
}

/// The levels kept in `mixes.txt` in dir, by mix name and track number: the last line for each.
pub fn read_mix_levels(dir: &Path) -> std::collections::BTreeMap<(String, usize), MixLevel> {
    let mut kept = std::collections::BTreeMap::new();
    for line in fs::read_to_string(dir.join(MIXES_NAME)).unwrap_or_default().lines() {
        // `DATE TIME  level N DB PAN NAME`: the name is the rest of the line.
        let mut rest = line.trim_start();
        let mut words = Vec::new();
        for _ in 0..6 {
            let Some((w, r)) = rest.split_once(char::is_whitespace) else { break };
            words.push(w);
            rest = r.trim_start();
        }
        let name = rest.trim_end();
        if words.len() < 6 || words[2] != "level" || name.is_empty() {
            continue;
        }
        let (Ok(n), Ok(db), Ok(pan)) = (words[3].parse(), words[4].parse::<f64>(), words[5].parse::<f64>())
        else {
            continue;
        };
        if db.is_finite() && pan.is_finite() {
            kept.insert((name.to_string(), n), MixLevel { db, pan });
        }
    }
    kept
}

/// The interface's other inputs' levels kept in `mixes.txt` in dir (`docs/monitor.md`), by mix
/// name and source (`Analogue 9`), and those muted: the last line for each.
pub fn read_input_levels(
    dir: &Path,
) -> (std::collections::BTreeMap<(String, String), MixLevel>, Vec<String>) {
    let mut kept = std::collections::BTreeMap::new();
    let mut muted: Vec<String> = Vec::new();
    for line in fs::read_to_string(dir.join(MIXES_NAME)).unwrap_or_default().lines() {
        // `DATE TIME  input SOURCE DB PAN MIX` (the source's spaces as `_`), or
        // `DATE TIME  input-mute SOURCE on|off`.
        let w: Vec<&str> = line.split_whitespace().collect();
        match w.get(2) {
            Some(&"input") if w.len() >= 7 => {
                let (Ok(db), Ok(pan)) = (w[4].parse::<f64>(), w[5].parse::<f64>()) else { continue };
                if db.is_finite() && pan.is_finite() {
                    kept.insert((w[6..].join(" "), w[3].replace('_', " ")), MixLevel { db, pan });
                }
            }
            Some(&"input-mute") if w.len() == 5 => {
                let source = w[3].replace('_', " ");
                muted.retain(|m| *m != source);
                if w[4] == "on" {
                    muted.push(source);
                }
            }
            _ => {}
        }
    }
    (kept, muted)
}

/// Appends an input's level and pan in a mix (by its source, `Analogue 9`) to `mixes.txt`.
pub fn log_input_level(dir: &Path, mix: &str, source: &str, l: MixLevel) -> Result<(), Error> {
    let line = format!(
        "{}  input {} {:.1} {:.2} {mix}\n",
        core_time::Local::now().date_time(),
        source.replace(' ', "_"),
        l.db,
        l.pan
    );
    append_lines(&dir.join(MIXES_NAME), &line, true, false)
}

/// Appends an input's mute (every mix) to `mixes.txt`.
pub fn log_input_mute(dir: &Path, source: &str, on: bool) -> Result<(), Error> {
    let line = format!(
        "{}  input-mute {} {}\n",
        core_time::Local::now().date_time(),
        source.replace(' ', "_"),
        if on { "on" } else { "off" }
    );
    append_lines(&dir.join(MIXES_NAME), &line, true, false)
}

/// The mixes' output levels kept in `mixes.txt` in dir (`docs/monitor-page.md`), by the mix's
/// name (one following another included): the last line for each.
pub fn read_out_levels(dir: &Path) -> std::collections::BTreeMap<String, f64> {
    let mut kept = std::collections::BTreeMap::new();
    for line in fs::read_to_string(dir.join(MIXES_NAME)).unwrap_or_default().lines() {
        // `DATE TIME  out DB NAME`: the name is the rest of the line.
        let w: Vec<&str> = line.split_whitespace().collect();
        if w.len() >= 5
            && w[2] == "out"
            && let Ok(db) = w[3].parse::<f64>()
            && db.is_finite()
        {
            kept.insert(w[4..].join(" "), db);
        }
    }
    kept
}

/// TALK's level kept in `mixes.txt` in dir (`docs/screen.md`, "Talkback"): the last line's.
pub fn read_talk_level(dir: &Path) -> Option<f64> {
    let mut kept = None;
    for line in fs::read_to_string(dir.join(MIXES_NAME)).unwrap_or_default().lines() {
        // `DATE TIME  talk DB`.
        let w: Vec<&str> = line.split_whitespace().collect();
        if w.len() == 4
            && w[2] == "talk"
            && let Ok(db) = w[3].parse::<f64>()
            && db.is_finite()
        {
            kept = Some(db);
        }
    }
    kept
}

/// Appends TALK's level to `mixes.txt` in dir.
pub fn log_talk_level(dir: &Path, db: f64) -> Result<(), Error> {
    let line = format!("{}  talk {db:.1}\n", core_time::Local::now().date_time());
    append_lines(&dir.join(MIXES_NAME), &line, true, false)
}

/// Appends a mix's output level (by its name) to `mixes.txt` in dir.
pub fn log_out_level(dir: &Path, mix: &str, db: f64) -> Result<(), Error> {
    let line = format!("{}  out {db:.1} {mix}\n", core_time::Local::now().date_time());
    append_lines(&dir.join(MIXES_NAME), &line, true, false)
}

/// Appends a track's level and pan in a mix (track number, mix name) to `mixes.txt` in dir.
pub fn log_mix_level(dir: &Path, mix: &str, number: usize, l: MixLevel) -> Result<(), Error> {
    let line =
        format!("{}  level {number} {:.1} {:.2} {mix}\n", core_time::Local::now().date_time(), l.db, l.pan);
    append_lines(&dir.join(MIXES_NAME), &line, true, false)
}

/// The slots (track numbers less 1) any take in dir has audio for: a track that's never been
/// recorded is empty, for HIDE EMPTY.
pub fn recorded_slots(dir: &Path) -> Result<std::collections::BTreeSet<usize>, Error> {
    let mut slots = std::collections::BTreeSet::new();
    for id in take_ids_in(dir)? {
        slots.extend(read_take(dir, id)?.segments.iter().map(|s| s.track));
    }
    Ok(slots)
}

/// Loads take id from the project in dir for reading only, without opening (and locking) the
/// project: for export, which runs beside the engine. The take can't be recorded into.
pub fn read_take(dir: &Path, id: u32) -> Result<Take, Error> {
    read_take_in(dir, dir, id)
}

/// Loads take id from the project in dir's trash, as [`read_take`] does.
pub fn read_trashed_take(dir: &Path, id: u32) -> Result<Take, Error> {
    read_take_in(dir, &dir.join(TRASH_DIR), id)
}

/// Loads take id of the project in dir from the directory takes.
fn read_take_in(dir: &Path, takes: &Path, id: u32) -> Result<Take, Error> {
    let path = dir.join(CONFIG_NAME);
    if !exists(&path) {
        return Err(Error(format!("no {CONFIG_NAME} in {}", dir.display())));
    }
    let config = config::load_config(&path)?;
    let shared = Arc::new(Shared::new(takes, config, Vec::new()));
    if !shared.dir.join(take::dir_name(id)).is_dir() {
        return Err(Error(format!("no {} in {}", take::dir_name(id), takes.display())));
    }
    Take::load(shared, id)
}

fn exists(path: &Path) -> bool {
    fs::metadata(path).is_ok()
}

/// A settings file's tracks, resolved against the physical inputs as [`Project::open`] does, but
/// without opening (and locking) the project: for tools that only read it.
pub fn tracks_of(config: &Config, phys: &[String]) -> Result<Vec<Track>, Error> {
    resolve_tracks(phys, &config.tracks, &BTreeMap::new()).map_err(Error)
}

/// Turns the track list into tracks, each with one input and a file name. With no list, every
/// physical input is a track ([`config::every_input`]).
///
/// A track's name is its place in `names` (by number) if it has one there, else the list's.
fn resolve_tracks(
    phys: &[String],
    list: &[TrackConfig],
    names: &BTreeMap<usize, String>,
) -> Result<Vec<Track>, String> {
    let all: Vec<TrackConfig>;
    let list = if list.is_empty() {
        if phys.is_empty() {
            return Err("no physical inputs, and no track list".into());
        }
        all = config::every_input(phys);
        &all
    } else {
        list
    };
    if list.len() > MAX_TRACKS {
        return Err(config::too_many(list.len()));
    }
    let mut tracks = Vec::new();
    for (i, tc) in list.iter().enumerate() {
        if tc.hidden {
            continue;
        }
        let file = format!("{:02}", i + 1);
        let name = names.get(&(i + 1)).unwrap_or(&tc.name);
        if tc.input.trim() == config::UNPATCHED {
            tracks.push(Track {
                name: name.clone(),
                input: String::new(),
                out: tc.out.clone(),
                mix: tc.in_mix(),
                offset: tc.offset,
                file,
                number: i + 1,
            });
            continue;
        }
        let n = config::input_number(&tc.input, phys.len()).map(|n| n.to_string());
        let src = resolve_inputs(phys, &[n.as_deref().unwrap_or(&tc.input)])
            .map_err(|e| format!("track {}: {e}", i + 1))?;
        if src.len() != 1 {
            return Err(format!(
                "track {}: input {} is {} inputs; give each track one",
                i + 1,
                quote(&tc.input),
                src.len()
            ));
        }
        tracks.push(Track {
            name: name.clone(),
            input: src.into_iter().next().unwrap(),
            out: tc.out.clone(),
            mix: tc.in_mix(),
            offset: tc.offset,
            file,
            number: i + 1,
        });
    }
    if tracks.is_empty() {
        return Err("every track is hidden: show one".into());
    }
    Ok(tracks)
}

/// A track's name as it goes into a file name: runs of anything but letters, digits and `._+-`
/// become `_`, without `_` or `.` at the ends.
pub fn file_name_part(name: &str) -> String {
    let mut s = String::new();
    let mut in_run = false;
    for c in name.trim().chars() {
        if c.is_ascii_alphanumeric() || "._+-".contains(c) {
            s.push(c);
            in_run = false;
        } else if !in_run {
            s.push('_');
            in_run = true;
        }
    }
    let s = s.trim_matches(['_', '.']);
    if s.is_empty() { "track".into() } else { s.into() }
}

/// Turns numbers from the physical input list (1-based), ranges like `3-10`, and port names
/// into port names.
fn resolve_inputs(phys: &[String], items: &[&str]) -> Result<Vec<String>, String> {
    let mut src = Vec::new();
    for item in items {
        let item = item.trim();
        if item.is_empty() {
            continue;
        }
        let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
        let (a, b) = match item.split_once('-') {
            Some((a, b)) if digits(a) && digits(b) => (a, b),
            None if digits(item) => (item, item),
            // A port name; connecting reports it if it's wrong.
            _ => {
                src.push(item.to_string());
                continue;
            }
        };
        // A number too big to parse is out of range too.
        let (a, b): (usize, usize) = (a.parse().unwrap_or(0), b.parse().unwrap_or(0));
        if a < 1 || b < a || b > phys.len() {
            return Err(format!("input {item}: inputs are numbered 1 to {}", phys.len()));
        }
        src.extend_from_slice(&phys[a - 1..b]);
    }
    if src.is_empty() {
        return Err("no input".into());
    }
    Ok(src)
}

/// s in double quotes, escaped as JSON.
fn quote(s: &str) -> String {
    serde_json::to_string(s).unwrap()
}

#[cfg(test)]
mod moved;
#[cfg(test)]
mod tests;
