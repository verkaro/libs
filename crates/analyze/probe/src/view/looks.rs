//! The five views.

use std::collections::BTreeMap;
use std::f64::consts::PI;

use analyze_bands::Layout;
use analyze_testkit::measure::{Spectrum, Window, matched, peak, peak_at, phasor, rms};
use core_units::{db_to_gain, gain_to_db_floored, power_to_db};
use serde_json::{Map, Value, json};

use super::{
    Axis, Drawing, Late, Note, Picture, Scale, Series, Sound, Span, Time, View, head, hz, level, num, nums,
    one_rate, opening, said, silent,
};

/// The most samples given one by one.
pub const POINTS: usize = 4096;
/// The width of a step of the curve, in full scales.
const STEP: f64 = 0.01;
/// The fewest cycles a loop is read over: the window's lobe is seven bins to a side, and DC and the second
/// harmonic are as many bins off as there are cycles.
const CYCLES: f64 = 8.0;
/// The quietest a drawing goes, under its loudest.
const DRAWN_DB: f64 = 160.0;
/// Columns a drawing's line is brought down to.
const COLUMNS: usize = 900;

fn axis(label: &str, unit: &str, scale: Scale) -> Axis {
    Axis { label: label.into(), unit: unit.into(), scale }
}

fn view(kind: &'static str, found: Map<String, Value>, says: Vec<String>, drawing: Drawing) -> View {
    View { kind, found, says, drawing, also: Map::new() }
}

/// The lowest and highest of each of `columns` equal parts of `n` samples, of which `x` has the first:
/// not a number where it's ended.
fn columns(x: &[f64], n: usize, columns: usize) -> (Vec<f64>, Vec<f64>) {
    (0..columns)
        .map(|c| {
            let [a, b] = [c, c + 1].map(|c| (c as u64 * n as u64 / columns as u64) as usize);
            let part = x.get(a..b.min(x.len())).unwrap_or(&[]);
            part.iter().fold((f64::NAN, f64::NAN), |(lo, hi), v| (lo.min(*v), hi.max(*v)))
        })
        .unzip()
}

/// `x` over time as a line: every sample, or down and up again in each column.
fn line(name: &str, x: &[f64], n: usize, from_secs: f64, rate: u32) -> Series {
    let at = |k: f64| from_secs + k / rate as f64;
    let points = if n <= POINTS {
        x.iter().enumerate().map(|(k, v)| (at(k as f64), *v)).collect()
    } else {
        let (lo, hi) = columns(x, n, COLUMNS);
        let wide = n as f64 / COLUMNS as f64;
        lo.iter()
            .zip(&hi)
            .enumerate()
            .flat_map(|(c, (lo, hi))| [(c as f64 * wide, *lo), ((c as f64 + 0.5) * wide, *hi)])
            .map(|(k, v)| (at(k), v))
            .filter(|p| p.1.is_finite())
            .collect()
    };
    Series { name: name.into(), points }
}

/// A stretch of a file, or of two on one time base: every sample up to [`POINTS`], and over that the lowest and
/// highest in each of `wide` columns. The trigger is the first file's.
pub fn trace(sounds: &mut [Sound], span: &Span, late: Late, wide: usize) -> Result<View, String> {
    let cut = span.find(&mut sounds[0])?;
    let rate = sounds[0].rate();
    let mut lates = vec![0];
    if let [a, b, ..] = sounds {
        one_rate(a, b)?;
        lates.push(late.find(a, b)?);
    }
    let n = usize::try_from(cut.len).map_err(|e| e.to_string())?;
    let mut traces = vec![];
    let (mut says, mut series) = (vec![], vec![]);
    for (s, late) in sounds.iter_mut().zip(&lates) {
        let from = cut.from.checked_add_signed(*late).ok_or_else(|| {
            format!("{}: {late} samples late, the stretch would start before the file does", s.name())
        })?;
        let x = s.read(from, cut.len)?;
        let mut t = Map::from_iter([("from_sample".to_string(), json!(from))]);
        if n <= POINTS {
            t.insert("values".into(), nums(&x));
        } else {
            let (lo, hi) = columns(&x, n, wide);
            t.insert("lo".into(), nums(&lo));
            t.insert("hi".into(), nums(&hi));
        }
        t.insert("peak".into(), num(peak(&x)));
        t.insert("peak_sample".into(), json!(from + peak_at(&x) as u64));
        says.push(format!(
            "{}, channel {} of {}: {} samples from {from}, peak {} dBFS at {}",
            s.name(),
            s.channel,
            s.channels(),
            x.len(),
            said(peak(&x)),
            from + peak_at(&x) as u64
        ));
        series.push(line(&s.name(), &x, n, cut.from as f64 / rate as f64, rate));
        traces.push(Value::Object(t));
    }
    let mut found = opening(&sounds.iter().collect::<Vec<_>>(), &cut);
    if let Some(l) = lates.get(1) {
        found.insert("late_samples".into(), json!(l));
        found.insert("late_by".into(), json!(late.word()));
    }
    if n > POINTS {
        found.insert("column_samples".into(), num(n as f64 / wide as f64));
    }
    found.insert("traces".into(), traces.into());
    let picture = Picture {
        title: "trace".into(),
        x: axis("time", "s", Scale::Linear),
        y: axis("level", "full scale", Scale::Linear),
        series,
        notes: vec![],
    };
    Ok(view("trace", found, says, Drawing::Lines(vec![picture])))
}

/// The loop a tone draws, or why there's none to read.
struct Loop {
    hz: f64,
    gain: (f64, f64),
    phase: f64,
    area: f64,
    floor: f64,
}

/// The area `y` draws round `x` in a cycle. Only the tone's own part of `y` has any, whatever harmonics it
/// makes, so it follows from the two levels and the angle between them, wherever the samples fall.
fn hysteresis(x: &[f64], y: &[f64], rate: u32) -> Result<Loop, String> {
    const W: Window = Window::BlackmanHarris7;
    if x.len() < 4 * W.lobe() || silent(x) {
        return Err("there's no tone in it".into());
    }
    let (tones, _) = Spectrum::new(x, rate, W).tones(1e-3 * peak(x) * 1e-4, 2);
    let Some(tone) = tones.first() else { return Err("there's no tone in it".into()) };
    let other = tones.get(1).map_or(0.0, |t| t.amp / tone.amp);
    if other > 1e-3 {
        return Err("the input isn't one steady tone".into());
    }
    let cycles = tone.hz * x.len() as f64 / rate as f64;
    if cycles < CYCLES {
        return Err(format!("{cycles:.1} cycles of the input are too few: {CYCLES}"));
    }
    let ((a, b), (c, d)) = (phasor(x, tone.hz, rate, W), phasor(y, tone.hz, rate, W));
    // What a bin of the output holds of nothing in particular: noise, or a format's rounding.
    let mut bins = Spectrum::new(y, rate, W).bins;
    let mid = bins.len() / 2;
    let hiss = *bins.select_nth_unstable_by(mid, f64::total_cmp).1;
    let gain = (a.hypot(b), c.hypot(d));
    Ok(Loop {
        hz: tone.hz,
        gain,
        phase: libm::atan2(b * c - a * d, a * c + b * d).to_degrees(),
        area: PI * (a * d - b * c).abs(),
        floor: PI * gain.0 * (gain.1 * other.max(1e-9) + 4.0 * hiss),
    })
}

/// The second file against the first, as an output against its input: the points in the order they were played
/// (every one up to [`POINTS`], and over that every so many), the curve they make in steps of 0.01 of
/// full scale, and for a steady tone the loop it draws. With [`Late::Mark`] and no stretch named, it
/// starts after the mark.
pub fn xy(x: &mut Sound, y: &mut Sound, span: &Span, late: Late) -> Result<View, String> {
    one_rate(x, y)?;
    let mut span = *span;
    if late == Late::Mark && span.from.is_none() && span.trigger.is_none() {
        span.from = Some(Time::Samples(x.mark()? + head(x.rate())));
    }
    let mut cut = span.find(x)?;
    let (rate, lag) = (x.rate(), late.find(x, y)?);
    let there = cut.from.checked_add_signed(lag).filter(|f| *f < y.frames()).ok_or_else(|| {
        format!("{}: {lag} samples late, it has nothing where the stretch starts", y.name())
    })?;
    cut.len = cut.len.min(y.frames() - there);
    let (a, b) = (x.numbers(cut.from, cut.len)?, y.numbers(there, cut.len)?);

    let every = a.len().div_ceil(POINTS);
    let points: Vec<(f64, f64)> = a.iter().copied().zip(b.iter().copied()).step_by(every).collect();
    let mut steps: BTreeMap<i64, (f64, f64, f64, f64, usize)> = BTreeMap::new();
    for (a, b) in a.iter().zip(&b) {
        let s = steps.entry((a / STEP).round() as i64).or_insert((0.0, 0.0, f64::MAX, f64::MIN, 0));
        *s = (s.0 + a, s.1 + b, s.2.min(*b), s.3.max(*b), s.4 + 1);
    }
    let curve: Vec<[f64; 5]> =
        steps.values().map(|(a, b, lo, hi, n)| [a / *n as f64, b / *n as f64, *lo, *hi, *n as f64]).collect();

    let mut found = opening(&[x, y], &cut);
    found.insert("late_samples".into(), json!(lag));
    found.insert("late_by".into(), json!(late.word()));
    let mut says = vec![format!(
        "{} against {}: {} samples, the second {lag} late; in from {:.6} to {:.6}, out from {:.6} to {:.6}",
        y.name(),
        x.name(),
        a.len(),
        a.iter().copied().fold(f64::MAX, f64::min),
        a.iter().copied().fold(f64::MIN, f64::max),
        b.iter().copied().fold(f64::MAX, f64::min),
        b.iter().copied().fold(f64::MIN, f64::max),
    )];
    match hysteresis(&a, &b, rate) {
        Ok(l) => {
            let open = l.area > l.floor;
            let tone = json!({
                "hz": num(l.hz), "in_dbfs": level(l.gain.0), "out_dbfs": level(l.gain.1), "phase_deg": num(l.phase),
            });
            found.insert("tone".into(), tone);
            found.insert("loop".into(), json!({ "area": num(l.area), "floor": num(l.floor), "open": open }));
            says.push(match open {
                true => format!(
                    "a loop at {}: area {:.3e} full scales squared, the output {:.4} degrees from the input",
                    hz(l.hz),
                    l.area,
                    l.phase
                ),
                false => format!(
                    "no loop at {}: area {:.1e}, under the least this can read, {:.1e}",
                    hz(l.hz),
                    l.area,
                    l.floor
                ),
            });
        }
        Err(why) => {
            found.insert("loop".into(), json!({ "area": null, "reason": why }));
            says.push(format!("no loop read: {why}"));
        }
    }
    found.insert("curve_columns".into(), json!(["in", "out", "lowest", "highest", "samples"]));
    found.insert("curve".into(), curve.iter().map(|c| nums(c)).collect());
    found.insert("points_every".into(), json!(every));
    found.insert("points".into(), points.iter().map(|p| nums(&[p.0, p.1])).collect());
    // Drawn, every sample of the first so many: a line through every fifth would cut corners the sound
    // doesn't, and the curve's middle would hide a loop.
    let points = a.iter().copied().zip(b.iter().copied()).take(POINTS).collect();
    let title = match every {
        1 => "output against input".to_string(),
        _ => format!("output against input, the first {POINTS} samples"),
    };
    let picture = Picture {
        title,
        x: axis("in", "full scale", Scale::Linear),
        y: axis("out", "full scale", Scale::Linear),
        series: vec![Series { name: y.name(), points }],
        notes: vec![],
    };
    Ok(view("xy", found, says, Drawing::Lines(vec![picture])))
}

/// A spectrum as a line on a log scale: the highest bin in each column.
fn drawn(name: &str, s: &Spectrum) -> Series {
    let top = gain_to_db_floored(s.bins.iter().copied().fold(0.0, f64::max));
    let (lo, hi) = (s.hz(1.0).max(10.0), s.rate as f64 / 2.0);
    let mut points: Vec<(f64, f64)> = vec![];
    let mut last = usize::MAX;
    for (k, b) in s.bins.iter().enumerate().skip(1).filter(|(k, _)| s.hz(*k as f64) >= lo) {
        let (at, db) = (s.hz(k as f64), gain_to_db_floored(*b).max(top - DRAWN_DB));
        let column = (libm::log(at / lo) / libm::log(hi / lo) * COLUMNS as f64) as usize;
        match points.last_mut() {
            Some(p) if column == last => {
                if db > p.1 {
                    *p = (at, db);
                }
            }
            _ => points.push((at, db)),
        }
        last = column;
    }
    Series { name: name.into(), points }
}

fn spectra(title: String, series: Vec<Series>, notes: Vec<Note>) -> Picture {
    Picture {
        title,
        x: axis("frequency", "Hz", Scale::Log),
        y: axis("level", "dBFS", Scale::Linear),
        series,
        notes,
    }
}

/// A stretch's spectrum through `window`: its peaks at `least` dBFS or over, loudest first, `most` of them at
/// the most, and every bin if `all`. Levels are a sine's peak.
pub fn spectrum(
    s: &mut Sound,
    span: &Span,
    window: Window,
    least: f64,
    most: usize,
    all: bool,
) -> Result<View, String> {
    let cut = span.find(s)?;
    let x = s.numbers(cut.from, cut.len)?;
    if x.len() < 4 * window.lobe() {
        return Err(format!("{} samples are too few for a {} window", x.len(), window.name()));
    }
    let sp = Spectrum::new(&x, s.rate(), window);
    let (tones, more) = sp.tones(db_to_gain(least), most);
    let mut found = opening(&[s], &cut);
    found.insert("window".into(), json!(window.name()));
    found.insert("bin_hz".into(), num(sp.hz(1.0)));
    found.insert("peak_dbfs".into(), level(peak(&x)));
    found.insert("rms_dbfs".into(), level(rms(&x)));
    found.insert("dc".into(), num(sp.dc));
    let mut says = vec![format!(
        "{}, channel {} of {}: {} samples from {}, {} window, bins of {:.4} Hz; peak {} dBFS, RMS {}",
        s.name(),
        s.channel,
        s.channels(),
        x.len(),
        cut.from,
        window.name(),
        sp.hz(1.0),
        said(peak(&x)),
        said(rms(&x))
    )];
    // Through no window, a tone that's off its bin is smeared over all of them.
    let leaks = window == Window::Rectangular && tones.first().is_some_and(|t| t.off.abs() > 1e-3);
    if leaks {
        let why = "the loudest tone isn't on a bin, so the stretch isn't whole cycles of it, and what it \
                   leaves in every other bin isn't in the sound: take whole cycles, or a window";
        found.insert("leaks".into(), json!(why));
        says.push(why.into());
    }
    found.insert("least_dbfs".into(), json!(least));
    found.insert("peaks".into(), tones.iter().map(|t| json!([num(t.hz), level(t.amp)])).collect());
    found.insert("peaks_left_out".into(), json!(more));
    if all {
        found.insert("bins_dbfs".into(), sp.bins.iter().map(|b| level(*b)).collect());
    }
    says.extend(tones.iter().map(|t| format!("  {:>12}  {:>8} dBFS", hz(t.hz), said(t.amp))));
    if more > 0 {
        says.push(format!("  and {more} more at {least} dBFS or over"));
    }
    let note = |t: &analyze_testkit::measure::Tone| Note {
        at: (t.hz, gain_to_db_floored(t.amp)),
        text: format!("{}, {}", hz(t.hz), said(t.amp)),
    };
    let notes = tones.iter().take(4).map(note).collect();
    let picture = spectra(format!("spectrum, {} window", window.name()), vec![drawn(&s.name(), &sp)], notes);
    Ok(view("spectrum", found, says, Drawing::Lines(vec![picture])))
}

/// A stretch's level in `count` bands, evenly spaced as the ear hears them from `low` to `high` Hz, every
/// 10 ms. In dBFS as a sine's peak.
pub fn bands(s: &mut Sound, span: &Span, count: usize, low: f64, high: f64) -> Result<View, String> {
    let layout = Layout::erb(s.rate(), count, low, high)?;
    let cut = span.find(s)?;
    let x = s.numbers(cut.from, cut.len)?;
    let power = analyze_bands::analyze(&x, &layout);
    // A sine's power is half its peak's square. To a hundredth of a dB: these are bands.
    let db = |p: f64| (power_to_db(2.0 * p) * 100.0).round() / 100.0;
    let frames: Vec<Vec<f64>> =
        power.chunks_exact(count).map(|f| f.iter().map(|p| db(*p as f64)).collect()).collect();
    let centres = layout.centres_hz();
    let mut says = vec![format!(
        "{}, channel {} of {}: {} frames of {count} bands from sample {}, a frame every 10 ms",
        s.name(),
        s.channel,
        s.channels(),
        frames.len(),
        cut.from
    )];
    let mut over = vec![];
    for (b, centre) in centres.iter().enumerate() {
        let mut v: Vec<f64> = frames.iter().map(|f| f[b]).collect();
        v.sort_by(f64::total_cmp);
        let of = [v[0], v[v.len() / 2], v[v.len() - 1]];
        let text = of.map(|v| if v.is_finite() { format!("{v:>8.2}") } else { format!("{:>8}", "-inf") });
        says.push(format!("  {centre:>8.0} Hz  {} dBFS", text.join(" ")));
        over.push(nums(&of));
    }
    let mut found = opening(&[s], &cut);
    found.insert("frame_secs".into(), json!(0.01));
    found.insert("window_samples".into(), json!(layout.window()));
    found.insert("centres_hz".into(), nums(&centres));
    found.insert("edges_hz".into(), nums(layout.edges_hz()));
    found.insert("over_columns".into(), json!(["lowest", "middle", "highest"]));
    found.insert("over".into(), over.into());
    found.insert("frames_dbfs".into(), frames.iter().map(|f| nums(f)).collect());
    let drawing = Drawing::Bands {
        title: format!("level in {count} bands: {}", s.name()),
        from_secs: cut.from as f64 / s.rate() as f64,
        hop_secs: 0.01,
        edges: layout.edges_hz().to_vec(),
        frames,
    };
    Ok(view("bands", found, says, drawing))
}

/// The second file with the first taken from it, channel by channel (the pairs in `sounds`): the first moved
/// and scaled to fit, unless `late` or `gain` says how, and what's left, how loud and at what
/// frequencies. The stretch is of both files.
pub fn diff(
    sounds: &mut [(Sound, Sound)],
    span: &Span,
    late: Late,
    gain: Option<f64>,
) -> Result<View, String> {
    let cut = span.find(&mut sounds[0].0)?;
    let rate = sounds[0].0.rate();
    let (mut rows, mut says, mut pictures) = (vec![], vec![], vec![]);
    for (a, b) in sounds.iter_mut() {
        one_rate(a, b)?;
        let lag = if late == Late::Match { None } else { Some(late.find(a, b)?) };
        let (x, y) = (a.numbers(cut.from, cut.len)?, b.numbers(cut.from, cut.len)?);
        let channel = a.channel;
        let mut row = Map::from_iter([("channel".to_string(), json!(channel))]);
        if silent(&x) && silent(&y) {
            row.insert("same".into(), json!(true));
            row.insert("reason".into(), json!("both are silent"));
            says.push(format!("channel {channel}: both are silent"));
            rows.push(Value::Object(row));
            continue;
        }
        let m = matched(&x, &y, lag, gain).ok_or_else(|| {
            format!("channel {channel}: there's no fit: one is silent there, or they don't overlap")
        })?;
        let (loud, at) = (peak(&m.left), cut.from + (m.from + peak_at(&m.left)) as u64);
        let left = rms(&m.left);
        // Nothing but what 64 bits lose in the scaling.
        let same = left <= 1e-15 * m.of;
        row.insert("late_samples".into(), num(m.late));
        row.insert("late_by".into(), json!(late.word()));
        row.insert("gain_db".into(), level(m.gain.abs()));
        row.insert("gain_by".into(), json!(if gain.is_some() { "said" } else { "match" }));
        row.insert("reversed".into(), json!(m.gain < 0.0));
        row.insert("compared_from_sample".into(), json!(cut.from + m.from as u64));
        row.insert("compared_samples".into(), json!(m.left.len()));
        row.insert("same".into(), json!(same));
        row.insert("under_db".into(), level(left / m.of));
        row.insert("rms_dbfs".into(), level(left));
        row.insert("peak_dbfs".into(), level(loud));
        row.insert("peak_sample".into(), json!(at));
        let how = format!(
            "channel {channel}: the second is {} samples late and {} dB{}",
            (m.late * 1e4).round() / 1e4,
            said(m.gain.abs()),
            if m.gain < 0.0 { ", upside down" } else { "" }
        );
        if same {
            says.push(format!("{how}; otherwise they're the same over {} samples", m.left.len()));
            rows.push(Value::Object(row));
            continue;
        }
        says.push(format!(
            "{how}; what's left is {} dB against it, RMS {} dBFS, peak {} at sample {at}",
            said(left / m.of),
            said(left),
            said(loud)
        ));
        const W: Window = Window::BlackmanHarris7;
        if m.left.len() >= 4 * W.lobe() {
            let sp = Spectrum::new(&m.left, rate, W);
            let (tones, more) = sp.tones(1e-3 * loud, 16);
            row.insert("window".into(), json!(W.name()));
            row.insert("peaks".into(), tones.iter().map(|t| json!([num(t.hz), level(t.amp)])).collect());
            row.insert("peaks_left_out".into(), json!(more));
            says.extend(tones.iter().take(5).map(|t| format!("  {:>12}  {:>8} dBFS", hz(t.hz), said(t.amp))));
            let whole = Spectrum::new(&x, rate, W);
            let title = format!("channel {channel}: the first, and what's left of the second");
            pictures.push(spectra(title, vec![drawn(&a.name(), &whole), drawn("what's left", &sp)], vec![]));
        }
        let from = (cut.from + m.from as u64) as f64 / rate as f64;
        pictures.push(Picture {
            title: format!("channel {channel}: what's left, over time"),
            x: axis("time", "s", Scale::Linear),
            y: axis("level", "full scale", Scale::Linear),
            series: vec![line("what's left", &m.left, m.left.len(), from, rate)],
            notes: vec![],
        });
        rows.push(Value::Object(row));
    }
    let (a, b) = &sounds[0];
    let mut found = opening(&[a, b], &cut);
    // Which channels is said by each row.
    for f in found["files"].as_array_mut().expect("the files are a list") {
        f.as_object_mut().expect("a file is an object").remove("channel");
    }
    if a.frames() != b.frames() {
        says.push(format!("the first is {} samples long and the second {}", a.frames(), b.frames()));
    }
    found.insert("channels".into(), rows.into());
    Ok(view("diff", found, says, Drawing::Lines(pictures)))
}
