//! Regions chosen and played, on made sounds, the answers from the SFZ spec.

use super::*;
use analyze_testkit::measure::tone;
use analyze_testkit::signal::sine;
use core_scratch::Scratch;
use file_sfz::Unknown;

const RATE: u32 = 48_000;

fn mono(x: Vec<f32>) -> Arc<Sample> {
    Arc::new(Sample { rate: RATE, channels: vec![x] })
}

/// One instrument of regions as an SFZ says them, each region's `sample` a number into `samples`.
fn instrument(sfz: &str, samples: &[Arc<Sample>]) -> Arc<Instrument> {
    let zones = file_sfz::instrument(sfz, Unknown::Refuse)
        .unwrap()
        .regions
        .into_iter()
        .map(|region| Zone { sample: samples[region.sample.parse::<usize>().unwrap()].clone(), region })
        .collect();
    Arc::new(Instrument::new(zones).unwrap())
}

fn play(vel: u8) -> Play {
    Play { key: 60, vel, semitones: 0.0, ring: 1.0 }
}

/// Notes at frames, rendered in blocks of `block`.
fn render(s: &mut Sampler, notes: &[(usize, u8)], n: usize, block: usize) -> Vec<f64> {
    let mut out = vec![0.0; n];
    let (mut done, mut next) = (0, 0);
    while done < n {
        while next < notes.len() && notes[next].0 == done {
            s.hit(0, play(notes[next].1));
            next += 1;
        }
        let to = notes.get(next).map_or(n, |x| x.0).min(n).min(done + block);
        s.add(0, [&mut out[done..to]]);
        s.advance(to - done);
        done = to;
    }
    out
}

fn sampler(i: Arc<Instrument>) -> Sampler {
    Sampler::new(RATE, vec![i], 32, 1)
}

/// Three samples of one value each, so what played is read off the output.
fn levels() -> Vec<Arc<Sample>> {
    [0.25, 0.5, 1.0].map(|v| mono(vec![v; 4])).to_vec()
}

#[test]
fn velocity_picks_a_layer_at_its_edges_and_sets_its_level() {
    let sfz = "<global> amp_veltrack=0\n<region> sample=0 hivel=63\n<region> sample=1 lovel=64 hivel=99\n<region> sample=2 lovel=100";
    for (vel, want) in [(1, 0.25), (63, 0.25), (64, 0.5), (99, 0.5), (100, 1.0), (127, 1.0)] {
        let out = render(&mut sampler(instrument(sfz, &levels())), &[(0, vel)], 4, 4);
        assert_eq!(out[0], want, "{vel}");
    }
    // Unsaid, the square of the velocity.
    for (sfz, vel, want) in [
        ("<region> sample=2", 127, 1.0),
        ("<region> sample=2", 64, (64.0f64 / 127.0).powi(2)),
        ("<region> sample=2 amp_veltrack=50", 1, 0.5 + 0.5 / 16129.0),
        ("<region> sample=2 amp_veltrack=-100", 127, 0.0),
        ("<region> sample=2 amp_velcurve_1=0.2 amp_velcurve_3=0.3", 2, 0.25),
        ("<region> sample=2 volume=-6", 127, 10f64.powf(-0.3)),
    ] {
        let out = render(&mut sampler(instrument(sfz, &levels())), &[(0, vel)], 4, 4);
        assert!((out[0] - want).abs() < 1e-12, "{sfz} at {vel}: {}", out[0]);
    }
}

#[test]
fn round_robins_go_in_order_and_start_again_at_a_reset() {
    let sfz = "<global> amp_veltrack=0 seq_length=3\n<region> sample=0 seq_position=1\n\
               <region> sample=1 seq_position=2\n<region> sample=2 seq_position=3";
    let mut s = sampler(instrument(sfz, &levels()));
    let notes: Vec<(usize, u8)> = (0..5).map(|i| (i * 10, 100)).collect();
    let out = render(&mut s, &notes, 50, 7);
    assert_eq!([out[0], out[10], out[20], out[30], out[40]], [0.25, 0.5, 1.0, 0.25, 0.5]);
    s.reset();
    assert_eq!(render(&mut s, &[(0, 100)], 4, 4)[0], 0.25);
}

#[test]
fn a_random_pick_is_one_of_them_each_note_and_the_same_each_run() {
    let sfz = "<global> amp_veltrack=0\n<region> sample=0 hirand=0.5\n<region> sample=2 lorand=0.5";
    let notes: Vec<(usize, u8)> = (0..40).map(|i| (i * 10, 100)).collect();
    let run = || render(&mut sampler(instrument(sfz, &levels())), &notes, 400, 64);
    let out = run();
    assert_eq!(out, run());
    let picked: Vec<f64> = (0..40).map(|i| out[i * 10]).collect();
    assert!(picked.iter().all(|v| *v == 0.25 || *v == 1.0), "{picked:?}");
    assert!(picked.contains(&0.25) && picked.contains(&1.0));
}

#[test]
fn a_region_is_cut_by_the_group_it_names_in_the_way_it_says() {
    let long = [mono(vec![0.5; 40_000]), mono(vec![0.0; 40_000])];
    for (mode, gone_by) in
        [("", 96), ("off_mode=time off_time=0.1", 4800), ("off_mode=normal ampeg_release=0.2", 9696)]
    {
        let sfz = format!(
            "<global> amp_veltrack=0\n<region> sample=0 key=60 off_by=1 {mode}\n<region> sample=1 key=61 group=1"
        );
        let mut s = sampler(instrument(&sfz, &long));
        let mut out = vec![0.0; 20_000];
        s.hit(0, play(100));
        s.add(0, [&mut out[..1000]]);
        s.advance(1000);
        s.hit(0, Play { key: 61, ..play(100) });
        s.add(0, [&mut out[1000..]]);
        assert_eq!(out[999], 0.5, "{mode}");
        let last = out.iter().rposition(|v| *v != 0.0).unwrap();
        assert!((1000 + gone_by - 40..1000 + gone_by).contains(&last), "{mode}: {last}");
    }
}

#[test]
fn offset_end_and_no_sound_at_all() {
    let ramp: Vec<f32> = (0..1000).map(|i| i as f32 / 1000.0).collect();
    let samples = [mono(ramp)];
    let sfz = "<region> sample=0 amp_veltrack=0 offset=500 end=799";
    let out = render(&mut sampler(instrument(sfz, &samples)), &[(0, 100)], 600, 600);
    // It comes in over half a millisecond from where it begins, and goes out to where it ends.
    assert!((out[30] - 0.530).abs() < 1e-6 && out[300..].iter().all(|v| *v == 0.0), "{}", out[30]);
    let mut silent = sampler(instrument("<region> sample=0 end=-1", &samples));
    assert!(render(&mut silent, &[(0, 100)], 100, 100).iter().all(|v| *v == 0.0));
}

#[test]
fn the_envelope_holds_and_falls_as_it_says() {
    let samples = [mono(vec![1.0; 48_000])];
    let sfz =
        "<region> sample=0 amp_veltrack=0 ampeg_attack=0.01 ampeg_hold=0.01 ampeg_decay=0.1 ampeg_sustain=25";
    let out = render(&mut sampler(instrument(sfz, &samples)), &[(0, 100)], 20_000, 333);
    assert_eq!((out[0], out[240], out[480], out[959]), (0.0, 0.5, 1.0, 1.0));
    let at = |k: usize| 0.25 + 0.75 * (-8.0 * (k - 960) as f64 / 4800.0).exp();
    for k in [960, 2000, 5760, 19_000] {
        assert!((out[k] - at(k)).abs() < 1e-12, "{k}");
    }
}

#[test]
fn pitch_follows_the_key_the_region_the_host_and_the_samples_rate() {
    let x: Vec<f32> = sine(440.0, 0.5, 48_000, 44_100).iter().map(|v| *v as f32).collect();
    let samples = [Arc::new(Sample { rate: 44_100, channels: vec![x] })];
    let heard = |sfz: &str, key: u8, semitones: f64, hz: f64| {
        let mut s = sampler(instrument(sfz, &samples));
        let mut out = vec![0.0; 9600];
        s.hit(0, Play { key, vel: 127, semitones, ring: 1.0 });
        s.add(0, [&mut out]);
        let (a, _) = tone(&out, hz, RATE, 100, 9000);
        assert!((a - 0.5).abs() < 0.01, "{sfz} {key} {semitones}: {a}");
    };
    heard("<region> sample=0 pitch_keycenter=69", 69, 0.0, 440.0);
    heard("<region> sample=0 pitch_keycenter=69", 72, 0.0, 523.2511);
    heard("<region> sample=0 pitch_keycenter=69 tune=-50", 69, 0.0, 427.4741);
    heard("<region> sample=0 pitch_keycenter=69 pitch_keytrack=0", 72, 12.0, 880.0);
}

#[test]
fn any_block_gives_the_same_bits() {
    let x: Vec<f32> = sine(997.0, 0.7, 20_000, RATE).iter().map(|v| *v as f32).collect();
    let samples = [mono(x)];
    let sfz = "<region> sample=0 tune=30 ampeg_decay=0.2 ampeg_sustain=10";
    let notes = [(0, 100), (700, 50), (9000, 127)];
    let want = render(&mut sampler(instrument(sfz, &samples)), &notes, 30_000, 30_000);
    for block in [1, 64, 1000, 4096] {
        assert_eq!(render(&mut sampler(instrument(sfz, &samples)), &notes, 30_000, block), want);
    }
}

#[test]
fn past_the_most_the_oldest_is_faded_not_dropped() {
    let samples = [mono(vec![0.5; 40_000])];
    let mut s = Sampler::new(RATE, vec![instrument("<region> sample=0 amp_veltrack=0", &samples)], 2, 1);
    let out = render(&mut s, &[(0, 1), (1000, 1), (2000, 1)], 3000, 256);
    assert_eq!((out[1999], out[2999]), (1.0, 1.0));
    assert!(out[2000..2096].windows(2).all(|w| (w[1] - w[0]).abs() < 0.02));
}

#[test]
fn a_file_loads_with_its_samples_shared_and_says_what_it_cant_play() {
    let dir = Scratch::new("synth-sampler-load");
    let mut w = file_wav::Writer::create(dir.join("a.wav"), RATE, file_wav::Format::F32).unwrap();
    w.write(&[0.5; 8]).unwrap();
    w.close().unwrap();
    std::fs::write(dir.join("k.sfz"), "<region> sample=a.wav key=36\n<region> sample=a.wav key=38").unwrap();
    let i = Loader::default().load(&dir.join("k.sfz"), Unknown::Refuse).unwrap();
    assert!(Arc::ptr_eq(&i.zones()[0].sample, &i.zones()[1].sample));
    assert_eq!((i.covers(36), i.covers(37), i.key_near(38), i.key_near(50)), (true, false, 38, 36));
    // What's included is read from the kit's folder, and so are its samples.
    std::fs::create_dir(dir.join("maps")).unwrap();
    std::fs::write(dir.join("maps/low.sfz"), "<region> sample=a.wav key=$K").unwrap();
    std::fs::write(dir.join("m.sfz"), "#define $K 40\n#include \"maps/low.sfz\"").unwrap();
    let i = Loader::default().load(&dir.join("m.sfz"), Unknown::Refuse).unwrap();
    assert_eq!((i.zones().len(), i.covers(40)), (1, true));
    // A name that isn't UTF-8 is still that file's.
    let name = std::os::unix::ffi::OsStrExt::from_bytes(b"caf\xe9.wav");
    std::fs::copy(dir.join("a.wav"), dir.join::<&std::ffi::OsStr>(name)).unwrap();
    std::fs::write(dir.join("n.sfz"), b"<region> sample=caf\xe9.wav").unwrap();
    assert!(Loader::default().load(&dir.join("n.sfz"), Unknown::Refuse).is_ok());
    std::fs::write(dir.join("l.sfz"), "<region> sample=a.wav loop_mode=loop_sustain").unwrap();
    let words = Loader::default().load(&dir.join("l.sfz"), Unknown::Refuse).err().unwrap();
    assert!(words.contains("l.sfz: line 1: loops"), "{words}");
}
