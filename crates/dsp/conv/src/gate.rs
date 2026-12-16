//! A room that stops: a convolver shut in time, as a gated reverb is, and opened again fresh.
//! Written for loot's ROOM OFF (2026-12-16; its brief).
//!
//! [`Gated`] starts shut. [`Gated::open`] lets sound in and out; [`Gated::shut`] fades what's
//! ringing to nothing over the time given, and then it costs nothing to run. Opened again, it
//! holds none of what it was ringing with before. If that's still fading when it's opened, it's
//! taken out over the short time given to [`Gated::new`] as the fresh one begins, which is why it
//! keeps two convolvers. Opened while it's open, it rings on as it was.
//!
//! Both are said between calls to [`Gated::run`], so a caller splits its block where they fall, and
//! any block size gives the same bits. Nothing allocates.

use crate::{Convolver, PARTITION};

/// How a side of it stands.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Is {
    Shut,
    Open,
    /// On its way from a level to another, 0 or 1: the next frame is the `k`th of `n`, from 1.
    Going {
        from: f64,
        to: f64,
        k: usize,
        n: usize,
    },
}

impl Is {
    /// Its level at the next frame.
    fn level(self) -> f64 {
        match self {
            Is::Shut => 0.0,
            Is::Open => 1.0,
            Is::Going { from, to, k, n } => {
                let x = 0.5 - 0.5 * libm::cos(std::f64::consts::PI * k as f64 / (n + 1) as f64);
                from + (to - from) * x
            }
        }
    }

    fn going(from: f64, to: f64, n: usize) -> Is {
        Is::Going { from, to, k: 1, n }.arrived()
    }

    /// A frame on.
    fn next(self) -> Is {
        match self {
            Is::Going { from, to, k, n } => Is::Going { from, to, k: k + 1, n }.arrived(),
            still => still,
        }
    }

    fn arrived(self) -> Is {
        match self {
            Is::Going { to, k, n, .. } if k > n => {
                if to == 0.0 {
                    Is::Shut
                } else {
                    Is::Open
                }
            }
            on => on,
        }
    }

    /// Open, or opening.
    fn opened(self) -> bool {
        self == Is::Open || matches!(self, Is::Going { to: 1.0, .. })
    }
}

struct Side {
    room: Convolver,
    is: Is,
}

/// A room of one channel that can be shut.
pub struct Gated {
    sides: [Side; 2],
    live: usize,
    /// The shortest fade that doesn't click, in frames.
    cut: usize,
}

impl Gated {
    /// A room with `ir`, shut. `cut` is how many frames the last of an old tail takes to go when
    /// it's opened again under it.
    pub fn new(ir: &[f32], cut: usize) -> Gated {
        let side = || Side { room: Convolver::new(ir, PARTITION), is: Is::Shut };
        Gated { sides: [side(), side()], live: 0, cut }
    }

    /// Whether there's nothing to hear from it.
    pub fn is_shut(&self) -> bool {
        self.sides.iter().all(|s| s.is == Is::Shut)
    }

    /// Opens it, fresh unless it's open already.
    pub fn open(&mut self) {
        let live = self.live;
        if self.sides[live].is.opened() {
            return;
        }
        // Where a fresh one can start: on either side that's done.
        match [live, 1 - live].into_iter().find(|s| self.sides[*s].is == Is::Shut) {
            Some(fresh) => {
                let old = &mut self.sides[1 - fresh];
                if let Is::Going { k, n, .. } = old.is
                    && n - k >= self.cut
                {
                    old.is = Is::going(old.is.level(), 0.0, self.cut);
                }
                self.sides[fresh].room.clear();
                self.sides[fresh].is = Is::Open;
                self.live = fresh;
            }
            // Opened twice within a cut: too close for a fresh one, so the last comes back up.
            None => self.sides[live].is = Is::going(self.sides[live].is.level(), 1.0, self.cut),
        }
    }

    /// Shuts it, over so many frames. Shut or shutting already, it goes on as it was.
    pub fn shut(&mut self, over: usize) {
        let side = &mut self.sides[self.live];
        if side.is.opened() {
            side.is = Is::going(side.is.level(), 0.0, over);
        }
    }

    /// `x` through the room into `y`, the same length, carrying on from the last call.
    pub fn run(&mut self, x: &[f32], y: &mut [f32]) {
        assert_eq!(x.len(), y.len());
        y.fill(0.0);
        let mut wet = [0.0; 256];
        for side in &mut self.sides {
            for (x, y) in x.chunks(wet.len()).zip(y.chunks_mut(256)) {
                if side.is == Is::Shut {
                    break;
                }
                let wet = &mut wet[..x.len()];
                side.room.run(x, wet);
                for (y, w) in y.iter_mut().zip(wet) {
                    if side.is == Is::Open {
                        *y += *w;
                    } else {
                        *y += (*w as f64 * side.is.level()) as f32;
                        side.is = side.is.next();
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CUT: usize = 96;

    /// Noise dying away, 60 dB over `n` frames.
    fn room(n: usize) -> Vec<f32> {
        let mut z = 7u32;
        (0..n)
            .map(|k| {
                z = z.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (z as i32 as f32 / i32::MAX as f32) * 10f32.powf(-3.0 * k as f32 / n as f32)
            })
            .collect()
    }

    fn tone(n: usize) -> Vec<f32> {
        (0..n).map(|k| (k as f32 * 0.05).sin() * 0.5).collect()
    }

    #[derive(Clone, Copy)]
    enum Do {
        Open,
        Shut(usize),
    }

    /// `x` through a gate, what's done to it at each frame said, in blocks of `block` split there.
    fn play(g: &mut Gated, x: &[f32], at: &[(usize, Do)], block: usize) -> Vec<f32> {
        let mut y = vec![0.0; x.len()];
        let mut k = 0;
        while k < x.len() {
            for (_, d) in at.iter().filter(|(f, _)| *f == k) {
                match d {
                    Do::Open => g.open(),
                    Do::Shut(over) => g.shut(*over),
                }
            }
            let next = at.iter().map(|(f, _)| *f).filter(|f| *f > k).min().unwrap_or(x.len());
            let to = (k + block).min(next).min(x.len());
            g.run(&x[k..to], &mut y[k..to]);
            k = to;
        }
        y
    }

    fn alone(ir: &[f32], x: &[f32]) -> Vec<f32> {
        let mut y = vec![0.0; x.len()];
        Convolver::new(ir, PARTITION).run(x, &mut y);
        y
    }

    #[test]
    fn it_starts_shut_and_open_its_the_convolver_to_the_bit() {
        let (ir, x) = (room(20_000), tone(30_000));
        let mut g = Gated::new(&ir, CUT);
        assert!(play(&mut g, &x, &[], 512).iter().all(|v| *v == 0.0) && g.is_shut());
        assert_eq!(play(&mut g, &x, &[(0, Do::Open)], 512), alone(&ir, &x));
    }

    #[test]
    fn shut_its_whole_to_that_frame_and_silent_after_its_fade() {
        let (ir, x) = (room(20_000), tone(30_000));
        let open = alone(&ir, &x);
        for over in [CUT, 5000] {
            let mut g = Gated::new(&ir, CUT);
            let y = play(&mut g, &x, &[(0, Do::Open), (11_111, Do::Shut(over))], 333);
            assert_eq!(y[..11_111], open[..11_111]);
            assert!(y[11_111 + over..].iter().all(|v| *v == 0.0) && g.is_shut());
            // Half way down it's half as loud.
            let k = 11_111 + over / 2;
            assert!((y[k] - open[k] * 0.5).abs() < open[k].abs() * 0.02 + 1e-6, "{} {}", y[k], open[k]);
        }
    }

    #[test]
    fn opened_again_it_holds_nothing_of_before() {
        // Long enough for every size of partition, and opened at places out of step with them.
        let (ir, x) = (room(40_000), tone(90_000));
        for at in [20_001, 33_333, 50_000] {
            let mut g = Gated::new(&ir, CUT);
            let y = play(&mut g, &x, &[(0, Do::Open), (15_000, Do::Shut(CUT)), (at, Do::Open)], 480);
            assert!(y[15_096..at].iter().all(|v| *v == 0.0));
            assert_eq!(y[at..], alone(&ir, &x[at..]));
        }
    }

    #[test]
    fn opened_while_the_old_tail_fades_the_old_is_gone_within_a_cut() {
        let (ir, x) = (room(40_000), tone(60_000));
        let mut g = Gated::new(&ir, CUT);
        let at = [(0, Do::Open), (15_000, Do::Shut(20_000)), (20_000, Do::Open)];
        let y = play(&mut g, &x, &at, 480);
        assert_eq!(y[20_000 + CUT..], alone(&ir, &x[20_000..])[CUT..]);
        // And it goes without a step: nothing much over the steps there were.
        let step =
            |r: std::ops::Range<usize>| y[r].windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
        assert!(step(19_990..20_110) < 3.0 * step(19_000..19_990), "{}", step(19_990..20_110));
    }

    #[test]
    fn opened_while_open_it_rings_on_and_opened_twice_at_once_it_doesnt_jump() {
        let (ir, x) = (room(20_000), tone(30_000));
        let mut g = Gated::new(&ir, CUT);
        assert_eq!(play(&mut g, &x, &[(0, Do::Open), (9000, Do::Open)], 512), alone(&ir, &x));
        // Only the tail sounding, so any step is the gate's own.
        let mut x = x;
        x[8900..].fill(0.0);
        let mut g = Gated::new(&ir, CUT);
        let twice =
            [(0, Do::Open), (9000, Do::Shut(CUT)), (9010, Do::Open), (9020, Do::Shut(CUT)), (9030, Do::Open)];
        let y = play(&mut g, &x, &twice, 512);
        let step =
            |r: std::ops::Range<usize>| y[r].windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
        assert!(step(8990..9200) <= 1.2 * step(8900..8990), "{} {}", step(8990..9200), step(8900..8990));
        assert!(!g.is_shut());
    }

    #[test]
    fn any_block_size_gives_the_same_bits() {
        let (ir, x) = (room(20_000), tone(30_000));
        let at = [(100, Do::Open), (8000, Do::Shut(3000)), (9500, Do::Open), (20_000, Do::Shut(CUT))];
        let want = play(&mut Gated::new(&ir, CUT), &x, &at, 30_000);
        for block in [1, 64, 257, 1000] {
            assert!(play(&mut Gated::new(&ir, CUT), &x, &at, block) == want, "{block}");
        }
    }
}
