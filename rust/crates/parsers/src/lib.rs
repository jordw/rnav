//! Spike B: faithful Rust ports of rnav's hand-written Go, Python and
//! TypeScript symbol parsers (internal/codeindex/ondemand/parse_{go,python,ts}.go)
//! and the lexkit primitives they use. The Go code is the oracle; see
//! ../../SPIKE-parsers.md.
pub mod cpp;
pub mod go;
pub mod lexkit;
pub mod python;
pub mod rust;
pub mod ts;
pub mod types;
pub mod zig;

pub use types::{parse, parse_bytes, Lang, SymbolInfo};
