//! Rooms, and what a rig of mics takes down in them: the ideal one, and the hard one.
//!
//! A [`Room`] is its responses, worked out once: a few seconds for a hard one, whose every sound is
//! half a million images. What happens in it is [`Conditions`]. [`Live`] runs it, a piece of any size
//! at a time with the same bits; [`Room::take`] and [`Room::tone`] are that, run to a length.
//!
//! **Levels.** The room tone at the anchor (mic 0) is always at [`BED_DB`], as RMS to 2 kHz, and
//! everything else is set against it. White noise is so loud a hertz, whatever the rate.

use super::conv::{Conv, Plan};
use super::response::{RING, images, plane, reflection, tail};
use super::{Complex, Mic, Point, Response, SOUND, at_hz, length, plus, rig};
use crate::signal::Rng;
use core_rng::{draw, mix};
use realfft::RealFftPlanner;
use std::f64::consts::{PI, TAU};

/// The room tone's level at the anchor, dBFS, its RMS to [`TOP`].
pub const BED_DB: f64 = -66.0;

/// Levels are taken from 0 Hz to here.
pub const TOP: f64 = 2000.0;

/// The small room, 8 × 10 ft, and the larger one, 11 × 14.
pub const SMALL: Point = [2.5, 3.0, 2.4];
pub const LARGE: Point = [3.5, 4.2, 2.4];

/// Where a talker who sways goes, in room axes: at rest, 3 cm back and forward across, 10 cm back
/// from the mic, and 2 cm towards it.
const SWAY: [Point; 5] =
    [[0.0, 0.0, 0.0], [-0.03, 0.0, 0.0], [0.03, 0.0, 0.0], [0.0, -0.10, 0.02], [0.0, 0.02, -0.02]];

/// The hard room's sounds in its walls, and how many of them are in the one wall when most are.
const WALLS: usize = 30;
const ONE_WALL: usize = 18;

/// The hum: Hz, and how loud.
const HUM: [(f64, f64); 5] = [(60.0, 1.0), (120.0, 1.4), (180.0, 0.6), (240.0, 0.5), (300.0, 0.3)];

/// The room tone falls from here as `1 / (1 + f/knee)`; so do the hum's and the fan's hiss.
const BED_KNEE: f64 = 60.0;
const HUM_KNEE: f64 = 120.0;
const FAN_KNEE: f64 = 200.0;
/// The bass no two mics share falls as the cube of that.
const OWN_KNEE: f64 = 25.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// The voice: its direct sound, image sources to 60 ms, then a tail coming from everywhere.
    /// The room tone: sound coming equally from everywhere, as [`super::covariance`] has it.
    Ideal,
    /// Image sources throughout, so the room has its modes, and the room tone from 30 places in
    /// its walls.
    Hard,
}

/// A room and the mics in it.
#[derive(Clone, Debug, PartialEq)]
pub struct Setup {
    pub kind: Kind,
    pub size: Point,
    /// Seconds to die 60 dB.
    pub t60: f64,
    pub mouth: Point,
    /// The mics as they're meant to be; the first is the anchor.
    pub mics: Vec<Mic>,
    /// How far the mics are from that: 1 is patterns off by about 0.04, aims by about 10° and
    /// places by about 1 cm each way, 0 is not at all.
    pub off: f64,
    /// A hard room's tone mostly through one wall, rather than from all six alike.
    pub one_wall: bool,
    pub rate: u32,
    /// Draws the mics' errors, the walls' sounds and the ideal room's tail.
    pub seed: u64,
}

impl Setup {
    /// The ideal room, with [`rig`] in it, the anchor a little wide (`p` 0.6).
    pub fn ideal(size: Point, t60: f64, rate: u32, seed: u64) -> Setup {
        let mouth = [size[0] / 2.0 + 0.05, 0.9, 1.2];
        Setup {
            kind: Kind::Ideal,
            size,
            t60,
            mouth,
            mics: rig(mouth, 0.6),
            off: 0.0,
            one_wall: false,
            rate,
            seed,
        }
    }

    /// The hard room, the same rig in it, put up by hand.
    pub fn hard(size: Point, t60: f64, rate: u32, seed: u64) -> Setup {
        let mouth = [size[0] / 2.0 + 0.12, 0.95, 1.2];
        let mics = rig(mouth, 0.6);
        Setup { kind: Kind::Hard, size, t60, mouth, mics, off: 1.0, one_wall: true, rate, seed }
    }
}

/// What goes on in a room. Levels in dB.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Conditions {
    /// The voice's pitch, Hz.
    pub pitch: f64,
    /// The voice over the room tone at the anchor, 50 to 300 Hz, its pauses counted.
    pub over: f64,
    /// Each mic's own hiss under its room tone, both as RMS to [`TOP`].
    pub hiss: f64,
    /// Bass no two mics share (air, stands) against each one's room tone: −15 is 15 dB under.
    pub rumble: Option<f64>,
    /// The talker sways 3 cm and leans back 10.
    pub sway: bool,
    /// A breath at the mouth in every pause, so far over the room tone, 50 to 500 Hz.
    pub breaths: Option<f64>,
    /// How much of each pause it fills, up to the next phrase: 1 is all of it.
    pub breath_part: f64,
    /// A 60 Hz hum from a corner, against the room tone.
    pub hum: Option<f64>,
    /// A fan across the room, against the room tone.
    pub fan: Option<f64>,
    /// How far the one wall is up from what it was.
    pub wall: f64,
}

impl Conditions {
    /// `take_sim.py`'s: the voice 25 dB over, and hiss 25 under.
    pub fn ideal() -> Conditions {
        Conditions {
            pitch: 115.0,
            over: 25.0,
            hiss: 25.0,
            rumble: None,
            sway: false,
            breaths: None,
            breath_part: 1.0,
            hum: None,
            fan: None,
            wall: 0.0,
        }
    }

    /// `hard_room.py`'s plain case, its row 2.
    pub fn hard() -> Conditions {
        Conditions { rumble: Some(-15.0), ..Conditions::ideal() }
    }

    /// Everything at once, its row 5, as it is while the room tone and the take are recorded. After
    /// it the wall goes up 8 dB ([`Conditions::wall`]).
    pub fn everything() -> Conditions {
        Conditions {
            hiss: 20.0,
            rumble: Some(-8.0),
            sway: true,
            breaths: Some(10.0),
            hum: Some(0.0),
            ..Conditions::ideal()
        }
    }
}

/// What one mic hears of every sound in a room.
#[derive(Clone)]
pub struct Heard {
    /// The mouth, at rest and everywhere it sways to.
    voice: Vec<Response>,
    /// The room tone, a response each.
    bed: Vec<Vec<f64>>,
    hum: Vec<f64>,
    fan: Vec<f64>,
}

/// Levels worked out from the responses, so none depends on how long a take is.
#[derive(Clone, Default)]
struct Levels {
    /// What makes the room tone [`BED_DB`] at the anchor, the hum and the fan as loud as it there.
    bed: f64,
    hum: f64,
    fan: f64,
    /// The room tone at each mic, RMS to [`TOP`].
    each: Vec<f64>,
    /// What makes the rumble's RMS 1.
    rumble: f64,
    /// What makes a breath as loud as the room tone, 50 to 500 Hz; and the hum's and the fan's
    /// power there against the room tone's.
    breath: f64,
    hum_low: f64,
    fan_low: f64,
    /// The room tone's power at the anchor, 50 to 300 Hz, and the anchor's response to the mouth.
    low: f64,
    anchor: Spectrum,
}

impl Levels {
    /// The voice's gain for `c`: its power at the anchor over the pitch's whole wander, its pauses
    /// counted as the share of time they take.
    fn loud(&self, c: &Conditions) -> f64 {
        const N: usize = 2000;
        let mut sum = 0.0;
        for i in 0..N {
            let t = i as f64 * 0.0503;
            let (hz, a) = (glide(t) * c.pitch, pulse(t));
            for k in 1..=(300.0 / hz) as usize {
                if k as f64 * hz >= 50.0 {
                    sum += a * a * 0.5 / (k * k) as f64 * self.anchor.at(k as f64 * hz);
                }
            }
        }
        let speaking = 2.5 / 3.5;
        (self.low * libm::pow(10.0, c.over / 10.0) / (sum / N as f64 * speaking)).sqrt()
    }
}

/// A room, its mics where they really are, and what they hear.
#[derive(Clone)]
pub struct Room {
    setup: Setup,
    mics: Vec<Mic>,
    heard: Vec<Heard>,
    walls: Vec<Source>,
    tail: Vec<(Point, Vec<f64>)>,
    levels: Levels,
    bed_shape: Vec<f64>,
    own_shape: Vec<f64>,
}

/// One of the sounds the room tone is made of.
#[derive(Clone, Copy)]
struct Source {
    /// A place, or for an ideal room a direction.
    at: Point,
    weight: f64,
    /// Whether it's in the one wall.
    near: bool,
}

/// `|X|²`, a bin every `step` Hz.
#[derive(Clone, Default)]
struct Spectrum {
    step: f64,
    power: Vec<f64>,
}

impl Spectrum {
    fn of(x: &[f64], rate: u32) -> Spectrum {
        let n = (4 * x.len()).next_power_of_two();
        let fft = RealFftPlanner::<f64>::new().plan_fft_forward(n);
        let mut t = x.to_vec();
        t.resize(n, 0.0);
        let mut f = fft.make_output_vec();
        fft.process(&mut t, &mut f).expect("sizes from the plan");
        Spectrum { step: rate as f64 / n as f64, power: f.iter().map(|c| c.norm_sqr()).collect() }
    }

    fn at(&self, hz: f64) -> f64 {
        self.power[((hz / self.step).round() as usize).min(self.power.len() - 1)]
    }

    /// The power [`white`] noise through it has from `lo` to `hi` Hz, shaped by `shape` as well.
    fn noise(&self, lo: f64, hi: f64, shape: impl Fn(f64) -> f64) -> f64 {
        let (a, b) = ((lo / self.step).ceil() as usize, (hi / self.step) as usize);
        let top = b.min(self.power.len() - 1);
        let sum: f64 = (a..=top)
            .map(|i| {
                let g = shape(i as f64 * self.step);
                self.power[i] * g * g
            })
            .sum();
        sum * self.step / TOP
    }
}

/// `1 / (1 + f/knee)`.
fn fall(knee: f64) -> impl Fn(f64) -> f64 {
    move |hz| 1.0 / (1.0 + hz / knee)
}

/// `gain` as a filter, an eighth of a second or so long and centred: for noise, which has no time
/// zero to come before.
fn shaped(gain: impl Fn(f64) -> f64, rate: u32) -> Vec<f64> {
    let n = (rate as usize / 8).next_power_of_two();
    let m = 4 * n;
    let fft = RealFftPlanner::<f64>::new().plan_fft_inverse(m);
    let mut f: Vec<Complex<f64>> =
        (0..=m / 2).map(|i| Complex::new(gain(i as f64 * rate as f64 / m as f64) / m as f64, 0.0)).collect();
    let mut t = fft.make_output_vec();
    fft.process(&mut f, &mut t).expect("sizes from the plan");
    (0..n).map(|i| t[(m + i - n / 2) % m] * (0.5 - 0.5 * libm::cos(TAU * i as f64 / n as f64))).collect()
}

/// `a` through `b`, whole.
fn convolved(a: &[f64], b: &[f64]) -> Vec<f64> {
    let len = a.len() + b.len() - 1;
    let n = len.next_power_of_two();
    let mut planner = RealFftPlanner::<f64>::new();
    let (fwd, inv) = (planner.plan_fft_forward(n), planner.plan_fft_inverse(n));
    let spectrum = |x: &[f64]| {
        let mut t = x.to_vec();
        t.resize(n, 0.0);
        let mut f = fwd.make_output_vec();
        fwd.process(&mut t, &mut f).expect("sizes from the plan");
        f
    };
    let mut f: Vec<Complex<f64>> =
        spectrum(a).iter().zip(spectrum(b)).map(|(a, b)| a * b / n as f64).collect();
    f[0].im = 0.0;
    f[n / 2].im = 0.0;
    let mut t = inv.make_output_vec();
    inv.process(&mut f, &mut t).expect("sizes from the plan");
    t.truncate(len);
    t
}

/// A number from the bell curve (Box and Muller's way).
fn normal(r: &mut Rng) -> f64 {
    let u = 1.0 - (0.5 + 0.5 * r.uniform());
    (-2.0 * libm::log(u)).sqrt() * libm::cos(PI * r.uniform())
}

/// A number from 0 to 1.
fn part(r: &mut Rng) -> f64 {
    0.5 + 0.5 * r.uniform()
}

/// `n` directions spread evenly over a sphere, spiralling.
fn spiral(n: usize) -> Vec<Point> {
    (0..n)
        .map(|i| {
            let z = 1.0 - (2.0 * i as f64 + 1.0) / n as f64;
            let (r, a) = ((1.0 - z * z).sqrt(), PI * (1.0 + 5f64.sqrt()) * (i as f64 + 0.5));
            [libm::cos(a) * r, libm::sin(a) * r, z]
        })
        .collect()
}

/// 288 directions, and how much of a sphere each stands for: Gauss and Legendre's 12 heights by 24
/// round. It's exact to the 23rd order, which holds mics 1.6 m apart to 500 Hz.
fn sphere() -> Vec<(Point, f64)> {
    const N: usize = 12;
    let mut out = vec![];
    for i in 0..N {
        // A root of the Legendre polynomial, by Newton's method.
        let mut x = libm::cos(PI * (i as f64 + 0.75) / (N as f64 + 0.5));
        let mut slope = 0.0;
        for _ in 0..20 {
            let (mut a, mut b) = (1.0, x);
            for k in 2..=N {
                (a, b) = (b, ((2 * k - 1) as f64 * x * b - (k - 1) as f64 * a) / k as f64);
            }
            slope = N as f64 * (x * b - a) / (x * x - 1.0);
            x -= b / slope;
        }
        let w = 1.0 / ((1.0 - x * x) * slope * slope);
        let r = (1.0 - x * x).sqrt();
        for j in 0..2 * N {
            let a = PI * (j as f64 + 0.5) / N as f64;
            out.push(([r * libm::cos(a), r * libm::sin(a), x], w / (2 * N) as f64));
        }
    }
    out
}

impl Room {
    /// Works the room out, on as many threads as there are mics to share among them. A hard room
    /// takes a few seconds.
    pub fn new(setup: Setup) -> Room {
        assert!(!setup.mics.is_empty(), "a room wants a mic");
        let mut r = Rng::new(mix(setup.seed));
        let mics: Vec<Mic> = setup
            .mics
            .iter()
            .map(|m| {
                let off = |r: &mut Rng, by: f64| [(); 3].map(|_| setup.off * by * normal(r));
                // A figure-8 can lean a little the other way.
                let least = if m.p == 0.0 { -0.05 } else { 0.0 };
                let p = (m.p + setup.off * 0.04 * normal(&mut r)).clamp(least, 1.0);
                let aim = plus(m.aim, off(&mut r, 0.12));
                Mic::new(plus(m.at, off(&mut r, 0.01)), aim, p)
            })
            .collect();
        let walls = match setup.kind {
            Kind::Ideal => {
                sphere().into_iter().map(|(at, w)| Source { at, weight: w.sqrt(), near: false }).collect()
            }
            Kind::Hard => (0..WALLS)
                .map(|i| {
                    let near = i < ONE_WALL;
                    let mut at: Point = std::array::from_fn(|k| part(&mut r) * setup.size[k]);
                    let (side, far) = ((part(&mut r) * 3.0) as usize, part(&mut r) < 0.5);
                    let (side, far) = if near && setup.one_wall { (0, false) } else { (side, far) };
                    at[side] = if far { setup.size[side] - 0.02 } else { 0.02 };
                    Source { at, weight: if near { 1.0 } else { 0.5 }, near }
                })
                .collect(),
        };
        let tail = if setup.kind == Kind::Ideal { tail_waves(&setup) } else { vec![] };
        let mut room = Room {
            heard: vec![],
            walls,
            tail,
            levels: Levels::default(),
            bed_shape: shaped(fall(BED_KNEE), setup.rate),
            own_shape: shaped(|f| libm::pow(fall(OWN_KNEE)(f), 3.0), setup.rate),
            mics,
            setup,
        };
        room.heard = room.each_mic(|m| room.hear(m));
        room.levels = room.measured();
        room
    }

    /// This room with mic `j` as `mic` is, everything as loud as it was: what [`Live::put`] makes of
    /// a room that's running.
    pub fn moved(&self, j: usize, mic: Mic) -> Room {
        let mut room = self.clone();
        room.heard[j] = room.hear(&mic);
        room.mics[j] = mic;
        room
    }

    /// This room with the talker's mouth at `mouth`, everything as loud as it was at its source: each
    /// mic of it heard ([`Room::hear`]) can be put in this one's [`Live`].
    pub fn talker(&self, mouth: Point) -> Room {
        let mut room = self.clone();
        room.setup.mouth = mouth;
        room.heard = room.each_mic(|m| room.hear(m));
        room
    }

    /// `f` of every mic, shared among the machine's threads.
    fn each_mic<T: Send>(&self, f: impl Fn(&Mic) -> T + Sync) -> Vec<T> {
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
        let next = std::sync::atomic::AtomicUsize::new(0);
        let mut out: Vec<(usize, T)> = std::thread::scope(|s| {
            let work = || {
                let mut mine = vec![];
                loop {
                    let j = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let Some(m) = self.mics.get(j) else { return mine };
                    mine.push((j, f(m)));
                }
            };
            let all: Vec<_> = (0..threads.min(self.mics.len())).map(|_| s.spawn(work)).collect();
            all.into_iter().flat_map(|t| t.join().expect("a room's thread")).collect()
        });
        out.sort_by_key(|(j, _)| *j);
        out.into_iter().map(|(_, t)| t).collect()
    }

    pub fn setup(&self) -> &Setup {
        &self.setup
    }

    /// The mics where they really are.
    pub fn mics(&self) -> &[Mic] {
        &self.mics
    }

    /// What `mic` hears of the mouth at rest and of every noise: for [`Live::put`]. It only reads the
    /// room, so it can be worked out on another thread while the room runs (a hard room's takes about
    /// a second).
    pub fn hear(&self, mic: &Mic) -> Heard {
        let s = &self.setup;
        let (corner, across) = ([0.3, s.size[1] - 0.3, 0.4], [s.size[0] - 0.25, s.size[1] - 0.5, 0.8]);
        Heard {
            voice: SWAY.iter().map(|by| self.response(plus(s.mouth, *by), mic)).collect(),
            bed: match s.kind {
                Kind::Ideal => {
                    let lead = length(s.size) / SOUND;
                    let wave = |w: &Source| plane(w.at, w.weight, s.mouth, lead, mic, s.rate);
                    self.walls.iter().map(wave).collect()
                }
                Kind::Hard => self
                    .walls
                    .iter()
                    .map(|w| {
                        let mut h = self.noise(w.at, mic);
                        h.iter_mut().for_each(|v| *v *= w.weight);
                        h
                    })
                    .collect(),
            },
            hum: self.noise(corner, mic),
            fan: self.noise(across, mic),
        }
    }

    fn noise(&self, at: Point, mic: &Mic) -> Vec<f64> {
        let s = &self.setup;
        images(s.size, reflection(s.size, s.t60), at, mic, 0.0, 0.4, s.rate).whole()
    }

    /// What `mic` hears of a point at `from`: image sources to 0.55 s in a hard room; to 60 ms in an
    /// ideal one, and then its tail.
    pub fn response(&self, from: Point, mic: &Mic) -> Response {
        let s = &self.setup;
        let back = reflection(s.size, s.t60);
        match s.kind {
            Kind::Hard => images(s.size, back, from, mic, 0.06, 0.55, s.rate),
            Kind::Ideal => {
                let secs = 0.06f64.max(TAIL * s.t60);
                let mut h = images(s.size, back, from, mic, 0.06, 0.06, s.rate);
                let n = ((secs + RING) * s.rate as f64) as usize;
                h.direct.resize(n, 0.0);
                h.early.resize(n, 0.0);
                h.late = tail(&self.tail, from, mic, n, s.rate);
                h
            }
        }
    }

    /// What every mic hears of a point at `from`: a room print, from a speaker there.
    pub fn responses(&self, from: Point) -> Vec<Response> {
        self.each_mic(|m| self.response(from, m))
    }

    /// What every mic hears of the mouth at rest.
    pub fn voice(&self) -> impl Iterator<Item = &Response> {
        self.heard.iter().map(|h| &h.voice[0])
    }

    /// What every mic hears of the mouth as it is `secs` into a take with a talker who sways, drawn with
    /// `seed`: where the take's own parts split at 60 ms, this can be split anywhere.
    pub fn voice_at(&self, seed: u64, secs: f64) -> Vec<Vec<f64>> {
        let share = swayed(seed, secs);
        let one = |h: &Heard| {
            let mut out = vec![0.0; h.voice.iter().map(|v| v.direct.len()).max().unwrap_or(0)];
            for (v, g) in h.voice.iter().zip(share) {
                out.iter_mut().zip(v.whole()).for_each(|(y, x)| *y += g * x);
            }
            out
        };
        self.heard.iter().map(one).collect()
    }

    /// What becomes of a voice on its way `through` something that makes one sound of every mic's, always the
    /// same way: how much louder what comes sooner than `after` s from its direct sound at the anchor is, and
    /// what comes later, dB against the anchor's own, in the octave about each of `octaves`, Hz.
    ///
    /// The mouth is where it is at every half second of somebody talking in `take`, a talker who sways drawn
    /// with `seed`, and each frequency counts as that voice has it.
    pub fn early_and_late(
        &self,
        take: &Take,
        seed: u64,
        after: f64,
        octaves: &[f64],
        through: impl Fn(&[Vec<f64>]) -> Vec<f64>,
    ) -> Vec<(f64, f64)> {
        let rate = self.setup.rate as usize;
        let away = length(super::less(self.mics[0].at, self.setup.mouth)) / SOUND;
        // Silence first, for what reaches ahead.
        let lead = rate / 10;
        let split = lead + super::LEAD + ((away + after) * rate as f64) as usize;
        let n = (4 * rate).next_power_of_two();
        let fft = RealFftPlanner::<f64>::new().plan_fft_forward(n);
        let power = |x: &[f64]| -> Vec<f64> {
            let mut t = x.to_vec();
            t.resize(n, 0.0);
            let mut f = fft.make_output_vec();
            fft.process(&mut t, &mut f).expect("sizes from the plan");
            f.iter().map(|v| v.norm_sqr()).collect()
        };
        // The voice, 4 Hz by 4 Hz, from a second at a time of its direct sound.
        let mut voice = vec![0.0; rate / 8 + 1];
        for x in take.direct[0].chunks(rate) {
            for (k, p) in power(x).iter().enumerate() {
                voice[(k * rate / n / 4).min(rate / 8)] += p;
            }
        }
        let mut sums = vec![[0.0; 4]; octaves.len()];
        for half in (0..2 * take.speaking.len() / rate).filter(|h| take.speaking[h * rate / 2]) {
            let mut h = self.voice_at(seed, half as f64 / 2.0);
            for h in &mut h {
                h.splice(0..0, vec![0.0; lead]);
                h.resize(2 * rate, 0.0);
            }
            let y = through(&h);
            for (i, x) in [&h[0][..split], &h[0][split..], &y[..split], &y[split..]].iter().enumerate() {
                let p = power(x);
                let k = |hz: f64| ((hz * n as f64 / rate as f64) as usize).min(p.len());
                for (sums, hz) in sums.iter_mut().zip(octaves) {
                    let r = std::f64::consts::SQRT_2;
                    let says = |k: usize| voice[(k * rate / n / 4).min(rate / 8)];
                    sums[i] += (k(hz / r)..k(hz * r)).map(|k| p[k] * says(k)).sum::<f64>();
                }
            }
        }
        let db = |r: f64| 10.0 * libm::log10(r);
        sums.into_iter().map(|s| (db(s[2] / s[0]), db(s[3] / s[1]))).collect()
    }

    fn measured(&self) -> Levels {
        let rate = self.setup.rate;
        let bed = fall(BED_KNEE);
        let power = |h: &Heard, lo: f64, hi: f64| -> f64 {
            h.bed.iter().map(|x| Spectrum::of(x, rate).noise(lo, hi, &bed)).sum()
        };
        let a = &self.heard[0];
        let gain = crate::level(BED_DB) / power(a, 0.0, TOP).sqrt();
        let (hum, fan) = (Spectrum::of(&a.hum, rate), Spectrum::of(&a.fan, rate));
        let lines = |lo: f64, hi: f64| -> f64 {
            let on = HUM.iter().filter(|(f, _)| *f >= lo && *f <= hi);
            on.map(|(f, g)| 0.5 * g * g * hum.at(*f)).sum::<f64>() + 0.09 * hum.noise(lo, hi, fall(HUM_KNEE))
        };
        let blown = |lo: f64, hi: f64| fan.noise(lo, hi, fall(FAN_KNEE));
        let anchor = Spectrum::of(&a.voice[0].whole(), rate);
        let low = power(a, 50.0, 500.0);
        let (whole, hums, fans) = (power(a, 0.0, TOP), lines(0.0, TOP), blown(0.0, TOP));
        let own = Spectrum::of(&self.own_shape, rate);
        Levels {
            bed: gain,
            hum: crate::level(BED_DB) / hums.sqrt(),
            fan: crate::level(BED_DB) / fans.sqrt(),
            each: self.heard.iter().map(|h| gain * power(h, 0.0, TOP).sqrt()).collect(),
            rumble: 1.0 / own.noise(0.0, TOP, |_| 1.0).sqrt(),
            breath: gain * (low / anchor.noise(50.0, 500.0, |_| 1.0)).sqrt(),
            hum_low: lines(50.0, 500.0) / hums * whole / low,
            fan_low: blown(50.0, 500.0) / fans * whole / low,
            low: gain * gain * power(a, 50.0, 300.0),
            anchor,
        }
    }

    /// What every mic's noise has in common and of its own at `hz`, as a covariance a hertz, row by
    /// row as [`super::covariance`] gives it: the room tone, each mic's hiss and its rumble. Worked
    /// out from the responses, not measured. The hum and the fan aren't in it.
    pub fn covariance(&self, hz: f64, c: &Conditions) -> Vec<Complex<f64>> {
        let n = self.mics.len();
        let rate = self.setup.rate;
        let mut r = vec![Complex::new(0.0, 0.0); n * n];
        let shape = at_hz(&self.bed_shape, hz, rate).norm_sqr();
        for (k, w) in self.walls.iter().enumerate() {
            let x: Vec<Complex<f64>> = self.heard.iter().map(|h| at_hz(&h.bed[k], hz, rate)).collect();
            let g = self.levels.bed * if w.near { crate::level(c.wall) } else { 1.0 };
            for i in 0..n {
                for j in 0..n {
                    r[i * n + j] += x[i] * x[j].conj() * (g * g * shape / TOP);
                }
            }
        }
        let own = at_hz(&self.own_shape, hz, rate).norm_sqr() * self.levels.rumble * self.levels.rumble;
        for j in 0..n {
            let each = self.levels.each[j] * self.levels.each[j] / TOP;
            let rumble = c.rumble.map_or(0.0, |db| own * libm::pow(10.0, db / 10.0));
            r[j * n + j] += each * (libm::pow(10.0, -c.hiss / 10.0) + rumble);
        }
        r
    }

    /// The room as it runs, from silence but for its noise, which has been going a while. `seed` draws
    /// the noise and the phrases.
    pub fn live(&self, c: Conditions, seed: u64) -> Live {
        Live::new(self, c, seed)
    }

    /// `secs` of somebody talking: 1.5 s of nothing, then phrases of 1.5 to 3.5 s with pauses of 0.6
    /// to 1.4 between them.
    pub fn take(&self, secs: f64, c: Conditions, seed: u64) -> Take {
        let mut live = self.live(c, seed);
        live.talk(true);
        live.read((secs * self.setup.rate as f64) as usize)
    }

    /// `secs` of the room with nobody talking.
    pub fn tone(&self, secs: f64, c: Conditions, seed: u64) -> Take {
        self.live(c, seed).read((secs * self.setup.rate as f64) as usize)
    }
}

/// The ideal room's tail goes on this many T₆₀s: to 102 dB down.
const TAIL: f64 = 1.7;

/// Noise dying at the room's rate from 60 directions, as loud as a room of its size and T₆₀ makes it
/// against the direct sound.
fn tail_waves(s: &Setup) -> Vec<(Point, Vec<f64>)> {
    const WAVES: usize = 60;
    let [x, y, z] = s.size;
    let rate = s.rate as f64;
    let n = (TAIL * s.t60 * rate) as usize;
    let die = |i: usize| libm::pow(10.0, -3.0 * i as f64 / (s.t60 * rate));
    let all: f64 = (0..n).map(|i| die(i) * die(i)).sum();
    let g = (s.t60 / (0.0032 * x * y * z) / all / WAVES as f64 * 3.0).sqrt();
    let from = (0.06 * rate) as usize;
    let waves = spiral(WAVES).into_iter().enumerate().map(|(w, way)| {
        let mut r = Rng::new(mix(s.seed ^ mix(w as u64 + 1000)));
        (way, (0..n).map(|i| if i < from { 0.0 } else { g * die(i) * r.uniform() }).collect())
    });
    waves.collect()
}

/// A piece of what the mics took down, by what it was: `[mic][frame]`, all the same length.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Take {
    pub rate: u32,
    /// The voice straight from the mouth; its reflections to 60 ms; its tail.
    pub direct: Vec<Vec<f64>>,
    pub early: Vec<Vec<f64>>,
    pub late: Vec<Vec<f64>>,
    pub breaths: Vec<Vec<f64>>,
    /// The room tone, with the hum and the fan.
    pub room: Vec<Vec<f64>>,
    /// Each mic's own: hiss, and bass no other mic has.
    pub own: Vec<Vec<f64>>,
    /// Whether the talker is in a phrase.
    pub speaking: Vec<bool>,
}

impl Take {
    fn parts(&self) -> [&Vec<Vec<f64>>; 6] {
        [&self.direct, &self.early, &self.late, &self.breaths, &self.room, &self.own]
    }

    fn parts_mut(&mut self) -> [&mut Vec<Vec<f64>>; 6] {
        [&mut self.direct, &mut self.early, &mut self.late, &mut self.breaths, &mut self.room, &mut self.own]
    }

    fn silent(mics: usize, n: usize, rate: u32) -> Take {
        let mut t = Take { rate, speaking: vec![false; n], ..Take::default() };
        t.parts_mut().into_iter().for_each(|p| *p = vec![vec![0.0; n]; mics]);
        t
    }

    /// What the mics gave: every part added, in the order they're listed.
    pub fn mics(&self) -> Vec<Vec<f64>> {
        sum(&self.parts())
    }

    /// The whole voice, as the room has it.
    pub fn voice(&self) -> Vec<Vec<f64>> {
        sum(&[&self.direct, &self.early, &self.late])
    }

    /// The room and the mics' own noise.
    pub fn noise(&self) -> Vec<Vec<f64>> {
        sum(&[&self.room, &self.own])
    }
}

fn sum(parts: &[&Vec<Vec<f64>>]) -> Vec<Vec<f64>> {
    let mut out = parts[0].clone();
    for p in &parts[1..] {
        for (out, p) in out.iter_mut().zip(p.iter()) {
            out.iter_mut().zip(p).for_each(|(y, x)| *y += x);
        }
    }
    out
}

/// How far a voice's pitch has wandered at `t` s, as a ratio.
fn glide(t: f64) -> f64 {
    libm::exp2(0.15 * libm::sin(TAU * 0.31 * t) + 0.08 * libm::sin(TAU * 1.7 * t))
}

/// How loud it is within a phrase: syllables, about four a second.
fn pulse(t: f64) -> f64 {
    0.55 + 0.45 * libm::sin(TAU * 4.1 * t)
}

/// From nothing to all over 50 ms, with no corner.
fn rise(secs: f64) -> f64 {
    let u = (secs / 0.05).clamp(0.0, 1.0);
    u - libm::sin(TAU * u) / TAU
}

/// Somebody talking: harmonics falling as their number, to 12 kHz or two fifths of the rate.
struct Talker {
    seed: u64,
    rate: f64,
    t: u64,
    phase: f64,
    /// The phrases begun, this one (or the next) from and to, and when the last ended, s.
    count: u64,
    from: f64,
    to: f64,
    ended: f64,
}

impl Talker {
    fn new(seed: u64, rate: u32) -> Talker {
        let mut t =
            Talker { seed, rate: rate as f64, t: 0, phase: 0.0, count: 0, from: 1.5, to: 1.5, ended: 0.0 };
        t.to += t.between(1.5, 3.5, 0);
        t
    }

    fn between(&self, lo: f64, hi: f64, what: u64) -> f64 {
        core_rng::between(lo, hi, draw(self.seed, 1, self.count, what))
    }

    /// The next frame: the voice, how open the mouth is to a breath, and whether it's in a phrase.
    fn next(&mut self, pitch: f64, breath_part: f64) -> (f64, f64, bool) {
        let t = self.t as f64 / self.rate;
        self.t += 1;
        if t >= self.to {
            self.ended = self.to;
            self.count += 1;
            self.from = self.to + self.between(0.6, 1.4, 1);
            self.to = self.from + self.between(1.5, 3.5, 0);
        }
        let hz = glide(t) * pitch;
        self.phase = (self.phase + hz / self.rate).fract();
        if t < self.from {
            let from = self.from - breath_part * (self.from - self.ended);
            return (0.0, rise(t - from).min(rise(self.from - t)), false);
        }
        let open = rise(t - self.from).min(rise(self.to - t)) * pulse(t);
        // cos(kθ) for every k by c_k = 2 cos θ c_(k−1) − c_(k−2).
        let c = libm::cos(TAU * self.phase);
        let (mut before, mut now, mut v) = (1.0, c, 0.0);
        for k in 1..=(12_000f64.min(0.4 * self.rate) / pitch) as usize {
            v += now / k as f64;
            (before, now) = (now, 2.0 * c * now - before);
        }
        (open * v, 0.0, true)
    }
}

/// How much of the voice is at each of [`SWAY`]'s places at `t` s.
fn swayed(seed: u64, t: f64) -> [f64; 5] {
    let (s, u) = (t as u64, t.fract());
    // A draw a second, averaged over three, and the way from one to the next.
    let at = |i: u64, s: u64| (0..3).map(|k| draw(seed, 10 + i, s + k, 0)).sum::<f64>() / 3.0;
    let k: [f64; 5] = std::array::from_fn(|i| {
        let x = at(i as u64, s) * (1.0 - u) + at(i as u64, s + 1) * u;
        x * x * x * x
    });
    let all: f64 = k.iter().sum();
    k.map(|x| x / all)
}

/// What's turned up and by how much: ramped across a block, so nothing steps.
#[derive(Clone, Copy, Default)]
struct Gains {
    voice: f64,
    breath: f64,
    sway: f64,
    wall: f64,
    hum: f64,
    fan: f64,
    hiss: f64,
    rumble: f64,
}

impl Gains {
    fn toward(&self, to: &Gains, t: f64) -> Gains {
        let m = |a: f64, b: f64| a + (b - a) * t;
        Gains {
            voice: m(self.voice, to.voice),
            breath: m(self.breath, to.breath),
            sway: m(self.sway, to.sway),
            wall: m(self.wall, to.wall),
            hum: m(self.hum, to.hum),
            fan: m(self.fan, to.fan),
            hiss: m(self.hiss, to.hiss),
            rumble: m(self.rumble, to.rumble),
        }
    }
}

// The sounds, in the order the convolver has them, then the room tone's own.
const BREATH: usize = SWAY.len();
const LINES: usize = BREATH + 1;
const HUMS: usize = LINES + 1;
const FAN: usize = HUMS + 1;
const BED: usize = FAN + 1;

// What it makes of them, by mic. The room tone comes out white and is shaped after, all at once.
const DIRECT: usize = 0;
const EARLY: usize = 1;
const LATE: usize = 2;
const BREATHS: usize = 3;
const POINTS: usize = 4;
const TONE: usize = 5;
const GROUPS: usize = 6;

/// A room running. It keeps what it needs of the [`Room`] it came from, so it can be sent anywhere.
pub struct Live {
    rate: u32,
    walls: Vec<Source>,
    levels: Levels,
    plan: Plan,
    /// The sounds into the mics; and the room tone's and the rumble's shapes, a mic each.
    heard: Conv,
    shapes: Conv,
    noise: Vec<Rng>,
    hiss: Vec<Rng>,
    rumble: Vec<Rng>,
    hum: [f64; HUM.len()],
    talker: Talker,
    conditions: Conditions,
    talking: bool,
    gains: Gains,
    seed: u64,
    /// Frames run.
    t: u64,
    /// The block last made, and how much of it's been read.
    made: Take,
    used: usize,
}

impl Live {
    fn new(room: &Room, c: Conditions, seed: u64) -> Live {
        let rate = room.setup.rate;
        // About a tenth of a second.
        let b = (rate as usize / 12).next_power_of_two();
        let plan = Plan::new(b);
        let n = room.mics.len();
        let longest = room.heard.iter().map(longest).max().unwrap_or(0) + room.bed_shape.len();
        let mut shapes = Conv::new(&plan, 2 * n, 2 * n, room.bed_shape.len().max(room.own_shape.len()));
        let (bed, own) = (plan.parts(&room.bed_shape), plan.parts(&room.own_shape));
        for j in 0..n {
            shapes.route(j, j, bed.clone());
            shapes.route(n + j, n + j, own.clone());
        }
        let rng = |i: usize| Rng::new(mix(seed ^ mix(i as u64 + 1)));
        let mut live = Live {
            heard: Conv::new(&plan, BED + room.walls.len(), GROUPS * n, longest),
            plan,
            shapes,
            noise: (0..BED + room.walls.len()).map(rng).collect(),
            hiss: (0..n).map(|j| rng(10_000 + j)).collect(),
            rumble: (0..n).map(|j| rng(20_000 + j)).collect(),
            hum: std::array::from_fn(|i| draw(seed, 2, i as u64, 0)),
            talker: Talker::new(mix(seed), rate),
            conditions: c,
            talking: false,
            gains: Gains::default(),
            seed,
            t: 0,
            made: Take::default(),
            used: b,
            rate,
            walls: room.walls.clone(),
            levels: room.levels.clone(),
        };
        for (j, heard) in room.heard.iter().enumerate() {
            live.put(j, heard);
        }
        live.gains = live.wanted();
        // The noise has been going since before we came in.
        for _ in 0..(longest + room.bed_shape.len()).div_ceil(b) {
            live.block(false);
        }
        live
    }

    pub fn conditions(&self) -> Conditions {
        self.conditions
    }

    /// Changes what goes on, over the next block (about a tenth of a second).
    pub fn set(&mut self, c: Conditions) {
        self.conditions = c;
    }

    /// Whether anybody's talking. It comes in and goes out over a block too; the phrases keep their
    /// own time.
    pub fn talk(&mut self, on: bool) {
        self.talking = on;
    }

    /// Puts mic `j` where `heard` was worked out for ([`Room::hear`]), over the next block. Its hiss
    /// is its own, and stays as loud.
    pub fn put(&mut self, j: usize, heard: &Heard) {
        let (n, rate) = (self.hiss.len(), self.rate);
        for (i, v) in heard.voice.iter().enumerate() {
            for (group, x) in [(DIRECT, &v.direct), (EARLY, &v.early), (LATE, &v.late)] {
                self.heard.route(i, group * n + j, self.plan.parts(x));
            }
        }
        let shape = |x: &[f64], knee: f64| convolved(x, &shaped(fall(knee), rate));
        self.heard.route(BREATH, BREATHS * n + j, self.plan.parts(&heard.voice[0].whole()));
        self.heard.route(LINES, POINTS * n + j, self.plan.parts(&heard.hum));
        self.heard.route(HUMS, POINTS * n + j, self.plan.parts(&shape(&heard.hum, HUM_KNEE)));
        self.heard.route(FAN, POINTS * n + j, self.plan.parts(&shape(&heard.fan, FAN_KNEE)));
        for (k, x) in heard.bed.iter().enumerate() {
            self.heard.route(BED + k, TONE * n + j, self.plan.parts(x));
        }
    }

    fn wanted(&self) -> Gains {
        let (c, l) = (&self.conditions, &self.levels);
        let on = |x: Option<f64>| x.map_or(0.0, crate::level);
        let (hum, fan) = (on(c.hum), on(c.fan));
        let talk = if self.talking { 1.0 } else { 0.0 };
        Gains {
            voice: talk * self.levels.loud(c),
            breath: talk
                * on(c.breaths)
                * l.breath
                * (1.0 + hum * hum * l.hum_low + fan * fan * l.fan_low).sqrt(),
            sway: if c.sway { 1.0 } else { 0.0 },
            wall: crate::level(c.wall),
            hum: hum * l.hum,
            fan: fan * l.fan,
            hiss: crate::level(-c.hiss),
            rumble: on(c.rumble) * l.rumble,
        }
    }

    /// The talker's own voice from the start, as it goes into the room, for the tests: 3 s of it.
    #[cfg(test)]
    pub(super) fn dry(&mut self) -> Vec<f64> {
        let mut talker = Talker::new(mix(self.seed), self.rate);
        let g = self.levels.loud(&self.conditions);
        let c = self.conditions;
        (0..3 * self.rate).map(|_| g * talker.next(c.pitch, c.breath_part).0).collect()
    }

    /// The next `n` frames.
    pub fn read(&mut self, n: usize) -> Take {
        let mut out = Take::silent(self.hiss.len(), n, self.rate);
        let mut at = 0;
        while at < n {
            if self.used == self.plan.block() {
                self.block(true);
                self.used = 0;
            }
            let m = (n - at).min(self.plan.block() - self.used);
            for (to, from) in out.parts_mut().into_iter().zip(self.made.parts()) {
                for (to, from) in to.iter_mut().zip(from) {
                    to[at..at + m].copy_from_slice(&from[self.used..self.used + m]);
                }
            }
            out.speaking[at..at + m].copy_from_slice(&self.made.speaking[self.used..self.used + m]);
            at += m;
            self.used += m;
        }
        out
    }

    /// A block more, the talker's clock running or not.
    fn block(&mut self, clock: bool) {
        let (b, n) = (self.plan.block(), self.hiss.len());
        let rate = self.rate;
        let (was, to) = (self.gains, self.wanted());
        let c = self.conditions;
        let loud = white(rate);
        let mut made = Take::silent(n, b, rate);
        let mut x = vec![vec![0.0; b]; BED + self.walls.len()];
        let mut own = vec![vec![0.0; b]; 2 * n];
        for k in 0..b {
            let g = was.toward(&to, (k + 1) as f64 / b as f64);
            let t = self.t as f64 / rate as f64;
            self.t += 1;
            let breath = if clock {
                let secs = self.talker.t as f64 / rate as f64;
                let (v, open, speaking) = self.talker.next(c.pitch, c.breath_part);
                made.speaking[k] = speaking && self.talking;
                if g.sway > 0.0 && v != 0.0 {
                    for (x, w) in x.iter_mut().zip(swayed(self.seed, secs)) {
                        x[k] = g.voice * v * g.sway * w;
                    }
                }
                x[0][k] += g.voice * v * (1.0 - g.sway);
                open
            } else {
                0.0
            };
            x[BREATH][k] = g.breath * breath * loud * self.noise[BREATH].uniform();
            for ((hz, a), phase) in HUM.iter().zip(&self.hum) {
                x[LINES][k] += g.hum * a * libm::sin(TAU * (hz * t + phase));
            }
            x[HUMS][k] = g.hum * 0.3 * loud * self.noise[HUMS].uniform();
            x[FAN][k] = g.fan * loud * self.noise[FAN].uniform();
            for (i, w) in self.walls.iter().enumerate() {
                let g = self.levels.bed * if w.near { g.wall } else { 1.0 };
                x[BED + i][k] = g * loud * self.noise[BED + i].uniform();
            }
            for j in 0..n {
                let each = self.levels.each[j];
                made.own[j][k] = each * g.hiss * loud * self.hiss[j].uniform();
                own[n + j][k] = each * g.rumble * loud * self.rumble[j].uniform();
            }
        }
        self.gains = to;
        let mut y = vec![vec![0.0; b]; GROUPS * n];
        self.heard.run(&x, &mut y);
        for j in 0..n {
            own[j].copy_from_slice(&y[TONE * n + j]);
            made.direct[j].copy_from_slice(&y[DIRECT * n + j]);
            made.early[j].copy_from_slice(&y[EARLY * n + j]);
            made.late[j].copy_from_slice(&y[LATE * n + j]);
            made.breaths[j].copy_from_slice(&y[BREATHS * n + j]);
        }
        let mut z = vec![vec![0.0; b]; 2 * n];
        self.shapes.run(&own, &mut z);
        for j in 0..n {
            for k in 0..b {
                made.room[j][k] = z[j][k] + y[POINTS * n + j][k];
                made.own[j][k] += z[n + j][k];
            }
        }
        self.made = made;
    }
}

/// White noise's peak for an RMS of 1 over 0 to [`TOP`], at any rate: it's as loud a hertz.
fn white(rate: u32) -> f64 {
    (3.0 * rate as f64 / (2.0 * TOP)).sqrt()
}

fn longest(h: &Heard) -> usize {
    let all = h.voice.iter().map(|v| v.direct.len()).chain(h.bed.iter().map(Vec::len));
    all.chain([h.hum.len(), h.fan.len()]).max().unwrap_or(0)
}
