use super::*;
use crate::take::fmt_frames;
use file_wav::{Reader, Writer};
use std::collections::BTreeMap;
use std::path::PathBuf;

fn inputs() -> Vec<String> {
    (1..=4).map(|i| format!("sys:capture_{i}")).collect()
}

/// A project's settings, with no template of the user's.
fn settings(dir: &Path) -> Result<(Config, String), Error> {
    settings_or(dir, None)
}

/// A directory of its own for each test, removed when it passes.
struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> TempDir {
        let d = std::env::temp_dir().join(format!("dexter-project-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        TempDir(d)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
}

/// Makes a project in dir with this dexter.yaml and opens it.
fn new_project(dir: &TempDir, sub: &str, yaml: &str) -> Project {
    let d = dir.0.join(sub);
    fs::create_dir_all(&d).unwrap();
    fs::write(d.join(CONFIG_NAME), yaml).unwrap();
    Project::open(&d, &inputs()).unwrap()
}

/// Hard cuts: these tests are about which file plays where. `fades` tests the fades.
const TWO_TRACKS: &str = r#"
jack: {driver: dummy, rate: 48000, period: 512}
crossfade_ms: 0
tracks:
  - {name: Vln 1, input: 2}
  - {name: "Vc/R", input: sys:capture_4, out: sys:playback_3, offset: 5}
"#;

/// Steps of a thousandth from `from`, each at the 24-bit value it's recorded as.
fn ramp(n: usize, from: f32) -> Vec<f32> {
    (0..n).map(|i| ((from + i as f32 / 1000.0) * 8_388_608.0).round() / 8_388_608.0).collect()
}

#[test]
fn tracks() {
    let dir = TempDir::new("tracks");
    let p = new_project(&dir, "a", TWO_TRACKS);
    let track = |name: &str, input: &str, out: &str, offset, file: &str| Track {
        name: name.into(),
        input: input.into(),
        out: out.into(),
        mix: out.is_empty(), // not said: in the mix unless it has an out
        offset,
        file: file[..2].into(),
        number: file[..2].parse().unwrap(),
    };
    assert_eq!(
        p.tracks()[..2],
        [
            track("Vln 1", "sys:capture_2", "", 0, "01-Vln_1"),
            track("Vc/R", "sys:capture_4", "sys:playback_3", 5, "02-Vc_R")
        ]
    );
    // Hidden and unpatched tracks: the engine gets the shown ones, each keeping its number.
    let some = new_project(
        &dir,
        "c",
        "jack: {driver: dummy, rate: 48000, period: 512}\ntracks:\n  - {name: A, input: 1}\n  - {name: B, input: 2, hidden: true}\n  - {name: C, input: none}\n",
    );
    assert!(some.config().tracks[1].hidden);
    let t = some.tracks();
    assert_eq!((t.len(), t[1].number, t[1].file.as_str(), t[1].input.as_str()), (7, 3, "03", ""));
    assert_eq!(some.slots(), [0, 2, 3, 4, 5, 6, 7]);
    // A take on track 3 is written as track 3, and read back there.
    let mut tk = some.new_take(1);
    tk.write(2, 0, &[0.5; 480]).unwrap();
    tk.close().unwrap();
    let back = read_take(&dir.0.join("c"), 1).unwrap();
    assert_eq!((back.segments[0].track, back.segments[0].file.as_str()), (2, "03.wav"));
    assert!(fs::read_to_string(dir.0.join("c/take01/segments.txt")).unwrap().contains("03.wav"));
    let none = fs::create_dir_all(dir.0.join("d")).and_then(|_| {
        fs::write(
            dir.0.join("d").join(CONFIG_NAME),
            format!(
                "jack: {{rate: 48000}}\ntracks: [{}]\n",
                ["{name: A, input: 1, hidden: true}"; 8].join(", ")
            ),
        )
    });
    none.unwrap();
    assert!(Project::open(dir.0.join("d"), &inputs()).err().unwrap().0.contains("every track is hidden"));
    let all = new_project(&dir, "b", "jack: {driver: dummy, rate: 48000, period: 512}\n");
    let inputs: Vec<&str> = all.tracks().iter().map(|t| t.input.as_str()).collect();
    assert_eq!(inputs[..4], self::inputs(), "no track list should record every input");
    assert_eq!(inputs[4..], [""; 4], "and blank ones to the eighth");
    assert_eq!(all.tracks()[3].file, "04");
}

#[test]
fn track_lists() {
    let phys = inputs();
    let tc = |name: &str, input: &str| TrackConfig {
        name: name.into(),
        input: input.into(),
        ..TrackConfig::default()
    };
    let err = |list: &[TrackConfig]| resolve_tracks(&phys, list, &BTreeMap::new()).unwrap_err();
    // A number past the inputs goes round again, as the banks do: 5 of 4 is 1, 8 is 4.
    let t = resolve_tracks(&phys, &[tc("a", "5"), tc("b", "8")], &BTreeMap::new()).unwrap();
    assert_eq!((t[0].input.as_str(), t[1].input.as_str()), ("sys:capture_1", "sys:capture_4"));
    assert_eq!(err(&[tc("a", "0")]), "track 1: input 0: inputs are numbered 1 to 4");
    assert_eq!(err(&[tc("a", "1-3")]), r#"track 1: input "1-3" is 3 inputs; give each track one"#);
    assert_eq!(
        err(&[tc("a", "99999999999999999999999")]),
        "track 1: input 99999999999999999999999: inputs are numbered 1 to 4"
    );
    assert_eq!(
        resolve_tracks(&[], &[], &BTreeMap::new()).unwrap_err(),
        "no physical inputs, and no track list"
    );
    let many: Vec<TrackConfig> = (0..65).map(|_| tc("a", "1")).collect();
    assert_eq!(err(&many), "65 tracks; at most 24, three machines of eight");
    let t = resolve_tracks(
        &phys,
        &[tc("  Ünï code / (L) ", " 2-2 "), tc("...", "x:y"), tc("a.b+c-d", "4")],
        &BTreeMap::new(),
    )
    .unwrap();
    // A file is its track's number, whatever the name is; the export names files from the name.
    let files: Vec<&str> = t.iter().map(|t| t.file.as_str()).collect();
    assert_eq!(files, ["01", "02", "03"]);
    let parts: Vec<String> =
        ["  Ünï code / (L) ", "...", "a.b+c-d"].iter().map(|n| file_name_part(n)).collect();
    assert_eq!(parts, ["n_code_L", "track", "a.b+c-d"]);
    assert_eq!((t[0].input.as_str(), t[1].input.as_str()), ("sys:capture_2", "x:y"));
}

#[test]
fn names_are_kept_in_names_txt() {
    assert_eq!(clean_name("  Guitar \t 1\n"), "Guitar 1");
    assert_eq!(clean_name("a\u{7}b"), "a b");
    assert_eq!(clean_name(&"x".repeat(60)).chars().count(), MAX_NAME);
    let dir = TempDir::new("names");
    let p = new_project(&dir, "a", TWO_TRACKS);
    assert!(read_names(p.dir()).is_empty());
    log_name(p.dir(), 2, "Bass  DI").unwrap();
    log_name(p.dir(), 1, "Kick").unwrap();
    log_name(p.dir(), 2, "Bass").unwrap(); // the last holds
    log_name(p.dir(), 3, "").unwrap(); // a name taken off
    let text = fs::read_to_string(p.dir().join("names.txt")).unwrap();
    assert!(text.lines().next().unwrap().ends_with("  name 2 Bass DI"), "{text}");
    // Lines that aren't names are left alone, as the other logs' are.
    fs::OpenOptions::new()
        .append(true)
        .open(p.dir().join("names.txt"))
        .unwrap()
        .write_all(b"junk\nx  name y z\n")
        .unwrap();
    let names = read_names(p.dir());
    assert_eq!(names.get(&1).map(String::as_str), Some("Kick"));
    assert_eq!(names.get(&2).map(String::as_str), Some("Bass"));
    assert_eq!(names.get(&3).map(String::as_str), Some(""));
    assert_eq!(names.len(), 3, "{names:?}");
    drop(p);
    // The next open has them, over the names in dexter.yaml; the files are by number.
    let p = Project::open(dir.0.join("a"), &inputs()).unwrap();
    let got: Vec<(&str, &str)> = p.tracks().iter().map(|t| (t.name.as_str(), t.file.as_str())).collect();
    assert_eq!(got[..3], [("Kick", "01"), ("Bass", "02"), ("", "03")]);
    assert_eq!(p.config().tracks[0].name, "Vln 1", "dexter.yaml is as it was");
}

/// A project is one, two or three machines of eight (Warren, 2026-12-27): a list of any other
/// number opens with the rest of its last one blank, the file as it was until the list is saved; none
/// listed is the interface's inputs, as far as 24; and more than that is refused.
#[test]
fn a_project_is_whole_machines_of_eight() {
    let dir = TempDir::new("machines");
    let list = |n: usize| {
        let mut y = "jack: {driver: dummy, rate: 48000, period: 512}\ntracks:\n".to_string();
        for i in 1..=n {
            y += &format!("  - {{name: T{i}, input: 1}}\n");
        }
        y
    };
    for (n, opens) in [(1, 8), (8, 8), (9, 16), (14, 16), (16, 16), (17, 24), (24, 24)] {
        let p = new_project(&dir, &format!("p{n}"), &list(n));
        let t = p.tracks();
        assert_eq!((t.len(), p.config().tracks.len()), (opens, opens), "{n}");
        assert_eq!(settings(p.dir()).unwrap().0.tracks.len(), opens, "as LIBRARY says");
        assert!(t[..n].iter().all(|t| t.input == "sys:capture_1"));
        assert!(t[n..].iter().all(|t| t.input.is_empty() && t.mix && t.name == format!("track {}", t.file)));
        assert_eq!(fs::read_to_string(p.dir().join(CONFIG_NAME)).unwrap(), list(n), "the file isn't touched");
    }
    // Saved from TRACKS, the file has them all.
    let d = dir.0.join("p14");
    write_tracks(&d, &settings(&d).unwrap().0.tracks).unwrap();
    assert!(fs::read_to_string(d.join(CONFIG_NAME)).unwrap().contains("- {name: track 16, input: none}"));

    let d = dir.0.join("p25");
    fs::create_dir_all(&d).unwrap();
    fs::write(d.join(CONFIG_NAME), list(25)).unwrap();
    let e = Project::open(&d, &inputs()).err().unwrap().0;
    assert!(e.ends_with("25 tracks; at most 24, three machines of eight"), "{e}");
    assert_eq!(settings(&d).unwrap_err().0, e);

    let none = |n: usize| {
        let phys: Vec<String> = (1..=n).map(|i| format!("sys:capture_{i}")).collect();
        resolve_tracks(&phys, &[], &BTreeMap::new()).unwrap()
    };
    assert_eq!([2, 8, 18, 32].map(|n| none(n).len()), [8, 8, 24, 24]);
    assert_eq!((none(18)[17].input.as_str(), none(18)[18].input.as_str()), ("sys:capture_18", ""));

    // A new project from a rig or a template that lists 14 is written with 16; 25 isn't made.
    let of = |n: usize| Config {
        tracks: vec![TrackConfig { name: "T".into(), input: "1".into(), ..TrackConfig::default() }; n],
        ..Config::default()
    };
    let make = |n: usize| {
        let d = dir.0.join(format!("new{n}"));
        crate::config::write_new(&d, of(n), "a rig", (&[], ""), 8, 0, &mut Vec::new())
            .map(|_| settings(&d).unwrap().0)
    };
    assert_eq!(make(14).unwrap().tracks.len(), 16);
    assert!(make(25).unwrap_err().0.contains("25 tracks; at most 24"));
    assert!(!dir.0.join("new25").join(CONFIG_NAME).exists());
}

#[test]
fn polarity_is_kept_in_phase_txt() {
    let dir = TempDir::new("phase");
    let p = new_project(&dir, "a", TWO_TRACKS);
    assert!(read_phase(p.dir()).is_empty());
    log_phase(p.dir(), 2, true).unwrap();
    log_phase(p.dir(), 1, true).unwrap();
    log_phase(p.dir(), 2, false).unwrap(); // the last holds
    log_phase(p.dir(), 3, true).unwrap();
    fs::OpenOptions::new()
        .append(true)
        .open(p.dir().join("phase.txt"))
        .unwrap()
        .write_all(b"junk\nx  flip y\n")
        .unwrap();
    assert_eq!(read_phase(p.dir()).into_iter().collect::<Vec<_>>(), [1, 3]);
    let text = fs::read_to_string(p.dir().join("phase.txt")).unwrap();
    assert!(text.lines().next().unwrap().ends_with("  flip 2"), "{text}");
}

#[test]
fn a_take_of_old_file_names_takes_new_ones() {
    // A take recorded when a file carried its track's name (testdata/rec's): recording on into
    // it makes files by number beside them, and the take reads as one.
    let dir = TempDir::new("mixed");
    let d = dir.0.join("rec");
    copy_rec_project(&d);
    let p = Project::open(&d, &inputs()).unwrap();
    let mut tk = p.load_take(1).unwrap();
    let before = tk.segments.len();
    tk.write(0, 500, &[0.25; 10]).unwrap();
    tk.write(0, 510, &[0.5; 10]).unwrap(); // carries on: the same file
    tk.end(0).unwrap();
    tk.write(0, 600, &[0.5; 10]).unwrap();
    tk.close().unwrap();
    let files: Vec<&str> = tk.segments[before..].iter().map(|s| s.file.as_str()).collect();
    assert_eq!(files, ["01.wav", "01.2.wav"]);
    assert!(tk.dir.join("01-Vln_1.wav").exists() && tk.dir.join("01.wav").exists());
    let back = p.load_take(1).unwrap();
    assert_eq!(back.segments.len(), before + 2);
    assert!(back.problems.is_empty(), "{:?}", back.problems);
}

#[test]
fn strict_config() {
    let dir = TempDir::new("strict");
    let open = |yaml: &str| {
        fs::write(dir.0.join(CONFIG_NAME), yaml).unwrap();
        Project::open(&dir.0, &inputs()).err().map(|e| e.0)
    };
    let jack = "jack: {driver: dummy, rate: 48000, period: 512}\n";
    let e = open(&format!("{jack}formt: s24\n")).unwrap();
    assert!(
        e.contains("line 2") && e.contains("formt"),
        "a misspelt key should be an error with its line: {e}"
    );
    let e = open(&format!("{jack}buffer: lots\n")).unwrap();
    assert!(e.contains("line 2"), "{e}");
    let e = open(&format!("{jack}tracks:\n  - {{name: a, input: 1}}\n  - {{name: b, inptu: 2}}\n")).unwrap();
    assert!(e.contains("line 4") && e.contains("inptu"), "{e}");
    assert!(!e.contains('\n'), "one line: {e}");
    assert_eq!(
        open(&format!("{jack}format: f32\n")).unwrap(),
        format!(
            "{}: format is f32: Dexter records 24-bit only. Take the line out: takes already recorded still play",
            dir.0.join(CONFIG_NAME).display()
        )
    );
    assert_eq!(open(&format!("{jack}format: s24\n")), None, "what a dexter.yaml said until 2026-12-26");
    let e = open("jack: {driver: dummy, rate: 44100, period: 512}\n").unwrap();
    assert!(e.ends_with("jack.rate is 44100: Dexter records at 48 kHz or more"), "{e}");
    assert!(open("jack: {driver: \"\"}\n").unwrap().ends_with("jack.driver is empty"));
    assert!(open("jack: {rate: 0}\n").unwrap().ends_with("jack.rate and jack.period must be set"));
    assert!(open(&format!("{jack}buffer: 0.5\n")).unwrap().ends_with("buffer must be at least 1 (seconds)"));
    assert!(open(&format!("{jack}buffer: .inf\n")).unwrap().ends_with("buffer must be at least 1 (seconds)"));
    assert!(
        open(&format!("{jack}tracks: [{{name: a, input: \" \"}}]\n"))
            .unwrap()
            .ends_with("track 1 has no input")
    );
    // Empty keys and empty files keep the defaults.
    assert_eq!(open("jack:\ntracks:\nformat:\n# nothing else\n"), None);
    assert_eq!(open(""), None);
    assert_eq!(open("# only a comment\n"), None);
}

#[test]
fn defaults() {
    let dir = TempDir::new("defaults");
    let p = new_project(&dir, "a", "jack: {driver: dummy}\n");
    let c = p.config();
    assert_eq!((c.jack.rate, c.jack.period, c.jack.periods, c.jack.realtime), (48000, 512, 2, true));
    assert_eq!((c.buffer, c.jack.device.as_str()), (10.0, "hw:0"));
    assert!(c.auto_input, "auto input is on unless the project says otherwise");
    let p = new_project(&dir, "b", "jack: {driver: dummy}\nauto_input: false\n");
    assert!(!p.config().auto_input);
}

#[test]
fn lock() {
    let dir = TempDir::new("lock");
    let p = new_project(&dir, "a", TWO_TRACKS);
    let e = Project::open(p.dir(), &inputs()).err().expect("a second open should be refused").0;
    assert_eq!(e, format!("this project is already open in another dexter (pid {})", std::process::id()));
    drop(p);
    Project::open(dir.0.join("a"), &inputs()).expect("the lock goes with the project");
}

#[test]
fn no_config() {
    let dir = TempDir::new("no_config");
    let e = Project::open(&dir.0, &inputs()).err().unwrap().0;
    assert_eq!(e, format!("no dexter.yaml in {}: run dexter-engine --init there first", dir.0.display()));
}

#[test]
fn quoting() {
    use crate::config::Config;
    let names = [
        "Vln 1",
        "hw:0",
        "",
        "-C",
        "-",
        "- x",
        "70",
        "1.5",
        "0x1F",
        "true",
        "Yes",
        "~",
        "it's",
        "a#b",
        "a #b",
        "a: b",
        "a:",
        ":a",
        "#a",
        "[a",
        "a]",
        "a,b",
        "{a",
        "&a",
        "\"a",
        "?a",
        "? a",
        " lead",
        "trail ",
        "tab\there",
        "ünï",
        "a\nb",
        ".inf",
        "2026-09-25",
        "12:30",
        "+1",
        "017",
        "=",
        "a'b",
        "\\",
        "x\u{7f}",
    ];
    let track = |n: &&str| {
        // A blank input doesn't validate; the name can be anything.
        let input = if n.trim().is_empty() { "1".to_string() } else { n.to_string() };
        TrackConfig { name: n.to_string(), input, out: n.to_string(), ..TrackConfig::default() }
    };
    let with = |names_of: &[&str]| {
        let mut c = Config {
            setup: names.map(String::from).into(),
            monitor: names.map(String::from).into(),
            tracks: names_of.iter().map(track).collect(),
            ..Config::default()
        };
        whole_banks(&mut c.tracks);
        c
    };
    let dir = TempDir::new("quoting");
    let path = dir.0.join("q.yaml");
    // As many tracks a file as there can be.
    for some in names.chunks(MAX_TRACKS) {
        let c = with(some);
        fs::write(&path, c.to_yaml()).unwrap();
        let back = crate::config::load_config(&path).unwrap_or_else(|e| panic!("{e}\n{}", c.to_yaml()));
        assert_eq!(back, c);
    }
    let c = with(&names);
    // Plain where plain is valid.
    let y = c.to_yaml();
    for plain in
        ["  - Vln 1\n", "  - -C\n", "  - it's\n", "  - a#b\n", "  - :a\n", "  - ?a\n", "  - ünï\n", "  - =\n"]
    {
        assert!(y.contains(plain), "{plain:?} not plain in\n{y}");
    }
}

#[test]
fn segments_and_punch_in() {
    let dir = TempDir::new("segments");
    let p = new_project(&dir, "a", TWO_TRACKS);
    let mut tk = p.new_take(1);
    // A first pass of 300 frames, in three writes: one segment.
    for i in 0..3 {
        tk.write(0, i * 100, &ramp(100, i as f32 / 10.0)).unwrap();
    }
    assert!(tk.recording(0));
    tk.end(0).unwrap();
    assert!(!tk.recording(0));
    // A punch-in over frames 100-149.
    tk.write(0, 100, &[0.0; 50]).unwrap();
    tk.end(0).unwrap();
    let files: Vec<&str> = tk.segments.iter().map(|s| s.file.as_str()).collect();
    assert_eq!((files, tk.length()), (vec!["01.wav", "01.2.wav"], 300));

    let mut out = vec![0.0f32; 300];
    tk.read(0, 0, &mut out).unwrap();
    assert_eq!(out[99], ramp(100, 0.0)[99]);
    assert_eq!((out[100], out[149]), (0.0, 0.0), "the punch-in wins over frames 100-149");
    assert_eq!(out[150], ramp(100, 0.1)[50]);
    tk.read(1, 0, &mut out).unwrap();
    assert!(out.iter().all(|&v| v == 0.0), "an unrecorded track reads as silence");
    tk.close().unwrap();

    // Nothing was overwritten: the first file still has the whole first pass.
    let r = Reader::open(tk.dir.join("01.wav")).unwrap();
    assert_eq!(r.frames(), 300);
}

/// A crash (or a full disk) mid-line leaves segments.txt's last line torn: the next segment's
/// line starts on a line of its own, so it isn't lost with the torn one.
#[test]
fn a_torn_index_line_loses_only_itself() {
    let dir = TempDir::new("torn");
    let p = new_project(&dir, "a", TWO_TRACKS);
    let mut tk = p.new_take(1);
    tk.write(0, 0, &ramp(300, 0.0)).unwrap();
    tk.close().unwrap();
    let index = tk.dir.join("segments.txt");
    fs::OpenOptions::new().append(true).open(&index).unwrap().write_all(b"01.wav  unt").unwrap();
    tk.write(1, 100, &[0.5; 50]).unwrap();
    tk.close().unwrap();
    let mut back = p.load_take(1).unwrap();
    let files: Vec<&str> = back.segments.iter().map(|s| s.file.as_str()).collect();
    assert_eq!(files, ["01.wav", "02.wav"], "{}", fs::read_to_string(&index).unwrap());
    let mut out = [0.0f32; 1];
    back.read(1, 120, &mut out).unwrap();
    assert_eq!(out[0], 0.5);
}

/// REVERT (docs/revert.md): the last recording pass is taken back, and stays on the disk.
#[test]
fn revert_the_last_pass() {
    let dir = TempDir::new("revert");
    let p = new_project(&dir, "a", TWO_TRACKS);
    let mut tk = p.new_take(1);
    assert_eq!(tk.revert().unwrap(), Vec::<String>::new(), "nothing recorded: nothing to revert");
    // A first pass on both tracks, then a punch-in on both over frames 100-149.
    tk.new_pass();
    tk.write(0, 0, &ramp(300, 0.0)).unwrap();
    tk.write(1, 0, &ramp(300, 0.5)).unwrap();
    tk.close().unwrap();
    tk.new_pass();
    tk.write(0, 100, &[0.0; 50]).unwrap();
    tk.write(1, 100, &[0.0; 250]).unwrap(); // past the end of the first pass
    assert!(tk.revert().is_err(), "refused while the files are still being written");
    tk.close().unwrap();
    assert_eq!(tk.length(), 350);

    let gone = tk.revert().unwrap();
    assert_eq!(gone, ["01.2.wav", "02.2.wav"]);
    let files: Vec<&str> = tk.segments.iter().map(|s| s.file.as_str()).collect();
    assert_eq!((files, tk.length()), (vec!["01.wav", "02.wav"], 300));
    let mut out = vec![0.0f32; 300];
    tk.read(0, 0, &mut out).unwrap();
    assert_eq!(out[120], ramp(300, 0.0)[120], "the first pass plays again where the punch was");
    assert_eq!(tk.revert().unwrap(), Vec::<String>::new(), "one level: the pass before stays");

    // On the disk: the files are all there, the index only appended to, and a take loaded
    // afresh leaves the reverted files out.
    for f in ["01.2.wav", "02.2.wav"] {
        assert!(tk.dir.join(f).exists(), "{f} was deleted");
    }
    let index = fs::read_to_string(tk.dir.join("segments.txt")).unwrap();
    let last: Vec<&str> = index.lines().rev().take(2).collect();
    assert!(last[1].starts_with("01.2.wav  reverted  ("), "{index}");
    assert!(last[0].starts_with("02.2.wav  reverted  ("), "{index}");
    let back = p.load_take(1).unwrap();
    let files: Vec<&str> = back.segments.iter().map(|s| s.file.as_str()).collect();
    assert_eq!((files, back.length()), (vec!["01.wav", "02.wav"], 300));
    assert_eq!(back.reverted, ["01.2.wav", "02.2.wav"]);
    assert!(back.problems.is_empty());
    let info = fs::read_to_string(tk.dir.join("info.txt")).unwrap();
    assert!(info.contains("\nReverted: ") && info.ends_with("01.2.wav\n02.2.wav\n"), "{info}");

    // A take loaded from the disk has no pass to revert; nor has an import.
    let mut back = back;
    assert_eq!(back.revert().unwrap(), Vec::<String>::new());
    back.new_pass();
    back.write(0, 0, &[0.1; 10]).unwrap();
    back.close().unwrap();
    back.no_pass();
    back.write(1, 0, &[0.1; 10]).unwrap();
    back.close().unwrap();
    assert_eq!(back.revert().unwrap(), ["01.3.wav"], "the recording, not the import after it");
    assert_eq!(back.segments.last().unwrap().file, "02.3.wav");
}

#[test]
fn recording_reads_as_silence() {
    let dir = TempDir::new("recording_silence");
    let p = new_project(&dir, "a", TWO_TRACKS);
    let mut tk = p.new_take(1);
    tk.write(1, 0, &ramp(10, 0.5)).unwrap();
    let mut out = [1.0f32; 10];
    tk.read(1, 0, &mut out).unwrap();
    assert_eq!(out, [0.0; 10]);
    assert!(tk.write(8, 0, &[0.0]).unwrap_err().0.contains("no track 9"));
    let info = fs::read_to_string(tk.dir.join("info.txt")).unwrap();
    assert!(info.contains("status    recording, or interrupted"), "{info}");
    tk.close().unwrap();
    let info = fs::read_to_string(tk.dir.join("info.txt")).unwrap();
    assert!(!info.contains("status"), "{info}");
}

#[test]
fn reload() {
    let dir = TempDir::new("reload");
    let p = new_project(&dir, "a", TWO_TRACKS);
    let mut tk = p.new_take(3);
    tk.write(1, 480, &ramp(100, 0.0)).unwrap();
    tk.add_mark(500).unwrap();
    tk.add_mark(20).unwrap();
    tk.close().unwrap();
    p.new_take(1).add_mark(0).unwrap(); // a take with only a mark

    let takes = p.takes().unwrap();
    let ids: Vec<u32> = takes.iter().map(|t| t.id).collect();
    assert_eq!(ids, [1, 3]);
    let got = &takes[1];
    let s = &got.segments[0];
    assert_eq!((got.segments.len(), s.track, s.at, s.frames, got.length()), (1, 1, 480, 100, 580));
    assert!(s.started.is_some());
    assert_eq!(got.marks, [20, 500]);
    assert_eq!(p.next_take_id(), 4);
    assert_eq!(p.load_take(3).unwrap().length(), 580);
    assert_eq!(p.load_take(9).unwrap().length(), 0);
}

#[test]
fn split_at_size_limit() {
    let dir = TempDir::new("split");
    let p = new_project(&dir, "a", TWO_TRACKS);
    let mut tk = p.new_take(1);
    tk.max_segment = 750; // 250 frames
    for i in 0..4 {
        tk.write(0, i * 100, &ramp(100, 0.0)).unwrap();
    }
    tk.close().unwrap();
    let placed: Vec<(i64, i64)> = tk.segments.iter().map(|s| (s.at, s.frames)).collect();
    assert_eq!(placed, [(0, 200), (200, 200)], "a full segment continues seamlessly in the next");
}

#[test]
fn take_rate_and_problems() {
    let dir = TempDir::new("rate");
    let p = new_project(&dir, "a", TWO_TRACKS);
    let t = dir.0.join("a/take01");
    fs::create_dir_all(&t).unwrap();
    for (name, rate) in [("01-Vln_1.wav", 44100), ("02-Vc_R.wav", 48000)] {
        let mut w = Writer::create(t.join(name), rate, Format::F32).unwrap();
        w.write(&ramp(441, 0.0)).unwrap();
        w.close().unwrap();
    }
    fs::write(t.join("03-Broken.wav"), "").unwrap(); // cut off by a crash
    fs::write(
        t.join("segments.txt"),
        "# comment\n01-Vln_1.wav  track 1  at 0\n02-Vc_R.wav  track 2  at 0\n03-Broken.wav  track 1  at 5\nmissing.wav  track 2  at 0\nnot an index line\n",
    )
    .unwrap();
    let takes = p.takes().expect("bad files shouldn't stop the project opening");
    let tk = &takes[0];
    assert_eq!((tk.rate(), tk.segments.len(), tk.tracks()), (44100, 1, 1));
    assert_eq!(tk.problems.len(), 3, "{:?}", tk.problems);
    assert_eq!(tk.problems[0], "02-Vc_R.wav is 48000 Hz, the take's other files 44100 Hz");
    assert_eq!(tk.problems[1], "03-Broken.wav: not a WAV file");
    assert!(tk.problems[2].starts_with("missing.wav: "), "{}", tk.problems[2]);
    assert_eq!(p.new_take(2).rate(), 48000);
}

/// A file listed twice in the index (a take recorded on 2026-10-02 has one) is one segment,
/// where the later line puts it: files are only made where none is, so it's that line's file.
#[test]
fn a_file_listed_twice_is_one_segment() {
    let dir = TempDir::new("twice");
    new_project(&dir, "a", TWO_TRACKS);
    let t = dir.0.join("a/take01");
    fs::create_dir_all(&t).unwrap();
    for name in ["01-Vln_1.wav", "02-Vc_R.wav", "01-Vln_1.2.wav"] {
        let mut w = Writer::create(t.join(name), 48000, Format::F32).unwrap();
        w.write(&ramp(480, 0.0)).unwrap();
        w.close().unwrap();
    }
    fs::write(
        t.join("segments.txt"),
        "01-Vln_1.wav  track 1  at 0  started 2026-10-02 19:53:35\n\
         02-Vc_R.wav  track 2  at 0  started 2026-10-02 19:53:35\n\
         01-Vln_1.wav  track 1  at 100  started 2026-10-02 21:50:02\n\
         01-Vln_1.2.wav  track 1  at 200  from 240\n01-Vln_1.2.wav  until 300\n\
         01-Vln_1.2.wav  reverted  (15:50:39)\n",
    )
    .unwrap();
    let tk = crate::read_take(&dir.0.join("a"), 1).unwrap();
    let got: Vec<(&str, i64)> = tk.segments.iter().map(|s| (s.file.as_str(), s.at)).collect();
    assert_eq!(got, [("02-Vc_R.wav", 0), ("01-Vln_1.wav", 100)]);
    assert_eq!((tk.reverted.as_slice(), tk.problems.len()), (&["01-Vln_1.2.wav".to_string()][..], 0));
}

#[test]
fn a_take_with_no_index_has_no_segments() {
    // A crash between creating a take's first file and indexing it leaves one empty file.
    let dir = TempDir::new("no_index");
    let p = new_project(&dir, "a", TWO_TRACKS);
    let t = dir.0.join("a/take01");
    fs::create_dir_all(&t).unwrap();
    drop(Writer::create(t.join("01.wav"), 48000, Format::F32).unwrap());
    let takes = p.takes().unwrap();
    assert_eq!((takes.len(), takes[0].segments.len(), takes[0].problems.len()), (1, 0, 0));
    // Recording into it again doesn't touch that file.
    let mut tk = p.load_take(1).unwrap();
    tk.write(0, 0, &[0.5; 4]).unwrap();
    tk.close().unwrap();
    assert_eq!(tk.segments[0].file, "01.2.wav");
}

#[test]
fn takes_are_24_bit() {
    let dir = TempDir::new("formats");
    let p = new_project(&dir, "a", TWO_TRACKS);
    assert_eq!((crate::FORMAT, p.bytes_per_track_second()), (Format::S24, 48000 * 3));
}

#[test]
fn disk_free() {
    let dir = TempDir::new("disk");
    let p = new_project(&dir, "a", TWO_TRACKS);
    assert!(p.disk_free() > 0);
}

#[test]
fn project_names() {
    assert_eq!(name(Path::new("/a/b/Chamber_Music")), "Chamber_Music");
    assert_eq!(name(Path::new("/a/b/Chamber_Music/")), "Chamber_Music");
    assert_eq!(name(Path::new("/a/b/c/..")), "b");
    let cwd = std::env::current_dir().unwrap();
    assert_eq!(name(Path::new(".")), cwd.file_name().unwrap().to_string_lossy());
    assert_eq!(name(Path::new("/")), "/");
}

#[test]
fn frames_as_time() {
    assert_eq!(fmt_frames(0, 48000), "0:00:00.0");
    assert_eq!(fmt_frames(72000, 48000), "0:00:01.5");
    assert_eq!(fmt_frames(47999, 48000), "0:00:00.9");
    assert_eq!(fmt_frames(48000 * 3671 + 24000, 48000), "1:01:11.5");
}

/// Copies testdata/rec to dir, since opening a project writes its lock.
fn copy_rec_project(to: &Path) {
    fn copy(from: &Path, to: &Path) {
        fs::create_dir_all(to).unwrap();
        for e in fs::read_dir(from).unwrap() {
            let e = e.unwrap();
            if e.file_type().unwrap().is_dir() {
                copy(&e.path(), &to.join(e.file_name()));
            } else {
                fs::copy(e.path(), to.join(e.file_name())).unwrap();
            }
        }
    }
    copy(&Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/rec"), to);
}

/// testdata/rec, a project recorded by an earlier Dexter, loads, and recording into
/// it carries on. It's never rewritten: it stands for the projects people have. (Recorded again
/// once, 2026-12-26, in 24-bit: it was 32-bit float, which Dexter no longer records.)
#[test]
fn opens_an_earlier_project() {
    let dir = TempDir::new("earlier_project");
    let d = dir.0.join("rec");
    copy_rec_project(&d);
    // Hard cuts, to read which file plays where (the copy's settings; testdata/rec is never
    // changed).
    let yaml = fs::read_to_string(d.join("dexter.yaml")).unwrap();
    fs::write(d.join("dexter.yaml"), yaml + "crossfade_ms: 0\n").unwrap();
    let p = Project::open(&d, &inputs()).unwrap();
    let takes = p.takes().unwrap();
    let ids: Vec<u32> = takes.iter().map(|t| t.id).collect();
    assert_eq!(ids, [1, 3]);
    let tk = &takes[0];
    let placed: Vec<(&str, usize, i64, i64)> =
        tk.segments.iter().map(|s| (s.file.as_str(), s.track, s.at, s.frames)).collect();
    assert_eq!(
        placed,
        [("01-Vln_1.wav", 0, 0, 300), ("02-Vc_R.wav", 1, 0, 250), ("01-Vln_1.2.wav", 0, 100, 50)]
    );
    assert!(tk.segments.iter().all(|s| s.started.is_some()));
    assert_eq!(tk.marks, [20, 72000]);
    assert_eq!(takes[1].marks, [0]);
    assert!(tk.problems.is_empty());

    let mut tk = p.load_take(1).unwrap();
    let mut out = vec![0.0f32; 300];
    tk.read(0, 0, &mut out).unwrap();
    assert_eq!(
        (out[99], out[100], out[150], out[299]),
        (ramp(100, 0.0)[99], 0.0, ramp(100, 0.1)[50], ramp(100, 0.2)[99])
    );

    // Another punch-in: the next file name, and the index appended to, not rewritten.
    let before = fs::read_to_string(tk.dir.join("segments.txt")).unwrap();
    tk.write(1, 10, &[0.25; 5]).unwrap();
    tk.add_mark(100).unwrap();
    tk.close().unwrap();
    let after = fs::read_to_string(tk.dir.join("segments.txt")).unwrap();
    assert!(after.starts_with(&before), "the index was rewritten");
    let added = &after[before.len()..];
    assert!(added.starts_with("02.wav                          track 2  at 10  started "), "{added:?}");
    let markers = fs::read_to_string(tk.dir.join("markers.txt")).unwrap();
    assert!(markers.lines().nth(2).unwrap().starts_with("0:00:00.0  frame 100  mark  ("), "{markers}");
    let again = p.load_take(1).unwrap();
    assert_eq!((again.segments.len(), again.marks.clone()), (4, vec![20, 100, 72000]));

    // Removing a mark appends an unmark line; loading replays the lines in order.
    let mut tk = again;
    tk.remove_mark(20).unwrap();
    tk.add_mark(100).unwrap();
    tk.remove_mark(100).unwrap();
    assert_eq!(tk.marks, [72000, 100]);
    let markers = fs::read_to_string(tk.dir.join("markers.txt")).unwrap();
    let lines: Vec<&str> = markers.lines().collect();
    assert_eq!(lines.len(), 6, "{markers}");
    assert!(lines[3].starts_with("0:00:00.0  frame 20  unmark  ("), "{markers}");
    assert_eq!(p.load_take(1).unwrap().marks, [100, 72000], "one of the two marks at 100 is left");
    tk.add_mark(20).unwrap();
    assert_eq!(p.load_take(1).unwrap().marks, [20, 100, 72000], "a mark made again after its unmark");

    // Notes on marks (docs/screen.md): notes.txt appended to, the last line for a position
    // counting, an empty one removing it; one line, its spaces made one.
    tk.set_note(100, "verse  1").unwrap();
    tk.set_note(20, "intro").unwrap();
    tk.set_note(100, "chorus\t2\n(loud)").unwrap();
    tk.set_note(20, "  ").unwrap();
    tk.set_note(20, "").unwrap(); // already none: nothing written
    let notes = fs::read_to_string(tk.dir.join("notes.txt")).unwrap();
    let lines: Vec<&str> = notes.lines().collect();
    assert_eq!(lines.len(), 4, "{notes}");
    assert!(
        lines[0].starts_with("0:00:00.0  frame 100  (") && lines[0].ends_with(")  note verse 1"),
        "{notes}"
    );
    assert!(lines[3].ends_with(")  note"), "{notes}");
    let again = p.load_take(1).unwrap();
    assert_eq!(again.notes.into_iter().collect::<Vec<_>>(), [(100, "chorus 2 (loud)".to_string())]);
    assert_eq!(again.marks, [20, 100, 72000], "markers.txt is as it was");
    assert_eq!(rec_protocol::clean_note(&"x".repeat(100)).len(), rec_protocol::NOTE_MAX);
}

/// The same recording as testdata/rec's take 1 gives the same info.txt (apart from the times),
/// the same index, and the same WAV files, byte for byte.
#[test]
fn records_as_before() {
    let dir = TempDir::new("info");
    let d = dir.0.join("rec");
    copy_rec_project(&d);
    let want_info = fs::read_to_string(d.join("take01/info.txt")).unwrap();
    fs::remove_dir_all(d.join("take01")).unwrap();
    fs::remove_dir_all(d.join("take03")).unwrap();
    let p = Project::open(&d, &inputs()).unwrap();
    let mut tk = p.new_take(1);
    for i in 0..3 {
        tk.write(0, i * 100, &ramp(100, i as f32 / 10.0)).unwrap();
    }
    tk.write(1, 0, &ramp(250, 0.5)).unwrap();
    tk.end(0).unwrap();
    tk.write(0, 100, &[0.0; 50]).unwrap();
    tk.close().unwrap();
    let info = fs::read_to_string(tk.dir.join("info.txt")).unwrap();
    let no_times = |s: &str| {
        s.lines()
            .map(|l| if l.len() > 19 && l.as_bytes()[l.len() - 3] == b':' { &l[..l.len() - 19] } else { l })
            .collect::<Vec<_>>()
            .join("\n")
    };
    // The same, but for the files' names: a file is its track's number now, where the project
    // from before had the track's name in it too. Columns follow the names' widths, so spaces
    // are compared as one.
    let by_number = |s: String| {
        let s = s.replace("01-Vln_1", "01").replace("02-Vc_R", "02");
        s.lines().map(|l| l.split_whitespace().collect::<Vec<_>>().join(" ")).collect::<Vec<_>>().join("\n")
    };
    assert_eq!(by_number(no_times(&info)), by_number(no_times(&want_info)));
    // The index too.
    let want_index =
        fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/rec/take01/segments.txt"))
            .unwrap();
    assert_eq!(
        by_number(no_times(&fs::read_to_string(tk.dir.join("segments.txt")).unwrap())),
        by_number(no_times(&want_index))
    );
    // And the wav files, byte for byte.
    for (f, old) in [("01.wav", "01-Vln_1.wav"), ("01.2.wav", "01-Vln_1.2.wav"), ("02.wav", "02-Vc_R.wav")] {
        let want =
            fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/rec/take01").join(old)).unwrap();
        assert!(fs::read(tk.dir.join(f)).unwrap() == want, "{f} differs from testdata/rec's {old}");
    }
}

#[test]
fn index_and_marker_lines() {
    use crate::take::{Marker::*, parse_index_line, parse_mark_line, parse_reverted_line};
    let seg =
        parse_index_line("01-Vln_1.2.wav                  track 1  at 100  started 2026-09-25 11:33:23")
            .unwrap();
    assert_eq!((seg.file.as_str(), seg.track, seg.at), ("01-Vln_1.2.wav", 0, 100));
    assert_eq!(seg.started.unwrap().date_time(), "2026-09-25 11:33:23");
    let seg = parse_index_line("02-Vc.wav track 2 at 0").unwrap();
    assert!(seg.started.is_none());
    for bad in [
        "# Segments of this take, oldest first.",
        "",
        "x track 0 at 5",
        "x track 1 at -",
        " x track 1 at 5",
        "x track 1",
    ] {
        assert!(parse_index_line(bad).is_none(), "{bad:?}");
    }
    assert_eq!(parse_mark_line("0:00:01.5  frame 72000  mark  (11:33:23)"), Some(Mark(72000)));
    assert_eq!(parse_mark_line("0:00:00.0  frame 100  mark 1  (12:00:00)"), Some(Mark(100)));
    assert_eq!(parse_mark_line("0:00:00.0  frame 150  resumed after a pause (splice)"), None);
    assert_eq!(parse_mark_line("0:00:00.0  frame 150  marker"), None);
    assert_eq!(parse_mark_line("0:00:00.0  frame 150  mark,"), Some(Mark(150)));
    assert_eq!(parse_mark_line("0:00:01.5  frame 72000  unmark  (11:34:00)"), Some(Unmark(72000)));
    assert_eq!(parse_mark_line("0:00:01.5  frame 72000  unmarked"), None);
    assert_eq!(
        parse_reverted_line("01-Vln_1.2.wav  reverted  (12:00:00)").as_deref(),
        Some("01-Vln_1.2.wav")
    );
    for bad in ["01-Vln_1.2.wav  until 9600", " x reverted", "x", "x track 1 at 5"] {
        assert!(parse_reverted_line(bad).is_none(), "{bad:?}");
    }
}

/// Fades where punches meet (docs/fades.md), 5 ms at 48 kHz: 240 frames, equal-power.
#[test]
fn fades() {
    let dir = TempDir::new("fades");
    let p = new_project(&dir, "f", &TWO_TRACKS.replace("crossfade_ms: 0", "crossfade_ms: 5"));
    let mut tk = p.new_take(1);
    // Track 1: 0.5 throughout; a punch at 4000-6000 of -0.5, with handles 3000-4000 and
    // 6000-7000.
    tk.write(0, 0, &[0.5; 10000]).unwrap();
    tk.begin(0, 4000).unwrap();
    tk.write(0, 3000, &[-0.5; 4000]).unwrap();
    tk.punch_out(0, 6000).unwrap();
    tk.end(0).unwrap();
    // Track 2: the same, punched in as before this, with no handles.
    tk.write(1, 0, &[0.5; 10000]).unwrap();
    tk.end(1).unwrap();
    tk.write(1, 4000, &[-0.5; 2000]).unwrap();
    tk.close().unwrap();
    let index = fs::read_to_string(tk.dir.join("segments.txt")).unwrap();
    assert!(index.contains("track 1  at 3000  from 4000  started "), "{index}");
    assert!(index.contains("01.2.wav  until 6000"), "{index}");

    let mut tk = p.load_take(1).unwrap();
    assert_eq!(tk.segments[1].plays(), (4000, 6000), "from the index");
    assert_eq!(tk.length(), 10000);
    let read = |tk: &mut Take, track| {
        let mut v = vec![0f32; 10000];
        tk.read(track, 0, &mut v).unwrap();
        v
    };
    let v = read(&mut tk, 0);
    // With handles: centred on 4000 and 6000.
    assert_eq!((v[3879], v[4120], v[5879], v[6120]), (0.5, -0.5, -0.5, 0.5));
    assert!(v[4000].abs() < 0.01 && v[6000].abs() < 0.01, "{} {}", v[4000], v[6000]);
    let g = |j: usize| (j as f64 + 0.5) / 240.0 * std::f64::consts::FRAC_PI_2;
    assert!((v[3880] as f64 - (0.5 * g(0).cos() - 0.5 * g(0).sin())).abs() < 1e-6, "equal-power");
    // At the take's edges, nothing on the other side: a fade-in and a fade-out.
    assert!(v[0].abs() < 0.01 && v[240] == 0.5 && v[9759] == 0.5 && v[9999].abs() < 0.01);

    // Without handles: the fade moves inside the punch.
    let w = read(&mut tk, 1);
    assert_eq!((w[3999], w[4240], w[5759], w[6000]), (0.5, -0.5, -0.5, 0.5));
    assert!(w[4000] > 0.45 && w[5999] > 0.45, "{} {}", w[4000], w[5999]);

    // The same audio however it's read: in odd chunks, as playback reads.
    let mut chunked = vec![0f32; 10000];
    for (k, c) in chunked.chunks_mut(97).enumerate() {
        tk.read(0, (k * 97) as i64, c).unwrap();
    }
    assert_eq!(chunked, v);
}

/// A long recording split into files at the size limit is one take: no fade where they join.
#[test]
fn no_fade_where_a_recording_carries_on() {
    let dir = TempDir::new("carries_on");
    let p = new_project(&dir, "c", &TWO_TRACKS.replace("crossfade_ms: 0", "crossfade_ms: 5"));
    let mut tk = p.new_take(1);
    tk.max_segment = 3 * 1000; // files of 1000 frames
    for i in 0..50 {
        tk.write(0, i * 100, &[0.25; 100]).unwrap();
    }
    tk.close().unwrap();
    let mut tk = p.load_take(1).unwrap();
    assert_eq!(tk.segments.len(), 5);
    let mut v = vec![0f32; 5000];
    tk.read(0, 0, &mut v).unwrap();
    assert!(v[240..4760].iter().all(|&x| x == 0.25), "a dip where files join");
}

#[test]
fn interface_and_loopback() {
    let dir = TempDir::new("iface");
    let yaml = "jack: {driver: alsa, device: hw:9, rate: 48000, period: 256}\n\
                interface: usb-Focusrite_Clarett_2Pre_USB_00000001-00\n\
                loopback: {out: system:playback_2, in: system:capture_2}\n";
    let p = new_project(&dir, "P", yaml);
    let c = p.config().clone();
    assert_eq!(c.interface.as_deref(), Some("usb-Focusrite_Clarett_2Pre_USB_00000001-00"));
    assert_eq!(
        c.loopback,
        Some(crate::Loopback::Ports { out: "system:playback_2".into(), input: "system:capture_2".into() })
    );
    // Written and read back alike.
    let d = dir.0.join("Q");
    fs::create_dir_all(&d).unwrap();
    fs::write(d.join(CONFIG_NAME), c.to_yaml()).unwrap();
    assert_eq!(settings(&d).unwrap().0, c);
    // Without them, as before: none.
    let p = new_project(&dir, "R", TWO_TRACKS);
    assert_eq!((p.config().interface.clone(), p.config().loopback.clone()), (None, None));
    assert!(!p.config().to_yaml().contains("interface:"));
    let bad = dir.0.join("S");
    fs::create_dir_all(&bad).unwrap();
    fs::write(bad.join(CONFIG_NAME), "loopback: sometimes\n").unwrap();
    assert!(settings(&bad).unwrap_err().0.contains("loopback must be off"));
}

/// A project whose interface isn't there runs on the dummy driver, at its rate and period,
/// with the inputs and outputs its tracks and monitor name.
#[test]
fn on_dummy() {
    let mut c = Config {
        interface: Some("usb-Focusrite_Clarett_2Pre_USB_00000001-00".into()),
        setup: vec!["amixer -c USB sset 'Clock Source' Internal".into()],
        monitor: vec!["system:playback_3".into(), "system:playback_4".into()],
        ..Config::default()
    };
    c.jack.rate = 88200;
    c.jack.period = 128;
    c.jack.input_latency = 40;
    c.tracks = ["1", "system:capture_12", "3-10"]
        .iter()
        .map(|i| TrackConfig { input: i.to_string(), ..TrackConfig::default() })
        .collect();
    c.tracks[0].out = "system:playback_6".into();
    let d = c.on_dummy();
    assert_eq!((d.interface.clone(), d.setup.len(), d.tracks.clone()), (None, 0, c.tracks.clone()));
    let args = d.jack.args("default").join(" ");
    assert!(args.ends_with("-d dummy -r 88200 -p 128 -C 12 -P 6"), "{args}");
    // No track list: sixteen inputs; a short one: eight.
    c.tracks.clear();
    assert!(c.on_dummy().jack.args("default").join(" ").contains("-C 16 -P 4"));
    c.tracks = vec![TrackConfig { input: "2".into(), ..TrackConfig::default() }];
    assert!(c.on_dummy().jack.args("default").join(" ").contains("-C 8 -P 4"));
}

/// How each segment was placed is written in its index line, read back, and shown in info.txt;
/// a take with any placed by JACK's figures alone says so (the red LAT).
#[test]
fn placement() {
    let dir = TempDir::new("placement");
    let p = new_project(&dir, "a", TWO_TRACKS);
    let mut tk = p.new_take(1);
    tk.placed = "loopback +6".into();
    tk.write(0, 0, &ramp(10, 0.5)).unwrap();
    assert_eq!(tk.lat(), None);
    tk.placed = "jack 46".into();
    tk.write(1, 0, &ramp(10, 0.5)).unwrap();
    assert_eq!(tk.lat(), Some("46"));
    tk.close().unwrap();
    let index = fs::read_to_string(tk.dir.join("segments.txt")).unwrap();
    assert!(index.lines().nth(1).unwrap().ends_with("  placed loopback +6"), "{index}");
    assert!(index.lines().nth(2).unwrap().ends_with("  placed jack 46"), "{index}");
    let info = fs::read_to_string(tk.dir.join("info.txt")).unwrap();
    assert!(info.contains("Not sample-accurate") && info.contains("placed\n"), "{info}");
    assert!(info.lines().any(|l| l.starts_with("02.wav") && l.ends_with("  jack 46")), "{info}");

    let back = p.takes().unwrap().into_iter().find(|t| t.id == 1).unwrap();
    let placed: Vec<&str> = back.segments.iter().map(|s| s.placed.as_str()).collect();
    assert_eq!(placed, ["loopback +6", "jack 46"]);
    assert_eq!(back.lat(), Some("46"));
    // Lines without it, and with it after a punch's from:, read as before.
    use crate::take::parse_index_line;
    let s = parse_index_line("01.wav  track 1  at 0  from 5  started 2026-09-25 11:33:23  placed jack 23/24")
        .unwrap();
    assert_eq!((s.from, s.placed.as_str(), s.started.is_some()), (5, "jack 23/24", true));
    assert_eq!(parse_index_line("01.wav track 1 at 0").unwrap().placed, "");

    // A check remembered from an earlier start of JACK: the amber LAT≈, unless JACK's alone too.
    let mut tk = p.new_take(2);
    tk.placed = "recalled +6".into();
    tk.write(0, 0, &ramp(10, 0.5)).unwrap();
    assert_eq!(tk.lat(), Some("≈"));
    tk.close().unwrap();
    let info = fs::read_to_string(tk.dir.join("info.txt")).unwrap();
    assert!(info.contains("Close, not exact") && !info.contains("Not sample-accurate"), "{info}");
    let back = p.takes().unwrap().into_iter().find(|t| t.id == 2).unwrap();
    assert_eq!(back.lat(), Some("≈"));
    let mut tk = p.new_take(3);
    tk.placed = "recalled +6".into();
    tk.write(0, 0, &ramp(10, 0.5)).unwrap();
    tk.placed = "jack 46".into();
    tk.write(1, 0, &ramp(10, 0.5)).unwrap();
    assert_eq!(tk.lat(), Some("46"));
    tk.close().unwrap();
}

#[test]
fn the_trash_moves_whole_takes_and_never_reuses_their_numbers() {
    let dir = TempDir::new("trash");
    let p = new_project(&dir, "a", TWO_TRACKS);
    let d = p.dir().to_path_buf();
    for id in 1..=3 {
        let mut tk = p.new_take(id);
        tk.write(0, 0, &[0.1; 10]).unwrap();
        tk.add_mark(5).unwrap();
        tk.close().unwrap();
    }
    assert!(trashed(&d).is_empty());
    trash_take(&d, 3).unwrap();
    trash_take(&d, 1).unwrap();
    assert!(!d.join("take03").exists() && d.join("trash/take03/segments.txt").is_file());
    assert_eq!(trashed(&d), [1, 3]);
    assert_eq!(p.takes().unwrap().iter().map(|t| t.id).collect::<Vec<_>>(), [2]);
    assert_eq!(p.next_take_id(), 4, "take03 in the trash keeps its number");
    let tk = read_trashed_take(&d, 3).unwrap();
    assert_eq!((tk.segments.len(), tk.marks.as_slice()), (1, &[5][..]));
    assert!(trash_take(&d, 3).unwrap_err().0.contains("there's no take03"));

    restore_take(&d, 1).unwrap();
    assert_eq!(trashed(&d), [3]);
    assert_eq!(p.takes().unwrap().iter().map(|t| t.id).collect::<Vec<_>>(), [1, 2]);
    assert!(restore_take(&d, 1).unwrap_err().0.contains("isn't in the trash"));
    // Never over anything: a take03 made meanwhile stays where it is.
    fs::create_dir(d.join("take03")).unwrap();
    assert!(restore_take(&d, 3).is_err());
    fs::remove_dir(d.join("take03")).unwrap();

    let (files, bytes) = usage(&d.join("trash/take03"));
    assert!(files >= 3 && bytes > 44, "{files} files, {bytes} bytes");
    let gone = empty_trash(&d).unwrap();
    assert_eq!(gone, Emptied { takes: vec![3], files, bytes });
    assert!(!d.join("trash").exists(), "an empty trash goes too");
    assert_eq!(p.next_take_id(), 4, "take03, deleted, keeps its number");
    assert_eq!(empty_trash(&d).unwrap(), Emptied::default());

    let log = fs::read_to_string(d.join(TAKES_LOG)).unwrap();
    let whats: Vec<&str> = log.lines().map(|l| l.split_whitespace().nth(2).unwrap()).collect();
    assert_eq!(whats, ["trash", "trash", "restore", "delete"], "{log}");
    assert!(log.lines().last().unwrap().ends_with(&format!("delete take03  ({files} files, {bytes} bytes)")));
}

#[test]
fn keepers_are_each_takes_last_word() {
    let dir = TempDir::new("keepers");
    let p = new_project(&dir, "a", TWO_TRACKS);
    let d = p.dir();
    assert!(keepers(d).is_empty());
    keep(d, 2, true).unwrap();
    keep(d, 5, true).unwrap();
    keep(d, 2, false).unwrap();
    assert_eq!(keepers(d).into_iter().collect::<Vec<_>>(), [5]);
    assert_eq!(p.next_take_id(), 1, "keeping a take doesn't take its number");
}

#[test]
fn mixes_in_dexter_yaml() {
    let dir = TempDir::new("mixyaml");
    let d = &dir.0;
    let write = |text: &str| fs::write(d.join(CONFIG_NAME), text).unwrap();
    // None said: one, CONTROL ROOM, on the monitor.
    write("jack: {driver: dummy}\nmonitor: [system:playback_1, system:playback_2]\n");
    let c = settings(d).unwrap().0;
    assert!(c.mixes.is_empty());
    let run = c.mixes_run();
    assert_eq!(run.len(), 1);
    assert_eq!((run[0].name.as_str(), run[0].control), ("CONTROL ROOM", true));
    assert_eq!(run[0].out, ["system:playback_1", "system:playback_2"]);
    // Listed: none marked, the first is the control room's.
    write("jack: {driver: dummy}\nmixes:\n  - {name: CR, out: [a, b]}\n  - {name: \"AUX: 1\"}\n");
    let c = settings(d).unwrap().0;
    let run = c.mixes_run();
    assert_eq!((run[0].control, run[1].control, run[1].out.len()), (true, false, 0));
    // Written back as read.
    let again = TempDir::new("mixyaml2");
    fs::write(again.0.join(CONFIG_NAME), c.to_yaml()).unwrap();
    assert_eq!(settings(&again.0).unwrap().0.mixes, c.mixes);
    assert!(c.to_yaml().contains("  - {name: \"AUX: 1\", out: []}\n"), "{}", c.to_yaml());
    // What isn't one.
    for (text, says) in [
        ("mixes: [{name: A}, {name: A}]\n", "two mixes are called A"),
        (
            "mixes: [{name: A, control: true}, {name: B, control: true}]\n",
            "only one mix is the control room's",
        ),
        ("mixes: [{name: \" A\"}]\n", "mix 1 needs a name"),
        ("mixes: [{name: A, out: [a, b, c]}]\n", "two ports at most"),
        ("mixes: [{name: A, colour: red}]\n", "unknown field"),
        ("mixes: [{name: A, hw: [LINE 1]}]\n", "in pairs"),
        ("mixes: [{name: A}, {name: B, follows: C}]\n", "B follows C, which isn't one of the mixes"),
        ("mixes: [{name: A}, {name: B, follows: A, talkback: true}]\n", "doesn't hear the talkback"),
        ("mixes: [{name: A, follows: A}]\n", "follows another"),
    ] {
        write(text);
        let e = settings(d).unwrap_err().0;
        assert!(e.contains(says), "{text}: {e}");
    }
    let nine: Vec<String> = (1..=9).map(|i| format!("{{name: M{i}}}")).collect();
    write(&format!("mixes: [{}]\n", nine.join(", ")));
    assert!(settings(d).unwrap_err().0.contains("at most 8 mixes"));

    // mixes.txt: the last line for a mix and a track counts; a torn or odd line is passed over.
    let p = TempDir::new("mixtxt");
    log_mix_level(&p.0, "AUX 1", 3, MixLevel { db: -6.0, pan: 0.25 }).unwrap();
    log_mix_level(&p.0, "AUX 1", 3, MixLevel { db: -7.5, pan: -1.0 }).unwrap();
    log_mix_level(&p.0, "CONTROL ROOM", 3, MixLevel { db: 0.0, pan: 0.0 }).unwrap();
    append_lines(
        &p.0.join("mixes.txt"),
        "2026-10-13 10:00:00  level x 1 2 AUX 1\n2026-10-13 10:00",
        true,
        false,
    )
    .unwrap();
    let kept = read_mix_levels(&p.0);
    assert_eq!(kept.len(), 2, "{kept:?}");
    assert_eq!(kept[&("AUX 1".to_string(), 3)], MixLevel { db: -7.5, pan: -1.0 });
    // An interface's own inputs (docs/monitor.md): levels by source, and mutes, beside the
    // tracks' lines and not mistaken for them.
    log_input_level(&p.0, "AUX 1", "Analogue 9", MixLevel { db: -12.0, pan: 0.5 }).unwrap();
    log_input_level(&p.0, "AUX 1", "S/PDIF 1", MixLevel { db: 0.0, pan: 0.0 }).unwrap();
    log_input_mute(&p.0, "S/PDIF 1", true).unwrap();
    log_input_mute(&p.0, "Analogue 9", true).unwrap();
    log_input_mute(&p.0, "Analogue 9", false).unwrap();
    // TALK's level: the last kept.
    assert_eq!(read_talk_level(&p.0), None);
    log_talk_level(&p.0, -3.0).unwrap();
    log_talk_level(&p.0, -9.5).unwrap();
    assert_eq!(read_talk_level(&p.0), Some(-9.5));
    let text = fs::read_to_string(p.0.join("mixes.txt")).unwrap();
    assert!(text.contains("  input Analogue_9 -12.0 0.50 AUX 1\n"), "{text}");
    assert!(text.contains("  input-mute S/PDIF_1 on\n"), "{text}");
    let (inputs, muted) = read_input_levels(&p.0);
    assert_eq!(inputs[&("AUX 1".to_string(), "Analogue 9".to_string())], MixLevel { db: -12.0, pan: 0.5 });
    assert_eq!(inputs.len(), 2);
    assert_eq!(muted, ["S/PDIF 1"]);
    assert_eq!(read_mix_levels(&p.0).len(), 2, "the tracks' as they were");
    // The mixes' output levels (docs/monitor-page.md), by the mix's name: the last counts.
    log_out_level(&p.0, "MAIN", -6.0).unwrap();
    log_out_level(&p.0, "AUX 1", -80.0).unwrap();
    log_out_level(&p.0, "MAIN", -12.5).unwrap();
    let text = fs::read_to_string(p.0.join("mixes.txt")).unwrap();
    assert!(text.contains("  out -12.5 MAIN\n"), "{text}");
    let outs = read_out_levels(&p.0);
    assert_eq!((outs.len(), outs["MAIN"], outs["AUX 1"]), (2, -12.5, -80.0));
    assert_eq!(
        (read_mix_levels(&p.0).len(), read_input_levels(&p.0).0.len()),
        (2, 2),
        "the others as they were"
    );
    assert_eq!(default_pan("OH L"), -1.0);
    assert_eq!(default_pan("Room_r"), 1.0);
    assert_eq!(default_pan("Real"), 0.0);
}

/// PROJECT's speaker switching (`docs/monitor.md`): written as `focusrite:`, on, off, or as found.
#[test]
fn focusrite_written_from_project() {
    let dir = TempDir::new("focusrite");
    let d = &dir.0;
    fs::write(
        d.join(CONFIG_NAME),
        "jack: {driver: alsa}\nmixes:\n  - {name: CR, hw: [LINE 9, LINE 10], talkback: true}\n",
    )
    .unwrap();
    let c = settings(d).unwrap().0;
    assert!(c.mixes[0].talkback);
    assert_eq!(c.mixes[0].yaml_item(), "- {name: CR, hw: [LINE 9, LINE 10], talkback: true}");
    for (set, line) in [
        (Some(false), "focusrite: {speaker_switching: false}"),
        (None, "focusrite: {}"),
        (Some(true), "focusrite: {speaker_switching: true}"),
    ] {
        let f = FocusriteConfig { speaker_switching: set };
        write_settings(d, &ProjectSet { focusrite: Some(f), ..ProjectSet::default() }).unwrap();
        let text = fs::read_to_string(d.join(CONFIG_NAME)).unwrap();
        assert!(text.lines().any(|l| l == line), "{text}");
        assert_eq!(settings(d).unwrap().0.focusrite, f);
    }
}

/// `locate:` (docs/locate.md): absent, jumps are at once; written and read back; and seconds
/// that make no sense are refused.
#[test]
fn locate_setting() {
    use crate::config::{Config, LocateConfig, load_config};
    let dir = TempDir::new("locate");
    let path = dir.0.join("dexter.yaml");
    let read = |text: &str| {
        std::fs::write(&path, text).unwrap();
        load_config(&path).map(|c| c.locate)
    };
    assert_eq!(read("format: s24\n").unwrap(), None);
    assert!(!Config::default().to_yaml().contains("locate:"));
    assert_eq!(read("locate: {}\n").unwrap(), Some(LocateConfig { near: 2.0, far: 8.0 }));
    let l = Some(LocateConfig { near: 1.5, far: 6.0 });
    assert_eq!(read(&Config { locate: l, ..Config::default() }.to_yaml()).unwrap(), l);
    for bad in ["{near: 0}", "{near: 9}", "{far: 61}", "{far: .nan}", "{fast: 1}"] {
        assert!(read(&format!("locate: {bad}\n")).is_err(), "{bad}");
    }
    assert_eq!(LocateConfig::parse("1.5,6").ok(), l);
    assert!(LocateConfig::parse("6").is_err());
}
