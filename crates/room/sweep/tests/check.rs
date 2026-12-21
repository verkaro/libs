//! A take judged: each line's word, on takes written out here.

use room_sweep::check::{Recording, Word, check, flags, worst};
use room_sweep::{Found, Mics, Plan, Take};

fn sweep(number: u32) -> Found {
    Found { number, at: 8.5, off: Some(-70.0), used: true, share: 0.0, spoiled: vec![] }
}

fn take(sweeps: u32) -> Take {
    Take {
        sweeps: (1..=sweeps).map(sweep).collect(),
        ppm: Some(12.0),
        rate: 48000,
        mics: Mics::Mono,
        heard: vec![vec![1.0; 10]],
        pre: 1,
        onset: 1,
        cut: 9,
        range: 60.0,
        quieter: Some(6.0),
    }
}

const FINE: Recording = Recording { peak_db: -9.0, clipped: 0 };

fn word(name: &str, plan: &Plan, t: &Take, rt: f64, rec: Recording) -> Word {
    check(plan, t, Some(rt), rec, flags).iter().find(|l| l.name == name).unwrap().word
}

#[test]
fn a_good_take_is_ok_and_each_fault_says_its_line() {
    let plan = Plan::new(10.0, 4, 8.0, 48000).unwrap();
    let good = take(4);
    assert_eq!(worst(&check(&plan, &good, Some(0.8), FINE, flags)), Word::Ok);
    assert_eq!(word("sweeps", &plan, &take(3), 0.8, FINE), Word::Look);
    assert_eq!(word("sweeps", &plan, &take(1), 0.8, FINE), Word::Look);
    let mut two = take(2);
    two.sweeps[1].off = Some(-12.0);
    assert_eq!(word("agreement", &plan, &two, 0.8, FINE), Word::Redo);
    let mut door = take(4);
    door.sweeps[2].share = 0.01;
    assert_eq!(word("agreement", &plan, &door, 0.8, FINE), Word::Ok, "a little left out");
    door.sweeps[2].share = 0.1;
    assert_eq!(word("agreement", &plan, &door, 0.8, FINE), Word::Look);
    assert_eq!(word("clipping", &plan, &good, 0.8, Recording { clipped: 3, ..FINE }), Word::Redo);
    assert_eq!(word("level", &plan, &good, 0.8, Recording { peak_db: -55.0, ..FINE }), Word::Look);
    for (range, want) in [(30.0, Word::Redo), (40.0, Word::Look), (50.0, Word::Ok)] {
        assert_eq!(word("noise", &plan, &Take { range, ..take(4) }, 0.8, FINE), want, "{range}");
    }
    // The second harmonic comes 1.0 s ahead of a 10 s sweep.
    assert_eq!(word("ringing", &plan, &good, 1.4, FINE), Word::Ok);
    let lines = check(&plan, &good, Some(2.5), FINE, flags);
    let ringing = lines.iter().find(|l| l.name == "ringing").unwrap();
    assert_eq!(ringing.word, Word::Look);
    assert!(ringing.said.contains("--secs 25"), "{}", ringing.said);
    let gap = check(&plan, &good, Some(9.0), FINE, flags);
    assert!(gap.iter().any(|l| l.said.contains("--gap 14")), "{gap:?}");
    // Another tool says it its own way.
    let own = check(&plan, &good, Some(2.5), FINE, |r| format!("{r:?}"));
    assert_eq!(
        own.iter().find(|l| l.word == Word::Look).unwrap().said.split(": ").last(),
        Some("Secs(25.0)")
    );
}
