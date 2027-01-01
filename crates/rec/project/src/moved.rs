//! A recording whose place moves in a pass (`Take::write`): vkro's table (`dexter-family/vkro/Dexter.md`), by writing a
//! steady 0.5 and reading it back from a project opened afresh.

use super::*;

const YAML: &str = "jack: {driver: dummy, rate: 48000, period: 64}\ncrossfade_ms: 5\ntracks: [{name: A, input: 1}, {name: B, input: 2}]\n";
/// Loud enough to count as heard.
const HEARD: f32 = 0.01;

/// What a run left: its files' words, where each plays, and track 1 as it's heard.
struct Ran {
    placed: Vec<String>,
    plays: Vec<(i64, i64)>,
    audio: Vec<f32>,
}

impl Ran {
    /// The frames from a to b that don't play at 0.5: how many, and the loudest.
    fn off(&self, a: usize, b: usize) -> (usize, f32) {
        let off: Vec<f32> = self.audio[a..b].iter().copied().filter(|v| (v - 0.5).abs() > 1e-6).collect();
        (off.len(), off.iter().fold(0.0, |p, v| p.max(*v)))
    }
    fn first(&self) -> usize {
        self.audio.iter().position(|v| v.abs() > HEARD).unwrap_or(0)
    }
    fn last(&self) -> usize {
        self.audio.iter().rposition(|v| v.abs() > HEARD).unwrap_or(0)
    }
}

fn open(dir: &Path) -> Project {
    Project::open(dir, &["a:1".into(), "a:2".into()]).unwrap()
}

/// A project in a directory of its own, removed after.
struct Dir(std::path::PathBuf);

impl Dir {
    fn new(name: &str) -> Dir {
        let d = std::env::temp_dir().join(format!("rec-project-moved-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join(CONFIG_NAME), YAML).unwrap();
        Dir(d)
    }

    /// Track 1 of take 1, from the disk.
    fn read(&self) -> Ran {
        let mut tk = open(&self.0).load_take(1).unwrap();
        let mut audio = vec![0.0; 30_000];
        tk.read(0, 0, &mut audio).unwrap();
        // The same however it's read.
        let mut odd = vec![0.0; 30_000];
        for (k, c) in odd.chunks_mut(61).enumerate() {
            tk.read(0, k as i64 * 61, c).unwrap();
        }
        assert!(odd == audio, "another block size reads otherwise");
        Ran {
            placed: tk.segments.iter().map(|s| s.placed.clone()).collect(),
            plays: tk.segments.iter().map(Segment::plays).collect(),
            audio,
        }
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn write(tk: &mut Take, track: usize, pos: i64, v: f32, n: usize, word: &str) {
    tk.placed = word.into();
    tk.write(track, pos, &vec![v; n]).unwrap();
}

/// Writes blocks (where, how many, the word) as one pass, punched if punch says from where to where, the
/// out-point told before which block.
fn run(name: &str, blocks: &[(i64, usize, &str)], punch: Option<(i64, i64, usize)>) -> Ran {
    let dir = Dir::new(name);
    {
        let p = open(&dir.0);
        let mut tk = p.new_take(1);
        tk.new_pass();
        if let Some((from, ..)) = punch {
            tk.begin(0, from).unwrap();
        }
        for (i, &(pos, n, word)) in blocks.iter().enumerate() {
            if let Some((_, until, _)) = punch.filter(|p| p.2 == i) {
                tk.punch_out(0, until).unwrap();
            }
            write(&mut tk, 0, pos, 0.5, n, word);
        }
        if let Some((_, until, _)) = punch.filter(|p| p.2 == blocks.len()) {
            tk.punch_out(0, until).unwrap();
        }
        tk.close().unwrap();
    }
    dir.read()
}

const A: &str = "marker 694";
const B: &str = "marker 700 moved +6";

/// The table. Before this (2026-12-31): one file and the first word; 486 frames off; 6 frames up to 0.70; 2,327
/// frames of lead-in; and 2,467 of tail, with the out-point told before the slip.
#[test]
fn a_place_that_moves() {
    let ran = run("on", &[(0, 10_000, "jack 512"), (10_000, 5000, A), (15_000, 5000, A)], None);
    assert_eq!(ran.placed, ["jack 512", A], "a new word starts a file, and the same one doesn't");
    assert_eq!(ran.off(1000, 19_000).0, 0, "carried straight on");

    let ran = run("later", &[(0, 10_000, A), (10_006, 10_000, B)], None);
    assert_eq!(ran.placed, [A, B]);
    assert_eq!(ran.off(1000, 19_000), (6, 0.0), "silence for the gap, and no longer");

    let ran = run("earlier", &[(0, 10_000, A), (9_994, 10_000, B)], None);
    assert_eq!((ran.placed.len(), ran.off(1000, 19_000).0), (2, 0), "the later one from its first frame");

    let (from, until) = (10_000, 20_000);
    let lead = [(from - 2400, 64, A), (from - 2400 + 70, 14_730, B)];
    let ran = run("lead", &lead, Some((from, until, 2)));
    assert_eq!(ran.plays[1], (from, until));
    assert_eq!(from - ran.first() as i64, 117, "half the fade, as with no slip");

    let tail = [(from - 2400, 12_464, A), (until + 70, 2400, B)];
    for told in [1, 2] {
        let ran = run("tail", &tail, Some((from, until, told)));
        assert_eq!(ran.plays[0], (from, until), "told before block {told}");
        assert!(ran.plays[1].0 == ran.plays[1].1, "begun in the tail, it doesn't play");
        assert!(ran.last() as i64 + 1 - until <= 117, "{}", ran.last());
    }
}

/// A punch over a recording that was there, its place moving by more than a fade, both ways: what's under it is
/// never heard in the gap, and its own in- and out-points fade as ever. REVERT takes back all its files.
#[test]
fn a_punch_that_moves_over_a_recording() {
    let dir = Dir::new("over");
    {
        let p = open(&dir.0);
        let mut tk = p.new_take(1);
        tk.new_pass();
        write(&mut tk, 0, 0, -0.25, 30_000, A);
        tk.end(0).unwrap();
        tk.new_pass();
        tk.begin(0, 10_000).unwrap();
        write(&mut tk, 0, 7600, 0.5, 5000, A);
        write(&mut tk, 0, 13_112, 0.5, 2000, "marker 182 moved -512");
        write(&mut tk, 0, 14_600, 0.5, 7800, "marker 694 moved +512");
        tk.punch_out(0, 20_000).unwrap();
        tk.close().unwrap();
        let ran = read_open(&mut tk);
        assert_eq!(ran[12_599..12_601], [0.5, 0.0], "as it was recorded, before it's loaded again");
    }
    let ran = dir.read();
    let v = &ran.audio;
    assert!(v[240..9800].iter().chain(&v[20_200..29_700]).all(|&x| x == -0.25), "what was there, outside it");
    assert!(v[10_200..12_600].iter().all(|&x| x == 0.5));
    assert!(v[12_600..13_112].iter().all(|&x| x == 0.0), "512 frames of silence");
    assert!(v[13_112..19_800].iter().all(|&x| x == 0.5), "joined where it came back, with no fade");

    // Each pass's files together. The pass isn't on the disk, so it's while the take is still open.
    let p = open(&dir.0);
    let mut tk = p.new_take(2);
    tk.new_pass();
    write(&mut tk, 0, 0, 0.5, 1000, A);
    write(&mut tk, 0, 1006, 0.5, 1000, B);
    tk.close().unwrap();
    assert_eq!(tk.revert().unwrap().len(), 2);
}

fn read_open(tk: &mut Take) -> Vec<f32> {
    let mut v = vec![0.0; 30_000];
    tk.read(0, 0, &mut v).unwrap();
    v
}

/// A backend may go on saying its place `moved` after the punch it moved in: the next punch fades in
/// as any other, and its line doesn't say it. A word for each track: one's doesn't split another's.
#[test]
fn only_what_moved_is_joined() {
    let dir = Dir::new("only");
    {
        let p = open(&dir.0);
        let mut tk = p.new_take(1);
        tk.new_pass();
        for k in 0..40 {
            write(&mut tk, 0, k * 500, 0.5, 500, B);
            write(&mut tk, 1, k * 500, 0.5, 500, "recalled 700");
        }
        tk.end(0).unwrap();
        tk.end(1).unwrap();
        assert_eq!(tk.segments.len(), 2);
        tk.begin(0, 5000).unwrap();
        write(&mut tk, 0, 5000, -0.5, 3000, B);
        tk.close().unwrap();
        assert_eq!(tk.lat(), Some("≈"), "track 2 alone was placed by a figure remembered");
    }
    let ran = dir.read();
    assert_eq!(ran.placed, ["marker 700", "recalled 700", "marker 700"]);
    let v = &ran.audio;
    assert!(v[5000] > 0.45 && v[5120].abs() < 0.01 && v[5240] == -0.5, "{} {}", v[5000], v[5120]);

    // And a later punch over a join is faded into and out of, whatever's under it.
    {
        let p = open(&dir.0);
        let mut tk = p.load_take(1).unwrap();
        write(&mut tk, 0, 21_000, 0.5, 1000, A);
        write(&mut tk, 0, 22_006, 0.5, 2000, B);
        tk.end(0).unwrap();
        tk.begin(0, 21_500).unwrap();
        write(&mut tk, 0, 21_100, -0.5, 1400, A);
        tk.punch_out(0, 22_003).unwrap(); // in the gap
        tk.close().unwrap();
    }
    let v = dir.read().audio;
    let whole = |a: usize, b: usize, x: f32| v[a..b].iter().all(|&y| y == x);
    assert!(whole(21_300, 21_380, 0.5) && whole(21_620, 21_999, -0.5) && whole(22_240, 23_700, 0.5));
    let steps = v[21_300..23_700].windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
    // The biggest is the join itself, 6 frames into the fade: 0.5 at sin(6/240 of a quarter turn).
    assert!(steps < 0.025, "no click: {steps}");
}
