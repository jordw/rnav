//! Spike B: faithful Rust ports of rnav's hand-written Go, Python and
//! TypeScript symbol parsers (internal/codeindex/ondemand/parse_{go,python,ts}.go)
//! and the lexkit primitives they use. The Go code is the oracle; see
//! ../../SPIKE-parsers.md.
pub mod cpp;
pub mod csharp;
pub mod erb;
pub mod go;
#[cfg(test)]
mod gotests_lexkit;
pub mod java;
pub mod kotlin;
pub mod lexkit;
pub mod lua;
pub mod php;
pub mod python;
pub mod ruby;
pub mod rust;
pub mod scala;
pub mod swift;
pub mod ts;
pub mod types;
pub mod yaml;
pub mod zig;

pub use types::{parse, parse_bytes, Lang, SymbolInfo};
