use super::*;

#[test]
fn true_stereo_folds_as_one_signal_hears_it() {
    let c = vec![vec![1.0, 0.0], vec![0.5, 0.0], vec![0.25, 0.0], vec![2.0, 0.0]];
    assert_eq!(fold(c).unwrap(), vec![vec![1.25, 0.0], vec![2.5, 0.0]]);
    assert_eq!(fold(vec![vec![1.0]]).unwrap(), vec![vec![1.0]]);
    assert!(fold(vec![vec![1.0]; 3]).is_none());
}

#[test]
fn unit_energy_is_unit_energy() {
    let c = vec![vec![0.5, 0.5, 0.0, 0.1], vec![0.2, -0.3, 0.4, 0.0]];
    let g = unit_energy(&c);
    let e: f64 = c.iter().flatten().map(|v| ((v * g) as f64).powi(2)).sum::<f64>() / 2.0;
    assert!((e - 1.0).abs() < 1e-6, "{e}");
    assert_eq!(unit_energy(&[vec![0.0; 4]]), 1.0);
}

#[test]
fn echoes_leave_out_the_direct_sound_and_keep_the_rest_in_time() {
    let rate = 48_000;
    // Silence, a direct sound at frame 100, an echo 10 ms after it, a quieter one at 30 ms.
    let mut ir = vec![0.0f32; 4000];
    ir[100] = 1.0;
    ir[101] = 0.5;
    ir[100 + 480] = 0.3;
    ir[100 + 1440] = -0.2;
    let c = vec![ir];
    assert_eq!(onset(&c), 100);
    let e = echoes(&c, rate);
    assert_eq!(e[0].len(), 3900, "from the onset");
    assert!(e[0][..120].iter().all(|v| *v == 0.0), "the direct sound gone");
    assert_eq!((e[0][480], e[0][1440]), (0.3, -0.2), "the echoes where they were, as they were");
    // In the millisecond after the gap, faded in.
    let mut ramp = vec![0.0f32; 400];
    ramp[1] = 1.0;
    ramp[120..200].fill(1.0);
    let f = echoes(&[ramp], rate);
    assert!(
        f[0][120] == 0.0 && f[0][144] > 0.4 && f[0][144] < 0.6 && f[0][168] == 1.0,
        "{:?}",
        &f[0][118..170]
    );
}

/// Any numbers at all, of any size: the gap is zeros, the tail past its fade is the IR, and the two
/// parts are the whole, to the bit.
#[test]
fn a_tail_and_the_rest_are_the_whole() {
    let mut x = 0x9e37_79b9_7f4a_7c15u64;
    let ir: Vec<f64> = (0..20_000)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            let v = (x >> 11) as f64 / (1u64 << 53) as f64 - 0.5;
            v * 10f64.powi((x % 24) as i32 - 20)
        })
        .collect();
    let (at, fade) = (1920, 240);
    for fade in [0, 1, fade, 15_000] {
        let (sooner, tail) = split(&ir, at, fade);
        assert!(tail[..at].iter().all(|v| v.to_bits() == 0), "its gap");
        assert!(tail[(at + fade).min(ir.len())..] == ir[(at + fade).min(ir.len())..], "then the IR");
        assert!(sooner[..at] == ir[..at]);
        assert!(ir.iter().zip(sooner.iter().zip(&tail)).all(|(v, (a, b))| (a + b).to_bits() == v.to_bits()));
        let rises = (at + 1..(at + fade).min(ir.len())).all(|k| (tail[k] / ir[k]).abs() <= 1.0);
        assert!(rises, "never over it");
    }
    // Past its end there's no tail.
    let (sooner, tail) = split(&ir, 30_000, 240);
    assert!(sooner == ir && tail.iter().all(|v| *v == 0.0));
}

#[test]
fn a_decay_shortened_takes_that_share_of_its_time() {
    let rate = 48_000;
    let (rt, from) = (0.6, 4800);
    let ir: Vec<f64> = (0..48_000).map(|k| 10f64.powf(-3.0 * k as f64 / rate as f64 / rt)).collect();
    let mut half = vec![ir.clone(), ir.clone()];
    shorten(&mut half, from, rate, rt, 0.5);
    assert!(half[0][..=from] == ir[..=from], "as it was to there");
    // 60 dB in half the time, from there.
    let fell = 20.0 * (half[0][from + 14_400] / half[0][from]).log10();
    assert!((fell + 60.0).abs() < 1e-6, "{fell}");
    // It ends 120 dB of what's taken off later: 60/0.6 dB more a second.
    assert!((half[0].len() as i64 - (from as i64 + 57_600).min(48_000)).abs() <= 1 && half[0] == half[1]);
    let mut quarter = vec![ir.clone()];
    shorten(&mut quarter, from, rate, rt, 0.25);
    assert!((quarter[0].len() as i64 - (from as i64 + 19_200)).abs() <= 1, "{}", quarter[0].len());
    let mut same = vec![ir.clone()];
    shorten(&mut same, from, rate, rt, 1.0);
    assert!(same[0] == ir);
}
