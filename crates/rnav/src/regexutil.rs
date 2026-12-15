//! Thin wrapper around the `regex` crate for byte-oriented search.

use regex::bytes::{Regex, RegexBuilder};

/// Compile a pattern, with the size limit rnav uses for large corpora.
pub fn compile(pat: &str) -> Result<Regex, String> {
    RegexBuilder::new(pat).size_limit(64 << 20).build().map_err(|e| e.to_string())
}

/// Compile a pattern given as raw argv bytes. Patterns must be UTF-8.
pub fn compile_bytes(pat: &[u8]) -> Result<Regex, Vec<u8>> {
    match std::str::from_utf8(pat) {
        Ok(s) => compile(s).map_err(|e| e.into_bytes()),
        Err(e) => Err(format!("invalid UTF-8 at byte {} in pattern", e.valid_up_to()).into_bytes()),
    }
}
