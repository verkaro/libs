use super::align::{Align, drift};
use super::arrival::{Loop, distance};
use super::matrix::{Cholesky, eigen};
use super::reach::{ceiling, coherence, multiple_coherence, over, settle, without, worth};
use super::*;
use analyze_testkit::field::room::SMALL;
use analyze_testkit::field::{self, Conditions, Mic, Room, Setup};
use analyze_testkit::signal::Rng;
use dsp_stft::Stft;
use std::sync::OnceLock;

mod clean;
mod tail;

type C = Complex<f64>;

/// The mouth is at the origin for what's worked out from a formula.
const MOUTH: [f64; 3] = [0.0; 3];

fn hard() -> &'static Room {
    static R: OnceLock<Room> = OnceLock::new();
    R.get_or_init(|| Room::new(Setup::hard(SMALL, 0.5, 4000, 1)))
}

fn ideal() -> &'static Room {
    static R: OnceLock<Room> = OnceLock::new();
    R.get_or_init(|| Room::new(Setup::ideal(SMALL, 0.35, 4000, 1)))
}

/// The reference's rigs by name: the close mic, then one of the pair, both, the omni too, all eight.
fn rig(name: &str, p: f64) -> Vec<Mic> {
    let n = match name {
        "one" => 2,
        "pair" => 3,
        "omni" => 4,
        _ => 8,
    };
    field::rig(MOUTH, p)[..n].to_vec()
}

fn exact(mics: &[Mic], hz: f64, margin: f64) -> (Vec<C>, Vec<C>) {
    let voice = mics.iter().map(|m| field::direct(m, MOUTH, hz)).collect();
    (field::with_hiss(field::covariance(mics, hz), margin), voice)
}

fn near(got: f64, want: f64, by: f64, what: &str) {
    assert!((got - want).abs() <= by, "{what}: {got} for {want}");
}

// The solver.

fn random(r: &mut Rng) -> C {
    Complex::new(r.uniform(), r.uniform())
}

/// A Hermitian matrix with its eigenvalues known, 1 down to 1e-8, its eigenvectors drawn (Gram and
/// Schmidt's way, twice over).
fn known(n: usize, seed: u64) -> (Vec<C>, Vec<f64>) {
    let mut r = Rng::new(seed);
    let mut q: Vec<Vec<C>> = vec![];
    while q.len() < n {
        let mut v: Vec<C> = (0..n).map(|_| random(&mut r)).collect();
        for _ in 0..2 {
            for u in &q {
                let dot: C = u.iter().zip(&v).map(|(u, v)| u.conj() * v).sum();
                v.iter_mut().zip(u).for_each(|(v, u)| *v -= u * dot);
            }
        }
        let size = v.iter().map(|v| v.norm_sqr()).sum::<f64>().sqrt();
        v.iter_mut().for_each(|v| *v /= size);
        q.push(v);
    }
    let values: Vec<f64> = (0..n).map(|k| 10f64.powf(-8.0 * k as f64 / (n - 1) as f64)).collect();
    let mut a = vec![Complex::new(0.0, 0.0); n * n];
    for (u, e) in q.iter().zip(&values) {
        for i in 0..n {
            for j in 0..n {
                a[i * n + j] += u[i] * u[j].conj() * *e;
            }
        }
    }
    (a, values)
}

fn times(a: &[C], x: &[C]) -> Vec<C> {
    a.chunks(x.len()).map(|row| row.iter().zip(x).map(|(a, x)| a * x).sum()).collect()
}

fn size(x: &[C]) -> f64 {
    x.iter().map(|v| v.norm_sqr()).sum::<f64>().sqrt()
}

fn apart(a: &[C], b: &[C]) -> f64 {
    size(&a.iter().zip(b).map(|(a, b)| a - b).collect::<Vec<_>>())
}

/// A condition of 10⁸, to 320 unknowns: the residual against what was asked for.
#[test]
fn cholesky_solves_what_wpe_will_ask() {
    for n in [2, 8, 16, 150, 320] {
        let (a, _) = known(n, n as u64);
        let mut r = Rng::new(9);
        let b: Vec<C> = (0..n).map(|_| random(&mut r)).collect();
        let x = Cholesky::new(&a, 0.0).expect("positive definite").solve(&b);
        let off = apart(&times(&a, &x), &b) / size(&b);
        assert!(off < 1e-6, "{n}: {off:e}");
    }
    let one = Cholesky::new(&[Complex::new(4.0, 0.0)], 1.0).unwrap().solve(&[Complex::new(0.0, 10.0)]);
    assert_eq!(one, [Complex::new(0.0, 2.0)]);
}

#[test]
fn cholesky_says_when_it_cant() {
    let m = |v: [f64; 4]| v.map(|x| Complex::new(x, 0.0));
    assert!(Cholesky::new(&m([1.0, 2.0, 2.0, 1.0]), 0.0).is_none());
    assert!(Cholesky::new(&m([0.0; 4]), 0.0).is_none());
    assert!(Cholesky::new(&m([1.0, f64::NAN, f64::NAN, 1.0]), 0.0).is_none());
    assert!(Cholesky::new(&m([1.0, 2.0, 2.0, 1.0]), 1.5).is_some());
}

#[test]
fn eigenvectors_are_found() {
    for n in [1, 2, 3, 8, 16] {
        let (a, values) = if n == 1 { (vec![Complex::new(3.0, 0.0)], vec![3.0]) } else { known(n, n as u64) };
        let all = size(&a);
        let got = eigen(&a);
        assert_eq!(got.len(), n);
        for (k, (value, v)) in got.iter().enumerate() {
            near(*value, values[k], 1e-13, "an eigenvalue");
            let scaled: Vec<C> = v.iter().map(|x| x * *value).collect();
            assert!(apart(&times(&a, v), &scaled) < 1e-6 * 1e-7 * all, "{n}, {k}");
            for (j, (_, u)) in got.iter().enumerate() {
                let dot: C = u.iter().zip(v).map(|(u, v)| u.conj() * v).sum();
                let want = if j == k { 1.0 } else { 0.0 };
                assert!((dot - want).norm() < 1e-13, "{n}: {j} and {k}");
            }
        }
    }
    // Two alike, and nothing at all.
    let same = eigen(&[2.0, 0.0, 0.0, 2.0].map(|x| Complex::new(x, 0.0)));
    assert_eq!((same[0].0, same[1].0), (2.0, 2.0));
    assert!(eigen(&[Complex::new(0.0, 0.0); 9]).iter().all(|(e, _)| *e == 0.0));
}

// The reach, from covariances known exactly.

/// Against `array_reference.py`, which was worked out apart from this: the brief's two tables, and more.
#[test]
fn the_reach_matches_the_outside_reference() {
    let mut seen = 0;
    for line in include_str!("../testdata/reach_reference.txt").lines().filter(|l| !l.starts_with('#')) {
        let w: Vec<&str> = line.split(' ').collect();
        let v = |k: usize| w[k].parse::<f64>().unwrap();
        if w[0] == "F" {
            let (r, d) = exact(&rig(w[1], v(2)), v(4), v(3));
            near(ceiling(&r).unwrap(), v(5), 0.05, line);
            near(settle(&r, &d, None).unwrap().reach(), v(6), 0.05, line);
        } else {
            let (r, d) = exact(&rig("eight", 0.6), v(3), v(2));
            let s = settle(&r, &d, w[1].parse().ok()).unwrap();
            near(s.reach(), v(4), 0.05, line);
            near(s.stray, v(5), 0.05, line);
        }
        seen += 1;
    }
    assert_eq!(seen, 9 * 2 * 6 + 2 * 6 * 7);
}

#[test]
fn the_filter_does_what_its_figures_say() {
    let (r, d) = exact(&rig("eight", 0.6), 200.0, 25.0);
    for limit in [None, Some(5.0), Some(0.0)] {
        let s = settle(&r, &d, limit).unwrap();
        // The voice as the anchor has it.
        let voice: C = s.weights.iter().zip(&d).map(|(w, d)| w.conj() * d).sum();
        assert!((voice / d[0] - 1.0).norm() < 1e-12);
        // What's left of the noise.
        let left: C = times(&r, &s.weights).iter().zip(&s.weights).map(|(x, w)| w.conj() * x).sum();
        near(left.re / s.after, 1.0, 1e-12, "what's left");
        assert_eq!(s.before, r[0].re);
        let stray: f64 = (0..8).map(|j| s.weights[j].norm_sqr() * r[j * 8 + j].re).sum();
        near(db(stray / r[0].re), s.stray, 1e-9, "stray");
        if let Some(limit) = limit {
            near(s.stray, limit, 1e-6, "the limit, met and no more than met");
            assert!(s.load > reach::LEAST);
        }
    }
    // Where stray is under the limit anyway, the limit changes nothing.
    let (r, d) = exact(&rig("eight", 0.6), 100.0, 25.0);
    assert_eq!(settle(&r, &d, Some(8.0)), settle(&r, &d, None));
}

/// A mic's gain knob and its place in time change nothing, the limit on.
#[test]
fn a_gain_or_a_delay_changes_nothing() {
    let mut random = Rng::new(3);
    for hz in [60.0, 150.0, 300.0, 500.0] {
        let (r, d) = exact(&rig("eight", 0.6), hz, 25.0);
        for limit in [None, Some(5.0)] {
            let was = settle(&r, &d, limit).unwrap();
            let turn: Vec<C> = (0..8)
                .map(|j| {
                    let (gain, late) =
                        if j == 0 { (0.0, 0.0) } else { (6.0 * random.uniform(), 0.001 * random.uniform()) };
                    Complex::from_polar(10f64.powf(gain / 20.0), -std::f64::consts::TAU * hz * late)
                })
                .collect();
            let moved: Vec<C> = (0..64).map(|k| r[k] * turn[k / 8] * turn[k % 8].conj()).collect();
            let voice: Vec<C> = d.iter().zip(&turn).map(|(d, t)| d * t).collect();
            let now = settle(&moved, &voice, limit).unwrap();
            near(now.reach(), was.reach(), 1e-6, "reach");
            near(now.stray, was.stray, 1e-6, "stray");
        }
    }
}

#[test]
fn coherence_is_what_two_mics_share() {
    let two = [0.0, 0.3].map(|x| Mic::new([x, 0.0, 0.0], [1.0, 0.0, 0.0], 1.0));
    for (hz, want) in [(50.0, 0.9875), (100.0, 0.9504), (200.0, 0.8105), (400.0, 0.3683)] {
        let r = field::covariance(&two, hz);
        near(coherence(&r, 0, 1).re, want, 1e-4, "coherence");
        // Of two, the ceiling is the coherence: 1 − γ² is left.
        near(multiple_coherence(&r).unwrap(), want * want, 1e-4, "multiple coherence");
    }
}

/// With the close mic a good deal wide, the omni is worth most of the reach, as the brief's table has it;
/// and the figure-8 over it nothing, its null being on the mouth and the rest alike to either side.
#[test]
fn a_mic_is_worth_what_goes_without_it() {
    let mics = field::rig(MOUTH, 0.7)[..5].to_vec();
    let (r, d) = exact(&mics, 100.0, 25.0);
    let worth = worth(std::slice::from_ref(&r), std::slice::from_ref(&d), None).unwrap();
    near(worth[2], 18.93 - 4.98, 0.05, "the omni");
    near(worth[3], 0.0, 0.01, "the figure-8");
    assert!(worth[0] > 1.0);
    near(worth[0], worth[1], 1e-6, "the pair, one as the other");
    let s = without(&r, &d, Some(5.0), 3).unwrap();
    assert_eq!(s.weights[3], Complex::new(0.0, 0.0));
}

#[test]
fn a_dead_mic_is_left_out_and_a_dead_anchor_said() {
    let (r, d) = exact(&rig("eight", 0.6), 150.0, 25.0);
    let silent = |j: usize| -> Vec<C> {
        (0..64).map(|k| if k / 8 == j || k % 8 == j { Complex::new(0.0, 0.0) } else { r[k] }).collect()
    };
    let dead = settle(&silent(2), &d, Some(5.0)).unwrap();
    assert_eq!(dead.weights[2], Complex::new(0.0, 0.0));
    near(dead.reach(), without(&r, &d, Some(5.0), 2).unwrap().reach(), 1e-9, "as if it weren't there");
    assert_eq!(coherence(&silent(2), 0, 2), Complex::new(0.0, 0.0));
    assert!(settle(&silent(0), &d, None).is_none() && ceiling(&silent(0)).is_none());
    let mut bad = r.clone();
    bad[9].re = f64::NAN;
    assert!(settle(&bad, &d, None).is_none());
    let mut mute = d.clone();
    mute[0] = Complex::new(0.0, 0.0);
    assert!(settle(&r, &mute, None).is_none());
    // Two mics exactly alike don't upset it, nor does one alone.
    let twin = vec![Complex::new(1.0, 0.0); 4];
    assert!(settle(&twin, &twin[..2], Some(5.0)).unwrap().weights.iter().all(|w| w.re.is_finite()));
    near(settle(&r[..1], &d[..1], Some(5.0)).unwrap().reach(), 0.0, 1e-12, "the anchor alone");
}

// Measured, from sound.

const BAND: std::ops::Range<usize> = 4..64;

fn measured(stft: &Stft, x: &[Vec<f64>], mut cov: Covariance) -> Covariance {
    Listen::new(stft, x.len()).push(x, |_, f| cov.add(f));
    cov
}

/// The voice's direct sound in `room` at every bin, by its formula.
fn voices(room: &Room, stft: &Stft) -> Vec<Vec<C>> {
    let at = |k: usize| {
        let hz = stft.hz(k, 4000.0);
        room.mics().iter().map(|m| field::direct(m, room.setup().mouth, hz)).collect()
    };
    BAND.map(at).collect()
}

/// The reach from 100 to 200 Hz, 200 to 300 and 300 to 500.
fn bands(stft: &Stft, at: impl Fn(usize) -> Settled) -> [f64; 3] {
    [(100.0, 200.0), (200.0, 300.0), (300.0, 500.0)].map(|(lo, hi)| {
        let in_it = |k: &usize| (lo..hi).contains(&stft.hz(*k, 4000.0));
        let all: Vec<Settled> = BAND.filter(in_it).map(&at).collect();
        over(&all)
    })
}

/// Twenty seconds of room tone in either room, against the room's own covariance: the filter it gives reaches
/// as far, on the noise as it really is, as one settled on that. Nothing here saw the answer.
#[test]
fn the_reach_measured_is_the_rooms() {
    let stft = Stft::seconds(0.128, 0.032, 4000.0);
    for (room, c) in [(ideal(), Conditions::ideal()), (hard(), Conditions::hard())] {
        let d = voices(room, &stft);
        let tone = room.tone(20.0, c, 2).noise();
        let cov = measured(&stft, &tone, Covariance::span(8, BAND));
        near(cov.frames(), (20.0 - 0.128f64) / 0.032 + 1.0, 1.0, "whole frames alone");
        let truth = |k: usize| room.covariance(stft.hz(k, 4000.0), &c);
        let best = bands(&stft, |k| settle(&truth(k), &d[k - BAND.start], Some(5.0)).unwrap());
        let got = bands(&stft, |k| {
            let s = settle(&cov.at(k), &d[k - BAND.start], Some(5.0)).unwrap();
            let r = truth(k);
            let left: C = times(&r, &s.weights).iter().zip(&s.weights).map(|(x, w)| w.conj() * x).sum();
            Settled { before: r[0].re, after: left.re, ..s }
        });
        for (got, best) in got.iter().zip(&best) {
            assert!(*got < best + 0.3 && *got > best - 1.5, "{:?}: {got} for {best}", room.setup().kind);
        }
    }
}

/// Forgetting as it goes against a span that says as much: the same reach within half a dB, whatever came
/// before forgotten.
#[test]
fn forgetting_reads_as_a_span_does() {
    let stft = Stft::seconds(0.128, 0.032, 4000.0);
    let c = Conditions::ideal();
    let d = voices(ideal(), &stft);
    let tone = ideal().tone(60.0, c, 3).noise();
    let mut live = Covariance::forgetting(8, BAND, 150.0);
    // A minute of something else first, 20 dB up.
    let other = ideal().tone(20.0, Conditions { fan: Some(20.0), ..c }, 4).noise();
    live = measured(&stft, &other, live);
    live = measured(&stft, &tone, live);
    near(live.frames(), 300.0, 1.0, "twice its time");
    let last: Vec<Vec<f64>> = tone.iter().map(|x| x[x.len() - (4 + 299) * 128..].to_vec()).collect();
    let span = measured(&stft, &last, Covariance::span(8, BAND));
    assert_eq!(span.frames(), 300.0);
    let [a, b] = [&live, &span]
        .map(|cov| bands(&stft, |k| settle(&cov.at(k), &d[k - BAND.start], Some(5.0)).unwrap()));
    for (a, b) in a.iter().zip(&b) {
        near(*a, *b, 0.5, "the reach");
    }
    live.clear();
    assert_eq!((live.frames(), live.at(10)[0]), (0.0, Complex::new(0.0, 0.0)));
}

/// Every mic's frames come together, the whole ones alone, the same bits at any size of piece.
#[test]
fn listening_takes_any_size_of_piece() {
    let stft = Stft::new(100, 30);
    let x: Vec<Vec<f64>> = (0..3).map(|j| analyze_testkit::signal::noise(2000, 1.0, j)).collect();
    let run = |piece: usize| {
        let (mut l, mut out) = (Listen::new(&stft, 3), vec![]);
        for from in (0..2000).step_by(piece) {
            let now: Vec<&[f64]> = x.iter().map(|x| &x[from..(from + piece).min(2000)]).collect();
            l.push(&now, |t, f| out.push((t, f.to_vec())));
        }
        out
    };
    let whole = run(2000);
    // Frame 3 begins at sample 20, and the last that's whole at 1880.
    assert_eq!((whole[0].0, whole.len()), (3, 63));
    for (t, frame) in &whole {
        let from = stft.start(*t) as usize;
        assert_eq!(frame.len(), 3);
        let f: C = (0..100)
            .map(|i| {
                let a = std::f64::consts::TAU / 100.0 * i as f64;
                Complex::from_polar(x[2][from + i] * (0.5 - 0.5 * a.cos()), -5.0 * a)
            })
            .sum();
        assert!((frame[2][5] - f).norm() < 1e-11);
    }
    for piece in [1, 7, 100, 333] {
        assert!(run(piece) == whole, "pieces of {piece}");
    }
}

// Where each mic stands.

/// A hard room at 48 kHz, for what has to be timed: its mics off from where they were meant to be.
fn timed() -> &'static Room {
    static R: OnceLock<Room> = OnceLock::new();
    R.get_or_init(|| Room::new(Setup::hard(SMALL, 0.5, 48_000, 2)))
}

fn away(room: &Room, j: usize) -> f64 {
    let (a, b) = (room.mics()[j].at, room.setup().mouth);
    (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f64>().sqrt()
}

/// Somebody talking in a hard room, the room tone under them: every mic's delay against the anchor, to a
/// centimetre, a swapped polarity found and a gain read. Not the figure-8's, its null being on the mouth.
#[test]
fn a_voice_lines_the_mics_up() {
    let room = timed();
    let stft = Stft::seconds(0.128, 0.032, 48_000.0);
    let t = room.take(6.0, Conditions::hard(), 1);
    let mut x = t.mics();
    x[2].iter_mut().for_each(|v| *v *= -1.0);
    let plain = t.mics()[5].clone();
    x[5].iter_mut().for_each(|v| *v *= 0.5);
    let align = |x: &[Vec<f64>]| {
        let mut a = Align::new(&stft, x.len(), 48_000.0);
        Listen::new(&stft, x.len()).push(x, |t, f| {
            if speaking(&stft, t) {
                a.add(f);
            }
        });
        a.mics()
    };
    fn speaking(stft: &Stft, t: usize) -> bool {
        stft.start(t) >= 72_000
    }
    let got = align(&x);
    let g: Vec<_> = got.iter().map(|g| g.unwrap()).collect();
    near(g[0].delay, 0.0, 1e-12, "the anchor against itself");
    assert_eq!((g[0].inverted, g[0].level), (false, 0.0));
    assert!(g[0].sure > 0.99);
    for j in [1, 2, 3, 5, 6, 7] {
        let want = away(room, j) - away(room, 0);
        near(g[j].delay * field::SOUND, want, 0.01, &format!("mic {j}, {:?}", g[j]));
        assert_eq!(g[j].inverted, j == 2, "mic {j}");
        assert!(g[j].sure > 0.6, "mic {j}: {}", g[j].sure);
    }
    x[5] = plain;
    near(align(&x)[5].unwrap().level - g[5].level, 20.0 * 2f64.log10(), 1e-9, "a gain");
    x[6].fill(0.0);
    assert!(align(&x)[6].is_none());
}

#[test]
fn a_drift_is_a_slope() {
    let at: Vec<(f64, f64)> = (0..10).map(|m| (60.0 * m as f64, 0.001 + 60.0 * m as f64 * 5e-6)).collect();
    near(drift(&at).unwrap(), 5e-6, 1e-15, "five in a million");
    assert!(drift(&at[..1]).is_none() && drift(&[]).is_none());
}

/// `rounds` of a second of sweep going round and round, through `h`, taken down from `from` on.
fn looped(h: &[f64], from: usize, rounds: usize) -> Vec<f64> {
    let sweep = room_sweep::Sweep { secs: 1.0, top: room_sweep::Sweep::top_for(48_000.0) }.samples(48_000);
    let n = sweep.len();
    let mut planner = realfft::RealFftPlanner::<f64>::new();
    let (fwd, inv) = (planner.plan_fft_forward(n), planner.plan_fft_inverse(n));
    let spectrum = |x: &[f64]| {
        let mut t = vec![0.0; n];
        x.iter().enumerate().for_each(|(k, v)| t[k % n] += v);
        let mut f = fwd.make_output_vec();
        fwd.process(&mut t, &mut f).unwrap();
        f
    };
    let mut f: Vec<C> = spectrum(h).iter().zip(spectrum(&sweep)).map(|(a, b)| a * b / n as f64).collect();
    f[0].im = 0.0;
    f[n / 2].im = 0.0;
    let mut t = inv.make_output_vec();
    inv.process(&mut f, &mut t).unwrap();
    (from..from + rounds * n).map(|k| t[k % n]).collect()
}

fn a_loop() -> Loop {
    let sweep = room_sweep::Sweep { secs: 1.0, top: room_sweep::Sweep::top_for(48_000.0) };
    Loop::new(&sweep.samples(48_000), 48_000.0)
}

/// A loop from a speaker where the mouth goes, in a hard room, begun anywhere: every mic's distance to a
/// centimetre, from the anchor's.
#[test]
fn a_loop_gives_every_distance() {
    let room = timed();
    let l = a_loop();
    assert_eq!(l.round(), 48_000);
    for from in [0, 20_000, 47_990] {
        let heard: Vec<_> = room
            .voice()
            .enumerate()
            .map(|(j, h)| {
                let mut x = looped(&h.whole(), from, 2);
                // Some hiss, 40 dB under the sweep at the anchor, and more than a whole number of rounds.
                let hiss = analyze_testkit::signal::noise(x.len(), 0.05, j as u64);
                x.iter_mut().zip(hiss).for_each(|(x, n)| *x += n);
                x.extend_from_within(..1000);
                l.hear(&x).unwrap()
            })
            .collect();
        let anchor = heard[0].anchor().unwrap();
        assert!(!anchor.inverted);
        for j in [1, 2, 3, 5, 6, 7] {
            let a = heard[j].first(anchor.at).unwrap();
            let got = distance(&anchor, away(room, 0), &a, 48_000.0);
            near(got, away(room, j), 0.01, &format!("mic {j}, begun at {from}"));
            assert!(!a.inverted);
        }
    }
    assert!(l.hear(&[0.0; 1000]).is_none());
    assert!(l.hear(&vec![0.0; 48_000]).unwrap().anchor().is_none());
}

/// A figure-8 over the omni in a hard room, faced at the speaker and then turned till its direct sound is
/// so far down: the null reads what it is, the room's sound filling it or not.
#[test]
fn a_null_reads_what_it_is() {
    let room = timed();
    let l = a_loop();
    let mouth = room.setup().mouth;
    let at = [mouth[0], mouth[1] + 0.30, mouth[2] + 0.05];
    let hear = |mic: &Mic| {
        let h = room.response(mouth, mic).whole();
        (l.hear(&looped(&h, 5, 1)).unwrap(), h.iter().map(|v| v * v).sum::<f64>())
    };
    let toward = [mouth[0] - at[0], mouth[1] - at[1], mouth[2] - at[2]];
    let (omni, _) = hear(&Mic::new(at, toward, 1.0));
    let when = omni.anchor().unwrap();
    let (faced, loud) = hear(&Mic::new(at, toward, 0.0));
    for down in [10.0, 20.0, 30.0] {
        // Turned about the upright through the mic and the mouth's own side.
        let across = [1.0, 0.0, 0.0];
        let off = 10f64.powf(-down / 20.0);
        let r = (0..3).map(|k| toward[k] * toward[k]).sum::<f64>().sqrt();
        let aim: [f64; 3] =
            std::array::from_fn(|k| off * toward[k] / r + (1.0 - off * off).sqrt() * across[k]);
        let (turned, left) = hear(&Mic::new(at, aim, 0.0));
        let read = faced.level(when.at) - turned.level(when.at);
        near(read, down, if down > 25.0 { 2.0 } else { 1.0 }, "the null");
        // A plain level would have shown far less.
        assert!(down < 15.0 || db(loud / left) < down - 5.0, "{}", db(loud / left));
    }
    // And to a degree or so, which side of the null it's on.
    let whole = faced.along(when.at, &omni, when.at).unwrap();
    for off in [-25.0f64, -5.0, 0.0, 5.0, 25.0] {
        let r = (0..3).map(|k| toward[k] * toward[k]).sum::<f64>().sqrt();
        let (s, c) = (off.to_radians().sin(), off.to_radians().cos());
        let aim: [f64; 3] = std::array::from_fn(|k| s * toward[k] / r + c * [1.0, 0.0, 0.0][k]);
        let (turned, _) = hear(&Mic::new(at, aim, 0.0));
        let read = (turned.along(when.at, &omni, when.at).unwrap() / whole).asin().to_degrees();
        near(read, off, 1.5, "how far off the null, and which way");
    }
    let back = [-toward[0], -toward[1], -toward[2]];
    let (behind, _) = hear(&Mic::new(at, back, 0.0));
    assert!(behind.first(when.at).unwrap().inverted);
}
