//! solana's chorus, ensemble and bucket brigade (moved here 2026-12-24 from its engine, 13dd17e), as it
//! calls them: a sample at a time, at its own figures. Its sound is held to the bit by its own golden files, so
//! no operation here changes its order.
//!
//! Each has a body that's handed its LFOs' places. solana's `next` hands it the counted ones
//! ([`Counted`](dsp_control::lfo::Counted)); the units hand it places worked out from the sample's number.

pub mod bbd;
pub mod chorus;
pub mod ensemble;
#[cfg(test)]
mod tests;

/// A tail dying away would sink into denormals, which are slow to reckon with. At 1e-30 and not the
/// 1e-200 of `specs/shared.md`: solana's bits are by this.
#[inline]
fn flush(state: &mut [f64]) {
    if state.iter().all(|s| s.abs() < 1e-30) {
        state.fill(0.0);
    }
}
