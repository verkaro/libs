use super::*;
use rec_project::{Project, read_take};
use std::time::Instant;

/// A directory of its own for each test, removed when it passes.
struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> TempDir {
        let d = std::env::temp_dir().join(format!("dexter-import-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join(UPLOADS)).unwrap();
        TempDir(d)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        if !thread::panicking() {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
}

/// A 16-bit WAV of frames interleaved samples: channel c's frame k is (c+1)*1000 + k.
fn wav(path: &Path, rate: u32, channels: u16, frames: u32) {
    let data = frames * channels as u32 * 2;
    let mut b = Vec::new();
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&channels.to_le_bytes());
    b.extend_from_slice(&rate.to_le_bytes());
    b.extend_from_slice(&(rate * channels as u32 * 2).to_le_bytes());
    b.extend_from_slice(&(channels * 2).to_le_bytes());
    b.extend_from_slice(&16u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data.to_le_bytes());
    for k in 0..frames {
        for c in 0..channels {
            b.extend_from_slice(&(((c as u32 + 1) * 1000 + k % 1000) as i16).to_le_bytes());
        }
    }
    fs::write(path, b).unwrap();
}

const FOUR: &str = "jack: {driver: dummy, rate: 48000, period: 512}\ntracks:\n  - {name: A, input: 1}\n  - {name: B, input: 2}\n  - {name: C, input: 3}\n  - {name: D, input: 4}\n";

fn inputs() -> Vec<String> {
    (1..=4).map(|i| format!("sys:capture_{i}")).collect()
}

/// Runs an import to its end, onto the project in dir from the engine's track first.
fn import(dir: &Path, files: &[&str], first: usize) -> String {
    import_as(dir, files, files, first)
}

/// [`import`], with the files' names as the user had them.
fn import_as(dir: &Path, files: &[&str], names: &[&str], first: usize) -> String {
    import_onto(dir, files, names, first, None)
}

/// [`import_as`], with room frames of tape for them.
fn import_onto(dir: &Path, files: &[&str], names: &[&str], first: usize, room: Option<i64>) -> String {
    let p = Project::open(dir, &inputs()).unwrap();
    let tape = Tape::open(&p, Arc::new(Log::discard())).unwrap();
    let out = Arc::new(Mutex::new(Vec::<u8>::new()));
    struct W(Arc<Mutex<Vec<u8>>>);
    impl std::io::Write for W {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let log = Arc::new(Log::new(Some(Box::new(W(out.clone()))), None).unwrap());
    let im = Imports::default();
    im.start(Job {
        dir: dir.to_path_buf(),
        files: files.iter().map(|f| dir.join(UPLOADS).join(f)).collect(),
        names: names.iter().map(|f| f.to_string()).collect(),
        take: 1,
        first,
        tracks: 4,
        numbers: vec![1, 2, 3, 4],
        rate: 48000,
        room,
        tape: tape.clone(),
        log,
    })
    .unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    while im.state().is_some() {
        assert!(Instant::now() < deadline, "the import didn't end");
        thread::sleep(Duration::from_millis(20));
    }
    tape.close().unwrap();
    String::from_utf8(out.lock().unwrap().clone()).unwrap()
}

fn have(program: &str) -> bool {
    Command::new(program).arg("--version").stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok()
}

#[test]
fn a_stereo_wav_onto_two_tracks() {
    let d = TempDir::new("stereo");
    fs::write(d.0.join("dexter.yaml"), FOUR).unwrap();
    wav(&d.0.join(UPLOADS).join("up-1"), 48000, 2, 4800);
    let log = import(&d.0, &["up-1"], 1);
    assert!(log.contains("take01: import: up-1 onto tracks 2-3"), "{log}");
    assert!(log.contains("take01: imported 1 file, onto tracks 2-3"), "{log}");
    let mut tk = read_take(&d.0, 1).unwrap();
    let files: Vec<(usize, &str, i64, i64)> =
        tk.segments.iter().map(|s| (s.track, s.file.as_str(), s.at, s.frames)).collect();
    assert_eq!(files, [(1, "02.wav", 0, 4800), (2, "03.wav", 0, 4800)]);
    // Past the fade in from silence at 0:00 (docs/fades.md).
    let mut v = vec![0f32; 3];
    tk.read(2, 500, &mut v).unwrap();
    assert!((v[0] * 32768.0 - 2500.0).abs() < 0.5, "the right channel on track 3: {v:?}");
    assert!(!d.0.join(UPLOADS).join("up-1").exists(), "the upload is removed");
}

/// A file longer than the tape left stops the import before anything is written, those that would
/// fit too (`docs/reel.md`); one that ends with the tape goes on.
#[test]
fn a_file_longer_than_the_tape() {
    let d = TempDir::new("tape");
    fs::write(d.0.join("dexter.yaml"), FOUR).unwrap();
    let files = || {
        wav(&d.0.join(UPLOADS).join("up-1"), 48000, 1, 48000);
        wav(&d.0.join(UPLOADS).join("up-2"), 48000, 1, 96000);
    };
    files();
    let names = ["short.wav", "long.wav"];
    let log = import_onto(&d.0, &["up-1", "up-2"], &names, 0, Some(95999));
    assert!(log.contains("long.wav is 0:02 long, and the reel has 0:01 for it"), "{log}");
    assert!(read_take(&d.0, 1).is_err(), "nothing was written");
    files();
    let log = import_onto(&d.0, &["up-1", "up-2"], &names, 0, Some(96000));
    assert!(log.contains("imported 2 files"), "{log}");
}

/// An import names the tracks after the files, as the user had them: without the extension, and
/// with the underscores as spaces; L and R after a stereo file's, which the mixes pan by.
#[test]
fn tracks_are_named_after_the_files() {
    assert_eq!(track_name_of("guide_vox.wav"), "guide vox");
    assert_eq!(track_name_of("Vln_1__take_3.flac"), "Vln 1 take 3");
    assert_eq!(track_name_of("/odd/path/Kick.mp3"), "Kick");
    assert_eq!(track_name_of(""), "");
    let d = TempDir::new("named");
    fs::write(d.0.join("dexter.yaml"), FOUR).unwrap();
    wav(&d.0.join(UPLOADS).join("up-1"), 48000, 1, 480);
    wav(&d.0.join(UPLOADS).join("up-2"), 48000, 2, 480);
    let log = import_as(&d.0, &["up-1", "up-2"], &["guide_vox.wav", "Over_head.wav"], 0);
    assert!(
        log.contains("track 1 is named guide vox") && log.contains("track 3 is named Over head R"),
        "{log}"
    );
    let names = rec_project::read_names(&d.0);
    let got: Vec<&str> = names.values().map(String::as_str).collect();
    assert_eq!(got, ["guide vox", "Over head L", "Over head R"]);
    assert!(!names.contains_key(&4), "the track the imports didn't reach keeps its name");
    // The project opens with them, over dexter.yaml's A, B, C.
    let p = Project::open(&d.0, &inputs()).unwrap();
    let all: Vec<&str> = p.tracks().iter().map(|t| t.name.as_str()).collect();
    assert_eq!(all[..4], ["guide vox", "Over head L", "Over head R", "D"]);
}

#[test]
fn another_rate_is_converted() {
    if !have("sox") && !have("ffmpeg") {
        eprintln!("skipping: neither sox nor ffmpeg is installed");
        return;
    }
    let d = TempDir::new("rate");
    fs::write(d.0.join("dexter.yaml"), FOUR).unwrap();
    wav(&d.0.join(UPLOADS).join("up-1"), 44100, 1, 44100);
    let log = import(&d.0, &["up-1"], 0);
    assert!(log.contains("(converted from 44100 Hz by "), "{log}");
    let tk = read_take(&d.0, 1).unwrap();
    let s = &tk.segments[0];
    assert!((s.frames - 48000).abs() < 50, "a second at 48 kHz: {}", s.frames);
    let leftovers: Vec<_> = fs::read_dir(d.0.join(UPLOADS)).unwrap().collect();
    assert!(leftovers.is_empty(), "the converted copy is removed too");
}

#[test]
fn flac_is_decoded() {
    if !have("flac") {
        eprintln!("skipping: flac isn't installed");
        return;
    }
    let d = TempDir::new("flac");
    fs::write(d.0.join("dexter.yaml"), FOUR).unwrap();
    let src = d.0.join("src.wav");
    wav(&src, 48000, 1, 2400);
    let st = Command::new("flac")
        .args(["--silent", "-o"])
        .arg(d.0.join(UPLOADS).join("up-1"))
        .arg(&src)
        .status()
        .unwrap();
    assert!(st.success());
    let log = import(&d.0, &["up-1"], 3);
    assert!(log.contains("onto track 4") && !log.contains("converted"), "{log}");
    let tk = read_take(&d.0, 1).unwrap();
    assert_eq!((tk.segments[0].track, tk.segments[0].frames), (3, 2400));
}

#[test]
fn too_few_tracks_writes_nothing() {
    let d = TempDir::new("room");
    fs::write(d.0.join("dexter.yaml"), FOUR).unwrap();
    wav(&d.0.join(UPLOADS).join("up-1"), 48000, 2, 480);
    wav(&d.0.join(UPLOADS).join("up-2"), 48000, 2, 480);
    let log = import(&d.0, &["up-1", "up-2"], 1);
    assert!(
        log.contains("import failed: the files have 4 channels, and there are 3 tracks from track 2 on"),
        "{log}"
    );
    assert!(
        !d.0.join("take01").join("segments.txt").exists() || read_take(&d.0, 1).unwrap().segments.is_empty()
    );
}
