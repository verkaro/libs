//! The PROJECT and TRACKS tabs, as both backends answer them (`docs/utility.md`): `dexter.yaml`
//! as it is now, and saving changes to it. The crossfade and the format take effect at once (the next read of
//! a take, the next take); the buffer and the monitor at the next engine start, so they're
//! listed as pending until then.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use rec_deck::{Audio, Deck};
use rec_log::Log;
use rec_project::{
    Config, Error, Live, MAX_MIXES, MAX_TRACKS, MixConfig, MixLevel, Project, ProjectSet, TrackConfig,
    UNPATCHED, recorded_slots, settings_or, write_mixes, write_settings, write_tracks,
};
use rec_protocol::{
    Command, Engine, InterfaceInfo, MixDef, MixStrip, Mode, ProjectChange, ProjectInfo, ProjectJack, Refusal,
    TrackEdit, TrackEntry, TrackList, saved_input,
};

/// Reads a project's settings, and says where from, as [`rec_project::settings_or`] does.
type Settings = fn(&Path) -> Result<(Config, String), Error>;

/// A project's settings, for an engine that has it open.
pub struct Desk {
    dir: PathBuf,
    settings: Settings,
    live: Live,
    /// What the engine started with, which a change waits for the next start to replace.
    buffer: f64,
    /// With the patch bay's changes since, which are made at once.
    monitor: std::sync::Mutex<Vec<String>>,
    /// The outputs the monitor can go to, and the inputs tracks can record.
    outputs: Vec<String>,
    inputs: Vec<String>,
    /// The track list the engine started with (none listed: every input, as then), with the
    /// direct outs the patch bay has changed since, which take effect at once.
    tracks: std::sync::Mutex<Vec<TrackConfig>>,
    log: Arc<Log>,
    /// The mixes' names as the engine runs them, and what keeps their levels in `mixes.txt`.
    mix_names: Mutex<Vec<String>>,
    /// The mixes the engine started with, with PATCH's changes since; and the mixes renamed
    /// since (old name, new), whose levels are kept under the new name.
    mixes_started: Mutex<Vec<MixConfig>>,
    renamed: Mutex<Vec<(String, String)>>,
    mix_notes: Mutex<Option<mpsc::Sender<MixNote>>>,
    mix_writer: Mutex<Option<thread::JoinHandle<()>>>,
    /// The Focusrite the engine runs on, if it is on one; and its `focusrite:` as started.
    interface: Mutex<Option<InterfaceInfo>>,
    focusrite_started: rec_project::FocusriteConfig,
}

/// For the thread that keeps the mixes' levels: a track's level changed, or an interface
/// input's, or write everything now.
enum MixNote {
    Level(String, usize, MixLevel),
    Input(String, String, MixLevel),
    Out(String, f64),
    Talk(f64),
    Flush(mpsc::Sender<()>),
}

/// What a level noted is of: a track (by number), an input (by source), or the mix's output.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Strip {
    Track(usize),
    Input(String),
    Out,
    /// TALK's level, the talkback's in every mix hearing it.
    Talk,
}

/// A level is written once it's been still this long, so a fader moved by hand is one line.
const MIX_STILL: Duration = Duration::from_secs(1);

/// Writes the levels noted to `mixes.txt` in dir as each comes to rest, and everything at a
/// flush or when the notes end.
fn keep_mix_levels(dir: PathBuf, log: Arc<Log>, rx: mpsc::Receiver<MixNote>) {
    let mut pending: BTreeMap<(String, Strip), (MixLevel, Instant)> = BTreeMap::new();
    let write = |pending: &mut BTreeMap<(String, Strip), (MixLevel, Instant)>, all: bool| {
        let now = Instant::now();
        let due: Vec<_> = pending
            .iter()
            .filter(|(_, (_, at))| all || now >= *at + MIX_STILL)
            .map(|(k, _)| k.clone())
            .collect();
        for k in due {
            let (l, _) = pending.remove(&k).unwrap();
            let (kept, what) = match &k.1 {
                Strip::Track(n) => (rec_project::log_mix_level(&dir, &k.0, *n, l), format!("track {n}")),
                Strip::Input(s) => (rec_project::log_input_level(&dir, &k.0, s, l), s.clone()),
                Strip::Out => (rec_project::log_out_level(&dir, &k.0, l.db), "the output".into()),
                Strip::Talk => (rec_project::log_talk_level(&dir, l.db), "TALK".into()),
            };
            if let Err(e) = kept {
                let mix = if k.0.is_empty() { String::new() } else { format!(" in {}", k.0) };
                log.warn(format!("{what}'s level{mix} isn't kept for next time: {}", e.0));
            }
        }
    };
    loop {
        let wait = pending
            .values()
            .map(|(_, at)| *at + MIX_STILL)
            .min()
            .map_or(Duration::from_secs(3600), |t| t.saturating_duration_since(Instant::now()));
        match rx.recv_timeout(wait) {
            Ok(MixNote::Level(mix, n, l)) => {
                pending.insert((mix, Strip::Track(n)), (l, Instant::now()));
            }
            Ok(MixNote::Input(mix, source, l)) => {
                pending.insert((mix, Strip::Input(source)), (l, Instant::now()));
            }
            Ok(MixNote::Out(mix, db)) => {
                pending.insert((mix, Strip::Out), (MixLevel { db, pan: 0.0 }, Instant::now()));
            }
            Ok(MixNote::Talk(db)) => {
                pending.insert((String::new(), Strip::Talk), (MixLevel { db, pan: 0.0 }, Instant::now()));
            }
            Ok(MixNote::Flush(ack)) => {
                write(&mut pending, true);
                let _ = ack.send(());
            }
            Err(mpsc::RecvTimeoutError::Timeout) => write(&mut pending, false),
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                write(&mut pending, true);
                return;
            }
        }
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        self.mix_notes.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(t) = self.mix_writer.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = t.join();
        }
    }
}

impl Desk {
    pub fn new(p: &Project, inputs: Vec<String>, outputs: Vec<String>, log: Arc<Log>) -> Desk {
        let tracks = named(p.dir(), listed(&p.config().tracks, &inputs));
        let (tx, rx) = mpsc::channel();
        let (dir, l) = (p.dir().to_path_buf(), log.clone());
        let writer =
            thread::Builder::new().name("mixes".into()).spawn(move || keep_mix_levels(dir, l, rx)).ok();
        Desk {
            mix_names: Mutex::new(Vec::new()),
            mixes_started: Mutex::new(p.config().mixes_all()),
            renamed: Mutex::new(Vec::new()),
            mix_notes: Mutex::new(Some(tx)),
            mix_writer: Mutex::new(writer),
            inputs,
            tracks: std::sync::Mutex::new(tracks),
            dir: p.dir().to_path_buf(),
            settings: |dir| settings_or(dir, None),
            live: p.live(),
            buffer: p.config().buffer,
            monitor: std::sync::Mutex::new(p.config().monitor.clone()),
            outputs,
            log,
            interface: Mutex::new(None),
            focusrite_started: p.config().focusrite,
        }
    }

    /// Reads the settings by read from now on, for a tool whose new projects have a template: it counts only
    /// if `dexter.yaml` has gone from under the open project.
    pub fn settings_by(mut self, read: Settings) -> Desk {
        self.settings = read;
        self
    }

    /// The Focusrite the engine runs on (`docs/monitor.md`), for PROJECT.
    pub fn set_interface(&self, i: Option<InterfaceInfo>) {
        *self.interface.lock().unwrap_or_else(|e| e.into_inner()) = i;
    }

    /// The mix a level is kept under: its name now, after any rename since the start.
    fn kept_name(&self, name: &str) -> String {
        let renamed = self.renamed.lock().unwrap_or_else(|e| e.into_inner());
        renamed.iter().rev().find(|(f, _)| *f == name).map_or(name.to_string(), |(_, t)| t.clone())
    }

    /// Keeps an interface input's level in a mix (by the mix's name as the engine runs it), when
    /// it's been still a second.
    pub fn note_input(&self, mix: &str, source: &str, db: f64, pan: f64) {
        self.note_mix(MixNote::Input(self.kept_name(mix), source.to_string(), MixLevel { db, pan }));
    }

    /// Keeps a mix's output level (by its name as the engine runs it, one following another
    /// included), when it's been still a second.
    pub fn note_out(&self, mix: &str, db: f64) {
        self.note_mix(MixNote::Out(self.kept_name(mix), db));
    }

    /// Keeps TALK's level, once it comes to rest.
    pub fn note_talk(&self, db: f64) {
        self.note_mix(MixNote::Talk(db));
    }

    /// TALK's level as kept with the project; 0 dB with none.
    pub fn talk_level(&self) -> f64 {
        rec_project::read_talk_level(&self.dir).unwrap_or(0.0)
    }

    /// Keeps an interface input's mute.
    pub fn note_input_mute(&self, source: &str, on: bool) {
        if let Err(e) = rec_project::log_input_mute(&self.dir, source, on) {
            self.log.warn(format!("{source}'s mute isn't kept for next time: {}", e.0));
        }
        self.log.print(format!("{source} {}", if on { "muted" } else { "unmuted" }));
    }

    /// The settings as `dexter.yaml` has them now.
    pub fn info(&self) -> Result<ProjectInfo, Refusal> {
        let (c, _) = (self.settings)(&self.dir).map_err(|e| Refusal::Other(e.0))?;
        let mut pending = Vec::new();
        if c.buffer != self.buffer {
            pending.push("buffer".to_string());
        }
        if c.monitor != *self.monitor.lock().unwrap_or_else(|e| e.into_inner()) {
            pending.push("monitor".to_string());
        }
        // Without `mixes:`, the one mix is the monitor's, which says it's pending itself.
        if !c.mixes.is_empty()
            && c.mixes_all() != *self.mixes_started.lock().unwrap_or_else(|e| e.into_inner())
        {
            pending.push("mixes".to_string());
        }
        if c.focusrite != self.focusrite_started {
            pending.push("focusrite".to_string());
        }
        let interface = self.interface.lock().unwrap_or_else(|e| e.into_inner()).clone().map(|mut i| {
            i.speaker_switching_set = c.focusrite.speaker_switching;
            i
        });
        let j = &c.jack;
        Ok(ProjectInfo {
            crossfade_ms: c.crossfade_ms,
            buffer: c.buffer,
            mix_db: c.mix_db,
            monitor: c.monitor.clone(),
            jack: ProjectJack {
                driver: j.driver.clone(),
                device: j.device.clone(),
                rate: j.rate,
                period: j.period,
                periods: j.periods,
                input_latency: j.input_latency,
                output_latency: j.output_latency,
            },
            outputs: self.outputs.clone(),
            pending,
            mixes: (c.mixes_all().into_iter())
                .map(|m| MixDef {
                    name: m.name,
                    out: m.out,
                    control: m.control,
                    from: None,
                    hw: m.hw,
                    follows: m.follows,
                    talkback: m.talkback,
                })
                .collect(),
            interface,
        })
    }

    /// Writes the change into `dexter.yaml`, only while stopped, and applies what applies at
    /// once.
    pub fn set(&self, ch: &ProjectChange, mode: Mode) -> Result<(), Refusal> {
        if mode != Mode::Stop {
            return Err(Refusal::Rolling);
        }
        if let Some(b) = ch.buffer
            && !(1.0..=rec_project::MAX_BUFFER).contains(&b)
        {
            return Err(Refusal::Other(format!("the buffer is 1 to {} seconds", rec_project::MAX_BUFFER)));
        }
        if let Some(m) = &ch.monitor {
            if m.len() != 2 {
                return Err(Refusal::Other("the monitor is two outputs: left, right".into()));
            }
            if let Some(bad) = m.iter().find(|o| !o.is_empty() && !self.outputs.contains(o)) {
                return Err(Refusal::Other(format!("{bad} isn't one of the interface's outputs")));
            }
        }
        if let Some(defs) = &ch.mixes {
            self.set_mixes(defs)?;
        }
        let monitor = ch.monitor.as_deref().map(monitor_list);
        let set = ProjectSet {
            crossfade_ms: ch.crossfade_ms,
            buffer: ch.buffer,
            monitor: monitor.clone(),
            mix_db: ch.mix_db,
            auto_input: None,
            focusrite: ch
                .focusrite
                .as_ref()
                .map(|f| rec_project::FocusriteConfig { speaker_switching: f.speaker_switching }),
        };
        if set == ProjectSet::default() {
            return Ok(());
        }
        let kept = write_settings(&self.dir, &set).map_err(|e| Refusal::Other(e.0))?;
        if let Some(ms) = ch.crossfade_ms {
            self.live.set_crossfade_ms(ms);
        }
        let mut said = Vec::new();
        if let Some(v) = ch.crossfade_ms {
            said.push(format!("crossfade_ms {v}"));
        }
        if let Some(v) = ch.buffer {
            said.push(format!("buffer {v} (from the next start)"));
        }
        if let Some(v) = &monitor {
            said.push(format!("monitor {} (from the next start)", monitor_said(v)));
        }
        if let Some(v) = ch.mix_db {
            said.push(format!("mix_db {v}"));
        }
        if let Some(f) = &ch.focusrite {
            let v = f.speaker_switching.map_or("as found", |on| if on { "on" } else { "off" });
            said.push(format!("speaker switching {v} (from the next start)"));
        }
        let old = kept.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        self.log.print(format!("dexter.yaml: {}; the old file is {old}", said.join(", ")));
        Ok(())
    }

    /// The tracks muted when the project was last open, by position among numbers (the engine's
    /// tracks' numbers).
    pub fn saved_mutes(&self, numbers: &[usize]) -> Vec<usize> {
        let muted = rec_project::read_mutes(&self.dir);
        (numbers.iter().enumerate()).filter(|(_, n)| muted.contains(n)).map(|(i, _)| i).collect()
    }

    /// Carries out a deck command for an engine with this project (numbers: its tracks'):
    /// the mutes it changes, and what REMUTE would bring back, are kept in `mutes.txt`, and
    /// AUTO INPUT in `dexter.yaml`, for the next start.
    pub fn command<A: Audio>(&self, deck: &Deck<A>, numbers: &[usize], c: Command) -> Result<(), Refusal> {
        // A polarity is kept in `phase.txt` when the deck has taken it.
        if let Command::Phase { track, on } = &c {
            let (i, on) = (*track as usize, *on);
            deck.command(c.clone())?;
            if let Some(&n) = numbers.get(i) {
                if let Err(e) = rec_project::log_phase(&self.dir, n, on) {
                    self.log.warn(format!("track {n}'s polarity isn't kept for next time: {}", e.0));
                }
                self.log
                    .print(format!("track {n} {}", if on { "flipped (Ø)" } else { "polarity as recorded" }));
            }
            return Ok(());
        }
        // A name is kept, and clients told: the deck has nothing to change.
        if let Command::TrackName { track, name } = &c {
            let n = *numbers.get(*track as usize).ok_or(Refusal::NoTrack)?;
            self.rename(n, name)?;
            deck.touch_names();
            return Ok(());
        }
        let (muted, memory, auto) = (deck.mutes().0, deck.mutes().1, deck.auto_input());
        let mix_set = match c {
            Command::MixSet { mix, track, .. } => Some((mix as usize, track as usize)),
            _ => None,
        };
        let mix_out = match &c {
            Command::MixOut { name, .. } => Some(name.clone()),
            _ => None,
        };
        deck.command(c)?;
        if let Some(name) = mix_out
            && let Ok(mixes) = deck.mixes()
            && let Some(o) = mixes.iter().flat_map(|m| &m.outs).find(|o| o.name == name)
        {
            self.note_out(&name, o.db);
        }
        if let Some((k, i)) = mix_set
            && let Ok(mixes) = deck.mixes()
            && let (Some(m), Some(&n)) = (mixes.get(k), numbers.get(i))
        {
            let s = m.tracks[i];
            let renamed = self.renamed.lock().unwrap_or_else(|e| e.into_inner());
            let name =
                renamed.iter().rev().find(|(f, _)| *f == m.name).map_or(m.name.clone(), |(_, t)| t.clone());
            drop(renamed);
            self.note_mix(MixNote::Level(name, n, MixLevel { db: s.db, pan: s.pan }));
        }
        let (now, now_memory) = deck.mutes();
        for (i, (&was, &is)) in muted.iter().zip(&now).enumerate() {
            if was != is {
                self.note_mute(numbers[i], is);
            }
        }
        if memory != now_memory {
            let n: Vec<usize> = now_memory.iter().map(|&i| numbers[i]).collect();
            if let Err(e) = rec_project::log_mute_memory(&self.dir, &n) {
                self.log.warn(format!("what REMUTE brings back isn't kept for next time: {}", e.0));
            }
        }
        let now_auto = deck.auto_input();
        if now_auto != auto {
            let set = ProjectSet { auto_input: Some(now_auto), ..ProjectSet::default() };
            match write_settings(&self.dir, &set) {
                Ok(_) => self.log.print(format!("auto input {}", if now_auto { "on" } else { "off" })),
                Err(e) => self.log.warn(format!("auto input isn't kept for next time: {}", e.0)),
            }
        }
        Ok(())
    }

    fn note_mix(&self, note: MixNote) {
        if let Some(tx) = &*self.mix_notes.lock().unwrap_or_else(|e| e.into_inner()) {
            let _ = tx.send(note);
        }
    }

    /// Writes every level still waiting to come to rest into `mixes.txt`: before the engine ends.
    pub fn flush_mixes(&self) {
        let (ack, done) = mpsc::channel();
        self.note_mix(MixNote::Flush(ack));
        let _ = done.recv_timeout(Duration::from_secs(2));
    }

    /// Sets the deck's mixes from `dexter.yaml` (as the engine started them), every track at
    /// 0 dB, panned by its name, then the levels kept in `mixes.txt`.
    fn restore_mixes<A: Audio>(&self, deck: &Deck<A>, client: &str, numbers: &[usize]) {
        let Ok((c, _)) = (self.settings)(&self.dir) else { return };
        let mixes = c.mixes_run();
        let names: Vec<String> = mixes.iter().map(|m| m.name.clone()).collect();
        let tracks = self.started();
        let strips: Vec<MixStrip> = (numbers.iter())
            .map(|&n| MixStrip {
                db: 0.0,
                pan: tracks.get(n.wrapping_sub(1)).map_or(0.0, |t| rec_project::default_pan(&t.name)),
            })
            .collect();
        let defs: Vec<(String, bool)> = mixes.iter().map(|m| (m.name.clone(), m.control)).collect();
        deck.set_mixes(client, &defs, &strips);
        for ((name, n), l) in rec_project::read_mix_levels(&self.dir) {
            let (Some(k), Some(i)) =
                (names.iter().position(|m| *m == name), numbers.iter().position(|&x| x == n))
            else {
                continue;
            };
            let set = Command::MixSet { mix: k as u32, track: i as u32, db: Some(l.db), pan: Some(l.pan) };
            let _ = deck.command(set);
        }
        // The mixes' output levels; those of mixes following another are the interface's.
        for (name, db) in rec_project::read_out_levels(&self.dir) {
            if names.contains(&name) {
                let _ = deck.command(Command::MixOut { name, db });
            }
        }
        *self.mix_names.lock().unwrap_or_else(|e| e.into_inner()) = names;
    }

    /// Puts back what was kept from when the project was last open, without keeping it again:
    /// the mixes and their levels, the mutes, what REMUTE brings back, and AUTO INPUT. client is the
    /// engine's JACK client, whose ports the mixes' are (`dexter:monitor_L`).
    pub fn restore<A: Audio>(&self, deck: &Deck<A>, client: &str, numbers: &[usize]) {
        self.restore_mixes(deck, client, numbers);
        for i in self.saved_mutes(numbers) {
            let _ = deck.command(Command::Mute { track: i as u32, on: true });
        }
        deck.remember_mutes(self.saved_mute_memory(numbers));
        let flipped = rec_project::read_phase(&self.dir);
        for (i, _) in numbers.iter().enumerate().filter(|(_, n)| flipped.contains(n)) {
            let _ = deck.command(Command::Phase { track: i as u32, on: true });
        }
        if let Ok((c, _)) = (self.settings)(&self.dir) {
            let _ = deck.command(Command::AutoInput { on: c.auto_input });
            if !c.auto_input {
                self.log.print("auto input off: armed tracks are on their inputs in PLAY");
            }
        }
    }

    /// What REMUTE brings back from when the project was last open, by position among numbers.
    pub fn saved_mute_memory(&self, numbers: &[usize]) -> Vec<usize> {
        let kept = rec_project::read_mute_memory(&self.dir);
        (numbers.iter().enumerate()).filter(|(_, n)| kept.contains(n)).map(|(i, _)| i).collect()
    }

    fn started(&self) -> Vec<TrackConfig> {
        self.tracks.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Keeps the direct outs the patch bay connected (track number → the port its `out_NN` is
    /// connected to now, or empty) as the tracks' `out:` in `dexter.yaml`, so they're connected
    /// again at the next start; the tracks stay in the mix or out of it as they were.
    pub fn keep_outs(&self, outs: &[(usize, String)]) {
        let Ok((c, _)) = (self.settings)(&self.dir) else { return };
        let mut list = named(&self.dir, listed(&c.tracks, &self.inputs));
        let mut said = Vec::new();
        for (n, port) in outs {
            let Some(t) = list.get_mut(n.wrapping_sub(1)) else { continue };
            if t.out == *port {
                continue;
            }
            let mix = t.in_mix();
            t.out = port.clone();
            t.mix = said_mix(mix, port);
            said.push(if port.is_empty() {
                format!("track {n}'s direct out: none")
            } else {
                format!("track {n}'s direct out: {port}")
            });
        }
        if said.is_empty() {
            return;
        }
        match write_tracks(&self.dir, &list) {
            Ok(_) => {
                // Made already: it isn't waiting for the next start.
                let mut started = self.tracks.lock().unwrap_or_else(|e| e.into_inner());
                for (n, port) in outs {
                    if let (Some(s), Some(t)) =
                        (started.get_mut(n.wrapping_sub(1)), list.get(n.wrapping_sub(1)))
                    {
                        s.out = port.clone();
                        s.mix = t.mix;
                    }
                }
                self.log.print(format!("{}; kept for the next start", said.join(", ")));
            }
            Err(e) => self.log.warn(format!("the direct outs aren't kept for next time: {}", e.0)),
        }
    }

    /// Keeps where the patch bay connected the monitor (left, right; empty: nowhere) as
    /// `monitor:` in `dexter.yaml`, so it's connected again at the next start.
    pub fn keep_monitor(&self, monitor: &[String]) {
        let Ok((c, _)) = (self.settings)(&self.dir) else { return };
        let monitor = monitor_list(monitor);
        if c.monitor == monitor {
            return;
        }
        let set = ProjectSet { monitor: Some(monitor.clone()), ..ProjectSet::default() };
        match write_settings(&self.dir, &set) {
            Ok(_) => {
                // Made already: it isn't waiting for the next start.
                *self.monitor.lock().unwrap_or_else(|e| e.into_inner()) = monitor.clone();
                self.log.print(format!("monitor {}; kept for the next start", monitor_said(&monitor)));
            }
            Err(e) => self.log.warn(format!("the monitor isn't kept for next time: {}", e.0)),
        }
    }

    /// Writes the PROJECT tab's mixes into `dexter.yaml`, from the next start; a mix renamed
    /// (`from`) takes its levels with it.
    fn set_mixes(&self, defs: &[MixDef]) -> Result<(), Refusal> {
        let other = |s: String| Refusal::Other(s);
        if defs.is_empty() || defs.len() > MAX_MIXES {
            return Err(other(format!("1 to {MAX_MIXES} mixes")));
        }
        let mut mixes = Vec::new();
        for (i, d) in defs.iter().enumerate() {
            let name = d.name.trim();
            if name.is_empty() || name.chars().count() > 24 || name.chars().any(char::is_control) {
                return Err(other(format!("mix {} needs a name, up to 24 characters", i + 1)));
            }
            if mixes.iter().any(|m: &MixConfig| m.name == name) {
                return Err(other(format!("two mixes are called {name}")));
            }
            if d.out.len() > 2 {
                return Err(other(format!("{name}'s out is two outputs at most: left, right")));
            }
            if let Some(bad) = d.out.iter().find(|o| !o.is_empty() && !self.outputs.contains(o)) {
                return Err(other(format!("{bad} isn't one of the interface's outputs")));
            }
            mixes.push(MixConfig {
                name: name.to_string(),
                out: monitor_list(&d.out),
                control: d.control,
                hw: d.hw.clone(),
                follows: d.follows.clone(),
                talkback: d.talkback && d.follows.is_none(),
            });
            let outputs =
                self.interface.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|i| i.outputs.clone());
            if let Some(outputs) = outputs
                && let Some(bad) =
                    d.hw.iter().find(|o| !outputs.iter().any(|x| x.eq_ignore_ascii_case(o.trim())))
            {
                return Err(other(format!("{bad} isn't one of the interface's outputs")));
            }
        }
        // A mix renamed: those following it follow the new name.
        for d in defs {
            if let Some(from) = &d.from
                && *from != d.name.trim()
            {
                for m in mixes.iter_mut().filter(|m| m.follows.as_deref() == Some(from.as_str())) {
                    m.follows = Some(d.name.trim().to_string());
                }
            }
        }
        // One removed: those following it are mixes of their own.
        for i in 0..mixes.len() {
            if let Some(f) = mixes[i].follows.clone()
                && !mixes.iter().any(|m| m.name == f)
            {
                mixes[i].follows = None;
            }
        }
        if !mixes.iter().any(|m| m.control)
            && let Some(first) = mixes.iter_mut().find(|m| m.follows.is_none())
        {
            first.control = true;
        }
        rec_project::check_mixes(&mixes).map_err(other)?;
        // A rename: the levels kept under the old name are kept under the new one too, and
        // from now on the engine's changes under it go there.
        let moved: Vec<(String, String)> = (defs.iter().zip(&mixes))
            .filter_map(|(d, m)| {
                d.from.as_ref().filter(|f| **f != m.name).map(|f| (f.clone(), m.name.clone()))
            })
            .collect();
        if !moved.is_empty() {
            self.flush_mixes();
            let kept = rec_project::read_mix_levels(&self.dir);
            let (inputs, _) = rec_project::read_input_levels(&self.dir);
            let outs = rec_project::read_out_levels(&self.dir);
            for (from, to) in &moved {
                if let Some(&db) = outs.get(from)
                    && let Err(e) = rec_project::log_out_level(&self.dir, to, db)
                {
                    self.log.warn(format!("{to}'s output level isn't kept: {}", e.0));
                }
                for ((mix, n), l) in &kept {
                    if mix == from
                        && let Err(e) = rec_project::log_mix_level(&self.dir, to, *n, *l)
                    {
                        self.log.warn(format!("track {n}'s level in {to} isn't kept: {}", e.0));
                    }
                }
                for ((mix, s), l) in &inputs {
                    if mix == from
                        && let Err(e) = rec_project::log_input_level(&self.dir, to, s, *l)
                    {
                        self.log.warn(format!("{s}'s level in {to} isn't kept: {}", e.0));
                    }
                }
            }
            let mut r = self.renamed.lock().unwrap_or_else(|e| e.into_inner());
            for (from, to) in moved {
                for e in r.iter_mut().filter(|e| e.1 == from) {
                    e.1 = to.clone();
                }
                r.push((from, to));
            }
        }
        let kept = write_mixes(&self.dir, &mixes).map_err(|e| other(e.0))?;
        let names: Vec<&str> = mixes.iter().map(|m| m.name.as_str()).collect();
        let old = kept.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        self.log.print(format!(
            "dexter.yaml: mixes {} (from the next start); the old file is {old}",
            names.join(", ")
        ));
        Ok(())
    }

    /// Keeps where the patch bay connected each mix's two ports (as the engine runs them; empty:
    /// nowhere) in `dexter.yaml`: the first in `monitor:` when there's no `mixes:`, else each
    /// mix's `out:`, so they're connected again at the next start. Not those whose tape return
    /// goes into a Focusrite's mixer (`on_interface`, by place): Dexter connects them itself.
    pub fn keep_mixes(&self, outs: &[Vec<String>], on_interface: &[usize]) {
        let Ok((c, _)) = (self.settings)(&self.dir) else { return };
        if c.mixes.is_empty() {
            if let Some(first) = outs.first() {
                self.keep_monitor(first);
                let mut started = self.mixes_started.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(m) = started.first_mut() {
                    m.out = monitor_list(first);
                }
            }
            return;
        }
        let names = self.mix_names.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let renamed = self.renamed.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let mut mixes = c.mixes.clone();
        let mut said = Vec::new();
        let mut changed = Vec::new();
        for (k, out) in outs.iter().enumerate() {
            let Some(name) = names.get(k).filter(|_| !on_interface.contains(&k)) else { continue };
            let name = renamed.iter().rev().find(|(f, _)| f == name).map_or(name.clone(), |(_, t)| t.clone());
            let out = monitor_list(out);
            if let Some(m) = mixes.iter_mut().find(|m| m.name == name)
                && m.out != out
            {
                m.out = out.clone();
                said.push(format!("{name} {}", monitor_said(&out)));
                changed.push((k, out));
            }
        }
        if said.is_empty() {
            return;
        }
        match write_mixes(&self.dir, &mixes) {
            Ok(_) => {
                // Made already: it isn't waiting for the next start.
                let mut started = self.mixes_started.lock().unwrap_or_else(|e| e.into_inner());
                for (k, out) in changed {
                    if let Some(m) = started.get_mut(k) {
                        m.out = out;
                    }
                }
                self.log.print(format!("{}; kept for the next start", said.join(", ")));
            }
            Err(e) => self.log.warn(format!("the mixes' outputs aren't kept for next time: {}", e.0)),
        }
    }

    /// How many mixes the engine runs.
    pub fn mix_count(&self) -> usize {
        self.mix_names.lock().unwrap_or_else(|e| e.into_inner()).len()
    }

    /// Whether the engine's mix k hears the talkback ([`Command::TalkTo`]), as it started or as
    /// changed since.
    pub fn talkback(&self, k: usize) -> bool {
        let names = self.mix_names.lock().unwrap_or_else(|e| e.into_inner());
        let Some(name) = names.get(k) else { return false };
        let started = self.mixes_started.lock().unwrap_or_else(|e| e.into_inner());
        started.iter().find(|m| m.name == *name).is_some_and(|m| m.talkback)
    }

    /// Keeps whether the engine's mix k hears the talkback in `dexter.yaml`, made at once: it
    /// isn't waiting for the next start.
    pub fn keep_talkback(&self, k: usize, on: bool) -> Result<(), Refusal> {
        let other = |s: String| Refusal::Other(s);
        let (c, _) = (self.settings)(&self.dir).map_err(|e| other(e.0))?;
        let running =
            self.mix_names.lock().unwrap_or_else(|e| e.into_inner()).get(k).cloned().ok_or(Refusal::NoMix)?;
        let renamed = self.renamed.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let name =
            renamed.iter().rev().find(|(f, _)| *f == running).map_or(running.clone(), |(_, t)| t.clone());
        let mut mixes = c.mixes.clone();
        let Some(m) = mixes.iter_mut().find(|m| m.name == name) else {
            return Err(other(format!(
                "{name} isn't one of the mixes in dexter.yaml, so its talkback can't be kept"
            )));
        };
        if m.follows.is_some() {
            return Err(other(format!("{name} follows another mix, so it doesn't hear the talkback")));
        }
        if m.talkback != on {
            m.talkback = on;
            write_mixes(&self.dir, &mixes).map_err(|e| other(format!("the talkback isn't kept: {}", e.0)))?;
        }
        let mut started = self.mixes_started.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(m) = started.iter_mut().find(|m| m.name == running) {
            m.talkback = on;
        }
        let what = if on { "hears the talkback" } else { "no longer hears the talkback" };
        self.log.print(format!("{name} {what}; kept for next time"));
        Ok(())
    }

    /// Keeps a mute (or unmute) of track number n, in `mutes.txt` and the log.
    pub fn note_mute(&self, n: usize, on: bool) {
        if let Err(e) = rec_project::log_mute(&self.dir, n, on) {
            self.log.warn(format!("track {n}'s mute isn't kept for next time: {}", e.0));
        }
        let what = if on { "muted in what's played" } else { "unmuted" };
        self.log.print(format!("track {n} {what}"));
    }

    /// Every track in `dexter.yaml`, hidden ones too.
    pub fn tracks(&self) -> Result<TrackList, Refusal> {
        let (c, _) = (self.settings)(&self.dir).map_err(|e| Refusal::Other(e.0))?;
        let list = named(&self.dir, listed(&c.tracks, &self.inputs));
        let recorded = recorded_slots(&self.dir).map_err(|e| Refusal::Other(e.0))?;
        let tracks = (list.iter().enumerate())
            .map(|(i, t)| TrackEntry {
                number: i as u32 + 1,
                edit: edit_of(t),
                recorded: recorded.contains(&i),
                port: port_of(&t.input, &self.inputs),
                patched: None,
            })
            .collect();
        Ok(TrackList {
            tracks,
            inputs: self.inputs.clone(),
            outputs: self.outputs.clone(),
            pending: without_live(&list) != without_live(&self.started()),
            max: MAX_TRACKS as u32,
        })
    }

    /// What `dexter.yaml` saves as each track's input now, by the tracks' numbers: what a
    /// track list calls patched is anything else ([`rec_protocol::mark_patched`]). None when
    /// the settings can't be read.
    pub fn saved_inputs(&self) -> Option<Vec<(usize, String)>> {
        let (c, _) = (self.settings)(&self.dir).ok()?;
        let saved = |t: &TrackConfig| saved_input(&port_of(&t.input, &self.inputs), &t.input);
        Some(listed(&c.tracks, &self.inputs).iter().enumerate().map(|(i, t)| (i + 1, saved(t))).collect())
    }

    /// Writes the track list, only while stopped: the tracks there already, in their places, then
    /// any new ones. Returns the offsets changed on tracks the engine has (by number), which it
    /// applies at once; the rest waits for the next start. Names change at once too, and are
    /// kept in `names.txt` ([`Desk::rename`]); a list that changes only names writes no
    /// `dexter.yaml`.
    pub fn set_tracks(&self, edits: &[TrackEdit], mode: Mode) -> Result<TrackChanges, Refusal> {
        if mode != Mode::Stop {
            return Err(Refusal::Rolling);
        }
        let (c, _) = (self.settings)(&self.dir).map_err(|e| Refusal::Other(e.0))?;
        let now = named(&self.dir, listed(&c.tracks, &self.inputs));
        let bad = |m: String| Err(Refusal::Other(m));
        if edits.len() < now.len() {
            return bad("tracks are hidden, never removed: the list keeps every track".into());
        }
        if edits.len() > MAX_TRACKS {
            return bad(format!("at most {MAX_TRACKS} tracks"));
        }
        if edits.iter().all(|e| e.hidden) {
            return bad("every track is hidden: show one".into());
        }
        let mut list = Vec::new();
        for (i, e) in edits.iter().enumerate() {
            let was = now.get(i);
            let input = e.input.trim();
            if input != UNPATCHED
                && !self.inputs.iter().any(|p| p == input)
                && was.is_none_or(|w| w.input != input)
            {
                return bad(format!("track {}: {input} isn't one of the interface's inputs", i + 1));
            }
            let out = e.out.trim();
            // In the mix: as asked, else as it was, else as the file would take it.
            let mix = e.mix.or(was.map(TrackConfig::in_mix)).unwrap_or(out.is_empty());
            if !out.is_empty() && !self.outputs.iter().any(|p| p == out) && was.is_none_or(|w| w.out != out) {
                return bad(format!("track {}: {out} isn't one of the interface's outputs", i + 1));
            }
            if e.offset.abs() > 100_000 {
                return bad(format!("track {}: an offset of {} frames is out of reach", i + 1, e.offset));
            }
            list.push(TrackConfig {
                name: e.name.trim().to_string(),
                input: input.to_string(),
                out: out.to_string(),
                mix: said_mix(mix, out),
                offset: e.offset,
                hidden: e.hidden,
            });
        }
        rec_project::whole_banks(&mut list);
        if list == now {
            return Ok(TrackChanges::default());
        }
        let renamed: Vec<(usize, String)> = (list.iter().enumerate())
            .filter(|(i, t)| now.get(*i).is_some_and(|w| w.name != t.name))
            .map(|(i, t)| (i + 1, t.name.clone()))
            .collect();
        let bare = |l: &[TrackConfig]| {
            l.iter().map(|t| TrackConfig { name: String::new(), ..t.clone() }).collect::<Vec<_>>()
        };
        let started = self.started();
        if bare(&list) == bare(&now) {
            for (n, name) in &renamed {
                self.rename(*n, name)?;
            }
            return Ok(TrackChanges { offsets: Vec::new(), renamed });
        }
        let kept = write_tracks(&self.dir, &list).map_err(|e| Refusal::Other(e.0))?;
        // Offsets on tracks the engine has take effect at once.
        let offsets: Vec<(usize, i64)> = (list.iter().enumerate())
            .filter(|(i, t)| started.get(*i).is_some_and(|s| !s.hidden && !t.hidden && s.offset != t.offset))
            .map(|(i, t)| (i + 1, t.offset))
            .collect();
        let old = kept.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let (shown, added) =
            (list.iter().filter(|t| !t.hidden).count(), list.len().saturating_sub(now.len()));
        let mut said = format!("dexter.yaml: the track list, {} tracks ({shown} shown", list.len());
        if added > 0 {
            said += &format!(", {added} added");
        }
        said += ")";
        if without_live(&list) != without_live(&started) {
            said += "; from the next start";
        }
        for (n, o) in &offsets {
            said += &format!("; track {n}'s offset {o} at once");
        }
        self.log.print(format!("{said}; the old file is {old}"));
        for (n, name) in &renamed {
            self.rename(*n, name)?;
        }
        Ok(TrackChanges { offsets, renamed })
    }

    /// The tracks' names now, by their numbers (`names.txt`'s, else `dexter.yaml`'s), for the
    /// patch bay; None when the settings can't be read.
    pub fn names(&self, numbers: &[usize]) -> Option<Vec<String>> {
        let l = self.tracks().ok()?;
        let name = |n: usize| l.tracks.iter().find(|t| t.number as usize == n).map(|t| t.edit.name.clone());
        Some(numbers.iter().map(|&n| name(n).unwrap_or_default()).collect())
    }

    /// Names track number n, at any time (REC too: no file's name has one in it): kept in
    /// `names.txt`, which wins over `dexter.yaml`'s name, and said in the log.
    pub fn rename(&self, n: usize, name: &str) -> Result<(), Refusal> {
        let name = rec_project::clean_name(name);
        rec_project::log_name(&self.dir, n, &name).map_err(|e| Refusal::Other(e.0))?;
        self.log.print(if name.is_empty() {
            format!("track {n}: name taken off")
        } else {
            format!("track {n} is named {name}")
        });
        Ok(())
    }
}

/// What [`Desk::set_tracks`] changed that takes effect at once: offsets by track number, and
/// the names, by number.
#[derive(Debug, Default)]
pub struct TrackChanges {
    pub offsets: Vec<(usize, i64)>,
    pub renamed: Vec<(usize, String)>,
}

/// tracks with the names `names.txt` has given them, by number.
fn named(dir: &Path, mut tracks: Vec<TrackConfig>) -> Vec<TrackConfig> {
    for (n, name) in rec_project::read_names(dir) {
        if let Some(t) = tracks.get_mut(n.wrapping_sub(1)) {
            t.name = name;
        }
    }
    tracks
}

/// The track list as `dexter.yaml` has it; none listed means every input, as the engine takes
/// it then.
fn listed(tracks: &[TrackConfig], inputs: &[String]) -> Vec<TrackConfig> {
    if tracks.is_empty() { rec_project::every_input(inputs) } else { tracks.to_vec() }
}

/// The interface's port an input names: itself, or the one a number from `--list` stands for.
fn port_of(input: &str, inputs: &[String]) -> String {
    if inputs.iter().any(|p| p == input) {
        return input.to_string();
    }
    match rec_project::input_number(input, inputs.len()) {
        Some(n) => inputs[n - 1].clone(),
        None => String::new(),
    }
}

/// The list without what changes at once, which a restart isn't waiting on: offsets and names.
fn without_live(tracks: &[TrackConfig]) -> Vec<TrackConfig> {
    tracks.iter().map(|t| TrackConfig { offset: 0, name: String::new(), ..t.clone() }).collect()
}

/// `mix:` as the file says it: only when it isn't what a track with that out takes anyway.
fn said_mix(mix: bool, out: &str) -> Option<bool> {
    (mix != out.trim().is_empty()).then_some(mix)
}

fn edit_of(t: &TrackConfig) -> TrackEdit {
    TrackEdit {
        name: t.name.clone(),
        input: t.input.clone(),
        out: t.out.clone(),
        mix: Some(t.in_mix()),
        offset: t.offset,
        hidden: t.hidden,
    }
}

/// The monitor as `monitor:` keeps it: left and right, or nothing when neither goes anywhere.
fn monitor_list(m: &[String]) -> Vec<String> {
    if m.iter().all(String::is_empty) { Vec::new() } else { m.to_vec() }
}

/// The monitor for the log.
fn monitor_said(m: &[String]) -> String {
    if m.is_empty() {
        return "none".into();
    }
    let side = |s: &str| if s.is_empty() { "none".to_string() } else { s.to_string() };
    m.iter().map(|s| side(s)).collect::<Vec<_>>().join(", ")
}
