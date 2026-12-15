//! Byte-oriented text helpers: strict UTF-8 decoding of paths and search
//! results (an invalid byte is one U+FFFD), trimming, case folding, C-style
//! quoting, POSIX shell quoting and JSON string encoding.

/// Decode one rune: invalid or truncated sequences yield (None, 1).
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

/// Number of runes, counting each invalid byte as one.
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

/// Unicode White_Space.
pub fn is_space(c: char) -> bool {
    c.is_whitespace()
}

/// Trim Unicode whitespace from both ends of a byte string (invalid UTF-8 is
/// never whitespace).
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

/// Lower-case a byte string; invalid UTF-8 becomes U+FFFD.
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
        match r {
            None => out.extend_from_slice("\u{FFFD}".as_bytes()),
            Some(c) => {
                for lc in c.to_lowercase() {
                    out.extend_from_slice(lc.encode_utf8(&mut buf).as_bytes());
                }
            }
        }
    }
    out
}

/// Lower-case one rune.
pub fn lower_rune(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

/// C-style double-quoted string (as printed for a path or a pattern).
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
            Some(c) => match c {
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
            },
        }
        i += w;
    }
    out.push('"');
    out
}

/// A character that can be printed as itself inside `quote`: not a control
/// character and not a non-ASCII whitespace character.
fn is_print(c: char) -> bool {
    if c.is_control() || (c.is_whitespace() && c != ' ') {
        return false;
    }
    // Format controls and private-use code points are not printable.
    let u = c as u32;
    !matches!(u, 0x00AD | 0x061C | 0x180E | 0x200B..=0x200F | 0x202A..=0x202E | 0x2060..=0x2064 | 0x2066..=0x206F
        | 0xFEFF | 0xFFF9..=0xFFFB | 0xE000..=0xF8FF | 0xF0000..=0xFFFFD | 0x100000..=0x10FFFD)
}

/// Parse a base-10 integer with an optional sign, within i64.
pub fn atoi(s: &str) -> Option<i64> {
    s.parse::<i64>().ok()
}

/// Single-quotes `s` for a POSIX shell unless it is non-empty and free of
/// shell metacharacters.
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

/// JSON string encoding (one U+FFFD per invalid byte).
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
