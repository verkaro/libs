use super::room::{BED_DB, LARGE, SMALL, TOP};
use super::*;
use crate::db;
use std::sync::OnceLock;

/// Everything under 500 Hz is whole at this rate, and a hard room runs in a moment.
const RATE: u32 = 4000;

/// One hard room for every test that wants one: it takes a few seconds to work out.
fn hard() -> &'static Room {
    static R: OnceLock<Room> = OnceLock::new();
    R.get_or_init(|| Room::new(Setup::hard(SMALL, 0.5, RATE, 1)))
}

fn ideal() -> &'static Room {
    static R: OnceLock<Room> = OnceLock::new();
    R.get_or_init(|| Room::new(Setup::ideal(SMALL, 0.35, RATE, 1)))
}

/// A slow test runs only with `FAMILY_SLOW` set, as CI does.
fn slow() -> bool {
    let on = std::env::var_os("FAMILY_SLOW").is_some();
    if !on {
        eprintln!("skipped: slow, set FAMILY_SLOW=1 to run it");
    }
    on
}

fn rms(x: &[f64]) -> f64 {
    (x.iter().map(|v| v * v).sum::<f64>() / x.len() as f64).sqrt()
}

/// `x`'s mean power from `lo` to `hi` Hz.
fn power(x: &[f64], lo: f64, hi: f64) -> f64 {
    let s = crate::measure::spectrum(x);
    let step = RATE as f64 / x.len() as f64;
    s[(lo / step).ceil() as usize..(hi / step) as usize].iter().map(|a| a * a / 2.0).sum()
}

fn ratio_db(a: f64, b: f64) -> f64 {
    10.0 * (a / b).log10()
}

/// The largest in `x`, dB against the largest in `y`.
fn under(x: &[f64], y: &[f64]) -> f64 {
    db(crate::measure::peak(x).max(1e-300) / crate::measure::peak(y))
}

/// The coherence of mics `i` and `j`, signed, from a covariance.
fn coherence(r: &[Complex<f64>], i: usize, j: usize) -> f64 {
    let n = r.len().isqrt();
    r[i * n + j].re / (r[i * n + i].re * r[j * n + j].re).sqrt()
}

// The closed forms.

#[test]
fn two_omnis_share_what_the_formula_says() {
    let two = [0.0, 0.3].map(|x| Mic::new([x, 0.0, 0.0], [1.0, 0.0, 0.0], 1.0));
    for (hz, want) in [(50.0, 0.9875), (100.0, 0.9504), (200.0, 0.8105), (400.0, 0.3683)] {
        let got = coherence(&covariance(&two, hz), 0, 1);
        assert!((got - want).abs() < 1e-4, "{hz} Hz: {got} for {want}");
    }
}

/// The reference sums 20,000 plane waves; here it's spherical Bessel functions. Neither was made
/// from the other.
#[test]
fn covariances_and_the_mouth_match_the_outside_reference() {
    let rig = rig([0.0; 3], 0.6);
    let mut seen = 0;
    for line in include_str!("../../testdata/field_reference.txt").lines().filter(|l| !l.starts_with('#')) {
        let mut w = line.split(' ');
        let kind = w.next().unwrap();
        let v: Vec<f64> = w.map(|x| x.parse().unwrap()).collect();
        let (got, want) = if kind == "R" {
            (covariance(&rig, v[0])[v[1] as usize * 8 + v[2] as usize], Complex::new(v[3], v[4]))
        } else {
            let d = |i: usize| direct(&rig[i], [0.0; 3], v[0]);
            (d(v[1] as usize) / d(0), Complex::new(v[2], v[3]))
        };
        assert!((got - want).norm() < 1e-3, "{line}: {got}");
        seen += 1;
    }
    assert_eq!(seen, 5 * (36 + 8));
}

#[test]
fn hiss_goes_on_each_mics_own_share() {
    let rig = rig([0.0; 3], 0.6);
    let (r, h) = (covariance(&rig, 100.0), with_hiss(covariance(&rig, 100.0), 20.0));
    for i in 0..8 {
        for j in 0..8 {
            let want = if i == j { r[i * 8 + j] * 1.01 } else { r[i * 8 + j] };
            assert!((h[i * 8 + j] - want).norm() < 1e-15);
        }
    }
}

// The responses.

/// The direct sound laid down in time, against the closed form: a place between two frames, and
/// the bass a directional mic gains up close.
#[test]
fn the_direct_sound_is_the_closed_forms() {
    for rate in [4000, 44_100, 48_000, 96_000] {
        let s = Setup { rate, ..Setup::ideal(SMALL, 0.35, RATE, 1) };
        let low = dsp_biquad::Biquad::highpass(response::LOW, std::f64::consts::FRAC_1_SQRT_2, rate as f64);
        for (j, mic) in s.mics.iter().enumerate().filter(|(j, _)| *j != 4) {
            let h = response::images(s.size, 0.8, s.mouth, mic, 0.0, 0.02, rate).direct;
            for hz in [50.0, 120.0, 250.0, 500.0] {
                let got = at_hz(&h, hz, rate).norm() / low.gain(hz, rate as f64).powi(2);
                let want = direct(mic, s.mouth, hz);
                assert!((got / want.norm() - 1.0).abs() < 2e-3, "{rate} {j} {hz}: {got} for {want}");
                // Against mic 0's the filter's phase is gone too.
                let h0 = response::images(s.size, 0.8, s.mouth, &s.mics[0], 0.0, 0.02, rate).direct;
                let got = at_hz(&h, hz, rate) / at_hz(&h0, hz, rate);
                let want = want / direct(&s.mics[0], s.mouth, hz);
                assert!((got - want).norm() < 4e-3 * want.norm(), "{rate} {j} {hz}: {got} for {want}");
            }
        }
    }
}

/// Nothing ahead of the direct sound, not even rounding; and nothing left after four T₆₀s, wherever
/// the response is cut. Nothing wraps round.
#[test]
fn nothing_comes_early_and_nothing_stays() {
    for room in [ideal(), hard()] {
        let t60 = room.setup().t60;
        for (mic, h) in room.mics().iter().zip(room.voice()) {
            let r = length(less(room.setup().mouth, mic.at));
            let arrives = (r / SOUND * RATE as f64) as usize + LEAD;
            let whole = h.whole();
            assert!(whole[..arrives + 1 - LEAD].iter().all(|v| *v == 0.0), "{mic:?}");
            let after = whole.get((4.0 * t60 * RATE as f64) as usize..).unwrap_or(&[]);
            assert!(after.iter().all(|v| v.abs() < 1e-5 * crate::measure::peak(&whole)));
            // It's silent where it ends, so the end is no step.
            assert!(
                under(&whole[whole.len() - 8..], &whole) < -100.0,
                "{}",
                under(&whole[whole.len() - 8..], &whole)
            );
        }
    }
}

/// The same of a take: the talker stops, and four T₆₀s on the voice is 100 dB down and stays there;
/// before the first phrase there was none.
#[test]
fn the_pauses_hear_no_voice() {
    for room in [ideal(), hard()] {
        let mut live = room.live(Conditions::ideal(), 3);
        live.talk(true);
        let said = live.read(4 * RATE as usize);
        live.talk(false);
        live.read((4.0 * room.setup().t60 * RATE as f64) as usize + RATE as usize / 6);
        let after = live.read(3 * RATE as usize);
        for j in 0..8 {
            let voice = &said.voice()[j];
            assert!(under(&after.voice()[j], voice) < -100.0);
            let first = said.speaking.iter().position(|s| *s).unwrap();
            assert!(first >= 3 * RATE as usize / 2 && under(&voice[..first], voice) < -100.0);
        }
    }
}

/// A room dies at the rate it's given: Schroeder's curve, −5 to −25 dB.
#[test]
fn a_room_dies_at_its_rate() {
    for (room, slack) in [(ideal(), 0.2), (hard(), 0.3)] {
        let h = room.voice().nth(3).unwrap().whole();
        let mut left: Vec<f64> = h
            .iter()
            .rev()
            .scan(0.0, |s, v| {
                *s += v * v;
                Some(*s)
            })
            .collect();
        left.reverse();
        // From 60 ms, when the direct sound is gone.
        let from = LEAD + (0.06 * RATE as f64) as usize;
        let at = |down: f64| {
            left[from..].iter().position(|v| ratio_db(*v, left[from]) < down).unwrap() as f64 / RATE as f64
        };
        let t60 = 3.0 * (at(-25.0) - at(-5.0));
        let want = room.setup().t60;
        assert!((t60 / want - 1.0).abs() < slack, "{t60} for {want}");
    }
}

/// A hard room has its modes. The lowest, along its longest side, is c/2L: 57 Hz at 3 m. Between two
/// opposite walls it stands out, and in the middle of the room there's nothing of it.
#[test]
fn a_hard_room_has_modes() {
    let [x, y, z] = SMALL;
    let omni = |at: Point| Mic::new(at, [0.0, 1.0, 0.0], 1.0);
    let back = response::reflection(SMALL, 0.8);
    let heard = |at: Point, hz: f64| {
        let h = response::images(SMALL, back, [x / 2.0, 0.05, z / 2.0], &omni(at), 0.0, 0.8, RATE);
        at_hz(&h.whole(), hz, RATE).norm()
    };
    let mode = SOUND / (2.0 * y);
    let wall = heard([x / 2.0, y - 0.05, z / 2.0], mode);
    assert!(wall > 2.5 * heard([x / 2.0, y / 2.0, z / 2.0], mode));
    assert!(wall > 2.0 * heard([x / 2.0, y - 0.05, z / 2.0], 1.5 * mode));
}

// The room tone.

/// The ideal room's tone, made of 288 plane waves, has the covariance the closed form gives, 50 to
/// 500 Hz, for all eight mics: so has what comes out of it.
#[test]
fn the_ideal_tone_is_from_everywhere() {
    let room = ideal();
    let c = Conditions { hiss: 300.0, ..Conditions::ideal() };
    for hz in [50.0, 100.0, 200.0, 400.0, 500.0] {
        let (got, want) = (room.covariance(hz, &c), covariance(room.mics(), hz));
        // Mic 3 is the omni.
        let scale = want[3 * 8 + 3].re / got[3 * 8 + 3].re;
        for (k, (g, w)) in got.iter().zip(&want).enumerate() {
            assert!((g * scale - w).norm() < 1e-3, "{hz} Hz, {} and {}: {} for {w}", k / 8, k % 8, g * scale);
        }
    }
    let two = [0.0, 0.3].map(|x| Mic::new([1.0 + x, 1.2, 1.2], [1.0, 0.0, 0.0], 1.0));
    let room = Room::new(Setup { mics: two.to_vec(), ..room.setup().clone() });
    for (hz, want) in [(50.0, 0.9875), (100.0, 0.9504), (200.0, 0.8105), (400.0, 0.3683)] {
        let got = coherence(&room.covariance(hz, &c), 0, 1);
        assert!((got - want).abs() < 2e-3, "{hz} Hz: {got} for {want}");
    }
}

/// What a room says its noise is, it is: a minute and a half of it measured in one-second windows, 1 Hz
/// fine where a hard room's modes are 4 Hz wide, over 20 Hz about each frequency: every mic's power,
/// and what it shares with the anchor, hiss and rumble and all. Over eight seeds nothing leant either way;
/// the widest scattered by 0.24 dB (the figure-8 at 80 Hz), so it's held to 0.8.
#[test]
fn the_tone_has_the_covariance_its_room_says() {
    if !slow() {
        return;
    }
    const N: usize = RATE as usize;
    let changed = Conditions { wall: 8.0, ..Conditions::hard() };
    for (room, c) in [(ideal(), Conditions::ideal()), (hard(), changed)] {
        let tone = room.tone(90.0, c, 5).noise();
        // Its ends fade: a Hann window, whose power is 3/8.
        let window: Vec<f64> =
            (0..N).map(|k| 0.5 - 0.5 * (std::f64::consts::TAU * k as f64 / N as f64).cos()).collect();
        let starts: Vec<usize> = (0..=tone[0].len() - N).step_by(N / 2).collect();
        // A second of it has a bin every hertz.
        let fft = realfft::RealFftPlanner::<f64>::new().plan_fft_forward(N);
        let spectrum = |x: &[f64]| {
            let mut x: Vec<f64> = x.iter().zip(&window).map(|(x, w)| x * w).collect();
            let mut out = fft.make_output_vec();
            fft.process(&mut x, &mut out).unwrap();
            out
        };
        let spectra: Vec<Vec<Vec<Complex<f64>>>> =
            starts.iter().map(|at| tone.iter().map(|x| spectrum(&x[*at..at + N])).collect()).collect();
        for mid in [80usize, 160, 320] {
            let (mut got, mut want) = (vec![Complex::new(0.0, 0.0); 8], vec![Complex::new(0.0, 0.0); 8]);
            let (mut got_own, mut want_own) = ([0.0; 8], [0.0; 8]);
            for hz in mid - 10..=mid + 10 {
                let r = room.covariance(hz as f64, &c);
                for j in 0..8 {
                    want[j] += r[j];
                    want_own[j] += r[j * 8 + j].re;
                }
            }
            for spectra in &spectra {
                for j in 0..8 {
                    for hz in mid - 10..=mid + 10 {
                        got[j] += spectra[0][hz] * spectra[j][hz].conj();
                        got_own[j] += spectra[j][hz].norm_sqr();
                    }
                }
            }
            // A power a hertz counts both sides of zero.
            let scale = 2.0 / (0.375 * N as f64 * RATE as f64) / starts.len() as f64;
            for j in 0..8 {
                let level = ratio_db(got_own[j] * scale, want_own[j]);
                assert!(level.abs() < 0.8, "{mid} Hz, mic {j}: {level} dB");
                let got = got[j] / (got_own[0] * got_own[j]).sqrt();
                let want = want[j] / (want_own[0] * want_own[j]).sqrt();
                assert!((got - want).norm() < 0.08, "{mid} Hz, mic {j}: {got} for {want}");
            }
        }
    }
}

#[test]
fn everything_is_as_loud_as_its_asked_to_be() {
    if !slow() {
        return;
    }
    for room in [ideal(), hard()] {
        let a = |t: &Take| rms(&t.room[0]);
        let quiet = room.tone(15.0, Conditions::ideal(), 2);
        let bed = a(&quiet);
        assert!((db(bed) - BED_DB).abs() < 0.7, "{}", db(bed));
        for j in 0..8 {
            let hiss = db(rms(&quiet.own[j]) / rms(&quiet.room[j]));
            assert!((hiss + 25.0).abs() < 1.0, "mic {j}: {hiss}");
        }
        // A hum as loud again as the room tone, at 60 Hz and its harmonics; a fan 6 dB over it.
        let hum = room.tone(15.0, Conditions { hum: Some(0.0), ..Conditions::ideal() }, 2);
        assert!((db(a(&hum) / bed) - 3.0).abs() < 0.7, "{}", db(a(&hum) / bed));
        let only: Vec<f64> = hum.room[0].iter().zip(&quiet.room[0]).map(|(h, q)| h - q).collect();
        assert!(power(&only, 119.0, 121.0) > 100.0 * power(&only, 149.0, 151.0));
        let fan = room.tone(15.0, Conditions { fan: Some(6.0), ..Conditions::ideal() }, 2);
        let only: Vec<f64> = fan.room[0].iter().zip(&quiet.room[0]).map(|(h, q)| h - q).collect();
        assert!((db(rms(&only) / bed) - 6.0).abs() < 0.7, "{}", db(rms(&only) / bed));
    }
    // The rumble is all bass: 15 dB under the room tone, and gone by 100 Hz.
    let c = Conditions { hiss: 300.0, ..Conditions::hard() };
    let t = hard().tone(60.0, c, 2);
    assert!((db(rms(&t.own[2]) / rms(&t.room[2])) + 15.0).abs() < 1.0);
    assert!(ratio_db(power(&t.own[2], 100.0, 200.0), power(&t.room[2], 100.0, 200.0)) < -40.0);
}

/// `hard_room.py`'s rows 2 and 10 say how far each mic's own noise is under its room tone from 100 to
/// 300 Hz: 28 to 31 dB, and 13 to 16. The walls' sounds are drawn afresh here, so within 2 dB.
#[test]
fn own_noise_stands_where_the_reference_has_it() {
    for (hiss, from, to) in [(25.0, 28.0, 31.0), (10.0, 13.0, 16.0)] {
        let c = Conditions { hiss, ..Conditions::hard() };
        let (mut all, mut own) = ([0.0; 2], [0.0; 2]);
        for hz in (100..300).step_by(5) {
            let r = hard().covariance(hz as f64, &c);
            let bare = hard().covariance(hz as f64, &Conditions { hiss: 400.0, rumble: None, ..c });
            let band = usize::from(hz >= 200);
            all[band] += bare[0].re;
            own[band] += r[0].re - bare[0].re;
        }
        for band in 0..2 {
            let under = ratio_db(all[band], own[band]);
            assert!(under > from - 2.0 && under < to + 2.0, "{hiss}, band {band}: {under}");
        }
    }
}

/// In a hard room the wall's noise goes up and the rest doesn't: what the mics share is no longer
/// what it was, which is what a filter learned before it has to bear.
#[test]
fn noise_can_change_after_the_room_tone() {
    let (c, after) = (Conditions::hard(), Conditions { wall: 8.0, ..Conditions::hard() });
    let (a, b) = (hard().tone(30.0, c, 7), hard().tone(30.0, after, 7));
    let up = db(rms(&b.room[0]) / rms(&a.room[0]));
    assert!(up > 5.0 && up < 8.0, "{up}");
    assert_eq!(a.own, b.own);
    // The same while it runs: what comes after is what it would have been all along, once the old has
    // died away.
    let mut live = hard().live(c, 7);
    let first = live.read(8 * RATE as usize);
    assert_eq!(first.room[0][..], a.room[0][..8 * RATE as usize]);
    live.set(after);
    live.read(RATE as usize);
    let then = live.read(8 * RATE as usize);
    let same = &b.room[0][9 * RATE as usize..17 * RATE as usize];
    assert!(crate::measure::null(&then.room[0], same) < 1e-12);
}

// The voice.

/// A take of each voice: what it's made of adds up to it; its pitch is where it was put; and it
/// stands as far over the room tone as was asked.
#[test]
fn voices_stand_where_theyre_put() {
    for room in [ideal(), hard()] {
        for pitch in [115.0, 160.0, 220.0] {
            let t = room.take(20.0, Conditions { pitch, ..Conditions::ideal() }, 11);
            let voice = &t.voice()[0];
            let over = ratio_db(power(voice, 50.0, 300.0), power(&t.room[0], 50.0, 300.0));
            assert!((over - 25.0).abs() < 2.0, "{pitch}: {over}");
            // It wanders by 17% each way: nothing under that, and plenty in it.
            let on = power(voice, 0.83 * pitch, 1.2 * pitch);
            assert!(ratio_db(power(voice, 10.0, 0.75 * pitch), on) < -35.0, "{pitch}");
            assert!(ratio_db(on, power(voice, 1.25 * pitch, 1.6 * pitch)) > 25.0, "{pitch}");
            let low = ratio_db(power(voice, 50.0, 80.0), power(&t.room[0], 50.0, 80.0));
            assert!(low < -10.0, "{pitch}: {low}");
            let spoken = t.speaking.iter().filter(|s| **s).count() as f64 / t.speaking.len() as f64;
            assert!((0.6..0.8).contains(&spoken), "{spoken}");
        }
    }
}

/// Everything at once, its parts added by hand in the order listed: the take, to the bit.
#[test]
fn a_takes_parts_add_up_to_it() {
    for room in [ideal(), hard()] {
        let t = room.take(20.0, Conditions { fan: Some(0.0), ..Conditions::everything() }, 4);
        let mics = t.mics();
        for j in 0..8 {
            for k in 0..mics[j].len() {
                let v = t.direct[j][k]
                    + t.early[j][k]
                    + t.late[j][k]
                    + t.breaths[j][k]
                    + t.room[j][k]
                    + t.own[j][k];
                assert_eq!(v.to_bits(), mics[j][k].to_bits());
            }
            for part in [&t.direct, &t.early, &t.late, &t.breaths, &t.room, &t.own] {
                assert!(rms(&part[j]) > 0.0);
            }
        }
    }
}

/// The voice at each mic is the voice through that mic's response, worked out the long way; so one
/// part alone can be put through a filter and mean something.
#[test]
fn the_voice_is_its_responses() {
    for room in [ideal(), hard()] {
        let c = Conditions::ideal();
        let t = room.take(3.0, c, 9);
        // An omni in nothing at all hears the talker; here the anchor's direct sound gives them back.
        let said = {
            let mut bare = room.live(c, 9);
            bare.dry()
        };
        for (j, h) in room.voice().enumerate() {
            for (part, ir) in [(&t.direct, &h.direct), (&t.early, &h.early), (&t.late, &h.late)] {
                for k in (6000..12_000).step_by(499) {
                    let want: f64 = ir.iter().enumerate().map(|(i, g)| g * said[k - i]).sum();
                    assert!((part[j][k] - want).abs() < 1e-12, "mic {j} at {k}: {} for {want}", part[j][k]);
                }
            }
        }
    }
}

/// A breath in every pause and in no phrase, as loud as asked while it lasts; half a pause of it
/// leaves the other half quiet.
#[test]
fn breaths_are_in_the_pauses() {
    if !slow() {
        return;
    }
    let c = Conditions { breaths: Some(10.0), ..Conditions::ideal() };
    let t = hard().take(40.0, c, 6);
    let pauses = |part: f64| {
        let t = hard().take(40.0, Conditions { breath_part: part, ..c }, 6);
        let loud = t.breaths[0].chunks(40).filter(|x| rms(x) > 0.2 * rms(&t.room[0])).count();
        loud as f64 * 40.0 / t.speaking.iter().filter(|s| !**s).count() as f64
    };
    let (whole, half) = (pauses(1.0), pauses(0.5));
    assert!(whole > 0.8 && (half / whole - 0.5).abs() < 0.15, "{whole} {half}");
    // From the middle of the first pause, 1.5 s long.
    let (from, to) = (RATE as usize / 5, 13 * RATE as usize / 10);
    let level: f64 = (0..20)
        .map(|seed| {
            let t = hard().take(1.5, c, seed);
            power(&t.breaths[0][from..to], 50.0, 500.0) / power(&t.room[0][from..to], 50.0, 500.0)
        })
        .sum::<f64>()
        / 20.0;
    assert!((ratio_db(level, 1.0) - 10.0).abs() < 1.5, "{}", ratio_db(level, 1.0));
    let deep = t.speaking.windows(4000).position(|w| w.iter().all(|s| *s)).unwrap();
    assert!(under(&t.breaths[0][deep + 3500..deep + 4000], &t.breaths[0]) < -40.0);
}

/// A talker who sways isn't where they were: the mics' shares of them move about.
#[test]
fn a_talker_sways() {
    let still = hard().take(30.0, Conditions::hard(), 8);
    let sways = hard().take(30.0, Conditions { sway: true, ..Conditions::hard() }, 8);
    assert_eq!(still.speaking, sways.speaking);
    assert_eq!(still.room, sways.room);
    let moved = |t: &Take| {
        let (a, b) = (&t.direct[0], &t.direct[3]);
        let shares: Vec<f64> = (0..a.len() / 2000)
            .map(|s| s * 2000..(s + 1) * 2000)
            .filter(|s| t.speaking[s.clone()].iter().all(|x| *x))
            .map(|s| db(rms(&a[s.clone()]) / rms(&b[s])))
            .collect();
        shares.iter().fold(f64::MIN, |m, v| m.max(*v)) - shares.iter().fold(f64::MAX, |m, v| m.min(*v))
    };
    assert!(
        moved(&sways) > 1.5 * moved(&still) && moved(&sways) > 0.5,
        "{} {}",
        moved(&still),
        moved(&sways)
    );
}

// Running.

#[test]
fn any_size_of_piece_gives_the_same_bits() {
    let room = hard();
    let c = Conditions::everything();
    let whole = room.take(5.0, c, 12);
    for size in [1usize, 77, 4096] {
        let mut live = room.live(c, 12);
        live.talk(true);
        let mut at = 0;
        let until = if size == 1 { 600 } else { whole.speaking.len() };
        while at < until {
            let n = size.min(until - at);
            let piece = live.read(n);
            for (p, w) in
                [(&piece.direct, &whole.direct), (&piece.room, &whole.room), (&piece.own, &whole.own)]
            {
                for j in 0..8 {
                    assert_eq!(p[j], w[j][at..at + n]);
                }
            }
            assert_eq!(piece.speaking, whole.speaking[at..at + n]);
            at += n;
        }
    }
    // And a room made again is the same room.
    let again = Room::new(ideal().setup().clone());
    assert_eq!(again.take(2.0, c, 12), ideal().take(2.0, c, 12));
}

/// A mic moved while the room runs: no click, the others not touched, and from when the move has
/// passed through, exactly what the room with the mic there all along would have given.
#[test]
fn a_mic_moves_while_it_runs() {
    let c = Conditions::hard();
    let to = Mic { at: plus(hard().mics()[1].at, [0.12, 0.05, 0.0]), ..hard().mics()[1] };
    let there = hard().moved(1, to);
    assert_ne!(there.covariance(100.0, &c)[1], hard().covariance(100.0, &c)[1]);
    let (stayed, moved) = (hard().take(6.0, c, 13), there.take(6.0, c, 13));
    let mut live = hard().live(c, 13);
    live.talk(true);
    let mut got = live.read(2 * RATE as usize).mics();
    live.put(1, &hard().hear(&to));
    for (g, x) in got.iter_mut().zip(live.read(4 * RATE as usize).mics()) {
        g.extend(x);
    }
    let (stayed, moved) = (stayed.mics(), moved.mics());
    for j in (0..8).filter(|j| *j != 1) {
        assert_eq!(got[j], stayed[j], "mic {j}");
    }
    let (before, after) = (2 * RATE as usize, 2 * RATE as usize + 2000);
    assert_eq!(got[1][..before], stayed[1][..before]);
    assert!(crate::measure::null(&got[1][after..], &moved[1][after..]) < 1e-12);
    let jump = |x: &[f64]| x.windows(2).fold(0.0f64, |m, w| m.max((w[1] - w[0]).abs()));
    assert!(jump(&got[1]) <= 1.1 * jump(&stayed[1]).max(jump(&moved[1])));
}

/// The talker somewhere else: heard as much later as that's further, the noise as it was.
#[test]
fn a_talker_moves() {
    let mouth = plus(hard().setup().mouth, [0.0, -0.08, 0.0]);
    let there = hard().talker(mouth);
    let first = |r: &Room, j: usize| {
        let h = &r.voice().nth(j).unwrap().direct;
        (0..h.len()).max_by(|a, b| h[*a].abs().total_cmp(&h[*b].abs())).unwrap() as f64
    };
    for j in [0, 3] {
        let by = |m: super::Point| super::length(super::less(hard().mics()[j].at, m));
        let want = (by(mouth) - by(hard().setup().mouth)) / super::SOUND * RATE as f64;
        let got = first(&there, j) - first(hard(), j);
        assert!((got - want).abs() <= 1.0, "mic {j}: {got} frames later, not {want}");
    }
    let c = Conditions::hard();
    assert_eq!(there.covariance(100.0, &c), hard().covariance(100.0, &c));
}

/// At another rate it's the same room: the same levels a hertz, the same covariance.
fn rate_changes_nothing(rate: u32) {
    let c = Conditions::hard();
    let room = Room::new(Setup { rate, ..Setup::ideal(SMALL, 0.35, RATE, 1) });
    for hz in [60.0, 150.0, 450.0] {
        let (a, b) = (ideal().covariance(hz, &c), room.covariance(hz, &c));
        for (x, y) in a.iter().zip(&b) {
            let most = 0.03 * x.norm().max(y.norm()) + 1e-4 * a[0].re;
            assert!((x - y).norm() < most, "{rate} {hz}: {x} {y}");
        }
    }
    let t = room.take(1.6, c, 1);
    assert_eq!(t.speaking.len(), (1.6 * rate as f64) as usize);
    assert!(t.mics().iter().flatten().all(|v| v.is_finite()));
}

#[test]
fn at_48_khz_its_the_same_room() {
    rate_changes_nothing(48_000);
}

#[test]
fn at_44_and_96_khz_its_the_same_room() {
    if slow() {
        rate_changes_nothing(44_100);
        rate_changes_nothing(96_000);
    }
}

/// The larger room, and everything at once, at 48 kHz: a smoke test of the size a tool will run.
#[test]
fn a_hard_room_at_48_khz() {
    if !slow() {
        return;
    }
    let room = Room::new(Setup::hard(LARGE, 0.6, 48_000, 2));
    let t = room.take(10.0, Conditions::everything(), 1);
    let level = db(rms(&t.room[0]));
    // The room tone and a hum as loud.
    assert!((level - BED_DB - 3.0).abs() < 1.5, "{level}");
    assert!(TOP < 24_000.0 && t.mics().iter().flatten().all(|v| v.abs() < 1.0));
}

/// The mouth as it is at a moment of a take: what the take has, worked out from the responses.
#[test]
fn the_mouth_where_it_has_swayed_to() {
    let room = hard();
    let still = room.voice_at(3, 2.0);
    let (a, b) = (room.voice_at(3, 2.01), room.voice_at(3, 4.0));
    assert!(crate::measure::null(&a[0], &still[0]) < 0.01 && crate::measure::null(&b[0], &still[0]) > 0.02);
    // A quarter of a second of a steady voice is as loud a take as its response makes it.
    let c = Conditions { sway: true, ..Conditions::ideal() };
    let take = room.take(3.0, c, 3);
    let at = (2.0 * RATE as f64) as usize..(2.25 * RATE as f64) as usize;
    let (x, y) = (&take.voice()[2][at.clone()], &take.voice()[0][at]);
    let heard = rms(x) / rms(y);
    let power = |h: &[f64]| {
        (1..20).map(|k| at_hz(h, 115.0 * k as f64, RATE).norm_sqr() / (k * k) as f64).sum::<f64>()
    };
    let told = (power(&still[2]) / power(&still[0])).sqrt();
    assert!((heard / told).log10().abs() < 0.15, "{heard} {told}");
}

/// Something that leaves out what comes after 50 ms, and something that halves it all.
#[test]
fn early_and_late_are_told_apart() {
    let (room, c) = (hard(), Conditions { sway: true, ..Conditions::ideal() });
    let take = room.take(4.0, c, 3);
    let away = length(less(room.mics()[0].at, room.setup().mouth)) / SOUND;
    let at = RATE as usize / 10 + LEAD + ((away + 0.050) * RATE as f64) as usize;
    let cut =
        |x: &[Vec<f64>]| x[0].iter().enumerate().map(|(i, v)| if i < at { *v } else { 0.1 * v }).collect();
    for (early, late) in room.early_and_late(&take, 3, 0.050, &[500.0, 1000.0], cut) {
        assert!(early.abs() < 0.01 && (late + 20.0).abs() < 0.01, "{early} {late}");
    }
    let half = |x: &[Vec<f64>]| x[0].iter().map(|v| 0.5 * v).collect();
    for (early, late) in room.early_and_late(&take, 3, 0.050, &[500.0, 1000.0], half) {
        assert!((early + 6.02).abs() < 0.01 && (late + 6.02).abs() < 0.01, "{early} {late}");
    }
}
