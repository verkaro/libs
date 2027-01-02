//! An audio process measured against a written spec, for a session that can't hear what it made
//! (`../dexter-family/assay/BRIEF-assay.md`; assay's milestone 1, session B, 2026-12-22). Written
//! here, not moved. The measuring itself is `analyze-testkit`'s, and `analyze-bench`'s and the
//! other `analyze` crates'; this says what to play, whether what came back can be trusted, and
//! whether it's what was asked for.
//!
//! - [`Plan`]: a spec, as TOML: a rate and a list of [`Check`]s, each a [`Measure`], where to read
//!   it and what to [`Expect`]. Read strictly: a word it doesn't know is refused, with its line.
//! - [`run`]: plays each check's probe through a fresh unit, in-process. [`run_files`] plays it through
//!   whatever reads one WAV and writes another; [`make_files`] and [`measure_files`] do that in two
//!   halves, for a program that's run by hand (assay's milestone 2, 2026-12-23).
//! - [`Gates`]: what the process is, found first: finite, linear, the same later, the same twice, how
//!   late. A measure that doesn't hold for the process is invalid, never quietly read another way.
//! - [`Report`]: every reading with its method, its floor and its verdict, as JSON.
//! - [`self_test`]: whether any of that is to be trusted: the engine on processes whose answers are
//!   known, a row for each, with how far off it was (session C, 2026-12-22).
//! - [`view`]: any file looked at as on a scope, as numbers: a trace from a trigger, one file against
//!   another, a spectrum, bands, and what's left of one when another is taken from it (milestone 3).
//!
//! - [`judge`] and [`judge_file`]: a sound that's already made, a print or a sketch, held to a spec with a
//!   `[print]` ([`PrintPlan`]), with the same expectations, verdicts and report
//!   (`../dexter-family/BRIEF-assay-prints.md`, step P2, 2026-12-23). [`judge_against`] has the sound that
//!   went in as well (step P4). [`judge_recipe`] has the print's own recipe in place of a spec
//!   ([`PrintPlan::from_recipe`], step P5, 2026-12-24).
//! - [`Pack`]: what every unit of a kind should pass, which a spec names and states its own figures for
//!   (milestone 4, begun 2026-12-23).
//! - [`facts_hold`]: a unit held to the facts it declares for a chain (`dsp-control`'s `Facts`,
//!   2026-12-23).
//! - [`Dials`]: a spec kept beside its unit, which is set by the recipe lines in the spec's heading, for a crate's
//!   own tests (2027-01-02, out of `dsp-mod`'s).
//!
//! **Three verdicts.** Pass, fail, and invalid: the number can't be trusted here, which isn't the same
//! as wrong. A reading under its own floor passes a ceiling that's above the floor, fails an
//! expectation that's above it, and is otherwise invalid.
//!
//! ```
//! use analyze_probe::{Plan, run};
//! # struct Half;
//! # impl analyze_testkit::rigs::Unit for Half {
//! #     fn process(&mut self, x: &mut [f64]) { x.iter_mut().for_each(|v| *v *= 0.5) }
//! #     fn process2(&mut self, l: &mut [f64], r: &mut [f64]) { self.process(l); self.process(r) }
//! #     fn gr_db(&self) -> f64 { 0.0 }
//! # }
//! let plan = Plan::from_toml(r#"
//!     schema = 1
//!     name = "a gain of a half"
//!     rate = 48000
//!
//!     [[check]]
//!     measure = "response"
//!     expect = { curve = [[20, -6.0206], [1000, -6.0206], [20000, -6.0206]], tol = 0.001 }
//!
//!     [[check]]
//!     measure = "thd"
//!     at_dbfs = -6
//!     expect = { max = -120 }
//! "#).unwrap();
//! run(&plan, || Half).must_pass();
//! ```
//!
//! The same plan and process give the same report, but where the FFT picks a SIMD path: the same for
//! one build, not promised between machines (as `analyze-bands` says).

mod dials;
mod facts;
mod files;
mod gates;
mod pack;
mod print;
mod read;
mod report;
mod self_test;
mod spec;
pub mod view;
mod way;

pub use dials::{Dials, not_run};
pub use facts::facts_hold;
pub use files::{Ask, make_files, measure_files, run_files};
pub use gates::{Gate, Gates};
pub use pack::{Pack, Packed, State};
pub use print::{
    Print, PrintCheck, PrintMeasure, PrintPlan, Printed, PrintedFile, Starts, judge, judge_against,
    judge_file, judge_recipe,
};
pub use read::run;
pub use report::{Asked, Judged, Outcome, Ran, Report, Verdict};
pub use self_test::{Known, SELF_TEST_RATES, self_test};
pub use spec::{Check, Expect, Mark, Measure, Method, Plan, Probe, Process, Weighting};

/// What a report says made it.
pub const ENGINE: &str = concat!("analyze-probe/", env!("CARGO_PKG_VERSION"));

/// The least a level is trusted at, in-process, dB: far over what the arithmetic leaves behind.
pub const FLOOR_DB: f64 = -200.0;

#[cfg(test)]
mod facts_tests;
#[cfg(test)]
mod files_tests;
#[cfg(test)]
mod tests;
