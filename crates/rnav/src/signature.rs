//! Port of the signature half of internal/codeindex/ondemand
//! (signatures.go: ExtractSignatureFromSource and the per-language
//! signature rules; blockscan.go: firstTopLevelBrace; lexkit's
//! CFamilyStrings). `focus <file>` prints these, one line per symbol.
//!
//! Everything works on bytes, as Go's strings do: a file that is not UTF-8
//! slices and trims the same way.

use crate::gocompat::{decode_rune, is_space, trim_space};
use parsers::lexkit::Scanner;

/// lexkit.CFamilyStrings: "…" and '…' literals, `…` raw strings, // and
/// /* */ comments.
pub(crate) fn cfamily_strings(s: &mut Scanner) -> bool {
    match s.peek() {
        b'"' => {
            s.scan_simple_string(b'"');
            true
        }
        b'\'' => {
            s.scan_simple_string(b'\'');
            true
        }
        b'`' => {
            s.next();
            while !s.eof() && s.peek() != b'`' {
                s.next();
            }
            if !s.eof() {
                s.next();
            }
            true
        }
        b'/' if s.peek_at(1) == b'/' => {
            s.skip_line_comment();
            true
        }
        b'/' if s.peek_at(1) == b'*' => {
            s.advance(2);
            s.skip_block_comment(b"*/");
            true
        }
        _ => false,
    }
}

/// firstTopLevelBrace: the first '{' outside strings and comments.
pub fn first_top_level_brace(body: &[u8]) -> Option<usize> {
    let mut s = Scanner::new(body);
    while !s.eof() {
        if cfamily_strings(&mut s) {
            continue;
        }
        if s.peek() == b'{' {
            return Some(s.pos);
        }
        s.next();
    }
    None
}

/// filepath.Ext (case kept, as ExtractSignatureFromSource uses it).
pub fn path_ext(p: &str) -> &str {
    let b = p.as_bytes();
    let mut i = b.len();
    while i > 0 && !crate::gopath::OS.is_sep(b[i - 1]) {
        i -= 1;
        if b[i] == b'.' {
            return &p[i..];
        }
    }
    ""
}

fn first_line(s: &[u8]) -> &[u8] {
    match s.iter().position(|&c| c == b'\n') {
        Some(i) => &s[..i],
        None => s,
    }
}

/// strings.TrimRight(s, " \t\n").
fn trim_right_ws(mut s: &[u8]) -> &[u8] {
    while let Some(&c) = s.last() {
        if c == b' ' || c == b'\t' || c == b'\n' {
            s = &s[..s.len() - 1];
        } else {
            break;
        }
    }
    s
}

/// strings.Fields over bytes (unicode.IsSpace; invalid UTF-8 is not space).
pub fn fields(s: &[u8]) -> Vec<&[u8]> {
    let mut out = Vec::new();
    let mut i = 0;
    let mut start: Option<usize> = None;
    while i < s.len() {
        let (r, w) = decode_rune(&s[i..]);
        let sp = matches!(r, Some(c) if is_space(c));
        match (sp, start) {
            (true, Some(st)) => {
                out.push(&s[st..i]);
                start = None;
            }
            (false, None) => start = Some(i),
            _ => {}
        }
        i += w;
    }
    if let Some(st) = start {
        out.push(&s[st..]);
    }
    out
}

fn brace_signature(body: &[u8]) -> Vec<u8> {
    match first_top_level_brace(body) {
        Some(i) => trim_right_ws(&body[..i]).to_vec(),
        None => first_line(body).to_vec(),
    }
}

fn extract_go_fields(body: &[u8]) -> Vec<u8> {
    let mut flds: Vec<Vec<u8>> = Vec::new();
    for line in body.split(|&c| c == b'\n') {
        let line = trim_space(line);
        if line.is_empty() || line == b"}" || line.starts_with(b"//") {
            continue;
        }
        let parts = fields(line);
        if parts.len() >= 2 {
            flds.push([parts[0], b" ", parts[1]].concat());
        } else if parts.len() == 1 && parts[0] != b"}" {
            flds.push(parts[0].to_vec());
        }
    }
    if flds.is_empty() {
        return Vec::new();
    }
    const MAX: usize = 30;
    if flds.len() > MAX {
        let mut s = flds[..MAX].join(&b"; "[..]);
        s.extend_from_slice(format!("; // ... {} more fields", flds.len() - MAX).as_bytes());
        return s;
    }
    flds.join(&b"; "[..])
}

fn go_signature(body: &[u8], typ: &str) -> Vec<u8> {
    match typ {
        "function" | "method" => brace_signature(body),
        "type" => match first_top_level_brace(body) {
            Some(i) => {
                let mut h = trim_right_ws(&body[..i + 1]).to_vec();
                h.push(b' ');
                let f = extract_go_fields(&body[i + 1..]);
                if f.is_empty() {
                    h.extend_from_slice(b"... }");
                } else {
                    h.extend_from_slice(&f);
                    h.extend_from_slice(b" }");
                }
                h
            }
            None => first_line(body).to_vec(),
        },
        _ => first_line(body).to_vec(),
    }
}

fn python_signature(body: &[u8]) -> Vec<u8> {
    let mut sig: Vec<&[u8]> = Vec::new();
    for line in body.split(|&c| c == b'\n') {
        let t = trim_space(line);
        if t.starts_with(b"@") {
            sig.push(line);
            continue;
        }
        if t.starts_with(b"def ") || t.starts_with(b"class ") {
            match line.iter().position(|&c| c == b':') {
                Some(i) => sig.push(&line[..i + 1]),
                None => sig.push(line),
            }
            break;
        }
        sig.push(line);
        break;
    }
    sig.join(&b"\n"[..])
}

/// ExtractSignatureFromSource(sym, src) for a symbol of `file` (abs path).
pub fn from_source(file: &str, typ: &str, name: &[u8], start: u32, end: u32, src: &[u8]) -> Vec<u8> {
    if end as usize > src.len() || start > end {
        return [typ.as_bytes(), b" ", name].concat();
    }
    let body = &src[start as usize..end as usize];
    match path_ext(file) {
        ".go" => go_signature(body, typ),
        ".py" => python_signature(body),
        ".js" | ".jsx" | ".ts" | ".tsx" | ".rs" | ".java" | ".c" | ".h" | ".cpp" | ".cc" | ".cxx" | ".hpp" | ".hxx"
        | ".hh" | ".php" | ".zig" => brace_signature(body),
        _ => first_line(body).to_vec(),
    }
}

/// dispatch.oneLine: the first line, trimmed.
pub fn one_line(s: &[u8]) -> &[u8] {
    trim_space(first_line(s))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn braces_skip_strings_and_comments() {
        assert_eq!(first_top_level_brace(b"f(x = \"{\") {"), Some(11));
        assert_eq!(first_top_level_brace(b"// {\n{"), Some(5));
        assert_eq!(first_top_level_brace(b"/* { */ `{` '{' x"), None);
        assert_eq!(brace_signature(b"func f() {\n}"), b"func f()");
        assert_eq!(path_ext("/a.b/c"), "");
        assert_eq!(path_ext("/a/c.GO"), ".GO");
    }

    #[test]
    fn go_type_fields() {
        let src = b"type T struct {\n\tA int // x\n\tB\n}";
        assert_eq!(go_signature(src, "type"), b"type T struct { A int; B }");
        assert_eq!(fields("a\u{a0}b  c".as_bytes()), vec![&b"a"[..], b"b", b"c"]);
    }
}

// Go test port (docs/port/GO-TESTS.md).
#[cfg(test)]
#[path = "gotests_blockscan.rs"]
mod gotests_blockscan;
