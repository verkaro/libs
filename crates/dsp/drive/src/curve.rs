//! The curves, as pure functions: see the crate's header.

#[cfg(test)]
mod tests;

use std::f64::consts::LN_2;

/// `ln cosh u`, without overflow, and exact near 0 where `ln(1 + small)` would lose its digits.
///
/// Below `|u| = 10` it is `log1p(2·sinh²(u/2))` (since `cosh u − 1 = 2 sinh²(u/2)`); above, it is
/// `|u| + log1p(e^(−2|u|)) − ln 2`, which can't overflow.
#[inline]
pub fn ln_cosh(u: f64) -> f64 {
    let a = libm::fabs(u);
    if a < 10.0 {
        let s = libm::sinh(0.5 * a);
        libm::log1p(2.0 * s * s)
    } else {
        a + libm::log1p(libm::exp(-2.0 * a)) - LN_2
    }
}

/// The soft curve: `tanh(k·x) / k`.
#[inline]
pub fn soft(k: f64, x: f64) -> f64 {
    libm::tanh(k * x) / k
}

/// The soft curve's antiderivative: `ln cosh(k·x) / k²`, even, 0 at 0.
#[inline]
pub fn soft_anti(k: f64, x: f64) -> f64 {
    ln_cosh(k * x) / (k * k)
}

/// The offset tanh: `(tanh(k(x+b)) − tanh(kb)) / (k(1 − tanh²(kb)))`. Slope 1 and value 0 at 0.
///
/// This is `dsp-dynamics::fet::stage` and solana's `bbd::overload`, in their order of operations.
/// With `b = 0` it is [`soft`], to the bit.
#[inline]
pub fn offset_tanh(k: f64, b: f64, x: f64) -> f64 {
    let tb = libm::tanh(k * b);
    (libm::tanh(k * (x + b)) - tb) / (k * (1.0 - tb * tb))
}

/// The offset tanh's antiderivative: `(ln cosh(k(x+b)) / k − t·x) / (k(1 − t²))`, `t = tanh(kb)`.
/// Its constant is whatever falls out; only differences of it mean anything.
#[inline]
pub fn offset_tanh_anti(k: f64, b: f64, x: f64) -> f64 {
    let t = libm::tanh(k * b);
    (ln_cosh(k * (x + b)) / k - t * x) / (k * (1.0 - t * t))
}

/// The hard clip: `x` up to `±1/k`, and `±1/k` beyond.
#[inline]
pub fn hard(k: f64, x: f64) -> f64 {
    let c = 1.0 / k;
    if x > c {
        c
    } else if x < -c {
        -c
    } else {
        x
    }
}

/// The hard clip's antiderivative: `x²/2` inside the knee, `|x|/k − 1/(2k²)` outside. Even.
#[inline]
pub fn hard_anti(k: f64, x: f64) -> f64 {
    let c = 1.0 / k;
    let a = libm::fabs(x);
    if a <= c { 0.5 * x * x } else { a * c - 0.5 * c * c }
}

/// The triangle wave of period 4 that is `t` on `[−1, 1]`, for `t ≥ 0`.
#[inline]
fn tri(t: f64) -> f64 {
    let m = t + 1.0 - 4.0 * libm::floor((t + 1.0) * 0.25);
    1.0 - libm::fabs(m - 2.0)
}

/// The fold: `x` up to `±1/k`, then back down to 0 at `2/k`, `−1/k` at `3/k`, and on with period
/// `4/k`.
#[inline]
pub fn fold(k: f64, x: f64) -> f64 {
    let c = 1.0 / k;
    let a = libm::fabs(x);
    if a <= c {
        return x;
    }
    let y = c * tri(a * k);
    if x < 0.0 { -y } else { y }
}

/// The fold's antiderivative: piecewise quadratic, even, period `4/k`, 0 at 0.
#[inline]
pub fn fold_anti(k: f64, x: f64) -> f64 {
    let c = 1.0 / k;
    let a = libm::fabs(x) * k;
    let m = a - 4.0 * libm::floor(a * 0.25);
    let g = if m <= 1.0 {
        0.5 * m * m
    } else if m <= 3.0 {
        2.0 * m - 0.5 * m * m - 1.0
    } else {
        let d = m - 4.0;
        0.5 * d * d
    };
    c * c * g
}
