//! Go RE2 (`regexp`) on top of the `regex` crate.
//!
//! The two engines share syntax and leftmost-first semantics, but differ in:
//!   * Perl classes and word boundaries: ASCII in Go, Unicode in Rust by
//!     default -> rewritten to explicit ASCII classes / `(?-u:\b)`.
//!   * `\<` `\>` are literals in Go, word boundaries in Rust -> rewritten.
//!   * `\Q...\E` quoting: Go only -> rewritten to escaped literals.
//!   * Error messages: Go's are reproduced for the common syntax errors by a
//!     small pre-parser (`go_check`). TODO(spike): not every Go error code.
//!   * Invalid UTF-8 in the haystack: Go treats each bad byte as U+FFFD (so
//!     `.` matches it); Rust's `.` does not. Not emulated.

use regex::bytes::{Regex, RegexBuilder};

/// Go's \p{…} names: unicode.Categories + unicode.Scripts + "Any"
/// (case-sensitive; Rust also accepts loose and binary-property names).
const GO_UNICODE_NAMES: &[&str] = &[
    "Adlam",
    "Ahom",
    "Anatolian_Hieroglyphs",
    "Any",
    "Arabic",
    "Armenian",
    "Avestan",
    "Balinese",
    "Bamum",
    "Bassa_Vah",
    "Batak",
    "Bengali",
    "Bhaiksuki",
    "Bopomofo",
    "Brahmi",
    "Braille",
    "Buginese",
    "Buhid",
    "C",
    "Canadian_Aboriginal",
    "Carian",
    "Caucasian_Albanian",
    "Cc",
    "Cf",
    "Chakma",
    "Cham",
    "Cherokee",
    "Chorasmian",
    "Co",
    "Common",
    "Coptic",
    "Cs",
    "Cuneiform",
    "Cypriot",
    "Cypro_Minoan",
    "Cyrillic",
    "Deseret",
    "Devanagari",
    "Dives_Akuru",
    "Dogra",
    "Duployan",
    "Egyptian_Hieroglyphs",
    "Elbasan",
    "Elymaic",
    "Ethiopic",
    "Georgian",
    "Glagolitic",
    "Gothic",
    "Grantha",
    "Greek",
    "Gujarati",
    "Gunjala_Gondi",
    "Gurmukhi",
    "Han",
    "Hangul",
    "Hanifi_Rohingya",
    "Hanunoo",
    "Hatran",
    "Hebrew",
    "Hiragana",
    "Imperial_Aramaic",
    "Inherited",
    "Inscriptional_Pahlavi",
    "Inscriptional_Parthian",
    "Javanese",
    "Kaithi",
    "Kannada",
    "Katakana",
    "Kawi",
    "Kayah_Li",
    "Kharoshthi",
    "Khitan_Small_Script",
    "Khmer",
    "Khojki",
    "Khudawadi",
    "L",
    "Lao",
    "Latin",
    "Lepcha",
    "Limbu",
    "Linear_A",
    "Linear_B",
    "Lisu",
    "Ll",
    "Lm",
    "Lo",
    "Lt",
    "Lu",
    "Lycian",
    "Lydian",
    "M",
    "Mahajani",
    "Makasar",
    "Malayalam",
    "Mandaic",
    "Manichaean",
    "Marchen",
    "Masaram_Gondi",
    "Mc",
    "Me",
    "Medefaidrin",
    "Meetei_Mayek",
    "Mende_Kikakui",
    "Meroitic_Cursive",
    "Meroitic_Hieroglyphs",
    "Miao",
    "Mn",
    "Modi",
    "Mongolian",
    "Mro",
    "Multani",
    "Myanmar",
    "N",
    "Nabataean",
    "Nag_Mundari",
    "Nandinagari",
    "Nd",
    "New_Tai_Lue",
    "Newa",
    "Nko",
    "Nl",
    "No",
    "Nushu",
    "Nyiakeng_Puachue_Hmong",
    "Ogham",
    "Ol_Chiki",
    "Old_Hungarian",
    "Old_Italic",
    "Old_North_Arabian",
    "Old_Permic",
    "Old_Persian",
    "Old_Sogdian",
    "Old_South_Arabian",
    "Old_Turkic",
    "Old_Uyghur",
    "Oriya",
    "Osage",
    "Osmanya",
    "P",
    "Pahawh_Hmong",
    "Palmyrene",
    "Pau_Cin_Hau",
    "Pc",
    "Pd",
    "Pe",
    "Pf",
    "Phags_Pa",
    "Phoenician",
    "Pi",
    "Po",
    "Ps",
    "Psalter_Pahlavi",
    "Rejang",
    "Runic",
    "S",
    "Samaritan",
    "Saurashtra",
    "Sc",
    "Sharada",
    "Shavian",
    "Siddham",
    "SignWriting",
    "Sinhala",
    "Sk",
    "Sm",
    "So",
    "Sogdian",
    "Sora_Sompeng",
    "Soyombo",
    "Sundanese",
    "Syloti_Nagri",
    "Syriac",
    "Tagalog",
    "Tagbanwa",
    "Tai_Le",
    "Tai_Tham",
    "Tai_Viet",
    "Takri",
    "Tamil",
    "Tangsa",
    "Tangut",
    "Telugu",
    "Thaana",
    "Thai",
    "Tibetan",
    "Tifinagh",
    "Tirhuta",
    "Toto",
    "Ugaritic",
    "Vai",
    "Vithkuqi",
    "Wancho",
    "Warang_Citi",
    "Yezidi",
    "Yi",
    "Z",
    "Zanabazar_Square",
    "Zl",
    "Zp",
    "Zs",
];

/// Rust spells Go's negated name `\p{^Greek}` as `\P{Greek}`.
fn rust_unicode_class(frag: &str) -> String {
    if let Some(rest) = frag.strip_prefix("\\p{^") {
        return format!("\\P{{{}", rest);
    }
    if let Some(rest) = frag.strip_prefix("\\P{^") {
        return format!("\\p{{{}", rest);
    }
    frag.to_string()
}

fn check_unicode_class(frag: &str) -> Result<(), String> {
    // frag is \pX, \PX, \p{Name} or \p{^Name}
    let name = if frag.as_bytes().get(2) == Some(&b'{') { &frag[3..frag.len() - 1] } else { &frag[2..] };
    let name = name.strip_prefix('^').unwrap_or(name);
    if GO_UNICODE_NAMES.contains(&name) {
        Ok(())
    } else {
        Err(err("invalid character class range", frag))
    }
}

/// Go's regexp sees an invalid UTF-8 byte as one U+FFFD rune. Matching the
/// haystack with every such byte replaced by U+FFFD reproduces that exactly
/// (std's from_utf8_lossy would merge some runs, so it is not used).
pub fn go_lossy(b: &[u8]) -> std::borrow::Cow<'_, [u8]> {
    if std::str::from_utf8(b).is_ok() {
        return std::borrow::Cow::Borrowed(b);
    }
    let mut out = Vec::with_capacity(b.len() + 16);
    let mut i = 0;
    while i < b.len() {
        let (r, w) = crate::gocompat::decode_rune(&b[i..]);
        match r {
            Some(_) => out.extend_from_slice(&b[i..i + w]),
            None => out.extend_from_slice("\u{FFFD}".as_bytes()),
        }
        i += w;
    }
    std::borrow::Cow::Owned(out)
}

/// Map a byte offset in go_lossy(b) back to b.
pub fn lossy_offset_to_orig(b: &[u8], lossy_off: usize) -> usize {
    let (mut i, mut j) = (0usize, 0usize);
    while i < b.len() && j < lossy_off {
        let (r, w) = crate::gocompat::decode_rune(&b[i..]);
        j += if r.is_some() { w } else { 3 };
        i += w;
    }
    i
}

pub fn quote_meta(s: &str) -> String {
    // regexp.QuoteMeta: backslash before each of \.+*?()|[]{}^$
    let mut out = String::with_capacity(s.len() * 2);
    for c in s.chars() {
        if "\\.+*?()|[]{}^$".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

fn err(code: &str, expr: &str) -> String {
    format!("error parsing regexp: {}: `{}`", code, expr)
}

/// Compile a Go regexp given as bytes (argv): Go rejects invalid UTF-8 with
/// the rest of the pattern from the first bad byte.
pub fn compile_bytes(pat: &[u8]) -> Result<Regex, Vec<u8>> {
    match std::str::from_utf8(pat) {
        Ok(s) => compile(s).map_err(|e| e.into_bytes()),
        Err(e) => {
            let mut m = b"error parsing regexp: invalid UTF-8: `".to_vec();
            m.extend_from_slice(&pat[e.valid_up_to()..]);
            m.push(b'`');
            Err(m)
        }
    }
}

/// Compile a Go regexp. Err carries Go's error text.
pub fn compile(pat: &str) -> Result<Regex, String> {
    let translated = go_check_translate(pat)?;
    RegexBuilder::new(&translated).size_limit(64 << 20).build().map_err(|e| {
        format!("error parsing regexp: (rnav: no Go equivalent) {}", e.to_string().lines().last().unwrap_or(""))
    })
}

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn push_lit(out: &mut String, c: char) {
    if "\\.+*?()|[]{}^$#&-~ ".contains(c) {
        out.push('\\');
    }
    out.push(c);
}

/// Validate with Go's parser rules (common cases) and translate to Rust syntax.
fn go_check_translate(pat: &str) -> Result<String, String> {
    let chars: Vec<(usize, char)> = pat.char_indices().collect();
    let mut out = String::with_capacity(pat.len() + 16);
    let mut i = 0;
    let mut depth: Vec<usize> = Vec::new();
    // can_repeat: there is an operand before (not at start / after ( or |)
    let mut can_repeat = false;
    // last token was a repetition operator (for nested-repetition errors)
    let mut last_rep: Option<usize> = None;
    let n = chars.len();
    let at = |k: usize| if k < n { chars[k].0 } else { pat.len() };
    while i < n {
        let (off, c) = chars[i];
        match c {
            '(' => {
                depth.push(off);
                // flags group (?i) etc. pass through; (?P<name> / (?<name> too
                let mut j = i + 1;
                out.push('(');
                if j < n && chars[j].1 == '?' {
                    // Go's parsePerlFlags: named groups, or flags [imsU-] then : or ).
                    let named = j + 1 < n
                        && (chars[j + 1].1 == '<' || (chars[j + 1].1 == 'P' && j + 2 < n && chars[j + 2].1 == '<'));
                    if !named {
                        let mut k = j + 1;
                        let mut sign_neg = false;
                        let mut saw_flag = false;
                        loop {
                            if k >= n {
                                return Err(err("invalid or unsupported Perl syntax", &pat[off..]));
                            }
                            match chars[k].1 {
                                'i' | 'm' | 's' | 'U' => saw_flag = true,
                                '-' if !sign_neg => {
                                    sign_neg = true;
                                    saw_flag = false;
                                }
                                ':' | ')' if !(sign_neg && !saw_flag) => break,
                                _ => return Err(err("invalid or unsupported Perl syntax", &pat[off..at(k + 1)])),
                            }
                            k += 1;
                        }
                    }
                    if named {
                        let name_start = if chars[j + 1].1 == '<' { j + 2 } else { j + 3 };
                        let Some(close) = (name_start..n).find(|&k| chars[k].1 == '>') else {
                            return Err(err("invalid named capture", &pat[off..]));
                        };
                        let name = &pat[at(name_start)..at(close)];
                        if name.is_empty() || !name.chars().all(is_word) {
                            return Err(err("invalid named capture", &pat[off..at(close + 1)]));
                        }
                    }
                    // copy up to ':' or ')' or '>' (named)
                    let start = j;
                    while j < n && chars[j].1 != ':' && chars[j].1 != ')' && chars[j].1 != '>' {
                        j += 1;
                    }
                    if j < n {
                        let end = j + 1;
                        out.push_str(&pat[at(start)..at(end)]);
                        if chars[j].1 == ')' {
                            // pure flag group: closes immediately
                            depth.pop();
                            i = end;
                            can_repeat = false;
                            last_rep = None;
                            continue;
                        }
                        i = end;
                    } else {
                        return Err(err("missing closing )", pat));
                    }
                } else {
                    i = j;
                }
                can_repeat = false;
                last_rep = None;
                continue;
            }
            ')' => {
                if depth.pop().is_none() {
                    return Err(err("unexpected )", pat));
                }
                out.push(')');
                can_repeat = true;
                last_rep = None;
            }
            '|' => {
                out.push('|');
                can_repeat = false;
                last_rep = None;
            }
            '*' | '+' | '?' => {
                if let Some(r) = last_rep {
                    // `a*?` is a non-greedy modifier, not a repetition.
                    if c == '?' && r + 1 == i {
                        out.push('?');
                        last_rep = None;
                        i += 1;
                        continue;
                    }
                    return Err(err("invalid nested repetition operator", &pat[at(r)..at(i + 1)]));
                }
                if !can_repeat {
                    return Err(err("missing argument to repetition operator", &pat[off..at(i + 1)]));
                }
                out.push(c);
                last_rep = Some(i);
                i += 1;
                continue;
            }
            '{' => {
                // {n}, {n,}, {n,m} is a repeat; anything else is a literal in Go.
                let mut j = i + 1;
                while j < n && (chars[j].1.is_ascii_digit() || chars[j].1 == ',') {
                    j += 1;
                }
                let body = &pat[at(i + 1)..at(j)];
                let valid = j < n
                    && chars[j].1 == '}'
                    && !body.is_empty()
                    && body.matches(',').count() <= 1
                    && !body.starts_with(',');
                if valid {
                    if !can_repeat {
                        return Err(err("missing argument to repetition operator", &pat[off..at(j + 1)]));
                    }
                    if let Some(r) = last_rep {
                        return Err(err("invalid nested repetition operator", &pat[at(r)..at(j + 1)]));
                    }
                    let (a, b) = body.split_once(',').map(|(a, b)| (a, Some(b))).unwrap_or((body, None));
                    let an: u32 = a.parse().unwrap_or(u32::MAX);
                    let bn: Option<u32> =
                        b.and_then(|b| if b.is_empty() { None } else { Some(b.parse().unwrap_or(u32::MAX)) });
                    if an > 1000 || bn.is_some_and(|b| b > 1000 || b < an) {
                        return Err(err("invalid repeat count", &pat[off..at(j + 1)]));
                    }
                    out.push_str(&pat[off..at(j + 1)]);
                    last_rep = Some(i);
                    i = j + 1;
                    continue;
                }
                out.push_str("\\{");
                can_repeat = true;
                last_rep = None;
            }
            '[' => {
                let (s, next) = class(pat, &chars, i)?;
                out.push_str(&s);
                i = next;
                can_repeat = true;
                last_rep = None;
                continue;
            }
            '\\' => {
                if i + 1 >= n {
                    return Err(err("trailing backslash at end of expression", ""));
                }
                let e = chars[i + 1].1;
                let mut next = i + 2;
                match e {
                    'b' => out.push_str("(?-u:\\b)"),
                    'B' => out.push_str("(?-u:\\B)"),
                    'd' => out.push_str("[0-9]"),
                    'D' => out.push_str("[^0-9]"),
                    's' => out.push_str("[\\t\\n\\f\\r ]"),
                    'S' => out.push_str("[^\\t\\n\\f\\r ]"),
                    'w' => out.push_str("[0-9A-Za-z_]"),
                    'W' => out.push_str("[^0-9A-Za-z_]"),
                    'A' | 'z' | 'a' | 'f' | 'n' | 'r' | 't' | 'v' => {
                        out.push('\\');
                        out.push(e);
                    }
                    'Q' => {
                        // literal text up to \E or end
                        let rest = &pat[at(i + 2)..];
                        let (lit, consumed) = match rest.find("\\E") {
                            Some(k) => (&rest[..k], k + 2),
                            None => (rest, rest.len()),
                        };
                        for ch in lit.chars() {
                            push_lit(&mut out, ch);
                        }
                        let end_byte = at(i + 2) + consumed;
                        next = chars.iter().position(|&(o, _)| o >= end_byte).unwrap_or(n);
                    }
                    'x' => {
                        let (s, nx) = hex_escape(pat, &chars, i)?;
                        out.push_str(&s);
                        next = nx;
                    }
                    'p' | 'P' => {
                        // \pL or \p{Greek}
                        if i + 2 >= n {
                            return Err(err("invalid character class range", &pat[off..]));
                        }
                        if chars[i + 2].1 == '{' {
                            let close = (i + 3..n).find(|&k| chars[k].1 == '}');
                            let Some(k) = close else { return Err(err("invalid character class range", &pat[off..])) };
                            next = k + 1;
                        } else {
                            next = i + 3;
                        }
                        check_unicode_class(&pat[off..at(next)])?;
                        out.push_str(&rust_unicode_class(&pat[off..at(next)]));
                    }
                    '0'..='7' if e == '0' || (i + 2 < n && chars[i + 2].1.is_ascii_digit()) => {
                        // Go: octal \0, \012 (backrefs \1.. are invalid)
                        if e != '0' {
                            return Err(err("invalid escape sequence", &pat[off..at(i + 2)]));
                        }
                        let mut k = i + 2;
                        let mut v = 0u32;
                        while k < n && k < i + 4 && ('0'..='7').contains(&chars[k].1) {
                            v = v * 8 + chars[k].1 as u32 - '0' as u32;
                            k += 1;
                        }
                        out.push_str(&format!("\\x{{{:x}}}", v));
                        next = k;
                    }
                    c if (c as u32) < 0x80 && !is_word(c) => push_lit(&mut out, c),
                    _ => return Err(err("invalid escape sequence", &pat[off..at(i + 2)])),
                }
                i = next;
                can_repeat = true;
                last_rep = None;
                continue;
            }
            '^' | '$' => {
                out.push(c);
                // Go: `^*` is allowed (repeat of empty assertion)
                can_repeat = true;
                last_rep = None;
            }
            '.' => {
                out.push('.');
                can_repeat = true;
                last_rep = None;
            }
            c => {
                push_lit(&mut out, c);
                can_repeat = true;
                last_rep = None;
            }
        }
        i += 1;
    }
    if !depth.is_empty() {
        return Err(err("missing closing )", pat));
    }
    Ok(out)
}

fn hex_escape(pat: &str, chars: &[(usize, char)], i: usize) -> Result<(String, usize), String> {
    let n = chars.len();
    let off = chars[i].0;
    let at = |k: usize| if k < n { chars[k].0 } else { pat.len() };
    if i + 2 < n && chars[i + 2].1 == '{' {
        let close = (i + 3..n).find(|&k| chars[k].1 == '}');
        let Some(k) = close else { return Err(err("invalid escape sequence", &pat[off..])) };
        let body = &pat[at(i + 3)..at(k)];
        if body.is_empty() || u32::from_str_radix(body, 16).map(|v| v > 0x10FFFF).unwrap_or(true) {
            return Err(err("invalid escape sequence", &pat[off..at(k + 1)]));
        }
        return Ok((pat[off..at(k + 1)].to_string(), k + 1));
    }
    if i + 3 < n && chars[i + 2].1.is_ascii_hexdigit() && chars[i + 3].1.is_ascii_hexdigit() {
        return Ok((pat[off..at(i + 4)].to_string(), i + 4));
    }
    Err(err("invalid escape sequence", &pat[off..at((i + 4).min(n))]))
}

/// A bracket class starting at chars[i] == '['. Returns the Rust text and
/// the index after the closing ']'.
fn class(pat: &str, chars: &[(usize, char)], i: usize) -> Result<(String, usize), String> {
    let n = chars.len();
    let off = chars[i].0;
    let at = |k: usize| if k < n { chars[k].0 } else { pat.len() };
    let mut out = String::from("[");
    let mut j = i + 1;
    if j < n && chars[j].1 == '^' {
        out.push('^');
        j += 1;
    }
    let mut first = true;
    loop {
        if j >= n {
            return Err(err("missing closing ]", &pat[off..]));
        }
        let c = chars[j].1;
        if c == ']' && !first {
            out.push(']');
            return Ok((out, j + 1));
        }
        first = false;
        if c == '[' && j + 1 < n && chars[j + 1].1 == ':' {
            // [:alpha:]
            if let Some(k) = (j + 2..n.saturating_sub(1)).find(|&k| chars[k].1 == ':' && chars[k + 1].1 == ']') {
                out.push_str(&pat[at(j)..at(k + 2)]);
                j = k + 2;
                continue;
            }
        }
        if c == '\\' {
            if j + 1 >= n {
                return Err(err("trailing backslash at end of expression", ""));
            }
            let e = chars[j + 1].1;
            match e {
                'd' => out.push_str("0-9"),
                's' => out.push_str("\\t\\n\\f\\r "),
                'w' => out.push_str("0-9A-Za-z_"),
                'D' | 'S' | 'W' => {
                    // TODO(spike): negated Perl class inside a bracket keeps
                    // Rust's Unicode meaning.
                    out.push('\\');
                    out.push(e);
                }
                'x' => {
                    let (s, nx) = hex_escape(pat, chars, j)?;
                    out.push_str(&s);
                    j = nx;
                    continue;
                }
                'p' | 'P' => {
                    let mut k = j + 3;
                    if j + 2 < n && chars[j + 2].1 == '{' {
                        let close = (j + 3..n).find(|&k| chars[k].1 == '}');
                        let Some(kk) = close else { return Err(err("invalid character class range", &pat[at(j)..])) };
                        k = kk + 1;
                    }
                    check_unicode_class(&pat[at(j)..at(k)])?;
                    out.push_str(&rust_unicode_class(&pat[at(j)..at(k)]));
                    j = k;
                    continue;
                }
                'a' | 'f' | 'n' | 'r' | 't' | 'v' => {
                    out.push('\\');
                    out.push(e);
                }
                c if (c as u32) < 0x80 && !is_word(c) => {
                    out.push('\\');
                    out.push(c);
                }
                _ => return Err(err("invalid escape sequence", &pat[at(j)..at(j + 2)])),
            }
            j += 2;
            continue;
        }
        // range validity a-b
        if j + 2 < n && chars[j + 1].1 == '-' && chars[j + 2].1 != ']' && chars[j + 2].1 != '\\' {
            let lo = c;
            let hi = chars[j + 2].1;
            if hi < lo {
                return Err(err("invalid character class range", &pat[at(j)..at(j + 3)]));
            }
        }
        match c {
            '[' | '&' | '~' | '-' if c != '-' || true => {
                if c == '-' {
                    // keep '-' as range operator unless at an edge
                    out.push('-');
                } else {
                    out.push('\\');
                    out.push(c);
                }
            }
            _ => out.push(c),
        }
        j += 1;
    }
}
