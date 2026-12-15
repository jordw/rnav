//! rnav's hand-written symbol parsers, one module per supported language,
//! the lexkit primitives they use, and the dispatch by extension (`types`).
//! The goldens are the oracle; see docs/design/parsers.md.
pub mod arguments;
pub mod cpp;
pub mod csharp;
pub mod erb;
pub mod go;
pub mod go_imports;
pub mod java;
pub mod kotlin;
pub mod lexkit;
#[cfg(test)]
mod lexkit_cases;
pub mod lua;
pub mod occurrence;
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
