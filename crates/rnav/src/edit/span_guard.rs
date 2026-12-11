//! A sanity check for symbol-addressed splices. The index is lexical, so a
//! parser that ends a declaration early (a multi-line initializer, say) would
//! make a replace or insert by symbol land inside the declaration and corrupt
//! the file with a success exit. A span that leaves a bracket open is that
//! case; the caller refuses it and points at a line range, which names the
//! real region and is not guarded.

/// True when `(`, `[` and `{` opened in `src` outnumber those closed. Strings,
/// char literals and comments are skipped well enough for a heuristic: it errs
/// toward "balanced" (a missed case only loses the guard, a false positive
/// would refuse a legitimate edit).
pub fn leaves_bracket_open(src: &[u8]) -> bool {
    let after_space = |i: usize| i == 0 || matches!(src[i - 1], b' ' | b'\t' | b'\n');
    let mut depth: i64 = 0;
    let mut i = 0;
    while i < src.len() {
        let c = src[i];
        let rest = &src[i..];
        if ((c == b'/' && rest.get(1) == Some(&b'/')) || c == b'#') && after_space(i) {
            // Only after whitespace: `://` in a URL or regex is not a comment.
            i = skip_line(src, i);
        } else if c == b'-' && rest.len() > 2 && rest[1] == b'-' && after_space(i) {
            // Lua/SQL `-- comment` (not C's `i--`, which follows an identifier).
            i = skip_line(src, i);
        } else if c == b'/' && rest.get(1) == Some(&b'*') {
            match find(&rest[2..], b"*/") {
                Some(j) => i += j + 3,
                None => return false,
            }
        } else if rest.starts_with(b"\"\"\"") || rest.starts_with(b"'''") {
            match find(&rest[3..], &rest[..3]) {
                Some(j) => i += j + 5,
                None => return false,
            }
        } else if c == b'"' || c == b'`' {
            i += 1;
            while i < src.len() && src[i] != c {
                if c == b'"' && src[i] == b'\\' {
                    i += 1;
                } else if c == b'"' && src[i] == b'\n' {
                    break;
                }
                i += 1;
            }
        } else if c == b'\'' {
            // A single-quoted string or char literal: skip to the closing quote
            // on the same line. No closing quote means a lone ' (an apostrophe,
            // a Rust lifetime) and it is ignored.
            let mut j = 1;
            while j < rest.len() && rest[j] != b'\n' {
                if rest[j] == b'\\' {
                    j += 2;
                    continue;
                }
                if rest[j] == b'\'' {
                    i += j;
                    break;
                }
                j += 1;
            }
        } else if matches!(c, b'(' | b'[' | b'{') {
            depth += 1;
        } else if matches!(c, b')' | b']' | b'}') {
            depth -= 1;
        }
        i += 1;
    }
    depth > 0
}

/// The index of the newline ending the line `i` is on (or the end of `src`);
/// the caller's `i += 1` then steps past it.
fn skip_line(src: &[u8], mut i: usize) -> usize {
    while i < src.len() && src[i] != b'\n' {
        i += 1;
    }
    i
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

#[cfg(test)]
#[path = "span_guard_tests.rs"]
mod tests;
