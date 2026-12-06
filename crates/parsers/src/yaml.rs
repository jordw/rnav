//! Port of internal/codeindex/ondemand/parse_yaml.go (ParseYAML), the
//! indentation-driven YAML outliner. Faithful, quirks included; Go is the
//! oracle (docs/port/SPIKE-parsers.md). Go strings are byte strings here.

use crate::go;
use std::collections::HashMap;

pub struct YamlSymbol {
    pub typ: &'static str,
    pub name: Vec<u8>,
    pub start_line: i64,
    pub end_line: i64,
}

const YAML_MAX_KEY_DEPTH: i64 = 3;

#[derive(Default)]
struct Node {
    parent: i64,
    item: bool,
    key: Vec<u8>,
    label: Vec<u8>,
    id_label: Vec<u8>,
    label_node: i64,
    indent: i64,
    content_col: i64,
    open: bool,
    start: i64,
    end: i64,
}

struct Scan {
    nodes: Vec<Node>,
    stack: Vec<usize>,
    last: i64,
    block_scalar: i64,
    flow_depth: i64,
    quote: u8,
}

pub fn parse_yaml(src: &[u8]) -> Vec<YamlSymbol> {
    let mut p = Scan { nodes: Vec::new(), stack: Vec::new(), last: 0, block_scalar: -1, flow_depth: 0, quote: 0 };
    for (i, raw) in src.split(|&c| c == b'\n').enumerate() {
        let mut end = raw.len();
        while end > 0 && raw[end - 1] == b'\r' {
            end -= 1;
        }
        p.line(i as i64 + 1, &raw[..end]);
    }
    p.close_to(-1);
    p.symbols()
}

/// strings.TrimSpace: ASCII fast path (as Go's), the Unicode-aware
/// go::trim_space only when a non-ASCII byte is at either end.
fn trim_space(v: &[u8]) -> &[u8] {
    let mut a = 0;
    let mut b = v.len();
    while a < b && matches!(v[a], b' ' | b'\t' | b'\n' | b'\x0b' | b'\x0c' | b'\r') {
        a += 1;
    }
    while b > a && matches!(v[b - 1], b' ' | b'\t' | b'\n' | b'\x0b' | b'\x0c' | b'\r') {
        b -= 1;
    }
    let t = &v[a..b];
    if !t.is_empty() && (t[0] >= 0x80 || t[t.len() - 1] >= 0x80) {
        return go::trim_space(t);
    }
    t
}

#[inline]
fn is_sp(c: u8) -> bool {
    c == b' ' || c == b'\t'
}

fn trim_left_sp(mut v: &[u8]) -> &[u8] {
    while let Some((&c, rest)) = v.split_first() {
        if !is_sp(c) {
            break;
        }
        v = rest;
    }
    v
}

impl Scan {
    fn line(&mut self, ln: i64, line: &[u8]) {
        let mut indent = 0usize;
        while indent < line.len() && is_sp(line[indent]) {
            indent += 1;
        }
        let body = &line[indent..];
        if self.block_scalar >= 0 {
            if body.is_empty() || indent as i64 > self.block_scalar {
                if !body.is_empty() {
                    self.last = ln;
                }
                return;
            }
            self.block_scalar = -1;
        }
        if self.flow_depth > 0 || self.quote != 0 {
            let (d, q) = yaml_scan_flow(line, self.flow_depth, self.quote);
            self.flow_depth = d;
            self.quote = q;
            self.last = ln;
            return;
        }
        if body.is_empty() || body[0] == b'#' {
            return;
        }
        if indent == 0 && (line.starts_with(b"---") || line.starts_with(b"...")) && (line.len() == 3 || is_sp(line[3]))
        {
            self.close_to(-1);
            return;
        }
        self.node(ln, indent as i64, body);
        self.last = ln;
    }

    fn node(&mut self, ln: i64, mut col: i64, mut t: &[u8]) {
        let mut owner = col;
        while t[0] == b'-' && (t.len() == 1 || is_sp(t[1])) {
            self.pop(col, true);
            self.push(Node {
                item: true,
                indent: col,
                content_col: -1,
                label_node: -1,
                start: ln,
                ..Default::default()
            });
            owner = col;
            let mut n = 1;
            while n < t.len() && is_sp(t[n]) {
                n += 1;
            }
            col += n as i64;
            t = &t[n..];
            if t.is_empty() || t[0] == b'#' {
                return;
            }
        }
        let (key, rest) = match yaml_key(t) {
            Some(kr) => kr,
            None => {
                self.value(t, owner);
                return;
            }
        };
        self.pop(col, false);
        let value = yaml_value_text(rest);
        let next = self.nodes.len() as i64;
        if let Some(&top) = self.stack.last() {
            let par = &mut self.nodes[top];
            if par.item {
                if par.content_col < 0 {
                    par.content_col = col;
                }
                if col == par.content_col {
                    match key.as_slice() {
                        b"name" => {
                            par.label = yaml_scalar(value);
                            par.label_node = next;
                        }
                        b"id" => {
                            par.id_label = yaml_scalar(value);
                            if par.label.is_empty() {
                                par.label_node = next;
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        let open = yaml_strip_props(value).is_empty();
        self.push(Node { key, indent: col, open, start: ln, ..Default::default() });
        self.value(value, col);
    }

    fn value(&mut self, v: &[u8], owner_col: i64) {
        let v = yaml_strip_props(trim_space(v));
        if v.is_empty() {
            return;
        }
        match v[0] {
            b'|' | b'>' => self.block_scalar = owner_col,
            b'[' | b'{' | b'"' | b'\'' => {
                let (d, q) = yaml_scan_flow(v, 0, 0);
                self.flow_depth = d;
                self.quote = q;
            }
            _ => {}
        }
    }

    fn push(&mut self, mut n: Node) {
        n.parent = match self.stack.last() {
            Some(&i) => i as i64,
            None => -1,
        };
        self.nodes.push(n);
        self.stack.push(self.nodes.len() - 1);
    }

    fn pop(&mut self, col: i64, dash: bool) {
        while let Some(&ti) = self.stack.last() {
            let top = &mut self.nodes[ti];
            if top.indent < col || (top.indent == col && dash && !top.item && top.open) {
                return;
            }
            top.end = self.last;
            self.stack.pop();
        }
    }

    fn close_to(&mut self, col: i64) {
        self.pop(col, false);
        self.block_scalar = -1;
        self.flow_depth = 0;
        self.quote = 0;
    }

    fn symbols(&self) -> Vec<YamlSymbol> {
        let n_nodes = self.nodes.len();
        let mut qname: Vec<Vec<u8>> = vec![Vec::new(); n_nodes];
        let mut depth = vec![0i64; n_nodes];
        let mut ok = vec![false; n_nodes];
        let mut seen: HashMap<Vec<u8>, i64> = HashMap::new();
        let mut out = Vec::new();
        for i in 0..n_nodes {
            let n = &self.nodes[i];
            let (prefix, mut d, mut good): (&[u8], i64, bool) = if n.parent >= 0 {
                let pi = n.parent as usize;
                (&qname[pi], depth[pi], ok[pi])
            } else {
                (b"", 0, true)
            };
            let mut name: Vec<u8>;
            if n.item {
                let label: &[u8] = if n.label.is_empty() { &n.id_label } else { &n.label };
                good = good && !label.is_empty();
                name = Vec::with_capacity(prefix.len() + label.len() + 2);
                name.extend_from_slice(prefix);
                name.push(b'[');
                name.extend_from_slice(label);
                name.push(b']');
            } else if prefix.is_empty() {
                name = n.key.clone();
            } else {
                name = Vec::with_capacity(prefix.len() + n.key.len() + 1);
                name.extend_from_slice(prefix);
                name.push(b'.');
                name.extend_from_slice(&n.key);
            }
            d += 1;
            let mut emit = good && n.end >= n.start;
            if n.item {
                emit = emit && d <= YAML_MAX_KEY_DEPTH + 1;
            } else {
                let is_label = n.parent >= 0 && self.nodes[n.parent as usize].label_node == i as i64;
                emit = emit && d <= YAML_MAX_KEY_DEPTH && !is_label;
            }
            if emit {
                let c = match seen.get_mut(&name) {
                    Some(c) => {
                        *c += 1;
                        *c
                    }
                    None => {
                        seen.insert(name.clone(), 1);
                        1
                    }
                };
                if c > 1 {
                    name.push(b'#');
                    name.extend_from_slice(c.to_string().as_bytes());
                }
                let typ = if n.item { "item" } else { "key" };
                out.push(YamlSymbol { typ, name: name.clone(), start_line: n.start, end_line: n.end });
            }
            qname[i] = name;
            depth[i] = d;
            ok[i] = good;
        }
        out
    }
}

/// yamlKey: "key: value" → (key, text after the colon), or None.
fn yaml_key(t: &[u8]) -> Option<(Vec<u8>, &[u8])> {
    if t[0] == b'"' || t[0] == b'\'' {
        let end = yaml_quote_end(t, 1, t[0])?;
        let after = trim_left_sp(&t[end + 1..]);
        if after.is_empty() || after[0] != b':' || (after.len() > 1 && !is_sp(after[1])) {
            return None;
        }
        return Some((yaml_scalar(&t[..end + 1]), &after[1..]));
    }
    if b"[{&*!|>%@`?#,".contains(&t[0]) {
        return None;
    }
    for i in 0..t.len() {
        match t[i] {
            b'#' => {
                if i > 0 && is_sp(t[i - 1]) {
                    return None;
                }
            }
            b':' if (i + 1 == t.len() || is_sp(t[i + 1])) => {
                let key = trim_space(&t[..i]);
                if key.is_empty() {
                    return None;
                }
                return Some((key.to_vec(), &t[i + 1..]));
            }
            _ => {}
        }
    }
    None
}

/// yamlValueText: trimmed inline value, trailing comment dropped.
fn yaml_value_text(v: &[u8]) -> &[u8] {
    let mut v = trim_space(v);
    if v.is_empty() {
        return v;
    }
    if v[0] == b'"' || v[0] == b'\'' {
        if let Some(end) = yaml_quote_end(v, 1, v[0]) {
            return &v[..end + 1];
        }
        return v;
    }
    if let Some(i) = v.windows(2).position(|w| w == b" #") {
        v = trim_space(&v[..i]);
    }
    v
}

/// yamlStripProps: drop leading anchor (&a) and tag (!t) properties.
fn yaml_strip_props(mut v: &[u8]) -> &[u8] {
    while !v.is_empty() && (v[0] == b'&' || v[0] == b'!') {
        match v.iter().position(|&c| is_sp(c)) {
            None => return b"",
            Some(i) => v = trim_left_sp(&v[i..]),
        }
    }
    v
}

fn replace_all(s: &[u8], old: &[u8], new: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len());
    let mut i = 0;
    while i < s.len() {
        if s[i..].starts_with(old) {
            out.extend_from_slice(new);
            i += old.len();
        } else {
            out.push(s[i]);
            i += 1;
        }
    }
    out
}

/// yamlScalar: unquote a one-line scalar for use as a label.
fn yaml_scalar(v: &[u8]) -> Vec<u8> {
    let v = trim_space(v);
    if v.len() >= 2 && (v[0] == b'"' || v[0] == b'\'') && v[v.len() - 1] == v[0] {
        let inner = &v[1..v.len() - 1];
        if v[0] == b'\'' {
            return replace_all(inner, b"''", b"'");
        }
        return replace_all(inner, b"\\\"", b"\"");
    }
    v.to_vec()
}

/// yamlQuoteEnd: index of the quote closing a scalar opened with q just
/// before i, or None if it doesn't close on this line.
fn yaml_quote_end(s: &[u8], mut i: usize, q: u8) -> Option<usize> {
    while i < s.len() {
        if q == b'"' && s[i] == b'\\' {
            i += 1;
        } else if s[i] == q {
            if q == b'\'' && i + 1 < s.len() && s[i + 1] == b'\'' {
                i += 2;
                continue;
            }
            return Some(i);
        }
        i += 1;
    }
    None
}

/// yamlScanFlow: flow depth and open-quote state across one line.
fn yaml_scan_flow(s: &[u8], mut depth: i64, mut quote: u8) -> (i64, u8) {
    let mut i = 0;
    while i < s.len() {
        let c = s[i];
        if quote != 0 {
            if quote == b'"' && c == b'\\' {
                i += 1;
            } else if c == quote {
                if quote == b'\'' && i + 1 < s.len() && s[i + 1] == b'\'' {
                    i += 1;
                } else {
                    quote = 0;
                }
            }
            i += 1;
            continue;
        }
        match c {
            b'"' | b'\'' => {
                if i == 0 || b" \t[{,:".contains(&s[i - 1]) {
                    quote = c;
                }
            }
            b'#' => {
                if i == 0 || is_sp(s[i - 1]) {
                    return (depth, quote);
                }
            }
            b'[' | b'{' => depth += 1,
            b']' | b'}' if depth > 0 => {
                depth -= 1;
            }
            _ => {}
        }
        i += 1;
    }
    (depth, quote)
}
