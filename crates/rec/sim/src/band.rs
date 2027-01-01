//! A deterministic stand-in for musicians playing into the inputs. It gives a per-track peak
//! level in dBFS for any moment, following a looping song form with a drum pattern, bass,
//! guitars, keys and vocal. It isn't audio: it only has to make meters behave like real sources.

use std::f64::consts::PI;

const V_KICK: usize = 0;
const V_SNARE: usize = 1;
const V_HATS: usize = 2;
const V_BASS: usize = 3;
const V_GTR_L: usize = 4;
const V_GTR_R: usize = 5;
const V_KEYS: usize = 6;
const V_VOX: usize = 7;

struct Section {
    name: &'static str,
    bars: i64,
    /// A dB offset for the whole band.
    gain: f64,
    vocal: bool,
    /// False: only hats, guitar L and keys play (the intro).
    full: bool,
}

const SONG: [Section; 8] = [
    Section { name: "intro", bars: 4, gain: -6.0, vocal: false, full: false },
    Section { name: "verse", bars: 8, gain: -2.0, vocal: true, full: true },
    Section { name: "chorus", bars: 8, gain: 2.0, vocal: true, full: true },
    Section { name: "verse", bars: 8, gain: -2.0, vocal: true, full: true },
    Section { name: "chorus", bars: 8, gain: 2.0, vocal: true, full: true },
    Section { name: "bridge", bars: 4, gain: 0.0, vocal: false, full: true },
    Section { name: "chorus", bars: 8, gain: 3.0, vocal: true, full: true },
    Section { name: "outro", bars: 4, gain: -4.0, vocal: false, full: true },
];

/// The number of sections in one pass of the song (a demo mark each).
pub const SECTIONS: usize = SONG.len();

/// What a track plays: 0 kick to 7 vocal, the first eight tracks in that order; the layers above
/// are room mics and doubles, shuffled.
pub fn kind_of(track: usize) -> usize {
    let layer = track / 8;
    if layer > 0 { (track + layer * 3) % 8 } else { track % 8 }
}

/// Names for the demo's tracks, to match what each plays (`kind_of`), so the strips read like a
/// session's: the first eight are the band, the next layers the doubles and mics.
pub fn demo_track_names(n: usize) -> Vec<String> {
    const BAND: [&str; 8] = ["Kick", "Snare", "Hats", "Bass DI", "Gtr L", "Gtr R", "Keys", "Lead vox"];
    const LAYERS: [[&str; 8]; 3] = [
        ["Kick out", "Snare btm", "OH L", "Bass amp", "Gtr L dbl", "Gtr R dbl", "Piano", "Vox dbl"],
        ["Kick sub", "Snare top", "OH R", "Bass sub", "Gtr L amp", "Gtr R amp", "Pad", "Harmony 1"],
        ["Room L", "Room R", "Tom 1", "Tom 2", "Gtr L ac", "Gtr R ac", "Organ", "Harmony 2"],
    ];
    (0..n)
        .map(|i| {
            let (layer, kind) = (i / 8, kind_of(i));
            match layer {
                0 => BAND[kind].to_string(),
                1..=3 => LAYERS[layer - 1][kind].to_string(),
                _ => format!("{} {}", BAND[kind], layer + 1),
            }
        })
        .collect()
}

/// The bars in one pass of the song.
pub fn song_bars() -> i64 {
    SONG.iter().map(|s| s.bars).sum()
}

fn section_at(bar: i64) -> &'static Section {
    let bar = bar.rem_euclid(song_bars());
    let mut b = bar;
    for s in &SONG {
        if b < s.bars {
            return s;
        }
        b -= s.bars;
    }
    &SONG[0]
}

/// A 16-step (sixteenth-note) bar pattern.
#[derive(Clone, Copy)]
struct Pattern(u16);

impl Pattern {
    fn on(self, step: i64) -> bool {
        self.0 & (1 << step) != 0
    }
}

fn steps(idx: &[i64]) -> Pattern {
    Pattern(idx.iter().fold(0, |p, i| p | 1 << i))
}

/// The band: its tempo, and the seed its playing varies by.
#[derive(Clone, Copy, Debug)]
pub struct Band {
    pub bpm: f64,
    pub seed: u64,
}

impl Band {
    pub fn bar_seconds(&self) -> f64 {
        4.0 * 60.0 / self.bpm
    }

    /// The start time of each section in one pass of the song.
    pub fn section_starts(&self) -> Vec<f64> {
        let mut bar = 0;
        SONG.iter()
            .map(|s| {
                let t = bar as f64 * self.bar_seconds();
                bar += s.bars;
                t
            })
            .collect()
    }

    /// A stable pseudo-random number in [0, 1) for (track, n, salt).
    fn rnd(&self, track: usize, n: i64, salt: u64) -> f64 {
        let h = core_rng::mix(
            self.seed
                ^ (track as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
                ^ (n as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F)
                ^ salt.wrapping_mul(0x1656_67B1_9E37_79F9),
        );
        (h >> 11) as f64 / (1u64 << 53) as f64
    }

    /// The input's peak level in dBFS for a track at time t (seconds).
    pub fn level(&self, track: usize, t: f64) -> f64 {
        let layer = track / 8;
        let kind = kind_of(track);

        let sixteenth = 60.0 / self.bpm / 4.0;
        let step_abs = (t / sixteenth).floor() as i64;
        let bar = step_abs / 16;
        let sec = section_at(bar);
        let chorus = sec.name == "chorus";

        let floor = -64.0 + 3.0 * self.rnd(track, (t * 25.0) as i64, 1); // mic hiss flicker
        if !sec.full && kind != V_HATS && kind != V_GTR_L && kind != V_KEYS {
            return floor;
        }

        // The most recent active step of a pattern, up to 16 steps back.
        let last_hit = |p: &dyn Fn(i64, i64) -> bool| -> Option<(f64, i64)> {
            (0..16)
                .map(|back| step_abs - back)
                .take_while(|&s| s >= 0)
                .find(|&s| p(s / 16, s % 16))
                .map(|s| (t - s as f64 * sixteenth, s))
        };
        let hit_level = |peak: f64, decay_db_per_s: f64, p: &dyn Fn(i64, i64) -> bool| -> f64 {
            match last_hit(p) {
                None => floor,
                Some((since, n)) => {
                    let v = peak + sec.gain + 4.0 * (self.rnd(track, n, 3) - 0.5) - decay_db_per_s * since;
                    v.max(floor)
                }
            }
        };

        let mut v = match kind {
            V_KICK => hit_level(-7.0, 90.0, &|bar, st| {
                steps(&[0, 8]).on(st) || (st == 10 && self.rnd(track, bar, 5) < 0.5)
            }),
            V_SNARE => hit_level(-8.0, 70.0, &|bar, st| {
                steps(&[4, 12]).on(st) || ((st == 7 || st == 15) && self.rnd(track, bar * 16 + st, 6) < 0.25)
            }),
            V_HATS => {
                let p = if chorus { Pattern(0xFFFF) } else { steps(&[0, 2, 4, 6, 8, 10, 12, 14]) };
                hit_level(-20.0, 150.0, &|_, st| p.on(st))
            }
            V_BASS => hit_level(-13.0, 10.0, &|_, st| steps(&[0, 3, 6, 8, 11, 14]).on(st)),
            V_GTR_L | V_GTR_R => {
                let p = if chorus { steps(&[0, 4, 8, 12]) } else { steps(&[0, 8]) };
                let peak = if kind == V_GTR_R { -13.5 } else { -12.0 };
                hit_level(peak, 8.0, &|_, st| p.on(st))
            }
            V_KEYS => {
                let base = if sec.name == "bridge" { -14.0 } else { -21.0 };
                base + sec.gain + 3.0 * (2.0 * PI * t / 8.0 + track as f64).sin()
            }
            V_VOX => {
                let mut v = floor;
                if sec.vocal && bar % 4 != 3 {
                    // a breath every fourth bar
                    let syl = (t * 4.2) as i64;
                    let frac = t * 4.2 - syl as f64;
                    let env = 1.0 - 0.65 * frac;
                    v = -13.0 + sec.gain + 20.0 * env.log10() + 5.0 * (self.rnd(track, syl, 7) - 0.5);
                    if chorus && self.rnd(track, syl, 8) < 0.01 && frac < 0.15 {
                        v = 0.5; // the singer leans in: a clip
                    }
                }
                v
            }
            _ => unreachable!(),
        };

        if layer > 0 {
            v -= 5.0 * layer as f64; // room mics and doubles sit lower
        }
        v.min(3.0).max(floor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_are_sane() {
        let b = Band { bpm: 118.0, seed: 1 };
        let (mut clips, mut loud) = (0, 0);
        for i in 0..8 {
            for n in 0..20000 {
                let v = b.level(i, n as f64 / 100.0);
                assert!((-70.0..=3.0).contains(&v), "track {i} level {v} out of range");
                if v >= 0.0 {
                    clips += 1;
                }
                if v > -18.0 {
                    loud += 1;
                }
            }
        }
        assert!(loud > 0, "the band never gets loud");
        assert!(clips <= 400, "the band clips too often: {clips} blocks");
    }
}
