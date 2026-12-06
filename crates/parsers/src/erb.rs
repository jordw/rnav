//! Port of internal/codeindex/ondemand/parse_erb.go (ParseERB, the ERB
//! template outliner). Go is the oracle; quirks are kept as they are.

use crate::go::trim_space;

pub struct ERBSymbol {
    pub typ: &'static str,
    pub name: Vec<u8>,
    pub start_line: i64,
    pub end_line: i64,
}

struct ErbOpen {
    sym: i64,
}

fn index(hay: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.len() > hay.len() {
        return None;
    }
    hay.windows(needle.len()).position(|w| w == needle)
}

fn count_nl(s: &[u8]) -> i64 {
    s.iter().filter(|&&c| c == b'\n').count() as i64
}

fn trim_left_set<'a>(s: &'a [u8], set: &[u8]) -> &'a [u8] {
    let mut i = 0;
    while i < s.len() && set.contains(&s[i]) {
        i += 1;
    }
    &s[i..]
}

pub fn parse_erb(src: &[u8]) -> Vec<ERBSymbol> {
    let s = src;
    let mut out: Vec<ERBSymbol> = Vec::new();
    let mut stack: Vec<ErbOpen> = Vec::new();
    let mut line: i64 = 1;
    let mut pos = 0usize;
    while let Some(i) = index(&s[pos..], b"<%") {
        line += count_nl(&s[pos..pos + i]);
        let start = pos + i + 2;
        let j = index(&s[start..], b"%>");
        let end = match j {
            Some(j) => start + j,
            None => s.len(),
        };
        let code = &s[start..end];
        let start_line = line;
        line += count_nl(code);
        pos = end;
        if j.is_some() {
            pos = end + 2;
        }
        if code.starts_with(b"%") || code.starts_with(b"#") {
            continue;
        }
        let code = trim_left_set(code, b"=-");
        let code = trim_space(code.strip_suffix(b"-").unwrap_or(code));
        erb_tag(code, start_line, line, &mut out, &mut stack);
    }
    for o in &stack {
        if o.sym >= 0 {
            out[o.sym as usize].end_line = line;
        }
    }
    let mut seen: std::collections::HashMap<Vec<u8>, i64> = std::collections::HashMap::new();
    for o in out.iter_mut() {
        let c = seen.entry(o.name.clone()).or_insert(0);
        *c += 1;
        if *c > 1 {
            o.name.push(b'#');
            o.name.extend_from_slice(c.to_string().as_bytes());
        }
    }
    out
}

fn cat(a: &[u8], b: &[u8]) -> Vec<u8> {
    let mut v = a.to_vec();
    v.extend_from_slice(b);
    v
}

fn erb_tag(code: &[u8], start_line: i64, end_line: i64, out: &mut Vec<ERBSymbol>, stack: &mut Vec<ErbOpen>) {
    let words = erb_words(code);
    if words.is_empty() {
        return;
    }
    let emit = |out: &mut Vec<ERBSymbol>, typ: &'static str, name: Vec<u8>| -> i64 {
        out.push(ERBSymbol { typ, name, start_line, end_line });
        out.len() as i64 - 1
    };
    let mut loop_head = false;
    match words[0].text {
        b"while" | b"until" | b"for" => {
            loop_head = true;
            stack.push(ErbOpen { sym: -1 });
        }
        b"if" | b"unless" | b"case" | b"begin" => stack.push(ErbOpen { sym: -1 }),
        _ => {}
    }
    let mut block_done = false;
    for (k, w) in words.iter().enumerate() {
        match w.text {
            b"do" => {
                if loop_head {
                    loop_head = false;
                    continue;
                }
                if block_done || trim_space(&code[..w.at]).is_empty() {
                    stack.push(ErbOpen { sym: -1 });
                    continue;
                }
                block_done = true;
                let (typ, name) = erb_block_name(&code[..w.at]);
                let sym = emit(out, typ, name);
                stack.push(ErbOpen { sym });
            }
            b"end" => {
                if let Some(o) = stack.pop() {
                    if o.sym >= 0 {
                        out[o.sym as usize].end_line = end_line;
                    }
                }
            }
            b"render" if !block_done && !erb_has_do(&words[k + 1..]) => {
                let t = erb_render_target(&code[w.at + 6..]);
                emit(out, "render", cat(b"render:", &t));
            }
            b"content_for" if k == 0 && !erb_has_do(&words) => {
                let t = erb_symbol_arg(&code[w.at + 11..]);
                emit(out, "section", cat(b"content_for:", t));
            }
            _ => {}
        }
    }
}

struct ErbWord<'a> {
    text: &'a [u8],
    at: usize,
}

fn erb_words(code: &[u8]) -> Vec<ErbWord<'_>> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < code.len() {
        let c = code[i];
        if c == b'"' || c == b'\'' {
            let q = c;
            i += 1;
            while i < code.len() && code[i] != q {
                if code[i] == b'\\' {
                    i += 1;
                }
                i += 1;
            }
            i += 1;
        } else if c == b'#' {
            return out;
        } else if erb_ident_start(c) {
            let mut j = i;
            while j < code.len() && erb_ident(code[j]) {
                j += 1;
            }
            if j < code.len() && (code[j] == b'?' || code[j] == b'!' || code[j] == b':') {
                j += 1;
                i = j;
                continue;
            }
            if i == 0 || (code[i - 1] != b'.' && code[i - 1] != b':' && code[i - 1] != b'@' && code[i - 1] != b'$') {
                out.push(ErbWord { text: &code[i..j], at: i });
            }
            i = j;
        } else {
            i += 1;
        }
    }
    out
}

fn erb_has_do(words: &[ErbWord]) -> bool {
    words.iter().any(|w| w.text == b"do")
}

fn erb_ident_start(c: u8) -> bool {
    c == b'_' || c.is_ascii_alphabetic()
}

fn erb_ident(c: u8) -> bool {
    erb_ident_start(c) || c.is_ascii_digit()
}

fn erb_block_name(head: &[u8]) -> (&'static str, Vec<u8>) {
    let head = trim_space(head);
    let mut call = head;
    if let Some(i) = call.iter().position(|c| b" \t\n(|{".contains(c)) {
        call = &call[..i];
    }
    let args = trim_space(&head[call.len()..]);
    match call {
        b"content_for" => return ("section", cat(b"content_for:", erb_symbol_arg(args))),
        b"render" => return ("render", cat(b"render:", &erb_render_target(args))),
        _ => {}
    }
    if call.is_empty() {
        call = b"block";
    }
    ("block", call.to_vec())
}

fn erb_render_target(args: &[u8]) -> Vec<u8> {
    let args = trim_left_set(args, b" \t\n(");
    for k in
        [&b"partial:"[..], b"template:", b"layout:", b"collection:", b":partial =>", b":template =>", b":layout =>"]
    {
        if let Some(i) = index(args, k) {
            if i == 0 || args[i - 1] == b' ' || args[i - 1] == b'(' || args[i - 1] == b',' {
                let s = erb_first_string(trim_space(&args[i + k.len()..]));
                if !s.is_empty() {
                    return s.to_vec();
                }
            }
        }
    }
    let s = erb_first_string(args);
    if !s.is_empty() {
        return s.to_vec();
    }
    let end = args.iter().position(|c| b" \t\n(),{".contains(c)).unwrap_or(args.len());
    let expr = args[..end].strip_suffix(b".new").unwrap_or(&args[..end]);
    if expr.is_empty() {
        return b"?".to_vec();
    }
    expr.to_vec()
}

fn erb_first_string(s: &[u8]) -> &[u8] {
    if s.is_empty() || (s[0] != b'"' && s[0] != b'\'') {
        return b"";
    }
    match s[1..].iter().position(|&c| c == s[0]) {
        Some(j) => &s[1..1 + j],
        None => b"",
    }
}

fn erb_symbol_arg(args: &[u8]) -> &[u8] {
    let args = trim_left_set(args, b" \t\n(");
    let s = erb_first_string(args);
    if !s.is_empty() {
        return s;
    }
    let args = args.strip_prefix(b":").unwrap_or(args);
    let mut end = 0;
    while end < args.len() && (erb_ident(args[end]) || args[end] == b'?' || args[end] == b'!') {
        end += 1;
    }
    if end == 0 {
        return b"?";
    }
    &args[..end]
}
