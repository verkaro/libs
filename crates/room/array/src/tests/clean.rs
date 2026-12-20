//! The cleaning: whole takes, every part of them known.

use super::*;
use analyze_testkit::field::Take;
use std::ops::Range;

const RATE: f64 = 4000.0;
const BANDS: [(f64, f64); 4] = [(50.0, 100.0), (100.0, 200.0), (200.0, 300.0), (300.0, 500.0)];

fn stft() -> Stft {
    Stft::seconds(0.128, 0.032, RATE)
}

/// `x`'s power in each band, over stretches of about a second laid half over each other, so that every
/// moment of it counts alike and no band spills into the next. Whole ones alone: it starts and stops dead.
fn powers(x: &[f64], bands: &[(f64, f64)]) -> Vec<f64> {
    powers_at(x, bands, RATE)
}

fn powers_at(x: &[f64], bands: &[(f64, f64)], rate: f64) -> Vec<f64> {
    let stft = Stft::seconds(1.0, 0.5, rate);
    let mut out = vec![0.0; bands.len()];
    let mut t = 0;
    stft.forward().push(x, |f: &[C]| {
        t += 1;
        if t == 1 {
            return;
        }
        for (out, (lo, hi)) in out.iter_mut().zip(bands) {
            let k = |hz: f64| ((hz / stft.hz(1, rate) - 1e-9).ceil() as usize).min(f.len());
            *out += f[k(*lo)..k(*hi)].iter().map(|v| v.norm_sqr()).sum::<f64>();
        }
    });
    out
}

/// How far `b` is over `a`, dB, in each band.
fn over_in(b: &[f64], a: &[f64]) -> [f64; 4] {
    let (b, a) = (powers(b, &BANDS), powers(a, &BANDS));
    std::array::from_fn(|i| db(b[i] / a[i]))
}

fn plus(a: &[Vec<f64>], b: &[Vec<f64>]) -> Vec<Vec<f64>> {
    a.iter().zip(b).map(|(a, b)| a.iter().zip(b).map(|(a, b)| a + b).collect()).collect()
}

fn less(a: &[f64], b: &[f64]) -> Vec<f64> {
    a.iter().zip(b).map(|(a, b)| a - b).collect()
}

/// A take's phrases, as a tool that had found them would have them.
pub(super) fn phrases(speaking: &[bool]) -> Phrases {
    let mut all: Vec<Range<usize>> = vec![];
    for k in (0..speaking.len()).filter(|k| speaking[*k]) {
        match all.last_mut() {
            Some(r) if r.end == k => r.end = k + 1,
            _ => all.push(k..k + 1),
        }
    }
    Phrases::new(all)
}

/// A small speaker's bass: falling 12 dB an octave under 120 Hz (Butterworth's, by the bilinear way).
fn speaker(x: &mut [f64]) {
    let k = (std::f64::consts::PI * 120.0 / RATE).tan();
    let q = std::f64::consts::SQRT_2;
    let g = 1.0 / (1.0 + q * k + k * k);
    let (a1, a2) = (2.0 * (k * k - 1.0) * g, (1.0 - q * k + k * k) * g);
    let (mut z1, mut z2) = (0.0, 0.0);
    for v in x {
        let y = g * *v + z1;
        z1 = -2.0 * g * *v - a1 * y + z2;
        z2 = g * *v - a2 * y;
        *v = y;
    }
}

/// Where it stands: 3 cm off the mouth's place.
fn beside(room: &Room) -> [f64; 3] {
    let m = room.setup().mouth;
    [m[0] + 0.02, m[1] + 0.01, m[2] + 0.02]
}

/// A room print from it, a little noise in it.
fn print(room: &Room) -> Vec<Vec<f64>> {
    let heard = room.responses(beside(room));
    let long = heard.iter().map(|h| h.direct.len()).max().unwrap();
    let mut random = Rng::new(7);
    let mut all: Vec<Vec<f64>> = heard
        .iter()
        .map(|h| {
            let mut x = h.whole();
            x.resize(long, 0.0);
            speaker(&mut x);
            x
        })
        .collect();
    let loud = (all[0].iter().map(|v| v * v).sum::<f64>() / long as f64).sqrt();
    all.iter_mut().flatten().for_each(|v| *v += 0.01 * loud * 3f64.sqrt() * random.uniform());
    all
}

/// What's learned from, put together.
struct Learnt {
    noise: Covariance,
    phrases: Covariance,
    print: Print,
}

fn learn(tone: &[Vec<f64>], take: &Take, print: &[Vec<f64>]) -> Learnt {
    let stft = stft();
    let bins = Settings::default().bins(&stft, RATE);
    let noise = measured(&stft, tone, Covariance::span(8, bins.clone()));
    let mut said = Covariance::span(8, bins.clone());
    let when = phrases(&take.speaking);
    Listen::new(&stft, 8).push(&take.mics(), |t, f| {
        if when.speaking(stft.start(t), stft.frame()) {
            said.add(f);
        }
    });
    Learnt { noise, phrases: said, print: Print::new(print, &stft, RATE, bins) }
}

impl Learnt {
    fn filter(&self, settings: &Settings) -> Filter {
        Filter::learn(&self.noise, Some(&self.phrases), Some(&self.print), &stft(), RATE, settings)
    }
}

/// The reach in `room`, from its noise's covariance as it really is and the voice's direct sound alone.
fn reach(room: &Room, c: &Conditions, limit: Option<f64>, keep: &[usize]) -> [f64; 4] {
    BANDS.map(|(lo, hi)| {
        let all: Vec<Settled> = (0..8)
            .map(|i| {
                let hz = lo + (hi - lo) * i as f64 / 7.0;
                let r = room.covariance(hz, c);
                let some: Vec<C> =
                    keep.iter().flat_map(|i| keep.iter().map(|j| r[i * 8 + j]).collect::<Vec<_>>()).collect();
                let d: Vec<C> =
                    keep.iter().map(|j| field::direct(&room.mics()[*j], room.setup().mouth, hz)).collect();
                settle(&some, &d, limit).unwrap()
            })
            .collect();
        over(&all)
    })
}

/// The witness of a take: what came off in its quiet pauses, against the room tone's.
fn witness(f: &Filter, tone: &[Vec<f64>], take: &Take) -> Witness {
    let stft = stft();
    let mut w = Witness::new(&stft, RATE, &BANDS);
    Listen::new(&stft, 2).push(&[&tone[0], &f.clean(tone)], |_, f| w.tone(f));
    let (x, when) = (take.mics(), phrases(&take.speaking));
    Listen::new(&stft, 2).push(&[&x[0], &f.clean(&x)], |t, f| {
        if when.resting(stft.start(t), stft.frame(), 2000) {
            w.pause(f);
        }
    });
    w
}

pub(super) fn slow() -> bool {
    let yes = std::env::var_os("FAMILY_SLOW").is_some();
    if !yes {
        println!("skipped: slow, set FAMILY_SLOW=1 to run it");
    }
    yes
}

const ALL: [usize; 8] = [0, 1, 2, 3, 4, 5, 6, 7];

/// "A whole take, in the ideal room", but for what has a test of its own below.
fn ideal_table(seeds: std::ops::Range<u64>, secs: f64, fresh_secs: f64) {
    let room = ideal();
    let print = print(room);
    let c = Conditions::ideal();
    let most = reach(room, &c, Some(5.0), &ALL);
    for (got, said) in most.iter().zip([29.0, 16.1, 8.7, 6.1]) {
        near(*got, said, 0.2, "the reach the brief gives");
    }
    for seed in seeds {
        let (tone, fresh) =
            (room.tone(10.0, c, seed + 10).noise(), room.tone(fresh_secs, c, seed + 20).noise());
        let cut = |f: &Filter| over_in(&fresh[0], &f.clean(&fresh));
        for pitch in [115.0, 160.0, 220.0] {
            let take = room.take(secs, Conditions { pitch, ..c }, seed);
            let l = learn(&tone, &take, &print);
            let f = l.filter(&Settings::default());
            let what = format!("seed {seed}, {pitch} Hz");
            let all = cut(&f);
            assert!(all[0] > 10.0, "{what}: {all:?}");
            for i in 1..4 {
                near(all[i], most[i], 2.0, &format!("{what}, the cut in band {i}"));
                let (lo, hi) = BANDS[i];
                near(f.cut(&l.noise, lo, hi).unwrap(), all[i], 2.0, &format!("{what}, as foretold, {i}"));
                near(f.reach(lo, hi).unwrap(), all[i], 2.0, &format!("{what}, its own reach, {i}"));
            }
            let voice = take.voice();
            let whole = f.clean(&voice);
            let (w, d) = (over_in(&whole, &voice[0]), over_in(&f.clean(&take.direct), &take.direct[0]));
            assert!(w[0].abs() < 2.0, "{what}, the whole voice: {w:?}");
            assert!(w[1..].iter().all(|w| w.abs() < 1.0), "{what}, the whole voice: {w:?}");
            assert!(d[1..].iter().all(|d| d.abs() < 1.5), "{what}, its direct sound: {d:?}");
            let again = restored(room, &f, &print, &whole);
            let off = over_in(&less(&again, &voice[0]), &voice[0]);
            assert!(off[1..].iter().all(|v| *v < -20.0), "{what}, with what went put back: {off:?}");
            if pitch == 115.0 {
                let less = cut(&l.filter(&Settings { without: vec![3], ..Settings::default() }));
                assert!(less[1] < all[1] - 3.0, "{what}, the omni is worth {} to {}", less[1], all[1]);
            }
            if pitch == 220.0 {
                let alone =
                    Filter::learn(&l.noise, Some(&l.phrases), None, &stft(), RATE, &Settings::default());
                let less = cut(&alone);
                assert!(less[0] < all[0] - 6.0, "{what}, the print is worth {} to {}", less[0], all[0]);
                assert!(f.bins()[0].print > 0.9 && alone.bins()[0].print == 0.0);
            }
        }
    }
}

/// What the filter took of the print, over the speaker's direct sound at the anchor, played back in after
/// the cleaned voice: the room as it was.
fn restored(room: &Room, f: &Filter, print: &[Vec<f64>], cleaned: &[f64]) -> Vec<f64> {
    // Silence first: the filter reaches half a frame ahead.
    const LEAD: usize = 512;
    let padded: Vec<Vec<f64>> =
        print.iter().map(|p| [vec![0.0; LEAD], p.clone(), vec![0.0; LEAD]].concat()).collect();
    let gone = less(&padded[0], &f.clean(&padded));
    let mut direct = room.responses(beside(room))[0].direct.clone();
    speaker(&mut direct);
    let n = (cleaned.len() + 16384).next_power_of_two();
    let mut p = realfft::RealFftPlanner::<f64>::new();
    let (fwd, inv) = (p.plan_fft_forward(n), p.plan_fft_inverse(n));
    let spectrum = |x: &[f64]| {
        let mut t = x.to_vec();
        t.resize(n, 0.0);
        let mut f = fwd.make_output_vec();
        fwd.process(&mut t, &mut f).unwrap();
        f
    };
    let (z, d, x) = (spectrum(&gone), spectrum(&direct), spectrum(cleaned));
    let mid = d[n / 8..n / 3].iter().map(|d| d.norm_sqr()).sum::<f64>() / (n / 3 - n / 8) as f64;
    let mut y: Vec<C> = (0..z.len())
        .map(|k| {
            let late = Complex::from_polar(1.0, std::f64::consts::TAU * (k * LEAD % n) as f64 / n as f64);
            x[k] * z[k] * late * d[k].conj() / (d[k].norm_sqr() + 1e-4 * mid) / n as f64
        })
        .collect();
    y[0].im = 0.0;
    y[n / 2].im = 0.0;
    let mut t = inv.make_output_vec();
    inv.process(&mut y, &mut t).unwrap();
    cleaned.iter().zip(&t).map(|(a, b)| a + b).collect()
}

#[test]
fn a_take_in_the_ideal_room() {
    ideal_table(1..2, 25.0, 25.0);
}

#[test]
fn a_take_in_the_ideal_room_at_length() {
    if slow() {
        ideal_table(2..4, 60.0, 30.0);
    }
}

/// Clean pauses teach as well as room tone does, which checks the room here. With breaths in them they
/// teach the filter to let noise through, and to take from the voice: why nothing learns from them.
#[test]
fn pauses_would_teach_if_nobody_breathed() {
    let room = ideal();
    let print = print(room);
    let quiet = Conditions { over: 35.0, ..Conditions::ideal() };
    let most = reach(room, &quiet, Some(5.0), &ALL);
    let fresh = room.tone(30.0, quiet, 21).noise();
    let taught = |c: Conditions| {
        let take = room.take(40.0, c, 1);
        let (stft, when) = (stft(), phrases(&take.speaking));
        let mut l = learn(&take.mics(), &take, &print);
        l.noise = Covariance::span(8, l.noise.bins());
        Listen::new(&stft, 8).push(&take.mics(), |t, f| {
            if when.resting(stft.start(t), stft.frame(), 1400) {
                l.noise.add(f);
            }
        });
        let f = l.filter(&Settings::default());
        over_in(&fresh[0], &f.clean(&fresh))
    };
    let clean = taught(quiet);
    (1..4).for_each(|i| near(clean[i], most[i], 2.0, "learned from clean pauses"));
    let breathed = taught(Conditions { breaths: Some(10.0), ..Conditions::ideal() });
    assert!((1..4).all(|i| breathed[i] < clean[i] - 5.0) && breathed[3] < 0.0, "{breathed:?}");
}

/// 500 directions, spread evenly.
fn around() -> impl Iterator<Item = [f64; 3]> {
    (0..500).map(|i| {
        let z = 1.0 - (2.0 * i as f64 + 1.0) / 500.0;
        let (q, a) = ((1.0 - z * z).sqrt(), i as f64 * 2.399963);
        [q * a.cos(), q * a.sin(), z]
    })
}

/// How loud a plane wave from `u` comes out of `g`.
fn wave(g: &[C], mics: &[Mic], u: [f64; 3], hz: f64) -> f64 {
    let heard = g.iter().zip(mics).map(|(g, m)| {
        let ahead: f64 = u.iter().zip(&m.at).map(|(u, x)| u * x).sum();
        g * Complex::from_polar(m.plane(u), std::f64::consts::TAU * hz / field::SOUND * ahead)
    });
    heard.sum::<C>().norm_sqr()
}

/// Noise the room tone never had: on one reference alone, or from any one direction, 3 dB down or more.
/// From exact covariances at the reference's own frequencies; then by a filter learned from 10 s, in
/// each band, as noise comes.
#[test]
fn what_it_never_learned_stays_down() {
    let mics = rig("eight", 0.6);
    for hz in [100.0, 150.0, 200.0, 300.0, 400.0, 500.0] {
        let (r, d) = exact(&mics, hz, 25.0);
        let g: Vec<C> = settle(&r, &d, Some(5.0)).unwrap().weights.iter().map(|w| w.conj()).collect();
        for j in 1..8 {
            let one = db(g[j].norm_sqr() * r[j * 9].re / r[0].re);
            assert!(one < -3.0, "mic {j} alone at {hz} Hz: {one}");
        }
        let worst = db(around().map(|u| wave(&g, &mics, u, hz)).fold(0.0, f64::max));
        assert!(hz > 400.0 || worst < -3.0, "the worst direction at {hz} Hz: {worst}");
    }
    let (room, c, stft) = (ideal(), Conditions::ideal(), stft());
    let f = learn(&room.tone(10.0, c, 11).noise(), &room.take(40.0, c, 1), &print(room))
        .filter(&Settings::default());
    for (lo, hi) in [(100.0, 200.0), (200.0, 300.0), (300.0, 400.0), (400.0, 500.0)] {
        let bins: Vec<(f64, Vec<C>, Vec<C>)> = Settings::default()
            .bins(&stft, RATE)
            .map(|k| (stft.hz(k, RATE), k))
            .filter(|(hz, _)| (lo..hi).contains(hz))
            .map(|(hz, k)| (hz, f.at(k), room.covariance(hz, &c)))
            .collect();
        let before: f64 = bins.iter().map(|(_, _, r)| r[0].re).sum();
        for j in 1..8 {
            let after: f64 = bins.iter().map(|(_, g, r)| g[j].norm_sqr() * r[j * 9].re).sum();
            assert!(db(after / before) < -3.0, "mic {j} alone from {lo}: {}", db(after / before));
        }
        let from = |u| bins.iter().map(|(hz, g, _)| wave(g, room.mics(), u, *hz)).sum::<f64>();
        let worst = db(around().map(from).fold(0.0, f64::max) / bins.len() as f64);
        assert!(lo >= 400.0 || worst < -3.0, "the worst direction from {lo}: {worst}");
    }
}

#[test]
fn a_fan_in_the_room_tone_comes_out() {
    let (room, c) = (ideal(), Conditions { fan: Some(0.0), ..Conditions::ideal() });
    let f = learn(&room.tone(10.0, c, 11).noise(), &room.take(40.0, c, 1), &print(room))
        .filter(&Settings::default());
    // The same noise with the fan and without it: the rest is the fan.
    let [on, off] = [c, Conditions::ideal()].map(|c| room.tone(30.0, c, 21).room);
    let fan: Vec<Vec<f64>> = on.iter().zip(&off).map(|(a, b)| less(a, b)).collect();
    let cut = over_in(&fan[0], &f.clean(&fan))[1];
    assert!(cut > 12.0, "{cut}");
}

/// The witness: breaths don't move it, and noise that changed after the room tone is said to have, and
/// where.
#[test]
fn the_pauses_bear_witness() {
    let (room, c) = (ideal(), Conditions { breath_part: 0.15, ..Conditions::ideal() });
    let tone = room.tone(10.0, c, 13).noise();
    let print = print(room);
    let verdict = |c: Conditions, secs: f64| {
        let take = room.take(secs, c, 3);
        witness(&learn(&tone, &take, &print).filter(&Settings::default()), &tone, &take).verdict().unwrap()
    };
    let v = verdict(Conditions { breaths: Some(20.0), ..c }, 75.0);
    assert!(v.seconds > 5.0 && v.changed().is_empty(), "{v:?}");
    // It says which frames those are, and they aren't all of them: there's a breath in every pause.
    assert_eq!(v.frames.len() as f64 * 0.032, v.seconds);
    assert!(v.frames.is_sorted() && v.frames.last() > Some(&v.frames.len()), "{:?}", v.frames);
    let v = verdict(Conditions { fan: Some(5.0), ..c }, 30.0);
    assert!(v.changed().contains(&witness::HEARD) && v.changed().contains(&(300.0, 500.0)), "{v:?}");
    assert!(Witness::new(&stft(), RATE, &BANDS).verdict().is_none());
}

#[test]
fn the_pauses_bear_witness_at_length() {
    if !slow() {
        return;
    }
    for (room, c) in [(ideal(), Conditions::ideal()), (hard(), Conditions::hard())] {
        let print = print(room);
        let tone = room.tone(10.0, c, 13).noise();
        let verdict = |c: Conditions, secs: f64| {
            let take = room.take(secs, c, 3);
            witness(&learn(&tone, &take, &print).filter(&Settings::default()), &tone, &take).verdict()
        };
        // Breaths in the last three tenths of each pause.
        let c = Conditions { breath_part: 0.3, ..c };
        let plain = verdict(c, 150.0).unwrap();
        assert!(plain.seconds > 5.0 && plain.changed().is_empty(), "{plain:?}");
        for breaths in [10.0, 20.0] {
            let v = verdict(Conditions { breaths: Some(breaths), ..c }, 150.0).unwrap();
            assert!(v.seconds > 5.0 && v.changed().is_empty(), "{v:?}");
            for (a, b) in v.cuts.iter().zip(&plain.cuts) {
                // So little is left under 100 Hz that it's less sure there.
                let by = if a.band.0 < 100.0 { 2.0 } else { 1.0 };
                near(a.seen, b.seen, by, &format!("the cut it saw in {:?}", a.band));
            }
            // Half of each leaves too little to go by: it says so, and nothing false.
            let half = Conditions { breaths: Some(breaths), breath_part: 0.5, ..c };
            assert!(verdict(half, 90.0).is_none_or(|v| v.seconds < 5.0 && v.changed().is_empty()));
        }
        let fan = verdict(Conditions { fan: Some(0.0), ..c }, 90.0).unwrap();
        assert!(fan.changed().contains(&witness::HEARD), "{fan:?}");
        let louder = verdict(Conditions { fan: Some(5.0), ..c }, 90.0).unwrap().changed();
        assert!(louder.contains(&(50.0, 100.0)) && louder.contains(&(300.0, 500.0)), "{louder:?}");
    }
    let wall = Conditions { wall: 8.0, ..Conditions::hard() };
    let room = hard();
    let tone = room.tone(10.0, Conditions::hard(), 13).noise();
    let take = room.take(60.0, wall, 3);
    let f = learn(&tone, &take, &print(room)).filter(&Settings::default());
    assert_eq!(witness(&f, &tone, &take).verdict().unwrap().changed().len(), 5);
}

/// A filter to try things on, and something to put through it: noise, loud and unrelated at every mic.
fn one() -> (Filter, Vec<Vec<f64>>) {
    static F: OnceLock<Filter> = OnceLock::new();
    let f = F.get_or_init(|| {
        let (room, c) = (hard(), Conditions::hard());
        learn(&room.tone(10.0, c, 11).noise(), &room.take(20.0, c, 1), &print(room))
            .filter(&Settings::default())
    });
    (f.clone(), (0..8).map(|j| analyze_testkit::signal::noise(20_000, 1.0, j)).collect())
}

pub(super) fn loud(x: &[f64]) -> f64 {
    x.iter().map(|v| v * v).sum()
}

#[test]
fn it_is_one_fixed_filter() {
    let (f, a) = one();
    let b: Vec<Vec<f64>> = (0..8).map(|j| analyze_testkit::signal::noise(20_000, 1.0, 50 + j)).collect();
    let (ya, yb) = (f.clean(&a), f.clean(&b));
    let both: Vec<f64> = ya.iter().zip(&yb).map(|(a, b)| a + b).collect();
    let off = db(loud(&less(&f.clean(&plus(&a, &b)), &both)) / loud(&both));
    assert!(off < -100.0, "of two together: {off}");
    // Later in, later out: by a number of samples that has nothing to do with its blocks.
    let late: Vec<Vec<f64>> = a.iter().map(|x| [vec![0.0; 777], x.clone()].concat()).collect();
    let y = f.clean(&late);
    let off = db(loud(&less(&y[777..], &ya)) / loud(&ya));
    assert!(off < -100.0, "later: {off}");
    assert_eq!(y.len(), 20_777);
    // A piece at a time, the same bits.
    for piece in [1, 999, 4096] {
        let (mut run, mut out) = (f.run(), vec![]);
        for from in (0..20_000).step_by(piece) {
            run.push(&a.iter().map(|x| &x[from..(from + piece).min(20_000)]).collect::<Vec<_>>(), &mut out);
        }
        run.finish(&mut out);
        assert!(out == ya, "pieces of {piece}");
    }
    let mut none = vec![];
    f.run().finish(&mut none);
    assert!(none.is_empty());
    // What it does is what its taps do, and what its bins say.
    let taps = f.taps();
    let direct: f64 = (0..8).map(|j| (0..512).map(|i| taps[j][i] * a[j][5000 + 256 - i]).sum::<f64>()).sum();
    near(ya[5000], a[0][5000] + direct, 1e-12, "a sample by hand");
    for k in [3, 4, 20, 64, 65, 100] {
        for (j, want) in f.at(k).iter().enumerate() {
            let turn =
                |i: usize| Complex::from_polar(1.0, -std::f64::consts::TAU * (k * (i + 256)) as f64 / 512.0);
            let got: C = taps[j].iter().enumerate().map(|(i, t)| turn(i) * *t).sum();
            let got = got + if j == 0 { 1.0 } else { 0.0 };
            assert!((got - want).norm() < 1e-12, "mic {j}, bin {k}");
        }
    }
}

#[test]
fn none_of_it_is_the_anchor() {
    let (mut f, x) = one();
    let bits = |x: &[f64]| x.iter().map(|v| v.to_bits()).collect::<Vec<_>>();
    assert_eq!(bits(&f.share(0.0).clean(&x)), bits(&x[0]));
    // Half of it is between the two, band by band: no notch.
    let room = hard();
    let fresh = room.tone(20.0, Conditions::hard(), 21).noise();
    let [half, all] = [0.5, 1.0].map(|s| over_in(&f.share(s).clean(&fresh), &fresh[0]));
    assert!(half.iter().zip(&all).all(|(h, a)| *h < 0.0 && h > a), "{half:?} {all:?}");
    f.pass(200.0, 300.0);
    let some = over_in(&f.clean(&fresh), &fresh[0]);
    assert!(some[2] > -1.0 && (some[3] - all[3]).abs() < 1.0 && f.reach(200.0, 300.0).is_none(), "{some:?}");
    f.pass(0.0, 1000.0);
    assert_eq!(bits(&f.clean(&x)), bits(&x[0]));
}

/// From 40 Hz above its top the anchor passes, and under its bottom.
#[test]
fn above_its_top_is_the_anchor() {
    let (f, _) = one();
    let x: Vec<Vec<f64>> = (0..8).map(|j| analyze_testkit::signal::noise(80_000, 1.0, j)).collect();
    let added = less(&f.clean(&x), &x[0]);
    let bands: Vec<(f64, f64)> =
        (0..27).map(|i| (540.0 + 50.0 * i as f64, 590.0 + 50.0 * i as f64)).collect();
    for ((a, b), band) in powers(&added, &bands).iter().zip(powers(&x[0], &bands)).zip(&bands) {
        assert!(db(a / b) < -60.0, "{band:?}: {}", db(a / b));
    }
}

/// Nobody talking, no noise, a dead mic, a clipped one: a number always, and never louder than the anchor
/// by more than 1 dB.
#[test]
fn what_goes_wrong_does_no_harm() {
    let (room, c) = (ideal(), Conditions::ideal());
    let print = print(room);
    let tone = room.tone(10.0, c, 11).noise();
    let take = room.take(20.0, c, 1);
    let x = take.mics();
    let never_louder = |f: &Filter, x: &[Vec<f64>], what: &str| {
        let y = f.clean(x);
        assert!(y.iter().all(|v| v.is_finite()), "{what}");
        for (i, over) in over_in(&y, &x[0]).iter().enumerate() {
            assert!(*over < 1.0, "{what}, band {i}: {over}");
        }
        let all = db(loud(&y) / loud(&x[0]));
        assert!(all < 1.0, "{what}: {all}");
    };
    let set = Settings::default();
    let with = |tone: &[Vec<f64>], take: &Take, print: Option<&Print>| {
        let l = learn(tone, take, &self::print(room));
        Filter::learn(&l.noise, Some(&l.phrases), print, &stft(), RATE, &set)
    };
    let l = learn(&tone, &take, &print);
    // Phrases said to be there that aren't.
    let nobody = Take { speaking: take.speaking.clone(), ..room.tone(20.0, c, 31) };
    for p in [None, Some(&l.print)] {
        never_louder(&with(&tone, &nobody, p), &nobody.mics(), "nobody talking");
        let f = with(&tone, &nobody, p);
        assert!(f.bins().iter().all(|b| b.over.is_none_or(|o| o < voice::PRINT_UNDER)), "and it's said");
    }
    let nothing = vec![vec![0.0; 40_000]; 8];
    let none = with(&nothing, &take, Some(&l.print));
    assert!(none.bins().iter().all(|b| b.settled.is_none()));
    assert!(none.clean(&x) == x[0], "no room tone");
    let alone = Filter::learn(&l.noise, None, None, &stft(), RATE, &set);
    assert!(alone.clean(&x) == x[0], "nothing to hold still");
    // Dead in both, in the take alone, in the room tone alone; the anchor too.
    let hush = |x: &[Vec<f64>], j: usize| {
        let mut x = x.to_vec();
        x[j].fill(0.0);
        x
    };
    let dead = |t: &Take, j: usize| {
        let mut t = t.clone();
        for part in [&mut t.direct, &mut t.early, &mut t.late, &mut t.breaths, &mut t.room, &mut t.own] {
            part[j].fill(0.0);
        }
        t
    };
    for j in [1, 3, 4] {
        for (tone, take) in
            [(hush(&tone, j), dead(&take, j)), (tone.clone(), dead(&take, j)), (hush(&tone, j), take.clone())]
        {
            let f = with(&tone, &take, Some(&l.print));
            never_louder(&f, &take.mics(), &format!("mic {j} dead"));
            assert!(f.taps()[j].iter().all(|v| *v == 0.0));
            // The rest still work.
            assert!(f.reach(100.0, 200.0).unwrap() > 8.0);
        }
    }
    let gone = dead(&take, 0);
    assert!(with(&tone, &gone, Some(&l.print)).clean(&gone.mics()) == vec![0.0; gone.speaking.len()]);
    // One clipped, a little and then a great deal, right through the take.
    for (j, part) in [(0, 0.5), (0, 0.25), (0, 0.1), (1, 0.1), (3, 0.1)] {
        let mut take = take.clone();
        let top = take.mics()[j].iter().fold(0.0, |a: f64, b| a.max(b.abs())) * part;
        let clipped: Vec<f64> = take.mics()[j].iter().map(|v| v.clamp(-top, top)).collect();
        for part in [&mut take.early, &mut take.late, &mut take.breaths, &mut take.room, &mut take.own] {
            part[j].fill(0.0);
        }
        take.direct[j] = clipped;
        let f = with(&tone, &take, Some(&l.print));
        never_louder(&f, &take.mics(), &format!("mic {j} clipped at {part}"));
        // It's the print that no longer fits, and it says so. Sound, it always does.
        assert!(j != 0 || part > 0.3 || f.bins().iter().any(|b| b.misfit));
    }
    assert!(l.filter(&set).bins().iter().all(|b| !b.misfit));
    // A print of some other setup: two of its cables swapped.
    let mut other = print.clone();
    other.swap(0, 3);
    let wrong = Print::new(&other, &stft(), RATE, l.noise.bins());
    for pitch in [160.0, 220.0] {
        let take = room.take(20.0, Conditions { pitch, ..c }, 1);
        never_louder(&with(&tone, &take, Some(&wrong)), &take.mics(), "another's print");
    }
}

/// `x` from about 150 to 450 Hz, as `hard_room.py` has it.
fn middling(x: &[f64]) -> Vec<f64> {
    let mut p = realfft::RealFftPlanner::<f64>::new();
    let (fwd, inv) = (p.plan_fft_forward(x.len()), p.plan_fft_inverse(x.len()));
    let mut f = fwd.make_output_vec();
    fwd.process(&mut x.to_vec(), &mut f).unwrap();
    for (k, v) in f.iter_mut().enumerate() {
        *v *= (-((k as f64 * RATE / x.len() as f64 - 300.0) / 140.0).powi(4)).exp() / x.len() as f64;
    }
    let mut t = inv.make_output_vec();
    inv.process(&mut f, &mut t).unwrap();
    t
}

/// How much of the voice comes out more than 10 ms ahead of its direct sound, against that, dB.
fn smear(room: &Room, f: &Filter) -> f64 {
    let h: Vec<Vec<f64>> = room
        .voice()
        .map(|h| {
            let mut x = [vec![0.0; 2000], h.whole()].concat();
            x.resize(8000, 0.0);
            x
        })
        .collect();
    let at = 2000 + field::LEAD + (0.15 / field::SOUND * RATE) as usize;
    let y = middling(&f.clean(&h));
    db(loud(&y[..at - 40]) / loud(&y[at - 40..at + 40]))
}

/// One room with everything wrong at once, three voices, against what's held to in it. Back come the cuts.
fn everything(room: &Room, seed: u64, secs: f64) {
    let c = Conditions::everything();
    let print = print(room);
    let tone = room.tone(10.0, c, seed + 50).noise();
    // The noise after it, the wall up.
    let after = Conditions { wall: 8.0, ..c };
    let fresh = room.tone(30.0, after, seed + 60).noise();
    for pitch in [115.0, 160.0, 220.0] {
        let take = room.take(secs, Conditions { pitch, ..c }, seed + 40);
        let l = learn(&tone, &take, &print);
        let f = l.filter(&Settings::default());
        let cut = over_in(&fresh[0], &f.clean(&fresh));
        let voice = take.voice();
        let whole = over_in(&f.clean(&voice), &voice[0]);
        let stands = over_in(&voice[0], &take.noise()[0]);
        let what = format!("room {seed}, {pitch} Hz: cut {cut:.1?}, voice {whole:.2?}");
        println!("{what}, smear {:.1}", smear(room, &f));
        assert!(cut[1] > 10.0 && cut[2] > 5.0 && cut[3] > 4.0, "{what}");
        assert!((0..4).all(|i| stands[i] < 0.0 || whole[i].abs() < 1.5), "{what}, over by {stands:.0?}");
        assert!(smear(room, &f) < -25.0, "{what}, smear {}", smear(room, &f));
    }
}

#[test]
fn everything_wrong_at_once() {
    everything(hard(), 1, 20.0);
}

/// The hard room's plain case over sixteen rooms, against `hard_room.py`'s own sixteen.
#[test]
fn sixteen_hard_rooms() {
    if !slow() {
        return;
    }
    let c = Conditions::hard();
    let mut mean = [0.0; 4];
    for seed in 1..17 {
        let room = Room::new(Setup::hard(SMALL, 0.5, 4000, seed));
        let l = learn(&room.tone(10.0, c, seed + 50).noise(), &room.take(30.0, c, seed + 40), &print(&room));
        let fresh = room.tone(30.0, c, seed + 60).noise();
        let cut = over_in(&fresh[0], &l.filter(&Settings::default()).clean(&fresh));
        println!("room {seed}: {cut:.1?}");
        (0..4).for_each(|i| mean[i] += cut[i] / 16.0);
    }
    println!("mean {mean:.1?}");
    for (got, want) in mean[1..].iter().zip([17.0, 8.9, 7.7]) {
        near(*got, want, 2.0, "the mean of sixteen");
    }
}

#[test]
fn everything_wrong_in_six_rooms() {
    if slow() {
        for seed in 1..4 {
            everything(&Room::new(Setup::hard(SMALL, 0.5, 4000, seed)), seed, 30.0);
            everything(&Room::new(Setup::hard(field::room::LARGE, 0.6, 4000, seed)), seed, 30.0);
        }
    }
}

/// The rates it'll be used at, 44.1 kHz's odd frame among them: the same room, the same cut, what it
/// foretells, and nothing added above.
#[test]
fn at_the_rates_recorded_at() {
    if !slow() {
        return;
    }
    let c = Conditions::hard();
    let mut first: Option<Vec<f64>> = None;
    for rate in [4000, 44_100, 48_000, 96_000] {
        let (room, hz) = (Room::new(Setup::hard(SMALL, 0.5, rate, 1)), rate as f64);
        let stft = Stft::seconds(0.128, 0.032, hz);
        let set = Settings::default();
        let bins = set.bins(&stft, hz);
        let take = room.take(15.0, c, 1);
        let when = phrases(&take.speaking);
        let noise = measured(&stft, &room.tone(10.0, c, 2).noise(), Covariance::span(8, bins.clone()));
        let mut said = Covariance::span(8, bins.clone());
        Listen::new(&stft, 8).push(&take.mics(), |t, f| {
            if when.speaking(stft.start(t), stft.frame()) {
                said.add(f);
            }
        });
        let sweeps: Vec<Vec<f64>> = room.responses(beside(&room)).iter().map(|h| h.whole()).collect();
        let print = Print::new(&sweeps, &stft, hz, bins);
        let f = Filter::learn(&noise, Some(&said), Some(&print), &stft, hz, &set);
        let fresh = room.tone(10.0, c, 3).noise();
        let y = f.clean(&fresh);
        assert_eq!(y.len(), fresh[0].len());
        let bands = [BANDS[0], BANDS[1], BANDS[2], BANDS[3], (540.0, 4000f64.min(hz / 2.0))];
        let (before, after) = (powers_at(&fresh[0], &bands, hz), powers_at(&y, &bands, hz));
        let cut: Vec<f64> = (0..4).map(|i| db(before[i] / after[i])).collect();
        println!("{rate}: {cut:.1?}");
        for i in 0..4 {
            let (lo, hi) = BANDS[i];
            near(f.cut(&noise, lo, hi).unwrap(), cut[i], 2.0, &format!("at {rate}, as foretold, {i}"));
            let first = first.get_or_insert(cut.clone())[i];
            near(cut[i], first, if i == 0 { 2.0 } else { 1.0 }, &format!("at {rate}, band {i}"));
        }
        let added = db(powers_at(&less(&y, &fresh[0]), &bands, hz)[4] / before[4]);
        assert!(added < -60.0, "at {rate}, above: {added}");
        let voice = take.voice();
        let (a, b) = (powers_at(&voice[0], &bands, hz), powers_at(&f.clean(&voice), &bands, hz));
        assert!((1..4).all(|i| db(b[i] / a[i]).abs() < 1.5), "at {rate}, the voice");
    }
}

#[test]
fn phrases_know_what_is_in_them() {
    let p = Phrases::new(vec![300..400, 100..200, 150..220, 50..50]);
    assert_eq!(p.ranges(), [100..220, 300..400]);
    assert!(p.speaking(100, 100) && p.speaking(49, 104) && !p.speaking(50, 100) && !p.speaking(-60, 100));
    // Two phrases in one frame are added up.
    assert!(p.speaking(200, 190) && !p.speaking(220, 80));
    assert!(p.resting(0, 100, 50) && !p.resting(1, 100, 50));
    assert!(p.resting(270, 30, 50) && !p.resting(269, 30, 50) && !p.resting(270, 31, 50));
    assert!(p.resting(450, 10_000, 50) && Phrases::default().resting(0, 10, 10));
}
