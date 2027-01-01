//! The callback allocates nothing: counted on this thread, over a run with everything in it.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;

use rec_engine::rt::{Control, PBLOCK, Route, Rt};
use rec_engine::{Sizes, rings};

struct Counting;

thread_local!(static COUNT: Cell<u64> = const { Cell::new(0) });

// SAFETY: everything goes to the system's allocator; only a count is kept beside it.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        COUNT.set(COUNT.get() + 1);
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        COUNT.set(COUNT.get() + 1);
        unsafe { System.dealloc(p, l) }
    }
}

#[global_allocator]
static A: Counting = Counting;

const TRACKS: usize = 4;

/// Plays, seeks, mutes, solos, flips, moves the levels, winds and stops, at periods that change
/// as it runs, with the capture ring emptied now and then, so that it fills too.
#[test]
fn a_period_allocates_nothing() {
    run(None);
    run(Some(240));
}

fn run(fade: Option<usize>) {
    let ctrl = Arc::new(Control::default());
    let (ends, mut capture, mut play) =
        rings(Sizes { tracks: TRACKS, extra: 1, rate: 48_000, shortest: 32, seconds: 0.2 });
    let routes = (0..TRACKS).map(|i| Route { direct: 2 + i, left: 0.5, right: 0.5 }).collect();
    let mut rt = Rt::new(TRACKS, 1, 0, ctrl.clone(), ends, routes, 48_000).with_extra(1);
    if let Some(frames) = fade {
        rt = rt.with_fade(frames);
    }
    ctrl.wind_level.0.store(-2000, Relaxed);
    let tape = vec![0.5; TRACKS * PBLOCK];
    let input = vec![0.25f32; 512];
    let mut outs = vec![vec![0f32; 512]; 2 + TRACKS];
    let (mut buf, mut at, mut seek, mut frames) = (Vec::new(), 0, 0, 0usize);
    let (mut heard, mut counted) = (0f32, 0);
    for k in 0..4000usize {
        let n = [32, 64, 128, 256, 512][k / 7 % 5];
        match k % 400 {
            0 => {
                (seek, at) = (seek + 1, k as i64);
                ctrl.play_mask.store(0b1111, Relaxed);
                ctrl.seek(seek, true, at);
            }
            50 => ctrl.play_mask.store(0b0101, Relaxed),
            100 => ctrl.mute_mask.store(0b0001, Relaxed),
            150 => ctrl.solo_mask.store(0b0100, Relaxed),
            200 => ctrl.flip_mask.store(0b0100, Relaxed),
            220 => ctrl.mono.store(true, Relaxed),
            240 => ctrl.mix_gains.set(0, 2, 0.1, 0.9),
            260 => ctrl.mix_centi_db.store(-(k as i32), Relaxed),
            300 => {
                seek += 1;
                ctrl.seek(seek, false, 0);
            }
            380 => [&ctrl.mute_mask, &ctrl.solo_mask, &ctrl.flip_mask].map(|m| m.store(0, Relaxed))[0],
            _ => {}
        }
        if k % 400 > 300 {
            ctrl.wind(20.0);
        }
        while k % 400 < 300 && play.space() {
            play.write(seek, at, &tape);
            at += PBLOCK as i64;
        }
        {
            let ins: [&[f32]; TRACKS + 1] = [&input[..n]; TRACKS + 1];
            let mut it = outs.iter_mut();
            let mut out: [&mut [f32]; 2 + TRACKS] = std::array::from_fn(|_| &mut it.next().unwrap()[..n]);
            let before = COUNT.get();
            rt.period(n, &ins, &mut out, frames as u32);
            counted += COUNT.get() - before;
        }
        frames += n;
        heard = outs[0][..n].iter().fold(heard, |m, x| m.max(x.abs()));
        if k % 1000 < 800 {
            while capture.read(&mut buf).is_some() {}
        }
    }
    assert!(heard > 0.1, "it played");
    assert!(ctrl.dropped.load(Relaxed) > 0, "and its ring was full for a while");
    assert_eq!(counted, 0);
}
