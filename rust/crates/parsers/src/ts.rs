//! Port of parse_ts.go (placeholder until ported).
use crate::types::RawSym;
pub struct TSImport { pub path: Vec<u8>, pub line: i64 }
pub struct TSResult { pub symbols: Vec<RawSym>, pub imports: Vec<TSImport> }
pub fn parse_ts(_src: &[u8]) -> TSResult { TSResult { symbols: Vec::new(), imports: Vec::new() } }
pub fn parse_tsx(_src: &[u8]) -> TSResult { TSResult { symbols: Vec::new(), imports: Vec::new() } }
