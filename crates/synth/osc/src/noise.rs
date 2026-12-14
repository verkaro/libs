//! White and pink noise from a seed. White is `core-rng`'s draw at the sample's own number, so
//! it depends on nothing but the seed, the voice and how many samples have gone. Pink is white
//! through Paul Kellet's published filter (flat in octaves to a fraction of a dB above about
//! 20 Hz at 96 kHz), scaled to white's level.

/// Uniform from −1 to 1.
#[derive(Clone, Copy, Debug)]
pub struct White {
    seed: u64,
    voice: u64,
    n: u64,
}

impl White {
    pub fn new(seed: u64, voice: u64) -> White {
        White { seed, voice, n: 0 }
    }

    #[inline]
    pub fn advance(&mut self) -> f64 {
        let v = 2.0 * core_rng::draw(self.seed, self.voice, self.n, 0) - 1.0;
        self.n += 1;
        v
    }
}

/// What brings the filter's output to white's RMS (measured, and held by a test).
const PINK_LEVEL: f64 = 0.33;

/// Pink noise: give it white a sample at a time.
#[derive(Clone, Copy, Debug, Default)]
pub struct Pink {
    b: [f64; 7],
}

impl Pink {
    #[inline]
    pub fn filter(&mut self, white: f64) -> f64 {
        let b = &mut self.b;
        b[0] = 0.99886 * b[0] + white * 0.0555179;
        b[1] = 0.99332 * b[1] + white * 0.0750759;
        b[2] = 0.96900 * b[2] + white * 0.1538520;
        b[3] = 0.86650 * b[3] + white * 0.3104856;
        b[4] = 0.55000 * b[4] + white * 0.5329522;
        b[5] = -0.7616 * b[5] - white * 0.0168980;
        let out = b[0] + b[1] + b[2] + b[3] + b[4] + b[5] + b[6] + white * 0.5362;
        b[6] = white * 0.115926;
        out * PINK_LEVEL
    }
}
