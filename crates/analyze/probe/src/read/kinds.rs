//! The readings the packs asked for (assay's milestone 4): what a tone makes at a frequency and how
//! finely it's rounded, a gate that chatters, what a limiter lets by, what's done between two channels,
//! and an echo's repeats.

use super::*;

/// Under this, beside the impulse that went in, a repeat isn't heard, dB.
const REPEAT_DB: f64 = -90.0;
/// How long an echo is quiet between one repeat and the next, at the least, seconds: a gap shorter than
/// this is the same repeat still sounding.
const REPEAT_GAP_SECS: f64 = 0.001;
/// Where a tail is said to have ended, under its loudest sample, dB.
const TAIL_DB: f64 = -60.0;
/// How far a gain turns before it has turned, dB.
const TURN_DB: f64 = 1.0;

impl Run<'_> {
    /// The level at one frequency with a tone of another in, against the tone that went in.
    pub(super) fn product(&mut self, c: &Check) -> Result<Reading, String> {
        let (rate, n) = (self.rate, self.rate as usize);
        let (at, hz) = (c.at_hz.unwrap_or(1000.0), c.tone_hz.unwrap_or(1000.0));
        if let Some(f) = [at, hz].into_iter().find(|f| f.fract() != 0.0) {
            return Err(format!("it's read over a second, so it wants whole Hz, not {f}"));
        }
        let (dbfs, lead) = (c.at_dbfs.unwrap_or(QUIET_DB), self.n(c.settle_secs.unwrap_or(SETTLE_SECS)));
        let on = self.play(format!("a second of {hz} Hz at {dbfs} dBFS after {lead}"), || {
            sine(hz, level(dbfs), lead + n, rate)
        })?;
        let (got, floor) = (tone(&on.y, at, rate, lead, n).0, db(measure::peak(&on.y)) + on.rel);
        number(db(got) - dbfs, floor.max(on.abs) - dbfs, DFT)
    }

    /// How finely it's rounded: what isn't the tone, taken for a rounding's error.
    pub(super) fn bits(&mut self, c: &Check) -> Result<Reading, String> {
        let (rate, n) = (self.rate, self.rate as usize);
        let (dbfs, lead) =
            (c.at_dbfs.unwrap_or(self.plan.ceiling_dbfs), self.n(c.settle_secs.unwrap_or(SETTLE_SECS)));
        // No two samples of it alike, so every step is met.
        let hz = telling(c.at_hz.unwrap_or(1000.0), n, rate);
        let on = self.play(format!("a second of {hz} Hz at {dbfs} dBFS after {lead}"), || {
            sine(hz, level(dbfs), lead + n, rate)
        })?;
        let a = tone(&on.y, hz, rate, lead, n).0;
        if db(a) <= on.abs {
            return Err("nothing of the tone came back".into());
        }
        let ratio = measure::thd_n(&on.y, hz, rate, lead, n).max(level(on.rel));
        // An error spread evenly over a step has the step's size over √12, and full scale is 2 of it.
        let bits = libm::log2(2.0 / (ratio * a / 2f64.sqrt() * 12f64.sqrt()));
        let mut r = number(bits, None, "error-as-a-step")?;
        r.notes.push(("tone_hz", hz));
        Ok(r)
    }

    /// How often the gain on a steady tone turns round.
    pub(super) fn chatter(&mut self, c: &Check) -> Result<Reading, String> {
        let on = self.carrier(c)?;
        let track = measure::track(&on.y[self.n(SETTLE_SECS)..], self.rate as f64 / 48.0, self.rate, 48);
        let gain = track.iter().map(|t| db(t.0).max(on.abs));
        // The last place it turned, or went on to, and which way it was going.
        let (mut far, mut up, mut turns, mut first) = (None::<f64>, None::<bool>, 0u32, 0.0);
        for (k, g) in gain.enumerate() {
            let was = *far.get_or_insert(g);
            match up {
                Some(true) if g > was => far = Some(g),
                Some(false) if g < was => far = Some(g),
                _ if (g - was).abs() > TURN_DB => {
                    if up.is_some() {
                        turns += 1;
                        if turns == 1 {
                            first = k as f64 * 48.0 / self.rate as f64;
                        }
                    }
                    (up, far) = (Some(g > was), Some(g));
                }
                _ => {}
            }
        }
        let mut r = number(turns as f64, None, "level-track")?;
        if turns > 0 {
            r.notes.push(("first_at_secs", first));
        }
        Ok(r)
    }

    /// The largest true peak out of anything the gates play.
    pub(super) fn loudest(&mut self) -> Result<Reading, String> {
        let (mut worst, mut floor) = ((f64::NEG_INFINITY, 0), f64::NEG_INFINITY);
        for (k, (name, x)) in rigs::trials(self.rate).into_iter().enumerate() {
            let back = self.way.play(&format!("trial: {name}"), &[&x])?;
            let peak = db(analyze_loudness::true_peak(&back.y[0], self.rate));
            if peak > worst.0 {
                worst = (peak, k);
            }
            floor = floor.max(back.abs);
        }
        let mut r = number(worst.0, floor, "bs.1770-true-peak")?;
        r.notes.push(("trial", worst.1 as f64));
        Ok(r)
    }

    /// What's done between two channels: noise in both, the same or not.
    pub(super) fn between(&mut self, c: &Check) -> Result<Reading, String> {
        if !self.way.two() {
            return Err("it takes one channel: [process] says channels = 1".into());
        }
        let (n, dbfs) = (self.rate as usize, c.at_dbfs.unwrap_or(QUIET_DB));
        let noise = |seed: u64| signal::noise(n, level(dbfs), seed);
        // The one in both is the one `balance` plays, under its name.
        let (what, l, r) = if c.measure == Measure::Side {
            ("both", noise(41), noise(41))
        } else {
            ("one in each", noise(41), noise(43))
        };
        let back = self.way.play(&format!("noise in stereo at {dbfs} dBFS: {what}"), &[&l, &r])?;
        let (y, floor) = (&back.y, back.abs);
        let of = |a: &[f64], b: &[f64], by: f64| -> Vec<f64> {
            a.iter().zip(b).map(|(a, b)| 0.5 * (a + by * b)).collect()
        };
        let mid = db(measure::rms(&of(&y[0], &y[1], 1.0)));
        match c.measure {
            Measure::Side => {
                if mid <= floor {
                    return Err("nothing came back that's the same in both".into());
                }
                number(db(measure::rms(&of(&y[0], &y[1], -1.0))) - mid, floor - mid, "rms")
            }
            Measure::FoldDown => {
                let was = db(measure::rms(&of(&l, &r, 1.0)));
                number(mid - was, floor - was, "rms")
            }
            _ => {
                let late = self.late("what's left")?;
                let (mut left, mut was) = (0.0, 0.0);
                for (x, y) in [(&l, &y[0]), (&r, &y[1])] {
                    for (x, y) in x.iter().zip(&y[late..]) {
                        left += (y - x) * (y - x);
                        was += x * x;
                    }
                }
                number(db((left / was).sqrt()), back.rel, "null")
            }
        }
    }

    /// An impulse, and what follows it for `secs`, against the impulse: 1 is all of it.
    fn struck(&mut self, c: &Check) -> Result<Vec<f64>, String> {
        let (n, top) = (self.n(c.secs.unwrap_or(4.0)), LINEAR_DB.min(self.plan.ceiling_dbfs));
        let on = self.play(format!("an impulse at {top} dBFS, heard over {n}"), || {
            signal::impulse(n, 0, level(top))
        })?;
        Ok(on.y.iter().map(|v| v / level(top)).collect())
    }

    /// Where each repeat of an impulse is, its first sample to its last. What's within a gap of the
    /// impulse itself isn't one: it's the sound going by.
    fn repeats(&self, h: &[f64]) -> Vec<(usize, usize)> {
        let (gap, least) = (self.n(REPEAT_GAP_SECS), level(REPEAT_DB));
        let mut found: Vec<(usize, usize)> = vec![];
        for (k, _) in h.iter().enumerate().filter(|(_, v)| v.abs() > least) {
            match found.last_mut() {
                Some(last) if k - last.1 <= gap => last.1 = k,
                _ => found.push((k, k)),
            }
        }
        let by = self.plan.process.latency_samples.unwrap_or(0) as usize;
        found.retain(|r| r.0 > by + gap);
        found
    }

    /// `at` is which repeat, unless it's darkening, whose check says.
    pub(super) fn echo(&mut self, c: &Check, at: f64) -> Result<Reading, String> {
        let h = self.struck(c)?;
        let found = self.repeats(&h);
        if c.measure == Measure::Tail {
            let top = measure::peak(&h) * level(TAIL_DB);
            let last = h.iter().rposition(|v| v.abs() > top).ok_or("nothing came back")?;
            if last > h.len() * 9 / 10 {
                let secs = h.len() as f64 / self.rate as f64;
                return Err(format!(
                    "still sounding after {secs} s: listen for longer (secs), or it never ends"
                ));
            }
            return number(last as f64 / self.rate as f64, None, "last-over-60-db-down");
        }
        let which = if c.measure == Measure::Darkening { c.repeat.unwrap_or(2) } else { at as usize };
        let one = |n: usize| {
            let r = found.get(n - 1).copied();
            r.ok_or(format!("repeat {n} isn't heard over {REPEAT_DB} dB: there's {}", found.len()))
        };
        let (from, to) = one(which)?;
        let by = self.plan.process.latency_samples.unwrap_or(0) as f64;
        match c.measure {
            Measure::RepeatTime => {
                number((from + measure::peak_at(&h[from..=to])) as f64 - by, None, "largest-sample")
            }
            Measure::RepeatLevel => {
                let whole = h[from..=to].iter().map(|v| v * v).sum::<f64>().sqrt();
                number(db(whole), REPEAT_DB, "energy")
            }
            _ => {
                let hz = c.at_hz.unwrap_or(1000.0);
                // Each to where the next begins, so all it left ringing is in it.
                let end = found.get(which).map_or(h.len(), |r| r.0);
                let [now, was] = [&h[from..end], &h[one(which - 1)?.0..from]]
                    .map(|h| db(measure::response(h, hz, self.rate).gain));
                if was.min(now) < REPEAT_DB {
                    return Err(format!("there's nothing of it at {hz} Hz"));
                }
                number(now - was, None, "impulse")
            }
        }
    }
}
