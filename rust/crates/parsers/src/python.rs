//! Port of parse_python.go (placeholder until ported).
use crate::types::RawSym;
pub struct PyImport { pub path: Vec<u8>, pub line: i64 }
pub struct PyResult { pub symbols: Vec<RawSym>, pub imports: Vec<PyImport> }
pub fn parse_python(_src: &[u8]) -> PyResult { PyResult { symbols: Vec::new(), imports: Vec::new() } }
