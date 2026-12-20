use super::*;
use analyze_testkit::{db, measure, signal};

/// moldymike's two sizes in seconds, and the rates it runs at.
const SIZES: [(f64, f64); 2] = [(0.128, 0.032), (0.064, 0.016)];
const RATES: [f64; 3] = [44_100.0, 48_000.0, 96_000.0];

fn noise(n: usize) -> Vec<f64> {
    signal::noise(n, 1.0, 7)
}

/// Under −120 dB is what moldymike's brief asks; it's rounding, so it's held to −280.
fn same(a: &[f64], b: &[f64], what: &str) {
    assert_eq!(a.len(), b.len(), "{what}");
    let off = measure::null(a, b);
    assert!(off < 1e-14, "{what}: {} dB", db(off));
}

#[test]
fn it_comes_back_as_it_went_in() {
    for rate in RATES {
        for (frame, hop) in SIZES {
            let s = Stft::seconds(frame, hop, rate);
            assert_eq!(s.frame(), (frame * rate).round() as usize);
            let x = noise(rate as usize + 123);
            same(&s.sound(&s.spectra(&x), x.len()), &x, &format!("{frame} s at {rate}"));
        }
    }
}

/// Any frame and hop: one that doesn't divide the other, an odd frame, the furthest apart and the
/// closest, and sounds shorter than a hop, of one sample, and of none.
#[test]
fn any_frame_and_hop() {
    for (frame, hop) in
        [(2, 1), (3, 1), (7, 3), (8, 1), (100, 50), (101, 50), (512, 128), (1000, 333), (1129, 17)]
    {
        let s = Stft::new(frame, hop);
        for n in [0, 1, hop - 1, hop, hop + 1, frame - 1, frame, frame + 1, 5 * frame + 3] {
            let x = noise(n);
            let spectra = s.spectra(&x);
            assert_eq!(spectra.len(), s.frames(n), "{frame}/{hop}, {n}");
            same(&s.sound(&spectra, n), &x, &format!("{frame}/{hop}, {n} samples"));
        }
    }
}

#[test]
#[should_panic(expected = "a hop of 51 for a frame of 100")]
fn a_hop_over_half_the_frame_is_refused() {
    Stft::new(100, 51);
}

#[test]
fn any_size_of_piece_gives_the_same_bits() {
    let s = Stft::seconds(0.128, 0.032, 48_000.0);
    let x = noise(40_000);
    let whole = s.spectra(&x);
    let back = s.sound(&whole, x.len());
    for piece in [1, 77, 1536, 6144, 25_000] {
        let (mut f, mut inv, mut t, mut out) = (s.forward(), s.inverse(), 0, vec![]);
        let mut each = |spectrum: &[Complex<f64>]| {
            assert_eq!(spectrum, &whole[t][..], "pieces of {piece}, frame {t}");
            inv.push(spectrum, &mut out);
            t += 1;
        };
        x.chunks(piece).for_each(|x| f.push(x, &mut each));
        f.finish(&mut each);
        assert_eq!(t, whole.len());
        assert!(out.len() >= x.len() && out.len() < x.len() + s.hop());
        assert_eq!(out[..x.len()], back[..]);
    }
}

/// It's as live as it can be: a spectrum the moment its frame is full, a hop of sound for each.
#[test]
fn nothing_waits_longer_than_it_must() {
    let s = Stft::new(64, 16);
    let (mut f, mut inv, mut out, mut made) = (s.forward(), s.inverse(), vec![], 0);
    for (k, v) in noise(200).iter().enumerate() {
        f.push(&[*v], |spectrum| {
            inv.push(spectrum, &mut out);
            made += 1;
        });
        // Frame t ends with sample (t + 1)·hop − 1.
        assert_eq!(made, (k + 1) / 16);
        assert_eq!(out.len(), (made * 16usize).saturating_sub(s.lead()));
    }
}

/// Each spectrum is the one the definition gives, of the stretch [`Stft::start`] says.
#[test]
fn a_spectrum_is_its_frames() {
    for (frame, hop) in [(64, 16), (45, 11)] {
        let s = Stft::new(frame, hop);
        let x = noise(300);
        for (t, spectrum) in s.spectra(&x).iter().enumerate() {
            assert_eq!(spectrum.len(), s.bins());
            for (k, got) in spectrum.iter().enumerate() {
                let mut want = Complex::new(0.0, 0.0);
                for i in 0..frame {
                    let turn = std::f64::consts::TAU / frame as f64;
                    let at = s.start(t) + i as isize;
                    let v = if at < 0 { 0.0 } else { x.get(at as usize).copied().unwrap_or(0.0) };
                    let w = 0.5 - 0.5 * (turn * i as f64).cos();
                    want += Complex::from_polar(v * w, -turn * (i * k) as f64);
                }
                assert!((got - want).norm() < 1e-12, "{frame}/{hop}, frame {t}, bin {k}");
            }
        }
    }
}

#[test]
fn levels_are_what_they_say() {
    let s = Stft::seconds(0.064, 0.016, 48_000.0);
    // 750 Hz is bin 48 of 3072.
    assert_eq!(s.hz(48, 48_000.0), 750.0);
    let tone = s.spectra(&signal::sine(750.0, 0.5, 48_000, 48_000));
    assert!((tone[20][48].norm() - 0.5 * 3072.0 / 4.0).abs() < 1e-9);
    // Uniform noise in (−1, 1): a variance of a third.
    let spectra = s.spectra(&noise(96_000));
    let inside = &spectra[4..spectra.len() - 4];
    let power: f64 = inside.iter().flat_map(|x| &x[2..1500]).map(|c| c.norm_sqr()).sum();
    let mean = power / (inside.len() * 1498) as f64;
    assert!((mean / (s.energy() / 3.0) - 1.0).abs() < 0.03, "{mean}");
}

/// What moldymike does: one size, back to samples, then the other, with gains on the way that leave
/// an imaginary part at the ends.
#[test]
fn two_sizes_in_one_run() {
    let x = noise(48_000);
    let sizes = SIZES.map(|(frame, hop)| Stft::seconds(frame, hop, 48_000.0));
    let mut y = x.clone();
    for s in &sizes {
        let mut spectra = s.spectra(&y);
        // Turned half way round and halved: a sound upside down, 6 dB down.
        spectra.iter_mut().flatten().for_each(|c| *c *= Complex::new(-0.5, 0.0));
        let ends = [0, s.bins() - 1];
        spectra.iter_mut().for_each(|f| ends.iter().for_each(|k| f[*k].im = 3.0));
        y = s.sound(&spectra, y.len());
    }
    let want: Vec<f64> = x.iter().map(|v| v / 4.0).collect();
    same(&y, &want, "there and back twice");
}
