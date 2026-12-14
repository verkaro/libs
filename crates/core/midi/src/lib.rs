//! MIDI as the family holds it. The parser and [`Midi`] were `hw-mcu`'s `midi.rs` (itself from
//! Dexter's `crates/mcu`), moved here 2026-12-14 for midl; [`msg`] was `hw-midi`'s. The rest
//! was written here that day.
//!
//! - [`Midi`], [`Parser`]: a stream of bytes into messages and back. They allocate.
//! - [`Short`], [`msg`]: a message of up to three bytes, with nothing allocated, for JACK's
//!   thread.
//! - [`Batch`]: the events of one period, each on a port at a frame, in room made beforehand.
//! - [`Tempo`], [`Timebase`]: ticks against frames, in whole numbers, so nothing drifts.
//!
//! Channels are 0 to 15 everywhere (channel 1 is 0).

mod batch;
pub mod msg;
mod short;
mod time;
mod wire;

pub use batch::{Batch, Event};
pub use short::Short;
pub use time::{Tempo, Timebase};
pub use wire::{Midi, Parser, hex};

#[cfg(test)]
mod tests;
