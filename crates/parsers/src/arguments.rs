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

pub fn call_layout(src: &[u8], open: usize, ext: &str) -> Option<Layout> {
    let mut commas = Vec::new();
    if src.get(open) != Some(&b'(') {
        return None;
    }
    let py = matches!(ext, "py" | "pyi");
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
    use super::argument_spans;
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
    }
    #[test]
    fn malformed_returns_none() {
        assert_eq!(argument_spans(b"f(a, [b)", 1, "rs"), None);
        assert_eq!(argument_spans(b"f(a", 1, "go"), None);
        assert_eq!(argument_spans(b"f(a)", 0, "go"), None);
        assert_eq!(argument_spans(b"f(a,,b)", 1, "go"), None);
        assert_eq!(argument_spans(b"f('open)", 1, "py"), None);
    }
}
