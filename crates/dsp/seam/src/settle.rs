//! The settled round: anything that goes round and rings, played until a round is the same as the
//! ones before it, so its start already holds what its end leaves ringing and it loops with no
//! seam. Written for loot's renders (2026-12-16; its brief, "The tail over the loop point").
//!
//! Two rounds that agree don't prove it, so the caller says what it knows:
//!
//! - **A late echo:** a room with one echo three rounds late gives three rounds alike and then a
//!   fourth that isn't. [`Ask::least`] is the round by which everything with a known end has come.
//! - **A slow drift:** a compressor that takes 5 s to let go hardly moves from one short round to
//!   the next, and is still far from where it's going. [`Ask::apart`] is how many rounds to look
//!   back over, long enough for what drifts to have moved.

/// What's asked: rounds of `frames`, in so many channels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ask {
    pub channels: usize,
    pub frames: usize,
    /// The first round that could be settled, counting from 0.
    pub least: usize,
    /// How many rounds apart two are compared, at least 1.
    pub apart: usize,
    /// The most rounds to play. At least `least + apart + 1` are played whatever it says.
    pub most: usize,
    /// How alike two have to be: the largest difference at any frame, full scale being 1.
    pub within: f64,
}

/// What was played.
#[derive(Clone, Debug, PartialEq)]
pub struct Settled {
    /// Every round, end to end, a list to a channel. The last is the one to keep.
    pub played: Vec<Vec<f64>>,
    /// How many rounds that is.
    pub rounds: usize,
    /// The first round as good as the last: it and every one after it are within what was asked.
    pub first: usize,
    /// The largest difference between the last round and the one it was compared with.
    pub off: f64,
    /// Whether that's within what was asked.
    pub settled: bool,
}

impl Settled {
    /// A channel's round `n`.
    pub fn round(&self, channel: usize, n: usize) -> &[f64] {
        let x = &self.played[channel];
        let frames = x.len() / self.rounds;
        &x[n * frames..(n + 1) * frames]
    }

    /// The round to keep, a channel of it.
    pub fn kept(&self, channel: usize) -> &[f64] {
        self.round(channel, self.rounds - 1)
    }

    fn apart(&self, a: usize, b: usize) -> f64 {
        (0..self.played.len())
            .flat_map(|c| self.round(c, a).iter().zip(self.round(c, b)))
            .fold(0.0, |m, (x, y)| m.max((x - y).abs()))
    }
}

/// Plays rounds until they settle. `play` is asked for the next frames, a list to a channel, all
/// one length, and is never asked for part of a round.
pub fn settle(ask: Ask, mut play: impl FnMut(&mut [&mut [f64]])) -> Settled {
    let apart = ask.apart.max(1);
    let mut s = Settled {
        played: vec![vec![]; ask.channels],
        rounds: 0,
        first: 0,
        off: f64::INFINITY,
        settled: false,
    };
    let mut go = |s: &mut Settled, n: usize| {
        for _ in 0..n {
            let from = s.rounds * ask.frames;
            let mut next: Vec<&mut [f64]> = s
                .played
                .iter_mut()
                .map(|c| {
                    c.resize(from + ask.frames, 0.0);
                    &mut c[from..]
                })
                .collect();
            play(&mut next);
            s.rounds += 1;
        }
    };
    go(&mut s, ask.least + 1);
    loop {
        go(&mut s, apart);
        let last = s.rounds - 1;
        s.off = s.apart(last, last - apart);
        s.settled = s.off <= ask.within;
        if s.settled || s.rounds + apart > ask.most {
            break;
        }
    }
    let last = s.rounds - 1;
    s.first = (ask.least.min(last)..last)
        .rev()
        .take_while(|r| s.apart(*r, last) <= ask.within)
        .last()
        .unwrap_or(last);
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASK: Ask = Ask { channels: 1, frames: 100, least: 0, apart: 1, most: 1000, within: 1e-6 };

    /// A click a round, into echoes: (frames late, level).
    fn echoes(taps: &'static [(usize, f64)]) -> impl FnMut(&mut [&mut [f64]]) {
        let mut now = 0;
        move |out| {
            for v in out[0].iter_mut() {
                *v = taps
                    .iter()
                    .filter(|(d, _)| now >= *d && (now - d).is_multiple_of(100))
                    .map(|(_, g)| g)
                    .sum();
                now += 1;
            }
        }
    }

    /// What's there grows toward 1, by a part of what's left a round.
    fn drift(part: f64) -> impl FnMut(&mut [&mut [f64]]) {
        let mut v = 0.0;
        move |out| {
            out[0].fill(v);
            v += (1.0 - v) * part;
        }
    }

    #[test]
    fn one_that_never_changes_is_settled_from_the_start() {
        let s = settle(ASK, echoes(&[(0, 1.0)]));
        assert!(s.settled && s.off == 0.0);
        assert_eq!((s.first, s.rounds), (0, 2));
    }

    #[test]
    fn an_echo_into_the_next_round_is_in_the_one_thats_kept() {
        let s = settle(ASK, echoes(&[(0, 1.0), (130, 0.5)]));
        assert_eq!(s.first, 1);
        assert_eq!(s.kept(0)[30], 0.5);
        assert_eq!(s.round(0, 0)[30], 0.0);
    }

    #[test]
    fn an_echo_later_than_that_is_only_found_if_its_said_to_be_coming() {
        let late = &[(0, 1.0), (330, 0.5)];
        // Two rounds agree, and both are wrong.
        let fooled = settle(ASK, echoes(late));
        assert!(fooled.settled && fooled.kept(0)[30] == 0.0);
        let s = settle(Ask { least: 4, ..ASK }, echoes(late));
        assert_eq!((s.first, s.kept(0)[30]), (4, 0.5));
    }

    #[test]
    fn a_slow_drift_is_only_found_if_its_looked_for_far_enough_apart() {
        let near = Ask { within: 1e-3, ..ASK };
        let fooled = settle(near, drift(0.01));
        assert!(fooled.settled && 1.0 - fooled.kept(0)[0] > 0.05);
        let s = settle(Ask { apart: 200, most: 3000, ..near }, drift(0.01));
        assert!(s.settled && 1.0 - s.kept(0)[0] < 1e-3);
        // And the first as good is said, before the one kept.
        assert!(s.first < s.rounds - 1 && 1.0 - s.round(0, s.first)[0] < 2e-3);
    }

    #[test]
    fn one_that_doesnt_settle_says_so_and_by_how_much() {
        let mut v = 0.0;
        let s = settle(Ask { most: 10, ..ASK }, |out| {
            v += 0.25;
            out[0].fill(v);
        });
        assert_eq!((s.settled, s.off, s.rounds, s.first), (false, 0.25, 10, 9));
        assert_eq!(s.played[0].len(), 1000);
    }
}
