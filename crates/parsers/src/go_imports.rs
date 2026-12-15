//! Go import hints for selectors. No dependency loading or type inference.
use crate::lexkit::Scanner;
use std::collections::HashMap;

#[derive(Default)]
pub struct Imports {
    // selector offset -> (import path, explicit alias)
    pub selectors: HashMap<usize, (std::sync::Arc<str>, bool)>,
}

pub fn package_name(data: &[u8]) -> Option<&str> {
    let ts = tokens(data, 2);
    match ts.as_slice() {
        [(_, "package"), (_, name)] if !name.is_empty() => Some(name),
        _ => None,
    }
}

fn tokens(data: &[u8], limit: usize) -> Vec<(usize, &str)> {
    let mut s = Scanner::new(data);
    if data.starts_with(&[0xef, 0xbb, 0xbf]) {
        s.advance(3);
    }
    let mut out = Vec::new();
    while !s.eof() && out.len() < limit {
        let at = s.pos;
        if s.starts_with(b"//") {
            s.skip_line_comment();
            continue;
        }
        if s.starts_with(b"/*") {
            s.advance(2);
            s.skip_block_comment(b"*/");
            continue;
        }
        let c = s.peek();
        if c.is_ascii_whitespace() {
            s.next();
            continue;
        }
        if matches!(c, b'"' | b'\'' | 96) {
            s.next();
            while !s.eof() {
                let ch = s.peek();
                s.next();
                if ch == c {
                    break;
                }
                if ch == b'\\' && c != 96 && !s.eof() {
                    s.next();
                }
            }
        } else if s.starts_with(b":=") {
            s.advance(2);
        } else if c.is_ascii_alphanumeric() || c == b'_' || c >= 128 {
            while !s.eof() && (s.peek().is_ascii_alphanumeric() || s.peek() == b'_' || s.peek() >= 128) {
                s.next();
            }
        } else {
            s.next();
        }
        out.push((at, std::str::from_utf8(&data[at..s.pos]).unwrap_or("")));
    }
    out
}

pub fn imports(data: &[u8]) -> Imports {
    let ts = tokens(data, usize::MAX);
    let word = |i: usize| ts.get(i).map_or("", |t| t.1);
    let mut info = Imports::default();
    if word(0) != "package" {
        return info;
    }
    let mut names = HashMap::new();
    let mut i = 2;
    while i < ts.len() {
        if word(i) == ";" {
            i += 1;
            continue;
        }
        if word(i) != "import" {
            break;
        }
        i += 1;
        let grouped = word(i) == "(";
        i += usize::from(grouped);
        while i < ts.len() && word(i) != ")" {
            if word(i) == ";" {
                i += 1;
                continue;
            }
            let quoted = |w: &str| matches!(w.as_bytes().first(), Some(b'"' | 96));
            let alias = if quoted(word(i)) {
                None
            } else {
                i += 1;
                Some(word(i - 1))
            };
            let lit = word(i);
            if !quoted(lit) || lit.len() < 3 || lit.as_bytes().first() != lit.as_bytes().last() {
                return info;
            }
            let path = &lit[1..lit.len() - 1];
            let local = alias.unwrap_or_else(|| path.rsplit('/').next().unwrap_or(""));
            if !matches!(local, "_" | "." | "") {
                names.insert(local, (std::sync::Arc::<str>::from(path), alias.is_some()));
            }
            i += 1;
            if !grouped {
                break;
            }
        }
        if grouped {
            i += 1;
        }
    }
    // Suppress common local shadows through the end of their lexical block.
    let mut shadows = Vec::new();
    let mut depth = 0usize;
    let mut signature = false;
    for j in i..ts.len() {
        let w = word(j);
        match w {
            "func" => signature = true,
            "{" => {
                depth += 1;
                signature = false;
            }
            "}" => {
                depth = depth.saturating_sub(1);
                shadows.retain(|&(_, d)| d <= depth);
            }
            _ => {}
        }
        let Some((path, explicit)) = names.get(w) else { continue };
        let prev = word(j - 1);
        let next = word(j + 1);
        if prev == "." {
            continue;
        }
        let mut k = j + 1;
        while word(k) == "," {
            k += 2;
        }
        if matches!(prev, "var" | "const" | "type")
            || word(k) == ":="
            || (signature && matches!(prev, "(" | ",") && !matches!(next, "." | ")"))
        {
            shadows.push((w, depth + usize::from(signature)));
        }
        if next == "." && j + 2 < ts.len() && !shadows.iter().any(|&(name, _)| name == w) {
            info.selectors.insert(ts[j + 2].0, (path.clone(), *explicit));
        }
    }
    info
}
