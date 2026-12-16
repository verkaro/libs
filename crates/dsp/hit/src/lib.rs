//! A sound played once from a place in time, its **beat** on the place: what comes before the
//! beat is a lead-in that starts early. It's trimmed, tuned, and stopped where it's told, by a cut
//! or a fade. Written for loot (2026-12-16; its brief, "BEAT" and "OFF").
//!
//! A [`Hit`] says where a sound lies, in frames from its place, and [`Hit::add`] adds any
//! stretch of it to a buffer. **It keeps nothing between calls:** each frame is worked out from
//! where it is, so blocks of any size give the same bits, a hit can be joined half way through,
//! and there are no voices to run out of. Nothing allocates, so it may run on JACK's thread, once
//! [`dsp_resample::read::warm`] has been called if it's tuned.
//!
//! - **Not tuned, its samples are the sound's own,** to the bit, outside the ramps below. Tuned,
//!   they're read by [`dsp_resample::read`], about 100 dB clean.
//! - **Trimmed inside the sound,** it comes in over [`IN`] from where it begins and goes out over
//!   [`CUT`] to where it ends, so a trim through the middle of a sound doesn't click. A sound
//!   left whole at either end is left alone there.
//! - **A stop starts where it's set:** the frame before it is whole, and it's gone by the time
//!   given. [`CUT`] is the shortest that doesn't click.
//! - **Every ramp** is a raised cosine, through `libm`.

use dsp_resample::read::{MOST, Weights};

/// How long a sound trimmed at its start takes to come in, in seconds: short, since what follows
/// is often a strike.
pub const IN: f64 = 0.0005;
/// How long a cut takes, in seconds.
pub const CUT: f64 = 0.002;

/// What part of a sound is played, and the frame of it that lands on the place, in the sound's
/// own frames. The beat may be outside the part that's played: trimming never moves it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Trim {
    /// The first frame played.
    pub begin: usize,
    /// The frame after the last.
    pub end: usize,
    /// The frame on the place.
    pub beat: usize,
}

/// Seconds as frames, to the nearest, and at least one: a ramp's length.
pub fn ramp(secs: f64, rate: u32) -> i64 {
    ((secs * rate as f64 + 0.5) as i64).max(1)
}

/// One playing of a sound. Its frames are counted from its place: the lead-in's are under 0.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    beat: i64,
    speed: f64,
    first: i64,
    last: i64,
    rise: i64,
    fall: i64,
    /// Where it's stopped, and how long that takes.
    stop: Option<(i64, i64)>,
}

impl Hit {
    /// A sound of `len` frames at `rate`, trimmed, read at `speed` ([`dsp_resample::read::speed`]
    /// makes one from semitones; kept within its [`MOST`] either way), and playing until it runs
    /// out. A trim past the sound's end is held to it.
    pub fn new(len: usize, trim: Trim, speed: f64, rate: u32) -> Hit {
        let speed = speed.clamp(MOST.recip(), MOST);
        let end = trim.end.min(len);
        let begin = trim.begin.min(end);
        let beat = trim.beat as i64;
        // The first frame at or past a place in the sound.
        let at = |k: usize| ((k as i64 - beat) as f64 / speed).ceil() as i64;
        Hit {
            beat,
            speed,
            first: at(begin),
            last: at(end),
            rise: if begin > 0 { ramp(IN, rate) } else { 0 },
            fall: if end < len { ramp(CUT, rate) } else { 0 },
            stop: None,
        }
    }

    /// Stopped from frame `at`, over `over` frames ([`ramp`]). Of two stops the earlier holds. One
    /// at or before its first frame, and it's never heard.
    pub fn stopped(mut self, at: i64, over: i64) -> Hit {
        if self.stop.is_none_or(|(was, _)| at < was) {
            self.stop = Some((at, over.max(0)));
        }
        self
    }

    /// The first frame it sounds at: under 0 by its lead-in.
    pub fn first(&self) -> i64 {
        self.first
    }

    /// The frame after the last it would sound at if nothing stopped it.
    pub fn runs_out(&self) -> i64 {
        self.last
    }

    /// The frame after the last it sounds at, any stop's ramp over.
    pub fn end(&self) -> i64 {
        match self.stop {
            Some((at, _)) if at <= self.first => self.first,
            Some((at, over)) => self.last.min(at + over),
            None => self.last,
        }
    }

    /// Its level at a frame between [`Hit::first`] and [`Hit::end`]: exactly 1 outside its ramps.
    pub fn gain(&self, k: i64) -> f64 {
        let mut g = 1.0;
        if k < self.first + self.rise {
            g *= part(k - self.first + 1, self.rise);
        }
        if k >= self.last - self.fall {
            g *= part(self.last - k, self.fall);
        }
        if let Some((at, over)) = self.stop
            && k >= at
        {
            g *= part(at + over - k, over);
        }
        g
    }

    /// Adds its frames from `from` on to `out`, at `level`: a channel of the sound to each.
    /// `weights` is only somewhere to work, for a hit that's tuned.
    pub fn add<const C: usize>(
        &self,
        sound: [&[f32]; C],
        weights: &mut Weights,
        from: i64,
        level: f64,
        mut out: [&mut [f64]; C],
    ) {
        let n = out.iter().map(|o| o.len()).min().unwrap_or(0) as i64;
        for k in from.max(self.first)..(from + n).min(self.end()) {
            let g = level * self.gain(k);
            let to = (k - from) as usize;
            if self.speed == 1.0 {
                for (o, x) in out.iter_mut().zip(sound) {
                    if let Some(v) = x.get((self.beat + k) as usize) {
                        o[to] += *v as f64 * g;
                    }
                }
            } else {
                weights.at(self.beat as f64 + k as f64 * self.speed, self.speed);
                for (o, x) in out.iter_mut().zip(sound) {
                    o[to] += weights.read(x, 0) as f64 * g;
                }
            }
        }
    }
}

/// A raised cosine, `k` frames up a ramp of `n`: 0 at 0, and 1 a frame past its last.
fn part(k: i64, n: i64) -> f64 {
    0.5 - 0.5 * libm::cos(std::f64::consts::PI * k as f64 / (n + 1) as f64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use analyze_testkit::measure::{spectrum, tone};
    use analyze_testkit::signal::{faded, impulse, sine};
    use analyze_testkit::strikes::{frame_count, frame_of};
    use analyze_testkit::{db, level};

    const RATE: u32 = 48_000;
    const CUT_FRAMES: i64 = 96;

    fn narrow(x: &[f64]) -> Vec<f32> {
        x.iter().map(|v| *v as f32).collect()
    }

    /// The hit's frames from `from`, in blocks of `block`.
    fn play(h: &Hit, x: &[f32], from: i64, n: usize, block: usize) -> Vec<f64> {
        let mut out = vec![0.0; n];
        let mut w = Weights::new();
        for (b, o) in out.chunks_mut(block).enumerate() {
            h.add([x], &mut w, from + (b * block) as i64, 1.0, [o]);
        }
        out
    }

    #[test]
    fn its_beat_is_on_its_place_and_its_lead_in_before_it_to_the_frame() {
        let x = frame_count(10_000);
        let h = Hit::new(x.len(), Trim { begin: 1000, end: 9000, beat: 4000 }, 1.0, RATE);
        assert_eq!((h.first(), h.runs_out(), h.end()), (-3000, 5000, 5000));
        let out = play(&h, &x, -5000, 12_000, 512);
        let (rise, fall) = (ramp(IN, RATE) as usize, ramp(CUT, RATE) as usize);
        assert_eq!((rise, fall), (24, 96));
        for (k, v) in out.iter().enumerate() {
            let at = k as i64 - 5000;
            if !(-3000..5000).contains(&at) {
                assert_eq!(*v, 0.0, "{at}");
            } else if (-3000 + 24..5000 - 96).contains(&at) {
                assert_eq!(frame_of(*v), Some((4000 + at) as usize), "{at}");
            } else {
                assert!(*v > 0.0 && *v < x[(4000 + at) as usize] as f64, "{at}");
            }
        }
    }

    #[test]
    fn a_trim_moves_neither_the_beat_nor_a_sound_left_whole() {
        let x = frame_count(10_000);
        for begin in [0, 1, 3999, 4000, 6000] {
            let h = Hit::new(x.len(), Trim { begin, end: 10_000, beat: 4000 }, 1.0, RATE);
            let out = play(&h, &x, 0, 6000, 6000);
            // Where it's heard past its ramp, the same frame's in the same place. No ramp at its
            // end, the sound's own.
            for at in (begin.saturating_sub(4000) + 24..6000).step_by(7) {
                assert_eq!(frame_of(out[at]), Some(4000 + at), "from {begin}");
            }
            assert_eq!(frame_of(out[5999]), Some(9999));
        }
        let whole = Hit::new(x.len(), Trim { begin: 0, end: 10_000, beat: 0 }, 1.0, RATE);
        let one = play(&whole, &narrow(&impulse(10_000, 0, 1.0)), 0, 4, 4);
        assert_eq!(one, [1.0, 0.0, 0.0, 0.0]);
    }

    #[test]
    fn a_stop_leaves_the_frame_before_it_whole_and_is_silent_once_its_over() {
        let x = frame_count(10_000);
        let whole = Trim { begin: 0, end: 10_000, beat: 100 };
        for (at, over) in [(2000, CUT_FRAMES), (2000, 3000), (2000, 0), (-50, 10)] {
            let h = Hit::new(x.len(), whole, 1.0, RATE).stopped(at, over);
            assert_eq!(h.end(), at + over);
            let out = play(&h, &x, -100, 10_000, 1000);
            let of = |k: i64| out[(k + 100) as usize];
            assert_eq!(frame_of(of(at - 1)), Some((at + 99) as usize));
            let mut last = 1.0;
            for k in at..at + over {
                let g = of(k) / x[(k + 100) as usize] as f64;
                assert!(g > 0.0 && g < last, "{g} at {k}");
                last = g;
            }
            assert!(out[(at + over + 100) as usize..].iter().all(|v| *v == 0.0));
        }
    }

    #[test]
    fn the_earlier_stop_holds_and_one_before_it_starts_silences_it() {
        let h = Hit::new(1000, Trim { begin: 0, end: 1000, beat: 100 }, 1.0, RATE);
        assert_eq!(h.stopped(500, 96).stopped(300, 96), h.stopped(300, 96).stopped(500, 96));
        assert_eq!(h.stopped(500, 96).stopped(300, 96).end(), 396);
        // Past where it runs out, a stop has nothing to do.
        assert_eq!(h.stopped(5000, 96).end(), h.runs_out());
        let x = vec![1.0; 1000];
        for at in [-100, -5000] {
            let never = h.stopped(at, 96);
            assert_eq!(never.end(), never.first());
            assert!(play(&never, &x, -200, 2000, 2000).iter().all(|v| *v == 0.0));
        }
    }

    #[test]
    fn any_block_size_gives_the_same_bits() {
        let x = narrow(&sine(997.0, 0.7, 20_000, RATE));
        for speed in [1.0, 1.37, 0.6] {
            let trim = Trim { begin: 500, end: 19_000, beat: 3000 };
            let h = Hit::new(x.len(), trim, speed, RATE).stopped(9000, 700);
            let want = play(&h, &x, -6000, 20_000, 20_000);
            assert!(want.iter().any(|v| *v != 0.0));
            for block in [1, 7, 64, 1000, 4096] {
                assert_eq!(play(&h, &x, -6000, 20_000, block), want, "{block}");
            }
        }
    }

    #[test]
    fn tuned_its_beat_stays_on_its_place_and_its_pitch_moves() {
        for semitones in [-12.0, -5.0, 0.0, 3.0, 7.0, 12.0] {
            let speed = dsp_resample::read::speed(semitones);
            let trim = Trim { begin: 0, end: 48_000, beat: 24_000 };
            let h = Hit::new(48_000, trim, speed, RATE);
            let n = (24_000.0 / speed) as i64;
            assert!((h.first() + n).abs() <= 1 && (h.runs_out() - n).abs() <= 1);
            let one = play(&h, &narrow(&impulse(48_000, 24_000, 1.0)), -500, 1000, 1000);
            assert_eq!(analyze_testkit::measure::peak_at(&one), 500, "{semitones}");
            // Its pitch: all of a tone's level is at the frequency it's moved to.
            let x = narrow(&sine(1000.0, 0.5, 48_000, RATE));
            let out = play(&h, &x, 0, 9600, 9600);
            let (a, _) = tone(&out, 1000.0 * speed, RATE, 0, 9600);
            assert!((db(a / 0.5)).abs() < 0.05, "{semitones}: {a}");
        }
    }

    #[test]
    fn a_cut_doesnt_click() {
        // A 1 kHz tone, faded in, cut at its crest half way. What's above 8 kHz is the cut's click:
        // a cut of no length splashes there, and one of 2 ms hardly does.
        let x = narrow(&faded(sine(1000.0, 0.5, 4800, RATE), 1000));
        let click = |over: i64| {
            let whole = Hit::new(x.len(), Trim { begin: 0, end: 4800, beat: 0 }, 1.0, RATE);
            let s = spectrum(&play(&whole.stopped(2412, over), &x, 0, 4800, 4800));
            db(s[800..].iter().map(|v| v * v).sum::<f64>().sqrt() / 0.5)
        };
        let (hard, soft) = (click(0), click(CUT_FRAMES));
        assert!(hard > -45.0 && soft < hard - 40.0, "{hard:.1} and {soft:.1} dB");
    }

    #[test]
    fn its_level_is_the_level_asked_and_its_added_to_whats_there() {
        let x = [vec![0.5f32; 100], vec![0.25f32; 100]];
        let h = Hit::new(100, Trim { begin: 0, end: 100, beat: 0 }, 1.0, RATE);
        let (mut l, mut r) = (vec![0.1; 10], vec![0.0; 10]);
        h.add([&x[0], &x[1]], &mut Weights::new(), 0, level(-6.0), [&mut l, &mut r]);
        assert!((l[5] - 0.1 - 0.5 * level(-6.0)).abs() < 1e-12);
        assert!((r[5] - 0.25 * level(-6.0)).abs() < 1e-12);
    }
}
