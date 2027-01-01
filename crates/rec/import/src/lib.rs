//! Import (Dexter's `docs/utility.md`, "Import"): audio files, uploaded into the project's `.import/`,
//! written onto a take's tracks at 0:00. A WAV at the project's rate is read as it is; FLAC is
//! decoded by `flac`; anything else, or another rate, is converted by `sox`, else `ffmpeg`. The
//! deck's tracks are mono, so each channel goes onto a track of its own, the tracks following
//! on from the first chosen. What's written is new segments, as a punch's are: they play over
//! what's there, which stays on disk.
//!
//! It runs in the engine, on a thread of its own at a low priority, one import at a time,
//! waiting whenever the transport rolls; it says what it does in the engine's log.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use file_wav::Reader;
use rec_log::Log;
use rec_protocol::{ExportState, ImportRequest, Refusal};
use rec_tape::Tape;

/// Where uploads wait in a project, and the converted copies beside them.
pub const UPLOADS: &str = ".import";

/// What stopping says.
const STOPPED: &str = "import stopped";

/// One import, as the engine starts it.
pub struct Job {
    /// The project's directory, where the tracks' names are kept (`names.txt`).
    pub dir: PathBuf,
    /// The uploads, in order, and their names as the user had them (for the log).
    pub files: Vec<PathBuf>,
    pub names: Vec<String>,
    /// The take, and the engine's first track (its position) and how many tracks it has.
    pub take: u32,
    pub first: usize,
    pub tracks: usize,
    /// The tracks' numbers, for what's said.
    pub numbers: Vec<usize>,
    pub rate: u32,
    /// The longest a file can be, in frames: to the reel's end (`docs/reel.md`; the engine sets
    /// it). None: any length.
    pub room: Option<i64>,
    pub tape: Arc<Tape>,
    pub log: Arc<Log>,
}

/// A job for req, onto the project in dir (take 0: the engine sets it): its files must be
/// uploads in `.import/`, and its first track one the engine has (numbers: its tracks').
pub fn job(
    dir: &Path,
    req: &ImportRequest,
    numbers: &[usize],
    rate: u32,
    tape: Arc<Tape>,
    log: Arc<Log>,
) -> Result<Job, Refusal> {
    let bad = |m: String| Err(Refusal::Other(m));
    if req.files.is_empty() {
        return bad("no files to import".into());
    }
    let mut files = Vec::new();
    for f in &req.files {
        let simple = !f.is_empty() && !f.starts_with('.') && !f.contains('/') && f != "..";
        let path = dir.join(UPLOADS).join(f);
        if !simple || !path.is_file() {
            return bad(format!("no upload {f:?}: upload the files again"));
        }
        files.push(path);
    }
    let Some(first) = numbers.iter().position(|&n| n == req.track as usize) else {
        return bad(format!("no track {} to import onto", req.track));
    };
    let names =
        (0..files.len()).map(|i| req.names.get(i).cloned().unwrap_or_else(|| req.files[i].clone())).collect();
    Ok(Job {
        dir: dir.to_path_buf(),
        files,
        names,
        take: 0,
        first,
        tracks: numbers.len(),
        numbers: numbers.to_vec(),
        rate,
        room: None,
        tape,
        log,
    })
}

/// Removes what's left in dir's `.import/`: uploads never imported, from before this engine.
pub fn clear_uploads(dir: &Path) {
    let _ = fs::remove_dir_all(dir.join(UPLOADS));
}

/// What an import wrote into: the take, its length now, and the tracks (the engine's) it wrote.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Grown {
    pub take: u32,
    pub length: i64,
    pub tracks: Vec<usize>,
}

/// The engine's imports: at most one under way.
#[derive(Default)]
pub struct Imports {
    shared: Arc<Shared>,
}

#[derive(Default)]
struct Shared {
    state: Mutex<Option<ExportState>>,
    rolling: AtomicBool,
    cancel: AtomicBool,
    /// A take that grew, and the tracks (the engine's) with audio on them now: the engine's
    /// loop tells the deck.
    grown: Mutex<Option<Grown>>,
    /// Tracks were named after files: the engine's loop tells its deck, which tells the pages.
    renamed: AtomicBool,
}

impl Imports {
    pub fn start(&self, job: Job) -> Result<(), Refusal> {
        {
            let mut st = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
            if st.is_some() {
                return Err(Refusal::Importing);
            }
            *st =
                Some(ExportState { take: job.take, total: job.files.len() as u32, ..ExportState::default() });
        }
        self.shared.cancel.store(false, Ordering::Relaxed);
        let shared = self.shared.clone();
        let spawned = thread::Builder::new().name("import".into()).spawn(move || {
            lower_priority();
            let (log, take, files) = (job.log.clone(), job.take, job.files.clone());
            let name = format!("take{take:02}");
            match run(&job, &shared) {
                Ok(said) => log.warn(format!("{name}: imported {said}")),
                Err(e) if e == STOPPED => log.warn(format!("{name}: import stopped")),
                Err(e) => log.warn(format!("{name}: import failed: {e}")),
            }
            for f in files {
                let _ = fs::remove_file(f);
            }
            *shared.state.lock().unwrap_or_else(|e| e.into_inner()) = None;
        });
        if let Err(e) = spawned {
            *self.shared.state.lock().unwrap_or_else(|e| e.into_inner()) = None;
            return Err(Refusal::Other(format!("can't start the import: {e}")));
        }
        Ok(())
    }

    pub fn stop(&self) -> Result<(), Refusal> {
        if self.state().is_none() {
            return Err(Refusal::NotImporting);
        }
        self.shared.cancel.store(true, Ordering::Relaxed);
        Ok(())
    }

    /// The import under way, for the state.
    pub fn state(&self) -> Option<ExportState> {
        *self.shared.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Says whether the transport rolls: the engine's loop calls it.
    pub fn set_rolling(&self, rolling: bool) {
        self.shared.rolling.store(rolling, Ordering::Relaxed);
    }

    /// A take an import made longer, once: the engine tells its deck.
    pub fn take_grown(&self) -> Option<Grown> {
        self.shared.grown.lock().unwrap_or_else(|e| e.into_inner()).take()
    }

    /// Whether an import named tracks since this was last asked, once: the engine tells its deck.
    pub fn take_renamed(&self) -> bool {
        self.shared.renamed.swap(false, Ordering::Relaxed)
    }
}

/// A file ready to write: a WAV at the project's rate, and whether it was converted, by what.
struct Ready {
    path: PathBuf,
    channels: usize,
    made: bool,
    note: String,
}

fn run(job: &Job, sh: &Shared) -> Result<String, String> {
    let work = job.files.first().and_then(|f| f.parent()).map(Path::to_path_buf).unwrap_or_default();
    let mut ready = Vec::new();
    let result = (|| {
        // Every file ready first, so a file that can't be read, or too few tracks, stops the
        // import before anything is written.
        for (i, f) in job.files.iter().enumerate() {
            wait(sh)?;
            let name = job.names.get(i).cloned().unwrap_or_else(|| f.display().to_string());
            let r = prepare(f, job.rate, &work, i).map_err(|e| format!("{name}: {e}"))?;
            ready.push(r);
        }
        let needed: usize = ready.iter().map(|r| r.channels).sum();
        let room = job.tracks.saturating_sub(job.first);
        if needed > room {
            let n = job.numbers.get(job.first).copied().unwrap_or(job.first + 1);
            return Err(format!(
                "the files have {needed} channels, and there are {room} tracks from track {n} on: add tracks (ADD 8 TRACKS), or start further up"
            ));
        }
        if let Some(max) = job.room {
            for (i, r) in ready.iter().enumerate() {
                let frames = Reader::open_any(&r.path).map_err(|e| e.to_string())?.frames() as i64;
                if frames > max {
                    let long = |f: i64| {
                        let s = f / job.rate.max(1) as i64;
                        format!("{}:{:02}", s / 60, s % 60)
                    };
                    return Err(format!(
                        "{} is {} long, and the reel has {} for it: put on a new reel, or shorten it",
                        job.names.get(i).cloned().unwrap_or_default(),
                        long(frames),
                        long(max)
                    ));
                }
            }
        }
        let mut track = job.first;
        let mut longest = 0i64;
        let mut said = Vec::new();
        for (i, r) in ready.iter().enumerate() {
            let name = job.names.get(i).cloned().unwrap_or_default();
            let frames = write(job, sh, r, track)?;
            longest = longest.max(frames);
            // Told file by file, so a later file that fails still leaves these shown as recorded.
            *sh.grown.lock().unwrap_or_else(|e| e.into_inner()) = Some(Grown {
                take: job.take,
                length: longest,
                tracks: (job.first..track + r.channels).collect(),
            });
            name_tracks(job, sh, &name, track, r.channels);
            let (a, b) = (job.numbers[track], job.numbers[track + r.channels - 1]);
            let onto = if a == b { format!("track {a}") } else { format!("tracks {a}-{b}") };
            job.log.print(format!("take{:02}: import: {name} onto {onto}{}", job.take, r.note));
            said.push(onto);
            track += r.channels;
            if let Some(s) = sh.state.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
                s.done = i as u32 + 1;
            }
        }
        let files = if ready.len() == 1 { "1 file".to_string() } else { format!("{} files", ready.len()) };
        Ok(format!("{files}, onto {}", said.join(", ")))
    })();
    for r in ready.iter().filter(|r| r.made) {
        let _ = fs::remove_file(&r.path);
    }
    result
}

/// A file's name for the track it goes onto: the name the user had it as, without its extension
/// and with its underscores as spaces (`guide_vox.wav` is `guide vox`).
pub fn track_name_of(file_name: &str) -> String {
    let stem = Path::new(file_name).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    rec_project::clean_name(&stem.replace('_', " "))
}

/// Names the tracks a file went onto (from the engine's track `first`, `channels` of them) after
/// the file: one channel, its name; two, with L and R after it (which the mixes pan by); more,
/// numbered. Kept in `names.txt`, over what the tracks were called.
fn name_tracks(job: &Job, sh: &Shared, file_name: &str, first: usize, channels: usize) {
    let base = track_name_of(file_name);
    if base.is_empty() {
        return;
    }
    for c in 0..channels {
        let name = match (channels, c) {
            (1, _) => base.clone(),
            (2, 0) => format!("{base} L"),
            (2, _) => format!("{base} R"),
            _ => format!("{base} {}", c + 1),
        };
        let n = job.numbers[first + c];
        match rec_project::log_name(&job.dir, n, &name) {
            Ok(()) => job.log.print(format!("track {n} is named {}", rec_project::clean_name(&name))),
            Err(e) => job.log.warn(format!("track {n}'s name isn't kept: {}", e.0)),
        }
    }
    sh.renamed.store(true, Ordering::Relaxed);
}

/// Waits while the transport rolls; stops when asked.
fn wait(sh: &Shared) -> Result<(), String> {
    let mut said = false;
    loop {
        if sh.cancel.load(Ordering::Relaxed) {
            return Err(STOPPED.into());
        }
        if !sh.rolling.load(Ordering::Relaxed) {
            if said {
                set_waiting(sh, false);
            }
            return Ok(());
        }
        if !said {
            set_waiting(sh, true);
            said = true;
        }
        thread::sleep(Duration::from_millis(250));
    }
}

fn set_waiting(sh: &Shared, waiting: bool) {
    if let Some(s) = sh.state.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        s.waiting = waiting;
    }
}

/// Writes a ready file's channels onto the engine's tracks from track, at 0:00, a second at a
/// time. Returns its length in frames.
fn write(job: &Job, sh: &Shared, r: &Ready, track: usize) -> Result<i64, String> {
    let mut rd = Reader::open_any(&r.path).map_err(|e| e.to_string())?;
    let frames = rd.frames() as i64;
    let block = job.rate.max(1) as usize;
    let mut bufs = vec![vec![0f32; block]; r.channels];
    let mut pos = 0i64;
    while pos < frames {
        wait(sh)?;
        let n = ((frames - pos) as usize).min(block);
        for b in bufs.iter_mut() {
            b.resize(n, 0.0);
        }
        rd.read_channels(pos, &mut bufs);
        for (c, b) in bufs.iter().enumerate() {
            job.tape.import(job.take, track + c, pos, b);
        }
        pos += n as i64;
    }
    for c in 0..r.channels {
        job.tape.end(job.take, track + c);
    }
    let err = job.tape.write_error();
    if !err.is_empty() {
        return Err(err);
    }
    Ok(frames)
}

/// Makes f ready to write: a WAV at rate, converted into work if need be.
fn prepare(f: &Path, rate: u32, work: &Path, i: usize) -> Result<Ready, String> {
    let mut head = [0u8; 12];
    let n = fs::File::open(f)
        .and_then(|mut h| std::io::Read::read(&mut h, &mut head))
        .map_err(|e| e.to_string())?;
    let head = &head[..n];
    let wav = head.len() == 12 && &head[..4] == b"RIFF" && &head[8..] == b"WAVE";
    // A WAV Dexter reads, at the project's rate: as it is.
    if wav
        && let Ok(r) = Reader::open_any(f)
        && r.rate() == rate
    {
        return Ok(Ready {
            path: f.to_path_buf(),
            channels: r.channels() as usize,
            made: false,
            note: String::new(),
        });
    }
    // FLAC: decoded by flac, then as a WAV.
    if head.starts_with(b"fLaC") {
        let out = work.join(format!(".decoded-{}-{i}.wav", std::process::id()));
        let _ = fs::remove_file(&out);
        tool("flac", Command::new("flac").args(["--decode", "--silent", "--force", "-o"]).arg(&out).arg(f))
            .map_err(|e| {
            if e.contains("isn't installed") {
                "decoding FLAC needs flac: sudo apt install flac".into()
            } else {
                e
            }
        })?;
        if let Ok(r) = Reader::open_any(&out)
            && r.rate() == rate
        {
            return Ok(Ready { path: out, channels: r.channels() as usize, made: true, note: String::new() });
        }
        let r = convert(&out, rate, work, i);
        let _ = fs::remove_file(&out);
        return r;
    }
    convert(f, rate, work, i)
}

/// Converts f to a 32-bit float WAV at rate, with sox, else ffmpeg.
fn convert(f: &Path, rate: u32, work: &Path, i: usize) -> Result<Ready, String> {
    let out = work.join(format!(".converted-{}-{i}.wav", std::process::id()));
    let _ = fs::remove_file(&out);
    let from = Reader::open_any(f).map(|r| r.rate()).ok();
    let sox = || {
        tool(
            "sox",
            Command::new("sox").arg("-q").arg(f).args(["-e", "floating-point", "-b", "32"]).arg(&out).args([
                "rate",
                "-v",
                &rate.to_string(),
            ]),
        )
    };
    let ffmpeg = || {
        tool(
            "ffmpeg",
            Command::new("ffmpeg")
                .args(["-nostdin", "-hide_banner", "-loglevel", "error", "-y", "-i"])
                .arg(f)
                .args(["-ar", &rate.to_string(), "-c:a", "pcm_f32le"])
                .arg(&out),
        )
    };
    let by = match sox() {
        Ok(()) => "sox",
        Err(sox_err) => match ffmpeg() {
            Ok(()) => "ffmpeg",
            Err(ff_err) => {
                let _ = fs::remove_file(&out);
                let missing = |e: &str| e.contains("isn't installed");
                return Err(if missing(&sox_err) && missing(&ff_err) {
                    format!(
                        "{}; converting it needs sox or ffmpeg: sudo apt install sox",
                        match from {
                            Some(r) => format!("it's at {r} Hz, and the project at {rate} Hz"),
                            None => "it isn't a WAV or FLAC file".into(),
                        }
                    )
                } else if missing(&sox_err) {
                    ff_err
                } else {
                    sox_err
                });
            }
        },
    };
    let r = Reader::open_any(&out).map_err(|e| format!("{by} made something Dexter can't read: {e}"))?;
    let note = match from {
        Some(r0) if r0 != rate => format!(" (converted from {r0} Hz by {by})"),
        _ => format!(" (converted by {by})"),
    };
    Ok(Ready { path: out, channels: r.channels() as usize, made: true, note })
}

/// Runs a program to its end; its error output, or that it isn't installed.
fn tool(name: &str, c: &mut Command) -> Result<(), String> {
    let out = c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).output();
    match out {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err(format!("{name} isn't installed")),
        Err(e) => Err(format!("can't run {name}: {e}")),
        Ok(o) if o.status.success() => Ok(()),
        Ok(o) => {
            let err = String::from_utf8_lossy(&o.stderr);
            Err(format!(
                "{name}: {}",
                err.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("failed").trim()
            ))
        }
    }
}

/// This thread, and the programs it starts, below the rest of the engine: nice 10.
fn lower_priority() {
    // SAFETY: gettid and setpriority on this thread only.
    unsafe {
        let tid = libc::syscall(libc::SYS_gettid) as libc::id_t;
        libc::setpriority(libc::PRIO_PROCESS, tid, 10);
    }
}

#[cfg(test)]
mod tests;
