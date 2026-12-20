//! The room's tail: what's left of the voice after 50 ms, and what's become of the rest.

use super::clean::{loud, phrases, slow};
use super::*;
use crate::tail::{Settings, Source};
use analyze_testkit::field::Take;
use std::sync::Arc;

/// Octaves, by their middles, Hz.
const OCTAVES: [f64; 4] = [500.0, 1000.0, 2000.0, 4000.0];

/// `x` a third of a second at a time.
fn pieces(x: &[Vec<f64>], rate: f64, each: &mut dyn FnMut(&[Vec<f64>])) {
    let piece = (rate / 3.0) as usize;
    for from in (0..x[0].len()).step_by(piece) {
        let to = x[0].len().min(from + piece);
        each(&x.iter().map(|x| x[from..to].to_vec()).collect::<Vec<_>>());
    }
}

/// The noise's filter for a take: no print, as nothing here is under its voice.
fn cancelling(tone: &[Vec<f64>], x: &[Vec<f64>], when: &Phrases, rate: f64) -> Filter {
    let (stft, set) = (Stft::seconds(0.128, 0.032, rate), crate::Settings::default());
    let bins = set.bins(&stft, rate);
    let noise = measured(&stft, tone, Covariance::span(x.len(), bins.clone()));
    let mut said = Covariance::span(x.len(), bins);
    Listen::new(&stft, x.len()).push(x, |t, f| {
        if when.speaking(stft.start(t), stft.frame()) {
            said.add(f);
        }
    });
    Filter::learn(&noise, Some(&said), None, &stft, rate, &set)
}

fn tail_of(x: &[Vec<f64>], tone: &[Vec<f64>], f: &Filter, when: &Phrases, rate: f64) -> Option<Arc<Tail>> {
    let take: Source = &|each| pieces(x, rate, each);
    let tone: Source = &|each| pieces(tone, rate, each);
    Tail::learn(take, tone, f, when, (0.5 * rate) as usize, rate, &Settings::default()).map(Arc::new)
}

/// The brief's line: 6 dB off what comes after 50 ms, and what comes before within 1.
fn held_to(room: &Room, c: Conditions, secs: f64, what: &str) -> (Filter, Filter, Take) {
    let (rate, seed) = (room.setup().rate as f64, room.setup().seed + 40);
    let (take, tone) = (room.take(secs, c, seed), room.tone(10.0, c, seed + 10).noise());
    let (x, when) = (take.mics(), phrases(&take.speaking));
    let f = cancelling(&tone, &x, &when, rate);
    let t = tail_of(&x, &tone, &f, &when, rate).expect("enough to learn from");
    let both = f.with(&t, 1.0);
    let on: Vec<f64> = OCTAVES.into_iter().filter(|hz| *hz < 0.4 * rate).collect();
    let left = room.early_and_late(&take, seed, 0.050, &on, |x| both.clean(x));
    let got: Vec<(f64, f64, f64)> = on.iter().zip(left).map(|(hz, (e, l))| (*hz, e, l)).collect();
    println!("{what}: {got:.2?}");
    for (hz, early, late) in got {
        assert!(early.abs() < 1.0, "{what}, {hz} Hz: {early} before 50 ms");
        assert!(late < -6.0, "{what}, {hz} Hz: {late} after it");
    }
    (f, both, take)
}

/// Everything wrong at once, the talker swaying, at 4 kHz.
#[test]
fn the_tail_goes_and_the_voice_stays() {
    let room = hard();
    let (f, both, take) = held_to(room, Conditions::everything(), 20.0, "4 kHz");
    let x = take.mics();
    // In pieces of any size, the same bits; none of it, the other filter to the bit.
    let all = both.clean(&x);
    let (mut run, mut out) = (both.run(), vec![]);
    let n = x[0].len();
    for from in (0..n).step_by(777) {
        run.push(&x.iter().map(|x| &x[from..(from + 777).min(n)]).collect::<Vec<_>>(), &mut out);
    }
    run.finish(&mut out);
    assert!(out == all);
    let (_, t) = (f.centre(), both.taps());
    assert!(t.iter().all(|h| h.len() == t[0].len() && h.iter().all(|v| v.is_finite())));
    assert!(both.share(0.0).clean(&x) == x[0]);
    // Half a share of both is half of what they add.
    let half = both.share(0.5).clean(&x);
    let off = (0..n).map(|i| (half[i] - 0.5 * (all[i] + x[0][i])).abs()).fold(0.0, f64::max);
    assert!(off < 1e-12, "{off}");
    // Under where it starts, what the cancelling does is left as it was.
    let added: Vec<f64> = all.iter().zip(f.clean(&x)).map(|(a, b)| a - b).collect();
    let mut low = added.clone();
    let cut = dsp_stft::Stft::seconds(0.5, 0.25, 4000.0);
    let (mut a, mut b) = (0.0, 0.0);
    cut.forward().push(&low, |s| a += s[..150].iter().map(|v| v.norm_sqr()).sum::<f64>());
    low.copy_from_slice(&x[0]);
    cut.forward().push(&low, |s| b += s[..150].iter().map(|v| v.norm_sqr()).sum::<f64>());
    assert!(db(a / b) < -50.0, "under 300 Hz: {}", db(a / b));
}

#[test]
fn the_tail_goes_in_any_hard_room() {
    if !slow() {
        return;
    }
    for (size, t60) in [(SMALL, 0.5), (field::room::LARGE, 0.6), (SMALL, 0.8)] {
        for seed in 1..4 {
            let room = Room::new(Setup::hard(size, t60, 16_000, seed));
            // The lowest voice is the hardest: it says the least up high.
            let c = Conditions { pitch: 115.0, ..Conditions::everything() };
            held_to(&room, c, 40.0, &format!("{} m, {t60} s, room {seed}", size[0]));
        }
    }
}

/// What's in a pause teaches it nothing: anything at all there, and it's the same to the bit. Nor is there
/// anything to learn with nobody talking, or too little of it.
#[test]
fn the_pauses_teach_it_nothing() {
    let (room, rate) = (hard(), 4000.0);
    let c = Conditions::hard();
    let take = room.take(20.0, c, 5);
    let (mut x, tone) = (take.mics(), room.tone(10.0, c, 15).noise());
    let all = phrases(&take.speaking);
    let f = cancelling(&tone, &x, &all, rate);
    // A phrase in the middle that nobody says is one: a long pause, with something loud in it.
    let mut said = all.ranges().to_vec();
    let gone = said.remove(3);
    let when = Phrases::new(said);
    let before = tail_of(&x, &tone, &f, &when, rate).unwrap();
    for x in &mut x {
        x[gone.start..gone.end - 2000].iter_mut().for_each(|v| *v *= -20.0);
    }
    assert!(before == tail_of(&x, &tone, &f, &when, rate).unwrap());
    assert!(before != tail_of(&x, &tone, &f, &all, rate).unwrap(), "and it would have");
    let first = all.ranges()[0].start;
    let short = Phrases::new(all.ranges().iter().take(1).map(|_| first..first + 1000).collect());
    assert!(tail_of(&x, &tone, &f, &Phrases::default(), rate).is_none());
    assert!(tail_of(&x, &tone, &f, &short, rate).is_none());
}

/// Dead mics, silence, a room tone with nothing in it: a number always, and no louder.
#[test]
fn a_tail_with_things_wrong() {
    let (room, rate, c) = (hard(), 4000.0, Conditions::hard());
    let take = room.take(15.0, c, 5);
    let (x, tone) = (take.mics(), room.tone(10.0, c, 15).noise());
    let when = phrases(&take.speaking);
    let hush = |x: &[Vec<f64>], gone: &[usize]| {
        let mut x = x.to_vec();
        gone.iter().for_each(|j| x[*j].fill(0.0));
        x
    };
    let all = [0, 1, 2, 3, 4, 5, 6, 7];
    for (what, x, tone) in [
        ("a dead mic", hush(&x, &[2]), hush(&tone, &[2])),
        ("dead in the take", hush(&x, &[2]), tone.clone()),
        ("only the anchor", hush(&x, &all[1..]), hush(&tone, &all[1..])),
        ("a dead anchor", hush(&x, &[0]), tone.clone()),
        ("a silent room tone", x.clone(), hush(&tone, &all)),
        ("nothing", hush(&x, &all), hush(&tone, &all)),
    ] {
        let f = cancelling(&tone, &x, &when, rate);
        let t = tail_of(&x, &tone, &f, &when, rate).unwrap();
        let (was, is) = (f.clean(&x), f.with(&t, 1.0).clean(&x));
        assert!(is.iter().all(|v| v.is_finite()), "{what}");
        assert!(loud(&is) <= 1.1 * loud(&was), "{what}: {} for {}", loud(&is), loud(&was));
    }
}
