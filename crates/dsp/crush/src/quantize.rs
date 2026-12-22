//! The rounding, as pure functions.
//!
//! Full scale, −1 to 1, has `2^(bits − 1)` steps either side of zero, and zero is one of the
//! levels: silence stays silent, the curve is odd to the bit, and 1 bit is −1, 0 and 1. μ-law and
//! A-law round the same way between their curve and its inverse, so their steps are closer
//! together near zero.

#[cfg(test)]
mod tests;

/// The most bits; the fewest is 1.
pub const MAX_BITS: u32 = 16;
/// G.711's μ.
pub const MU: f64 = 255.0;
/// G.711's A.
pub const A: f64 = 87.6;

/// How the steps are spaced.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Law {
    /// Evenly.
    #[default]
    Linear,
    /// μ-law: closer near zero, as a phone line's in North America and Japan.
    Mu,
    /// A-law: the same idea, as a phone line's elsewhere.
    A,
}

/// The steps either side of zero at `bits`, held to 1 to [`MAX_BITS`].
#[inline]
pub fn steps(bits: u32) -> f64 {
    f64::from(1u32 << (bits.clamp(1, MAX_BITS) - 1))
}

/// `x`, from −1 to 1, by the law's curve, from −1 to 1.
#[inline]
pub fn compress(law: Law, x: f64) -> f64 {
    let a = libm::fabs(x);
    let y = match law {
        Law::Linear => return x,
        Law::Mu => libm::log1p(MU * a) / libm::log1p(MU),
        Law::A => {
            let whole = 1.0 + libm::log(A);
            if a < 1.0 / A { A * a / whole } else { (1.0 + libm::log(A * a)) / whole }
        }
    };
    libm::copysign(y, x)
}

/// [`compress`] undone. 1 comes back as 1 to the bit.
#[inline]
pub fn expand(law: Law, y: f64) -> f64 {
    let a = libm::fabs(y);
    let x = match law {
        Law::Linear => return y,
        _ if a >= 1.0 => 1.0,
        Law::Mu => libm::expm1(a * libm::log1p(MU)) / MU,
        Law::A => {
            let whole = 1.0 + libm::log(A);
            if a < 1.0 / whole { a * whole / A } else { libm::exp(a * whole - 1.0) / A }
        }
    };
    libm::copysign(x, y)
}

/// `x` held to ±1 and rounded to the nearest of the law's levels at `bits`, half away from zero.
/// `dither` is in steps, added just before the rounding: [`dither`]'s, or 0 for none.
#[inline]
pub fn quantize(law: Law, bits: u32, x: f64, dither: f64) -> f64 {
    let steps = steps(bits);
    let level = libm::round(compress(law, x.clamp(-1.0, 1.0)) * steps + dither);
    // Dither can carry a value at full scale one step past it.
    expand(law, level.clamp(-steps, steps) / steps)
}

/// The dither for held value `k` of `channel`, in steps: triangular, −1 to 1, from two draws that
/// depend on nothing but the arguments (`core-rng`).
#[inline]
pub fn dither(seed: u64, channel: u64, k: u64) -> f64 {
    core_rng::draw(seed, channel, k, 0) + core_rng::draw(seed, channel, k, 1) - 1.0
}
