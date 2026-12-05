//! Go standard-library behaviours the output depends on, byte for byte:
//! strconv.Quote (%q), strings.TrimSpace, strings.ToLower, strconv.Atoi,
//! utf8.RuneCount, and Go's UTF-8 decoding of invalid bytes (one RuneError per
//! bad byte).

/// Decode one rune the way Go's utf8.DecodeRune does: invalid or truncated
/// sequences yield (None, 1).
pub fn decode_rune(b: &[u8]) -> (Option<char>, usize) {
    if b.is_empty() {
        return (None, 0);
    }
    let c0 = b[0];
    if c0 < 0x80 {
        return (Some(c0 as char), 1);
    }
    let n = if c0 & 0xE0 == 0xC0 {
        2
    } else if c0 & 0xF0 == 0xE0 {
        3
    } else if c0 & 0xF8 == 0xF0 {
        4
    } else {
        return (None, 1);
    };
    if b.len() < n {
        return (None, 1);
    }
    match std::str::from_utf8(&b[..n]) {
        Ok(s) => (s.chars().next(), n),
        Err(_) => (None, 1),
    }
}

/// utf8.RuneCount.
pub fn rune_count(b: &[u8]) -> usize {
    if b.is_ascii() {
        return b.len();
    }
    let mut i = 0;
    let mut n = 0;
    while i < b.len() {
        let (_, w) = decode_rune(&b[i..]);
        i += w;
        n += 1;
    }
    n
}

/// unicode.IsSpace.
pub fn is_space(c: char) -> bool {
    matches!(
        c,
        '\t' | '\n' | '\u{0B}' | '\u{0C}' | '\r' | ' ' | '\u{85}' | '\u{A0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200A}' | '\u{2028}' | '\u{2029}' | '\u{202F}' | '\u{205F}' | '\u{3000}'
    )
}

/// strings.TrimSpace over bytes (invalid UTF-8 is never space).
pub fn trim_space(b: &[u8]) -> &[u8] {
    let mut start = 0;
    while start < b.len() {
        let (r, w) = decode_rune(&b[start..]);
        match r {
            Some(c) if is_space(c) => start += w,
            _ => break,
        }
    }
    let mut end = b.len();
    while end > start {
        // find the start of the last rune
        let mut s = end - 1;
        while s > start && end - s < 4 && (b[s] & 0xC0) == 0x80 {
            s -= 1;
        }
        let (r, w) = decode_rune(&b[s..end]);
        let (r, w) = if s + w == end { (r, w) } else { (None, 1) };
        match r {
            Some(c) if is_space(c) => end -= w,
            _ => break,
        }
    }
    &b[start..end]
}

/// strings.ToLower: per-rune unicode.ToLower; invalid UTF-8 becomes U+FFFD.
pub fn to_lower(s: &[u8]) -> Vec<u8> {
    if s.is_ascii() {
        return s.to_ascii_lowercase();
    }
    let mut out = Vec::with_capacity(s.len());
    let mut i = 0;
    let mut buf = [0u8; 4];
    while i < s.len() {
        let (r, w) = decode_rune(&s[i..]);
        i += w;
        let c = match r {
            None => '\u{FFFD}',
            Some(c) => go_lower_rune(c),
        };
        out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
    }
    out
}

fn go_lower_rune(c: char) -> char {
    // unicode.ToLower is a single-rune mapping; Rust's may expand (İ -> i̇).
    // Go maps İ (U+0130) to 'i'; for other expansions take the first rune.
    let mut it = c.to_lowercase();
    let first = it.next().unwrap_or(c);
    first
}

/// strconv.Quote (as used by %q on a string).
pub fn quote(s: &[u8]) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    let mut i = 0;
    while i < s.len() {
        let (r, w) = decode_rune(&s[i..]);
        match r {
            None => {
                out.push_str(&format!("\\x{:02x}", s[i]));
            }
            Some(c) => {
                match c {
                    '"' => out.push_str("\\\""),
                    '\\' => out.push_str("\\\\"),
                    '\u{07}' => out.push_str("\\a"),
                    '\u{08}' => out.push_str("\\b"),
                    '\u{0C}' => out.push_str("\\f"),
                    '\n' => out.push_str("\\n"),
                    '\r' => out.push_str("\\r"),
                    '\t' => out.push_str("\\t"),
                    '\u{0B}' => out.push_str("\\v"),
                    c if is_print(c) => out.push(c),
                    c if (c as u32) < 0x20 || c as u32 == 0x7f => out.push_str(&format!("\\x{:02x}", c as u32)),
                    c if (c as u32) < 0x10000 => out.push_str(&format!("\\u{:04x}", c as u32)),
                    c => out.push_str(&format!("\\U{:08x}", c as u32)),
                }
            }
        }
        i += w;
    }
    out.push('"');
    out
}

/// Approximation of strconv.IsPrint: graphic characters and U+0020.
/// TODO(spike): Go uses exact Unicode tables; this treats control, format,
/// surrogate, private-use and unassigned-ish ranges as non-printable.
fn is_print(c: char) -> bool {
    let u = c as u32;
    if u < 0x20 || (0x7f..0xa0).contains(&u) {
        return false;
    }
    if u == 0xad {
        return false;
    }
    if (0x2000..=0x200f).contains(&u) && u != 0x2000 {
        // U+2000..200A are spaces (not graphic in Go except U+0020), 200B-200F format
        return false;
    }
    if u == 0x2000 {
        return false;
    }
    if (0x2028..=0x202f).contains(&u) || (0x205f..=0x206f).contains(&u) {
        return false;
    }
    if u == 0xa0 || u == 0x1680 || u == 0x3000 || u == 0xfeff {
        return false;
    }
    if (0xe000..=0xf8ff).contains(&u) || (0xfff9..=0xfffb).contains(&u) {
        return false;
    }
    true
}

/// strconv.Atoi (base 10, optional sign, int64 range).
pub fn atoi(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    let (neg, digits) = match b.first() {
        Some(b'+') => (false, &b[1..]),
        Some(b'-') => (true, &b[1..]),
        _ => (false, b),
    };
    if digits.is_empty() || !digits.iter().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let mut v: i128 = 0;
    for &d in digits {
        v = v * 10 + (d - b'0') as i128;
        if v > i64::MAX as i128 + 1 {
            return None;
        }
    }
    let v = if neg { -v } else { v };
    if v > i64::MAX as i128 || v < i64::MIN as i128 {
        return None;
    }
    Some(v as i64)
}

/// shellQuote from dispatch/files.go.
pub fn shell_quote(s: &[u8]) -> Vec<u8> {
    const SPECIAL: &[u8] = b" \t\n'\"\\$`|&;<>()*?[]{}!#~";
    if !s.is_empty() && !s.iter().any(|c| SPECIAL.contains(c)) {
        return s.to_vec();
    }
    let mut out = vec![b'\''];
    for &c in s {
        if c == b'\'' {
            out.extend_from_slice(b"'\\''");
        } else {
            out.push(c);
        }
    }
    out.push(b'\'');
    out
}

/// encoding/json string encoding with SetEscapeHTML(false).
pub fn json_string(out: &mut Vec<u8>, s: &[u8]) {
    out.push(b'"');
    let mut i = 0;
    while i < s.len() {
        let c = s[i];
        if c < 0x80 {
            match c {
                b'"' => out.extend_from_slice(b"\\\""),
                b'\\' => out.extend_from_slice(b"\\\\"),
                b'\n' => out.extend_from_slice(b"\\n"),
                b'\r' => out.extend_from_slice(b"\\r"),
                b'\t' => out.extend_from_slice(b"\\t"),
                0x08 => out.extend_from_slice(b"\\b"),
                0x0c => out.extend_from_slice(b"\\f"),
                c if c < 0x20 => out.extend_from_slice(format!("\\u{:04x}", c).as_bytes()),
                c => out.push(c),
            }
            i += 1;
            continue;
        }
        let (r, w) = decode_rune(&s[i..]);
        match r {
            None => out.extend_from_slice(b"\\ufffd"),
            Some('\u{2028}') => out.extend_from_slice(b"\\u2028"),
            Some('\u{2029}') => out.extend_from_slice(b"\\u2029"),
            Some(_) => out.extend_from_slice(&s[i..i + w]),
        }
        i += w;
    }
    out.push(b'"');
}
