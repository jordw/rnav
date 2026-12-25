//! Balanced argument-list span extraction shared by language parsers.
use crate::lexkit::Scanner;
use std::ops::Range;

/// Return trimmed byte spans for top-level arguments in the call at `open`.
/// Returns `None` when the opening parenthesis, delimiter, or string is malformed.
pub fn argument_spans(src: &[u8], open: usize, ext: &str) -> Option<Vec<Range<usize>>> {
    Some(call_layout(src, open, ext)?.args)
}

pub struct Layout {
    pub args: Vec<Range<usize>>,
    pub commas: Vec<usize>,
    pub close: usize,
}

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'$' || b >= 0x80
}

fn supports_generics(ext: &str) -> bool {
    matches!(ext, "rs" | "ts" | "tsx" | "java" | "cs" | "cpp" | "cc" | "cxx" | "hpp" | "h" | "kt" | "swift")
}

/// If `src[pos..]` starts a Rust raw string (`r"..."`, `r#"..."#`, `br#"..."#`, `cr#"..."#`),
/// return `(open_quote_pos, hash_count)`.
fn rust_raw_string_start(src: &[u8], pos: usize) -> Option<(usize, usize)> {
    if pos > 0 && is_ident_byte(src[pos - 1]) {
        return None;
    }
    let after_prefix = match src.get(pos)? {
        b'r' => pos + 1,
        b'b' | b'c' if src.get(pos + 1) == Some(&b'r') => pos + 2,
        _ => return None,
    };
    let mut i = after_prefix;
    while src.get(i) == Some(&b'#') {
        i += 1;
    }
    if src.get(i) == Some(&b'"') {
        Some((i, i - after_prefix))
    } else {
        None
    }
}

fn scan_rust_raw_string(src: &[u8], open_quote: usize, hashes: usize) -> Option<usize> {
    let mut i = open_quote + 1;
    while i < src.len() {
        if src[i] == b'"' {
            let mut h = 0;
            while h < hashes && src.get(i + 1 + h) == Some(&b'#') {
                h += 1;
            }
            if h == hashes {
                return Some(i + 1 + hashes);
            }
        }
        i += 1;
    }
    None
}

/// If `src[pos..]` is a Rust character literal (`'a'`, `'\n'`, `'\u{1F600}'`), return
/// the byte offset after the closing `'`. Returns `None` for lifetimes like `'a` or `'static`.
fn rust_char_literal_end(src: &[u8], pos: usize) -> Option<usize> {
    if src.get(pos) != Some(&b'\'') {
        return None;
    }
    let next = *src.get(pos + 1)?;
    if next == b'\\' {
        let esc = *src.get(pos + 2)?;
        let end = if esc == b'u' && src.get(pos + 3) == Some(&b'{') {
            let mut i = pos + 4;
            while i < src.len() && src[i] != b'}' && src[i] != b'\n' && src[i] != b'\'' {
                i += 1;
            }
            if src.get(i) != Some(&b'}') {
                return None;
            }
            i + 1
        } else if esc == b'x' {
            pos + 5
        } else {
            pos + 3
        };
        return (src.get(end) == Some(&b'\'')).then_some(end + 1);
    }
    if next == b'\'' || next == b'\n' || next == b'\r' {
        return None;
    }
    let ch = std::str::from_utf8(src.get(pos + 1..(pos + 5).min(src.len()))?).ok()?.chars().next()?;
    let end = pos + 1 + ch.len_utf8();
    (src.get(end) == Some(&b'\'')).then_some(end + 1)
}

fn is_rust_closure_start(src: &[u8], open: usize, pos: usize) -> bool {
    if src.get(pos) != Some(&b'|') || src.get(pos + 1) == Some(&b'|') {
        return false;
    }
    let mut i = pos;
    while i > open && src[i - 1].is_ascii_whitespace() {
        i -= 1;
    }
    if i <= open + 1 {
        return true;
    }
    let prev = src[i - 1];
    if matches!(prev, b'(' | b',' | b'[' | b'{' | b'=' | b':' | b';' | b'!' | b'&' | b'*' | b'>' | b'+' | b'-' | b'?') {
        return true;
    }
    if is_ident_byte(prev) {
        let end = i;
        while i > open && is_ident_byte(src[i - 1]) {
            i -= 1;
        }
        return matches!(
            &src[i..end],
            b"move" | b"async" | b"static" | b"return" | b"yield" | b"break" | b"match" | b"if" | b"else" | b"in"
        );
    }
    false
}

/// Skip a Rust closure parameter list `|a, b: Vec<i32>|` starting at the opening `|`.
fn skip_rust_closure_params(src: &[u8], pos: usize) -> Option<usize> {
    let mut s = Scanner::new(src);
    s.pos = pos + 1;
    let mut stack: Vec<u8> = Vec::new();
    let mut angle_depth = 0usize;
    while !s.eof() {
        let c = s.peek();
        if s.starts_with(b"//") {
            s.skip_line_comment();
            continue;
        }
        if s.starts_with(b"/*") {
            s.advance(2);
            s.skip_block_comment(b"*/");
            continue;
        }
        if let Some((q, hashes)) = rust_raw_string_start(src, s.pos) {
            s.pos = scan_rust_raw_string(src, q, hashes)?;
            continue;
        }
        if c == b'\'' {
            if let Some(end) = rust_char_literal_end(src, s.pos) {
                s.pos = end;
            } else {
                s.next();
            }
            continue;
        }
        if c == b'"' {
            s.next();
            while !s.eof() {
                let ch = s.peek();
                s.next();
                if ch == b'\\' && !s.eof() {
                    s.next();
                } else if ch == b'"' {
                    break;
                }
            }
            continue;
        }
        match c {
            b'|' if stack.is_empty() && angle_depth == 0 => return Some(s.pos + 1),
            b';' if stack.is_empty() => return None,
            b'(' => {
                stack.push(b')');
                s.next();
            }
            b'[' => {
                stack.push(b']');
                s.next();
            }
            b'{' => {
                stack.push(b'}');
                s.next();
            }
            b')' | b']' | b'}' => {
                if stack.pop() != Some(c) {
                    return None;
                }
                s.next();
            }
            b'<' if stack.is_empty() => {
                angle_depth += 1;
                s.next();
            }
            b'>' if stack.is_empty() && angle_depth > 0 => {
                if s.pos > 0 && src[s.pos - 1] == b'-' {
                    s.next();
                } else {
                    angle_depth -= 1;
                    s.next();
                }
            }
            _ => {
                s.next();
            }
        }
    }
    None
}

/// If `src[pos]` is `<` starting a generic type argument list (e.g., `::<i32, i32>` or
/// `Map<K, V>()`), return the byte offset right after the matching `>`.
fn skip_type_args(src: &[u8], pos: usize, ext: &str, require_attached: bool) -> Option<usize> {
    if src.get(pos) != Some(&b'<') || !supports_generics(ext) {
        return None;
    }
    let turbofish = pos >= 2 && &src[pos - 2..pos] == b"::";
    if require_attached && !turbofish && !(pos > 0 && is_ident_byte(src[pos - 1])) {
        return None;
    }
    let mut s = Scanner::new(src);
    s.pos = pos + 1;
    let mut depth = 1usize;
    let mut stack: Vec<u8> = Vec::new();
    while !s.eof() {
        let c = s.peek();
        if s.starts_with(b"//") {
            s.skip_line_comment();
            continue;
        }
        if s.starts_with(b"/*") {
            s.advance(2);
            s.skip_block_comment(b"*/");
            continue;
        }
        if ext == "rs" && c == b'\'' {
            if let Some(end) = rust_char_literal_end(src, s.pos) {
                s.pos = end;
            } else {
                s.next();
            }
            continue;
        }
        if c == b'"' || (c == b'\'' && ext != "rs") {
            let q = c;
            s.next();
            let mut closed = false;
            while !s.eof() {
                let ch = s.peek();
                s.next();
                if ch == b'\\' && !s.eof() {
                    s.next();
                } else if ch == q {
                    closed = true;
                    break;
                }
            }
            if !closed {
                return None;
            }
            continue;
        }
        if stack.is_empty()
            && (c == b';'
                || s.starts_with(b"==")
                || s.starts_with(b"!=")
                || s.starts_with(b"&&")
                || s.starts_with(b"||")
                || s.starts_with(b"<="))
        {
            return None;
        }
        match c {
            b'(' => {
                stack.push(b')');
                s.next();
            }
            b'[' => {
                stack.push(b']');
                s.next();
            }
            b'{' => {
                stack.push(b'}');
                s.next();
            }
            b')' | b']' | b'}' => {
                if stack.pop() != Some(c) {
                    return None;
                }
                s.next();
            }
            b'<' if stack.is_empty() => {
                depth += 1;
                s.next();
            }
            b'>' if stack.is_empty() => {
                if s.pos > 0 && matches!(src[s.pos - 1], b'-' | b'=') {
                    s.next();
                } else {
                    depth -= 1;
                    s.next();
                    if depth == 0 {
                        if turbofish {
                            return Some(s.pos);
                        }
                        let mut k = s.pos;
                        while k < src.len() && src[k].is_ascii_whitespace() {
                            k += 1;
                        }
                        let ok = matches!(src.get(k), Some(b'(' | b'.' | b')' | b',' | b'{' | b'[' | b'>'))
                            || src.get(k..k + 2) == Some(b"::");
                        return ok.then_some(s.pos);
                    }
                }
            }
            _ => {
                s.next();
            }
        }
    }
    None
}

/// Find the opening `(` of a call whose identifier ends at byte `end`, skipping horizontal
/// whitespace and optional generic type arguments (`::<T>` in Rust or `<T>` in generic languages).
pub fn find_call_open(src: &[u8], end: usize, ext: &str) -> Option<usize> {
    let mut pos = end;
    while pos < src.len() && matches!(src[pos], b' ' | b'\t') {
        pos += 1;
    }
    if src.get(pos) == Some(&b'(') {
        return Some(pos);
    }
    if ext == "rs" && src.get(pos..pos + 3) == Some(b"::<") {
        let after = skip_type_args(src, pos + 2, ext, false)?;
        let mut k = after;
        while k < src.len() && matches!(src[k], b' ' | b'\t') {
            k += 1;
        }
        return (src.get(k) == Some(&b'(')).then_some(k);
    }
    if ext != "rs" && supports_generics(ext) && src.get(pos) == Some(&b'<') {
        let after = skip_type_args(src, pos, ext, false)?;
        let mut k = after;
        while k < src.len() && matches!(src[k], b' ' | b'\t') {
            k += 1;
        }
        return (src.get(k) == Some(&b'(')).then_some(k);
    }
    None
}

/// Skip a Python `lambda ...:` parameter list starting at `lambda`.
fn skip_py_lambda_params(src: &[u8], pos: usize) -> Option<usize> {
    if pos > 0 && is_ident_byte(src[pos - 1]) {
        return None;
    }
    if !src[pos..].starts_with(b"lambda") {
        return None;
    }
    let after = pos + 6;
    if !matches!(src.get(after), Some(b' ' | b'\t' | b'\r' | b'\n' | b':')) {
        return None;
    }
    let mut s = Scanner::new(src);
    s.pos = after;
    let mut stack: Vec<u8> = Vec::new();
    while !s.eof() {
        let c = s.peek();
        if c == b'#' {
            s.skip_line_comment();
            continue;
        }
        if c == b'\'' || c == b'"' {
            let q = c;
            let triple = s.src.get(s.pos..s.pos + 3) == Some(&[q, q, q][..]);
            s.advance(if triple { 3 } else { 1 });
            let mut closed = false;
            while !s.eof() {
                if triple && s.src.get(s.pos..s.pos + 3) == Some(&[q, q, q][..]) {
                    s.advance(3);
                    closed = true;
                    break;
                }
                let ch = s.peek();
                if !triple && ch == q {
                    s.next();
                    closed = true;
                    break;
                }
                if ch == b'\\' {
                    s.next();
                    if !s.eof() {
                        s.next();
                    }
                } else {
                    s.next();
                }
            }
            if !closed {
                return None;
            }
            continue;
        }
        match c {
            b':' if stack.is_empty() => return Some(s.pos + 1),
            b'(' => {
                stack.push(b')');
                s.next();
            }
            b'[' => {
                stack.push(b']');
                s.next();
            }
            b'{' => {
                stack.push(b'}');
                s.next();
            }
            b')' | b']' | b'}' => {
                if stack.pop() != Some(c) {
                    return None;
                }
                s.next();
            }
            _ => {
                s.next();
            }
        }
    }
    None
}

pub fn call_layout(src: &[u8], open: usize, ext: &str) -> Option<Layout> {
    let mut commas = Vec::new();
    if src.get(open) != Some(&b'(') {
        return None;
    }
    let py = matches!(ext, "py" | "pyi");
    let rs = ext == "rs";
    let mut s = Scanner::new(src);
    s.pos = open + 1;
    let mut stack = vec![b')'];
    let mut spans = Vec::new();
    let mut first = None;
    let mut last = 0usize;
    while !s.eof() {
        let c = s.peek();
        if (py && c == b'#') || (!py && s.starts_with(b"//")) {
            s.skip_line_comment();
            continue;
        }
        if !py && s.starts_with(b"/*") {
            s.advance(2);
            s.skip_block_comment(b"*/");
            continue;
        }
        if py && stack.len() == 1 && c == b'l' {
            if let Some(end) = skip_py_lambda_params(src, s.pos) {
                first.get_or_insert(s.pos);
                s.pos = end;
                last = s.pos;
                continue;
            }
        }
        if rs {
            if let Some((q, hashes)) = rust_raw_string_start(src, s.pos) {
                let start = s.pos;
                s.pos = scan_rust_raw_string(src, q, hashes)?;
                first.get_or_insert(start);
                last = s.pos;
                continue;
            }
            if c == b'\'' {
                let start = s.pos;
                if let Some(end) = rust_char_literal_end(src, s.pos) {
                    s.pos = end;
                    first.get_or_insert(start);
                    last = s.pos;
                } else {
                    // Rust lifetime (`'a`, `'static`, `'_`) or loop label.
                    first.get_or_insert(start);
                    s.next();
                    last = s.pos;
                }
                continue;
            }
            if stack.len() == 1 && is_rust_closure_start(src, open, s.pos) {
                if let Some(end) = skip_rust_closure_params(src, s.pos) {
                    first.get_or_insert(s.pos);
                    s.pos = end;
                    last = s.pos;
                    continue;
                }
            }
        }
        if c == b'\'' || c == b'"' || matches!(ext, "ts" | "tsx" | "js" | "jsx" | "go") && c == b'`' {
            let q = c;
            let triple = py && s.src.get(s.pos..s.pos + 3) == Some(&[q, q, q][..]);
            let start = s.pos;
            s.advance(if triple { 3 } else { 1 });
            let mut closed = false;
            while !s.eof() {
                if triple && s.src.get(s.pos..s.pos + 3) == Some(&[q, q, q][..]) {
                    s.advance(3);
                    closed = true;
                    break;
                }
                let ch = s.peek();
                if !triple && ch == q {
                    s.next();
                    closed = true;
                    break;
                }
                if ch == b'\\' && !(ext == "go" && q == 96) {
                    s.next();
                    if !s.eof() {
                        s.next();
                    }
                } else {
                    s.next();
                }
            }
            if !closed {
                return None;
            }
            first.get_or_insert(start);
            last = s.pos;
            continue;
        }
        if stack.len() == 1 && c == b'<' {
            if let Some(end) = skip_type_args(src, s.pos, ext, true) {
                first.get_or_insert(s.pos);
                s.pos = end;
                last = s.pos;
                continue;
            }
        }
        match c {
            b'(' => {
                first.get_or_insert(s.pos);
                stack.push(b')');
                s.next();
                last = s.pos;
            }
            b'[' => {
                first.get_or_insert(s.pos);
                stack.push(b']');
                s.next();
                last = s.pos;
            }
            b'{' => {
                first.get_or_insert(s.pos);
                stack.push(b'}');
                s.next();
                last = s.pos;
            }
            b')' | b']' | b'}' => {
                if stack.last().copied() != Some(c) {
                    return None;
                }
                if stack.len() == 1 {
                    if let Some(a) = first {
                        spans.push(a..last);
                    }
                    return Some(Layout { args: spans, commas, close: s.pos });
                }
                stack.pop();
                first.get_or_insert(s.pos);
                s.next();
                last = s.pos;
            }
            b',' if stack.len() == 1 => {
                commas.push(s.pos);
                let a = first?;
                spans.push(a..last);
                s.next();
                first = None;
            }
            _ => {
                if !c.is_ascii_whitespace() {
                    first.get_or_insert(s.pos);
                    last = s.pos + 1;
                }
                s.next();
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::{argument_spans, find_call_open};
    fn args<'a>(src: &'a str, open: usize, ext: &str) -> Vec<&'a str> {
        argument_spans(src.as_bytes(), open, ext).unwrap().iter().map(|r| &src[r.clone()]).collect()
    }
    #[test]
    fn empty_trailing_comma() {
        assert_eq!(args("f()", 1, "rs"), Vec::<&str>::new());
        assert_eq!(args("f(a,  b,)", 1, "rs"), ["a", "b"]);
    }
    #[test]
    fn nested_strings_comments_multiline() {
        let src = "f(a, call(x, y), [1, 2], {k: \"v,)\",}, /* , */ z)";
        assert_eq!(args(src, 1, "ts"), ["a", "call(x, y)", "[1, 2]", "{k: \"v,)\",}", "z"]);
    }
    #[test]
    fn python_comments_and_triples() {
        assert_eq!(args("f(a, # comment,\n b,)", 1, "py"), ["a", "b"]);
        assert_eq!(args("f('''a, )\nb''', c)", 1, "py"), ["'''a, )\nb'''", "c"]);
        assert_eq!(args("apply(lambda x, y: x + y, 10)", 5, "py"), ["lambda x, y: x + y", "10"]);
        assert_eq!(args("apply(lambda x=(1, 2), y=3: x, 10)", 5, "py"), ["lambda x=(1, 2), y=3: x", "10"]);
        assert_eq!(
            args("apply(lambda x, y: lambda a, b: x + a, 10)", 5, "py"),
            ["lambda x, y: lambda a, b: x + a", "10"]
        );
        assert_eq!(args("apply(lambda: 1, 2)", 5, "py"), ["lambda: 1", "2"]);
        assert_eq!(args("apply(lambda_fn(1, 2), 3)", 5, "py"), ["lambda_fn(1, 2)", "3"]);
    }
    #[test]
    fn rust_closures_lifetimes_raw_strings_and_generics() {
        assert_eq!(args("apply(|x, y| x + y, 10)", 5, "rs"), ["|x, y| x + y", "10"]);
        assert_eq!(
            args("apply(move |x: Vec<i32>, y: (u8, u8)| x, 10)", 5, "rs"),
            ["move |x: Vec<i32>, y: (u8, u8)| x", "10"]
        );
        assert_eq!(args("f(a | b, c | d)", 1, "rs"), ["a | b", "c | d"]);
        assert_eq!(args("f(|| 1, 2)", 1, "rs"), ["|| 1", "2"]);
        assert_eq!(args("f(h::<&'a str>(), 2)", 1, "rs"), ["h::<&'a str>()", "2"]);
        assert_eq!(args("f('a', '\\'', '\\u{1F600}', 2)", 1, "rs"), ["'a'", "'\\''", "'\\u{1F600}'", "2"]);
        assert_eq!(args("f(r#\"a \" b, )\"#, 1)", 1, "rs"), ["r#\"a \" b, )\"#", "1"]);
        assert_eq!(args("f(Map::<i32, i32>::new(), 3)", 1, "rs"), ["Map::<i32, i32>::new()", "3"]);
        assert_eq!(args("f(a < b, c > d)", 1, "rs"), ["a < b", "c > d"]);
        assert_eq!(args("f(new Map<string, number>(), 3)", 1, "ts"), ["new Map<string, number>()", "3"]);
        assert_eq!(args("f(a < b, c > (1))", 1, "ts"), ["a < b", "c > (1)"]);
    }
    #[test]
    fn find_call_open_handles_generics() {
        assert_eq!(find_call_open(b"combine::<i32>(1, 2)", 7, "rs"), Some(14));
        assert_eq!(find_call_open(b"combine::<Vec<i32>, String>(1)", 7, "rs"), Some(27));
        assert_eq!(find_call_open(b"fetch<User, Error>(1)", 5, "ts"), Some(18));
        assert_eq!(find_call_open(b"a < b", 1, "ts"), None);
    }
    #[test]
    fn malformed_returns_none() {
        assert_eq!(argument_spans(b"f(a, [b)", 1, "rs"), None);
        assert_eq!(argument_spans(b"f(a", 1, "go"), None);
        assert_eq!(argument_spans(b"f(a)", 0, "go"), None);
        assert_eq!(argument_spans(b"f(a,,b)", 1, "go"), None);
        assert_eq!(argument_spans(b"f('open)", 1, "py"), None);
        assert_eq!(argument_spans(b"f(r#\"unclosed\")", 1, "rs"), None);
    }
}
