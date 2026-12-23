//! Where a signal goes high or low.

/// A gate that's low is high from here up.
pub const HIGH: f64 = 0.6;
/// One that's high is low from here down.
pub const LOW: f64 = 0.4;

/// As far as a signal is followed, so that the distance between two samples is always a number.
const FAR: f64 = 1e300;

/// What a sample gives: where it went high or low, if it did, as how far through the step from the
/// sample before to this one it was, 0 to 1, on a straight line between the two. Never both.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Edges {
    pub rose: Option<f64>,
    pub fell: Option<f64>,
}

/// Reads a signal as a gate. Before its first sample it's low and the signal was 0, so one that
/// starts high rises there.
///
/// A gate that jumps from 0 to 1 is found 0.6 of the way through its step each time, up or down, so
/// the time between two is right.
///
/// How far through is what `synth_osc::sync::Synced` takes, so any signal can reset one: a sample
/// later than its own master would, which says that its cycle will end before the next sample, where
/// this says that it did since the last.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Edge {
    high: bool,
    last: f64,
}

impl Edge {
    /// What a rack has to know of it.
    pub const FACTS: dsp_control::Facts = dsp_control::Facts::SOURCE;

    /// Whether it's high, as of the last sample.
    #[inline]
    pub fn high(&self) -> bool {
        self.high
    }

    /// The next sample. One that isn't a number is as if the signal had stayed where it was.
    #[inline]
    pub fn next(&mut self, x: f64) -> Edges {
        let last = self.last;
        let x = if x.is_nan() { last } else { x.clamp(-FAR, FAR) };
        self.last = x;
        let mut edges = Edges::default();
        if self.high {
            if x <= LOW {
                self.high = false;
                edges.fell = Some((last - LOW) / (last - x));
            }
        } else if x >= HIGH {
            self.high = true;
            edges.rose = Some((HIGH - last) / (x - last));
        }
        edges
    }
}
