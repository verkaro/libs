//! Scenes (`docs/screen.md`, "Scenes"): the mixes as they were stored, numbered 1 to
//! [`SCENES`], kept with the project in `scenes.txt`, as dexter-mixer's box of dots kept them
//! in its `mixer.yaml`. A scene is every mix's levels and pans (its tracks', by their numbers,
//! and on a Focusrite the interface's inputs', by name) and each output's level: never the
//! mutes, SOLO, MONO, DIM or where a mix goes. A recall sends the commands a hand would, for
//! what differs, so `mixes.txt` and the interface follow as they always do.
//!
//! `scenes.txt` is only appended to, a line a change, the last for a number counting:
//!
//! ```text
//! 2026-10-20 23:10:02  store 3  {"mixes":[{"name":"AUX 1","tracks":{"1":[-6.0,0.0]},…}]}
//! 2026-10-20 23:12:40  erase 3
//! ```

use std::collections::BTreeMap;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use rec_log::Log;
use rec_protocol::{Command, MixInfo, Mode, Refusal, SCENES};
use serde::{Deserialize, Serialize};

const SCENES_NAME: &str = "scenes.txt";

/// One mix in a scene.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct SceneMix {
    name: String,
    /// By track number: level (dB) and pan.
    #[serde(default)]
    tracks: BTreeMap<usize, (f64, f64)>,
    /// The interface's inputs that aren't tracks', by name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    inputs: BTreeMap<String, (f64, f64)>,
    /// Its outputs' levels (its own and each following it), by name; none under the knob.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    outs: BTreeMap<String, f64>,
}

/// The mixes as they were stored.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Scene {
    mixes: Vec<SceneMix>,
}

/// A level or a pan counts as moved past this.
const CLOSE: f64 = 0.005;

impl Scene {
    /// The mixes as they are now; numbers: the engine's tracks' numbers, by position.
    fn of(mixes: &[MixInfo], numbers: &[usize]) -> Scene {
        let mixes = mixes
            .iter()
            .map(|m| SceneMix {
                name: m.name.clone(),
                tracks: numbers.iter().zip(&m.tracks).map(|(&n, s)| (n, (s.db, s.pan))).collect(),
                inputs: m.inputs.iter().map(|i| (i.input.clone(), (i.db, i.pan))).collect(),
                outs: m.outs.iter().filter(|o| !o.knob).map(|o| (o.name.clone(), o.db)).collect(),
            })
            .collect();
        Scene { mixes }
    }

    /// The commands that set mixes as this scene has them: only for what differs, and only for
    /// what both have (a track, a mix or an output since added or gone is left as it is).
    fn commands(&self, mixes: &[MixInfo], numbers: &[usize]) -> Vec<Command> {
        let apart = |a: f64, b: f64| (a - b).abs() > CLOSE;
        let mut out = Vec::new();
        for (k, m) in mixes.iter().enumerate() {
            let Some(s) = self.mixes.iter().find(|s| s.name == m.name) else { continue };
            for (i, (now, &n)) in m.tracks.iter().zip(numbers).enumerate() {
                if let Some(&(db, pan)) = s.tracks.get(&n)
                    && (apart(now.db, db) || apart(now.pan, pan))
                {
                    out.push(Command::MixSet {
                        mix: k as u32,
                        track: i as u32,
                        db: Some(db),
                        pan: Some(pan),
                    });
                }
            }
            for now in &m.inputs {
                if let Some(&(db, pan)) = s.inputs.get(&now.input)
                    && (apart(now.db, db) || apart(now.pan, pan))
                {
                    let input = now.input.clone();
                    out.push(Command::InputSet { mix: k as u32, input, db: Some(db), pan: Some(pan) });
                }
            }
            for now in m.outs.iter().filter(|o| !o.knob) {
                if let Some(&db) = s.outs.get(&now.name)
                    && apart(now.db, db)
                {
                    out.push(Command::MixOut { name: now.name.clone(), db });
                }
            }
        }
        out
    }
}

struct Inner {
    scenes: BTreeMap<u32, Scene>,
    /// The number last stored or recalled; 0 for none.
    recalled: u32,
    /// Whether the mixes have moved since, worked out for the mixes' count of changes then.
    moved: Option<(u64, bool)>,
}

/// The scenes of an engine's project (or kept in memory, for takes in memory).
pub struct Scenes {
    dir: Option<PathBuf>,
    numbers: Vec<usize>,
    log: Option<Arc<Log>>,
    inner: Mutex<Inner>,
}

impl Scenes {
    /// The scenes kept in dir's `scenes.txt` (none: in memory alone); numbers: the engine's
    /// tracks' numbers, by position.
    pub fn open(dir: Option<&Path>, numbers: &[usize], log: Option<Arc<Log>>) -> Scenes {
        let mut scenes = BTreeMap::new();
        if let Some(text) = dir.and_then(|d| fs::read_to_string(d.join(SCENES_NAME)).ok()) {
            for line in text.lines() {
                match parse_line(line) {
                    Some((n, Some(s))) => {
                        scenes.insert(n, s);
                    }
                    Some((n, None)) => {
                        scenes.remove(&n);
                    }
                    None => {}
                }
            }
        }
        Scenes {
            dir: dir.map(Path::to_path_buf),
            numbers: numbers.to_vec(),
            log,
            inner: Mutex::new(Inner { scenes, recalled: 0, moved: None }),
        }
    }

    /// Whether c is a scene's command, which [`Scenes::run`] carries out.
    pub fn is_scene(c: &Command) -> bool {
        matches!(c, Command::SceneStore { .. } | Command::SceneRecall { .. } | Command::SceneErase { .. })
    }

    /// Carries out a scene's command over the mixes as they are now, sending what a recall sets
    /// through send (the engine's own command path). mode: the transport's, for REC.
    pub fn run(
        &self,
        c: &Command,
        mode: Mode,
        mixes: &[MixInfo],
        send: impl Fn(Command) -> Result<(), Refusal>,
    ) -> Result<(), Refusal> {
        let n = match *c {
            Command::SceneStore { n } | Command::SceneRecall { n } | Command::SceneErase { n } => n,
            _ => return Err(Refusal::Other("not a scene's command".into())),
        };
        if !(1..=SCENES).contains(&n) {
            return Err(Refusal::Other(format!("there's no scene {n}: they're 1 to {SCENES}")));
        }
        let mut d = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        match c {
            Command::SceneStore { .. } => {
                let s = Scene::of(mixes, &self.numbers);
                let json = serde_json::to_string(&s).map_err(|e| Refusal::Other(e.to_string()))?;
                self.append(&format!("store {n}  {json}"))?;
                d.scenes.insert(n, s);
                d.recalled = n;
                d.moved = None;
                self.say(format!("scene {n} stored"));
            }
            Command::SceneErase { .. } => {
                if d.scenes.contains_key(&n) {
                    self.append(&format!("erase {n}"))?;
                    d.scenes.remove(&n);
                    self.say(format!("scene {n} erased"));
                }
                if d.recalled == n {
                    d.recalled = 0;
                }
                d.moved = None;
            }
            _ => {
                let s = d.scenes.get(&n).ok_or_else(|| Refusal::Other(format!("scene {n} is empty")))?;
                if mode == Mode::Rec {
                    return Err(Refusal::Recording);
                }
                let cmds = s.commands(mixes, &self.numbers);
                let (all, mut failed) = (cmds.len(), 0);
                for cmd in cmds {
                    if send(cmd).is_err() {
                        failed += 1;
                    }
                }
                d.recalled = n;
                d.moved = None;
                if failed > 0 {
                    self.warn(format!("scene {n} recalled, but {failed} of its {all} changes were refused"));
                } else {
                    self.say(format!("scene {n} recalled ({all} changes)"));
                }
            }
        }
        Ok(())
    }

    /// What the dots show. count: the mixes' count of changes now (the state's `mixes`), and
    /// mixes, asked only when it has moved since it was last looked at.
    pub fn status(&self, count: u64, mixes: impl FnOnce() -> Vec<MixInfo>) -> rec_protocol::Scenes {
        let mut d = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let stored: Vec<u32> = d.scenes.keys().copied().collect();
        if d.recalled != 0 && !d.scenes.contains_key(&d.recalled) {
            d.recalled = 0;
        }
        let moved = match (d.recalled, d.moved) {
            (0, _) => false,
            (_, Some((at, moved))) if at == count => moved,
            (n, _) => {
                let moved = !d.scenes[&n].commands(&mixes(), &self.numbers).is_empty();
                d.moved = Some((count, moved));
                moved
            }
        };
        rec_protocol::Scenes { stored, recalled: d.recalled, moved }
    }

    fn append(&self, what: &str) -> Result<(), Refusal> {
        let Some(dir) = &self.dir else { return Ok(()) };
        let line = format!("{}  {what}\n", core_time::Local::now().date_time());
        let path = dir.join(SCENES_NAME);
        fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .and_then(|mut f| f.write_all(line.as_bytes()))
            .map_err(|e| Refusal::Other(format!("{}: {e}", path.display())))
    }

    fn say(&self, text: String) {
        if let Some(l) = &self.log {
            l.print(text);
        }
    }

    fn warn(&self, text: String) {
        if let Some(l) = &self.log {
            l.warn(text);
        }
    }
}

/// A line of `scenes.txt`: the number, and its scene (none: erased).
fn parse_line(line: &str) -> Option<(u32, Option<Scene>)> {
    // The date and the time, then what.
    let rest = line.splitn(3, ' ').nth(2)?.trim_start();
    let (op, rest) = rest.split_once(' ')?;
    let rest = rest.trim_start();
    let (n, json) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
    let n: u32 = n.parse().ok()?;
    match op {
        "store" => serde_json::from_str(json.trim()).ok().map(|s| (n, Some(s))),
        "erase" => Some((n, None)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rec_protocol::{InputStrip, MixStrip, OutStrip};

    fn mix(name: &str, tracks: &[(f64, f64)], out: f64) -> MixInfo {
        MixInfo {
            name: name.into(),
            tracks: tracks.iter().map(|&(db, pan)| MixStrip { db, pan }).collect(),
            outs: vec![OutStrip { name: name.into(), db: out, knob: false }],
            ..MixInfo::default()
        }
    }

    /// Stored, moved, recalled through the commands for what differs, kept in `scenes.txt` and
    /// read again; erased; a recall refused during REC and for an empty number.
    #[test]
    fn store_recall_erase() {
        let dir = std::env::temp_dir().join(format!("dexter-scenes-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let numbers = [1, 3];
        let sc = Scenes::open(Some(&dir), &numbers, None);
        let mut cr = mix("CONTROL ROOM", &[(0.0, 0.0), (-6.0, -1.0)], 0.0);
        cr.inputs =
            vec![InputStrip { input: "Analogue 9".into(), db: -10.0, pan: 0.0, ..InputStrip::default() }];
        cr.outs.push(OutStrip { name: "MAIN".into(), db: -3.0, knob: false });
        let aux = mix("AUX 1", &[(-3.0, 0.5), (0.0, 0.0)], -12.0);
        let now = vec![cr, aux];
        let none = |_c: Command| -> Result<(), Refusal> { panic!("a store sends nothing") };
        sc.run(&Command::SceneStore { n: 2 }, Mode::Stop, &now, none).unwrap();
        assert_eq!(
            sc.status(1, || now.clone()),
            rec_protocol::Scenes { stored: vec![2], recalled: 2, moved: false }
        );
        // The mixes move: track 3 in AUX 1, the input, MAIN's level.
        let mut moved = now.clone();
        moved[1].tracks[1].db = -20.0;
        moved[0].inputs[0].pan = 0.5;
        moved[0].outs[1].db = -9.0;
        assert!(sc.status(2, || moved.clone()).moved);
        assert!(sc.status(2, || panic!("cached for the same count")).moved);
        let sent = Mutex::new(Vec::new());
        sc.run(&Command::SceneRecall { n: 2 }, Mode::Play, &moved, |c| {
            sent.lock().unwrap().push(c);
            Ok(())
        })
        .unwrap();
        assert_eq!(
            sent.into_inner().unwrap(),
            [
                Command::InputSet { mix: 0, input: "Analogue 9".into(), db: Some(-10.0), pan: Some(0.0) },
                Command::MixOut { name: "MAIN".into(), db: -3.0 },
                Command::MixSet { mix: 1, track: 1, db: Some(0.0), pan: Some(0.0) },
            ],
            "only what differs"
        );
        assert_eq!(
            sc.run(&Command::SceneRecall { n: 2 }, Mode::Rec, &moved, |_| Ok(())),
            Err(Refusal::Recording),
            "not during REC"
        );
        assert!(matches!(
            sc.run(&Command::SceneRecall { n: 1 }, Mode::Stop, &now, |_| Ok(())),
            Err(Refusal::Other(_))
        ));
        assert!(matches!(
            sc.run(&Command::SceneStore { n: 6 }, Mode::Stop, &now, none),
            Err(Refusal::Other(_))
        ));
        // Kept: read again from scenes.txt.
        sc.run(&Command::SceneStore { n: 5 }, Mode::Rec, &moved, none).unwrap();
        let again = Scenes::open(Some(&dir), &numbers, None);
        assert_eq!(again.status(0, Vec::new).stored, [2, 5]);
        let s = &again.inner.lock().unwrap().scenes[&2];
        assert_eq!(s.commands(&now, &numbers), [], "scene 2 is the mixes as stored");
        // Erased, and so after reading again.
        sc.run(&Command::SceneErase { n: 2 }, Mode::Stop, &now, none).unwrap();
        assert_eq!(
            sc.status(3, || moved.clone()),
            rec_protocol::Scenes { stored: vec![5], recalled: 5, moved: false },
            "scene 5, stored from the mixes moved"
        );
        let text = fs::read_to_string(dir.join(SCENES_NAME)).unwrap();
        assert_eq!(text.lines().count(), 3, "{text}");
        assert!(text.lines().last().unwrap().ends_with("  erase 2"), "{text}");
        assert_eq!(Scenes::open(Some(&dir), &numbers, None).status(0, Vec::new).stored, [5]);
        fs::remove_dir_all(&dir).unwrap();
    }
}
