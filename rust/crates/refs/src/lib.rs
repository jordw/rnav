//! Port of rnav's internal/refs (Go): the comment/string classifier
//! ([`classify`], classify.go) and lexical, classified occurrence finding
//! (this file, refs.go's per-file half). The repo walk and the `refs`
//! command live in the rnav crate (refscmd.rs); edits (rename/drop ballots,
//! replace) call this crate too.
//!
//! Recursion: see [`classify`]'s module doc. Run on a big-stack thread.

pub mod classify;

pub use classify::{class_of, classified_ranges, lang_for, lang_for_base, Class, Lang, Range};

/// One word-bounded (or substring) occurrence in a file (Go's
/// refs.Occurrence without the file, which the caller holds).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Occurrence {
    /// 1-based line.
    pub line: usize,
    /// 1-based byte column.
    pub col: usize,
    /// Byte offset of the occurrence's start.
    pub byte: usize,
    pub class: Class,
    /// The source line, `strings.TrimSpace`d.
    pub text: Vec<u8>,
    /// A comment/string occurrence inside a range that never closed, in a
    /// known language.
    pub suspect: bool,
}

/// scanFile: the word-bounded occurrences of name in one file, classified.
pub fn scan_file(lg: &Lang, data: &[u8], name: &[u8]) -> Vec<Occurrence> {
    let hits = name_occurrences(data, name);
    if hits.is_empty() {
        return Vec::new();
    }
    classify_hits(lg, data, &hits)
}

/// scanFileSubstring: raw (not word-bounded) occurrences, classified.
pub fn scan_file_substring(lg: &Lang, data: &[u8], pattern: &[u8]) -> Vec<Occurrence> {
    let hits = substring_occurrences(data, pattern);
    if hits.is_empty() {
        return Vec::new();
    }
    classify_hits(lg, data, &hits)
}

/// classify: hit offsets in one file to classified occurrences.
pub fn classify_hits(lg: &Lang, data: &[u8], hits: &[usize]) -> Vec<Occurrence> {
    // hits are ascending: classes up to the last one need only the prefix
    let ranges = classify::classified_ranges_through(data, lg, hits.iter().copied().max().unwrap_or(0));
    let lines = LineTable::new(data);
    hits.iter()
        .map(|&off| {
            let (line, col) = lines.locate(off);
            let (class, open) = class_of(off, &ranges);
            Occurrence {
                line,
                col,
                byte: off,
                class,
                text: parsers::go::trim_space(lines.text(data, line)).to_vec(),
                suspect: open && lg.known,
            }
        })
        .collect()
}

/// substringOccurrences: offsets of every non-overlapping occurrence of pat.
pub fn substring_occurrences(src: &[u8], pat: &[u8]) -> Vec<usize> {
    let mut out = Vec::new();
    if pat.is_empty() {
        return out;
    }
    let mut i = 0;
    while i + pat.len() <= src.len() {
        if &src[i..i + pat.len()] == pat {
            out.push(i);
            i += pat.len();
        } else {
            i += 1;
        }
    }
    out
}

/// nameOccurrences: offsets of every word-bounded occurrence of name.
pub fn name_occurrences(src: &[u8], name: &[u8]) -> Vec<usize> {
    let mut out = Vec::new();
    if name.is_empty() {
        return out;
    }
    let m = name.len();
    let first = name[0];
    let mut i = 0;
    while i + m <= src.len() {
        // jump to the next candidate first byte (same hits as a byte-by-byte
        // scan: a skipped position cannot start a match)
        match memchr_from(src, first, i, src.len() - m + 1) {
            None => break,
            Some(k) => i = k,
        }
        if &src[i..i + m] == name
            && !(i > 0 && classify::is_ident_byte(src[i - 1]))
            && !(i + m < src.len() && classify::is_ident_byte(src[i + m]))
        {
            out.push(i);
            i += m;
        } else {
            i += 1;
        }
    }
    out
}

fn memchr_from(src: &[u8], b: u8, from: usize, to: usize) -> Option<usize> {
    if from >= to {
        return None;
    }
    src[from..to].iter().position(|&c| c == b).map(|k| from + k)
}

/// lineTable: byte offsets to 1-based line and column.
pub struct LineTable {
    starts: Vec<usize>,
}

impl LineTable {
    pub fn new(src: &[u8]) -> Self {
        let mut starts = vec![0];
        for (i, &b) in src.iter().enumerate() {
            if b == b'\n' {
                starts.push(i + 1);
            }
        }
        LineTable { starts }
    }

    pub fn locate(&self, off: usize) -> (usize, usize) {
        let (mut lo, mut hi) = (0usize, self.starts.len() - 1);
        while lo < hi {
            let mid = (lo + hi).div_ceil(2);
            if self.starts[mid] <= off {
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
        (lo + 1, off - self.starts[lo] + 1)
    }

    pub fn text<'a>(&self, src: &'a [u8], line: usize) -> &'a [u8] {
        if line < 1 || line > self.starts.len() {
            return b"";
        }
        let start = self.starts[line - 1];
        let end = if line < self.starts.len() { self.starts[line] - 1 } else { src.len() };
        &src[start..end]
    }
}
