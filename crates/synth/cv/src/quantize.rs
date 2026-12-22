//! A pitch moved onto a scale.

/// Every semitone, in cents.
pub const CHROMATIC: [f64; 12] =
    [0.0, 100.0, 200.0, 300.0, 400.0, 500.0, 600.0, 700.0, 800.0, 900.0, 1000.0, 1100.0];

/// The major scale, in cents, on whatever pitch 0.0 is: A, unless the pitch is moved first.
pub const MAJOR: [f64; 7] = [0.0, 200.0, 400.0, 500.0, 700.0, 900.0, 1100.0];

/// Which step of the scale a pitch between two goes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// The nearer; the lower, from halfway.
    Nearest,
    /// The one below, so a rising pitch waits until it reaches the next.
    Below,
}

/// How far under a step still counts as on it, octaves: a millionth of a cent or so. The same
/// pitch worked out two ways (40/12, or 3 octaves and 400 cents) can differ in its last bit, and
/// [`Mode::Below`] would drop it a whole step.
const SLIP: f64 = 1e-9;

/// `octaves` moved to a step of `scale`: cents within an octave (0 and up, under 1200), the
/// same in every octave, in any order. A pitch already on a step comes back as it was, to the
/// bit, if it came from here. An empty scale, or a pitch that isn't finite, moves nothing.
#[inline]
pub fn quantize(octaves: f64, scale: &[f64], mode: Mode) -> f64 {
    let home = octaves.floor();
    let mut best = None;
    // The octave each side too: the nearest step may be over the line, and a scale needn't
    // start at 0.
    for octave in [home - 1.0, home, home + 1.0] {
        for cents in scale {
            let step = octave + cents / 1200.0;
            // How far off it is: the least wins, and on a tie the lower.
            let off = match mode {
                Mode::Nearest => (step - octaves).abs(),
                Mode::Below if step <= octaves + SLIP => octaves - step,
                Mode::Below => continue,
            };
            let better = match best {
                None => off.is_finite(),
                Some((b, s)) => off < b || (off == b && step < s),
            };
            if better {
                best = Some((off, step));
            }
        }
    }
    best.map_or(octaves, |(_, step)| step)
}
