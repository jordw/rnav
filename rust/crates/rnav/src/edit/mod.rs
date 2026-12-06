//! The edit engine and the single-file edit commands (rust/SPIKE-step4-edit.md):
//! `plan`/`commit replace`, `commit insert`, `plan`/`commit drop --in a range`
//! and `commit create`, byte-identical to Go's internal/dispatch, internal/plan,
//! internal/edit and internal/atomic. The splice is the leanto-generated core
//! (crates/editcore/leanto), the same Lean model Go's internal/editcore comes from.
//!
//! - `txn`: the transaction, commit locks, EOL handling, atomic writes.
//! - `plan`: the planners (Replace, ReplaceBatch, ranges, Insert).
//! - `diff`: UnifiedDiff, ChangedLineSpans, ChangedRuns.
//! - `cmd`: the commands, and what is handed to Go.
//! - `splice_batch`: many close-gap deletions in one file, spliced in pieces
//!   (the generated splice is quadratic in them).
pub(crate) mod bytes_util;
pub mod cmd;
pub mod diff;
pub mod plan;
pub mod splice_batch;
pub mod txn;

pub use cmd::run;
