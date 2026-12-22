//! What an audio process's acceptance tests need (Tape's RFC, section 5 and 10): test signals
//! made from code, a synthetic corpus of speech-like and other sounds, and the measurements
//! that say whether a process stayed within its limits. Written for the suite, 2026-11-01.
//!
//! Everything is generated from code, the same every time (noise from a fixed-seed generator),
//! so a corpus never needs storing and a test never depends on a recording.
//!
//! - [`signal`]: sines with whole cycles, stepped log sines, impulses, noise, the torture set.
//! - [`measure`]: a tone's amplitude and phase, THD, products that aren't harmonics, nulls.
//! - [`corpus`]: voices (pulse trains through formants, whispered to shouted), sibilants,
//!   plosives, a boom and a lav of one voice, a sweep, impacts, a bed, room tone, silence; and,
//!   added 2026-11-02 for ducky, `speech` (a voice with speech's spectrum) and `phrases` (that,
//!   gated into phrases).
//! - [`field`]: several mics in a room, every part known: a voice, the room tone and each mic's own
//!   noise, in an ideal room and a hard one (2026-12-19, for moldymike).
//! - [`rigs`]: the checks every shaping unit passes: the same bits at any block size, finite, no
//!   click on a held key, no slower on a tail (2026-12-22, out of `dsp-dynamics`' tests).
//! - [`rooms`]: impulse responses whose echoes or decay are known (2026-12-16, for loot).
//! - [`strikes`]: coins, a till, a tear and others, with the frame of every strike in them, and a
//!   sound that counts its own frames (2026-12-16, for loot).

pub mod corpus;
pub mod field;
pub mod measure;
pub mod rigs;
pub mod rooms;
pub mod signal;
pub mod strikes;

/// A level as dB (1.0 is 0 dB).
pub use core_units::gain_to_db as db;

/// dB as a level.
pub use core_units::db_to_gain as level;
