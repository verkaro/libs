//! The readings of what moves a sound, wears it, or changes its pitch, and the de-esser's times (assay's
//! milestone 4, part 3).

use std::f64::consts::{PI, TAU};

use analyze_testkit::measure::{Spectrum, Window, spectrum};

use super::*;

/// The steady voice under an ess, Hz and dBFS.
const VOICE_HZ: f64 = 1000.0;
const VOICE_DB: f64 = -20.0;
/// How long a stretch an ess's level is read over, seconds: no time is told closer than this.
const ESS_SECS: f64 = 0.001;
/// How deep a dip is a notch, under what's either side of it, dB.
const NOTCH_DB: f64 = 10.0;
/// The sung sound's pitch, and its one resonance and how wide.
const SUNG_HZ: f64 = 55.0;
const FORMANT_HZ: f64 = 1000.0;
const FORMANT_WIDE_HZ: f64 = 300.0;
/// Wow is slower than this and flutter faster, Hz (AES6).
const WOW_TO_HZ: f64 = 6.0;

/// `sin(πx) / πx`.
fn sinc(x: f64) -> f64 {
    if x == 0.0 { 1.0 } else { libm::sin(PI * x) / (PI * x) }
}

/// The amplitude of a tone of `hz` in the middle of `x` with another of `under` beside it: the least
/// squares of the two, so neither is taken for the other however short the stretch. The other may be
/// growing or dying away as it goes: what turns the whole sound down moves the voice too, and a voice 40 dB
/// over the ess, moved 2%, isn't to be heard as ess (a release of 50 ms read 45 without it).
fn beside_a_voice(x: &[f64], hz: f64, under: f64, rate: u32) -> f64 {
    const N: usize = 8;
    let half = 0.5 * x.len() as f64;
    let row = |k: usize| {
        let [a, b] = [hz, under].map(|f| TAU * f * k as f64 / rate as f64);
        let t = (k as f64 + 0.5 - half) / half;
        let (c, s) = (libm::cos(b), libm::sin(b));
        [libm::cos(a), libm::sin(a), c, s, t * c, t * s, t * t * c, t * t * s]
    };
    let mut m = [[0.0f64; N + 1]; N];
    for (k, v) in x.iter().enumerate() {
        let r = row(k);
        for i in 0..N {
            (0..N).for_each(|j| m[i][j] += r[i] * r[j]);
            m[i][N] += r[i] * v;
        }
    }
    for i in 0..N {
        let top = m[i];
        for (j, row) in m.iter_mut().enumerate() {
            if j != i {
                let k = row[i] / top[i];
                row.iter_mut().zip(&top).for_each(|(v, t)| *v -= k * t);
            }
        }
    }
    (m[0][N] / m[0][0]).hypot(m[1][N] / m[1][1])
}

/// A pitch from one frequency to another, cents.
fn cents(from: f64, to: f64) -> f64 {
    1200.0 * libm::log2(to / from)
}

/// How long after `from` the gain is last short of 63% of the way from `was` to `end`, seconds. The last,
/// and not the first it's there: when an ess stops, a de-esser's own band rings for half a millisecond, far
/// over the quiet ess that's read, and would be taken for the gain come back.
pub(super) fn last_short_of(gain: &[(f64, f64)], (from, to): (f64, f64), was: f64, end: f64) -> Option<f64> {
    if (end - was).abs() < 0.1 {
        return None;
    }
    let there = was + (end - was) * (1.0 - libm::exp(-1.0));
    let inside: Vec<_> = gain.iter().filter(|g| g.0 > from && g.0 <= to).collect();
    let short = inside.iter().rposition(|g| (g.1 - there) * (end - was) < 0.0);
    let Some(k) = short else { return Some(0.0) };
    let (a, b) = (inside[k], inside.get(k + 1)?);
    Some(a.0 + (b.0 - a.0) * (there - a.1) / (b.1 - a.1) - from)
}

/// Where the resonance is that the tones of `x` lie under: the top of a parabola, in octaves and dB,
/// through the loudest and its neighbours.
fn resonance(x: &[f64], rate: u32) -> Option<f64> {
    let (mut found, _) = Spectrum::new(x, rate, Window::BlackmanHarris).tones(1e-6, 400);
    found.sort_by(|a, b| a.hz.total_cmp(&b.hz));
    let top = (0..found.len()).max_by(|&a, &b| found[a].amp.total_cmp(&found[b].amp))?;
    let [a, b, c] = found.get(top.checked_sub(1)?..top + 2)? else { return None };
    let at = [a, b, c].map(|t| (libm::log2(t.hz / b.hz), db(t.amp)));
    let ([(p, u), (_, v), (q, w)], half) = (at, 0.5);
    // Through (p, u), (0, v), (q, w).
    let bend = ((w - v) / q - (u - v) / p) / (q - p);
    let slope = (u - v) / p - bend * p;
    (bend < 0.0).then(|| b.hz * libm::exp2(-half * slope / bend))
}

impl Run<'_> {
    /// How loud an ess is under a steady voice, at every place in a burst, as `burst` has it.
    pub(super) fn ess(&mut self, c: &Check) -> Result<Burst, String> {
        let (late, rate) = (self.late("an ess")?, self.rate);
        let hz = c.at_hz.unwrap_or(6000.0);
        let (lo, hi) = (c.from_dbfs.unwrap_or(-60.0), c.at_dbfs.unwrap_or(-12.0));
        let (parts, len) = self.parts(c, hz, lo, hi)?;
        let room = self.room();
        let on =
            self.play(format!("an ess of {hz} Hz, {lo} to {hi} dBFS, under a voice over {len}"), || {
                let mut x = sine(hz, 1.0, len, rate);
                for p in &parts {
                    x[p.start..p.start + p.len].iter_mut().for_each(|v| *v *= level(p.db));
                }
                x.iter_mut().zip(sine(VOICE_HZ, level(VOICE_DB), len, rate)).for_each(|(x, v)| *x += v);
                x.resize(len + room, 0.0);
                x
            })?;
        let (n, hop) = (self.n(ESS_SECS), self.n(ESS_SECS / 8.0).max(1));
        let mut gain = vec![];
        for p in &parts {
            let y = &on.y[late + p.start..][..p.len];
            for k in (0..=p.len - n).step_by(hop) {
                let a = beside_a_voice(&y[k..k + n], hz, VOICE_HZ, rate);
                gain.push(((p.start as f64 + k as f64 + 0.5 * n as f64) / rate as f64, db(a) - p.db));
            }
        }
        Ok(Burst { signal: self.bursts(parts), gain, hz })
    }

    /// The dips in what a still process does to every frequency.
    pub(super) fn notches(&mut self) -> Result<Reading, String> {
        self.needs_impulse()?;
        let h = &self.gates.impulse;
        let hz = self.rate as f64 / h.len() as f64;
        let bins: Vec<f64> = spectrum(h).iter().map(|v| db(*v)).collect();
        let (from, to) = ((20.0 / hz).ceil() as usize, (0.45 * self.rate as f64 / hz) as usize);
        let (mut count, mut top, mut dip) = (0, f64::MIN, f64::MAX);
        for v in &bins[from..=to] {
            if dip < top - NOTCH_DB {
                // Down in one: out of it once it's as far up again.
                dip = dip.min(*v);
                if *v > dip + NOTCH_DB {
                    count += 1;
                    (top, dip) = (*v, f64::MAX);
                }
            } else {
                top = top.max(*v);
                dip = *v;
            }
        }
        number(count as f64, None, "impulse")
    }

    /// How far the speed wanders, slowly or quickly: its RMS, a part of a hundred.
    pub(super) fn wander(&mut self, c: &Check) -> Result<Reading, String> {
        let on = self.carrier(c)?;
        let (rate, lead) = (self.rate, self.n(SETTLE_SECS));
        let (hz, per) = (rate as f64 / 48.0, rate as f64 / 48.0);
        let track = measure::track(&on.y[lead..], hz, rate, 48);
        if track.iter().any(|t| db(t.0) < on.abs) {
            return Err("the tone goes away altogether".into());
        }
        let speed: Vec<f64> =
            measure::cents(&track, hz, rate, 48).iter().map(|c| libm::exp2(c / 1200.0) - 1.0).collect();
        let (n, mean) = (speed.len(), measure::dc(&speed));
        let shaped: Vec<f64> = speed
            .iter()
            .enumerate()
            .map(|(k, v)| (v - mean) * (0.5 - 0.5 * libm::cos(TAU * (k as f64 + 0.5) / n as f64)))
            .collect();
        let (low, high) = if c.measure == Measure::Wow { (0.5, WOW_TO_HZ) } else { (WOW_TO_HZ, 100.0) };
        let mut sum = 0.0;
        for (k, a) in spectrum(&shaped).iter().enumerate() {
            let f = k as f64 * per / n as f64;
            if f >= low && f < high {
                // What the track's own window, four hops of it, and the hop it's differenced over take off.
                let x = 4.0 * f / per;
                let a = a / (sinc(x) / (1.0 - x * x) * sinc(f / per));
                sum += 0.5 * a * a;
            }
        }
        // The Hann window lets three eighths of the power by.
        let least = 100.0 * level(on.rel);
        number(100.0 * (sum / 0.375).sqrt(), least.max(1e-7), "phase-track")
    }

    /// What's heard of nothing: a third of an octave of it, or how often it crackles.
    pub(super) fn of_silence(&mut self, c: &Check) -> Result<Reading, String> {
        let (rate, lead, n) = (self.rate, self.n(SETTLE_SECS), self.n(c.secs.unwrap_or(8.0)));
        let on = self.play(format!("silence, heard over {n}"), || vec![0.0; lead + n])?;
        let y = &on.y[lead..];
        if c.measure == Measure::Crackle {
            let mut found = analyze_defects::find(&[y], rate);
            found.retain(|d| db(d.peak) > CLICK_DB);
            return number(found.len() as f64 * rate as f64 / n as f64, None, "defects");
        }
        let (hz, sixth) = (c.at_hz.unwrap_or(1000.0), libm::exp2(1.0 / 6.0));
        let near = |k: usize| (hz / sixth..hz * sixth).contains(&(k as f64 * rate as f64 / n as f64));
        let sum: f64 = spectrum(y).iter().enumerate().filter(|(k, _)| near(*k)).map(|(_, a)| a * a).sum();
        number(db(sum.sqrt()), on.abs, "third-octave")
    }

    /// A pitch, a resonance, or a length: what comes out against what went in.
    pub(super) fn pitched(&mut self, c: &Check) -> Result<Reading, String> {
        let (rate, lead, n) = (self.rate, self.n(c.settle_secs.unwrap_or(SETTLE_SECS)), self.rate as usize);
        let sung = c.measure == Measure::Formant;
        let (hz, dbfs) = (c.at_hz.unwrap_or(1000.0), c.at_dbfs.unwrap_or(QUIET_DB));
        let on = if sung {
            self.play(format!("a sung sound at {dbfs} dBFS after {lead}"), || {
                signal::sung(SUNG_HZ, FORMANT_HZ, FORMANT_WIDE_HZ, level(dbfs), lead + n, rate)
            })?
        } else {
            self.play(format!("a pitch of {hz} Hz at {dbfs} dBFS after {lead}"), || {
                sine(hz, level(dbfs), lead + n, rate)
            })?
        };
        let by = on.got as f64 / on.x.len() as f64;
        if c.measure == Measure::Length {
            return number(by, None, "samples");
        }
        // As far in as it settles, however much shorter it's come out.
        let y = &on.y[..on.got.min(on.y.len())];
        let y = &y[((lead as f64 * by.min(1.0)) as usize).min(y.len())..];
        if y.len() < rate as usize / 4 || measure::peak(y) < level(on.abs) {
            return Err("there's too little of it to read".into());
        }
        if sung {
            let [was, now] = [&on.x[lead..], y].map(|x| resonance(x, rate));
            let (was, now) = was.zip(now).ok_or("no resonance is left in it")?;
            return number(cents(was, now), None, "envelope-peak");
        }
        let (found, _) = Spectrum::new(y, rate, Window::BlackmanHarris).tones(measure::peak(y) * 0.01, 1);
        let heard = found.first().ok_or("there's no pitch in it")?;
        let mut r = number(cents(hz, heard.hz), None, "largest-peak")?;
        r.notes.push(("heard_hz", heard.hz));
        Ok(r)
    }
}
