//! Iteration constructs found lexically, so a search
//! hit can say whether it runs once or once per item (`[in loop: …]`).
//!
//! `analyze` and `lang`, then one scanner per family: `scan_brace` (C-like
//! and JS, with the JSX stepping), `scan_ruby`, `scan_python` and
//! `erb_to_ruby` for ERB.
use parsers::lexkit::{Scanner, DEFAULT_IDENT_CONT as CONT, DEFAULT_IDENT_START as START};

/// One loop. Lines and columns are 1-based; columns are byte offsets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Loop {
    pub kind: String,
    pub line: i64,
    pub col: i64,
    pub end_line: i64,
    pub end_col: i64,
}

impl Loop {
    /// Whether the loop's span holds (line, col).
    pub fn contains(&self, line: i64, col: i64) -> bool {
        if line < self.line || line > self.end_line {
            return false;
        }
        if col <= 0 {
            if line == self.line {
                return self.line == self.end_line;
            }
            return true;
        }
        if line == self.line && col < self.col {
            return false;
        }
        if line == self.end_line && col > self.end_col {
            return false;
        }
        true
    }
}

/// The innermost loop containing any of `cols` on `line` (empty
/// cols: position unknown), and how many loops contain it.
pub fn at<'a>(loops: &'a [Loop], line: i64, cols: &[i64]) -> Option<(&'a Loop, i64)> {
    let zero = [0i64];
    let cols = if cols.is_empty() { &zero[..] } else { cols };
    let mut best: Option<&Loop> = None;
    let mut depth = 0;
    for &c in cols {
        let mut b = None;
        let mut d = 0;
        for l in loops {
            if l.line > line {
                break;
            }
            if l.contains(line, c) {
                d += 1;
                b = Some(l);
            }
        }
        if d > depth {
            best = b;
            depth = d;
        }
    }
    best.map(|b| (b, depth))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lang {
    Ruby,
    Erb,
    Brace,
    Js,
    Jsx,
    Python,
}

/// A file's language: by base name (filepath.Base: `\` separates too on
/// Windows), then by filepath.Ext (case-sensitive).
pub fn lang(path: &[u8]) -> Option<Lang> {
    let base = match path.iter().rposition(|&b| crate::pathrules::OS.is_sep(b)) {
        Some(i) => &path[i + 1..],
        None => path,
    };
    if base.ends_with(b".erb") {
        return Some(Lang::Erb);
    }
    if base == b"Rakefile" || base == b"Gemfile" || base.ends_with(b".gemspec") {
        return Some(Lang::Ruby);
    }
    let ext: &[u8] = match base.iter().rposition(|&b| b == b'.') {
        Some(i) => &base[i..],
        None => b"",
    };
    match ext {
        b".rb" | b".rake" | b".ru" => Some(Lang::Ruby),
        b".py" => Some(Lang::Python),
        b".go" | b".c" | b".h" | b".cc" | b".cpp" | b".hpp" | b".cxx" | b".java" | b".cs" | b".kt" | b".kts"
        | b".swift" | b".rs" | b".php" | b".scala" | b".zig" | b".dart" => Some(Lang::Brace),
        b".ts" | b".mts" | b".cts" => Some(Lang::Js),
        b".js" | b".jsx" | b".mjs" | b".cjs" | b".tsx" => Some(Lang::Jsx),
        _ => None,
    }
}

/// The loops of a file whose `lang` is known.
pub fn analyze(l: Lang, src: &[u8]) -> Vec<Loop> {
    let mut loops = match l {
        Lang::Ruby => scan_ruby(src),
        Lang::Erb => scan_ruby(&erb_to_ruby(src)),
        Lang::Brace => scan_brace(src, Mode::C),
        Lang::Js => scan_brace(src, Mode::Js),
        Lang::Jsx => scan_brace(src, Mode::Jsx),
        Lang::Python => scan_python(src),
    };
    loops.sort_by(|a, b| a.line.cmp(&b.line).then(a.col.cmp(&b.col))); // stable, as sort.SliceStable
    loops
}

/// Byte offset to 1-based (line, col).
struct LineTable(Vec<usize>);

impl LineTable {
    fn new(src: &[u8]) -> Self {
        let mut t = vec![0];
        for (i, &b) in src.iter().enumerate() {
            if b == b'\n' {
                t.push(i + 1);
            }
        }
        LineTable(t)
    }
    fn pos(&self, off: usize) -> (i64, i64) {
        let i = self.0.partition_point(|&x| x <= off);
        let i = i.saturating_sub(1);
        (i as i64 + 1, (off - self.0[i]) as i64 + 1)
    }
}

fn spans_to_loops(src: &[u8], spans: Vec<(Vec<u8>, usize, usize)>) -> Vec<Loop> {
    let lt = LineTable::new(src);
    spans
        .into_iter()
        .map(|(label, open, end)| {
            let (l, c) = lt.pos(open);
            let (el, ec) = lt.pos((end.saturating_sub(1)).max(open));
            Loop { kind: String::from_utf8_lossy(&label).into_owned(), line: l, col: c, end_line: el, end_col: ec }
        })
        .collect()
}

fn is_digit(c: u8) -> bool {
    c.is_ascii_digit()
}

fn is_alnum(c: u8) -> bool {
    c.is_ascii_alphanumeric()
}

/// `Scanner::peek_at` with a signed offset (0 out of range).
fn peek_rel(s: &Scanner, n: isize) -> u8 {
    let i = s.pos as isize + n;
    if i < 0 || i as usize >= s.src.len() {
        0
    } else {
        s.src[i as usize]
    }
}

/// Skips a C-family string or comment (the cases `scan_brace` reaches it
/// with).
fn cfamily_strings(s: &mut Scanner) -> bool {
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
        b'/' => {
            if s.peek_at(1) == b'/' {
                s.skip_line_comment();
                return true;
            }
            if s.peek_at(1) == b'*' {
                s.advance(2);
                s.skip_block_comment(b"*/");
                return true;
            }
            false
        }
        _ => false,
    }
}

// ------------------------------------------------------------------ brace

const BRACE_ITERATORS: &[&[u8]] = &[
    b"forEach",
    b"for_each",
    b"map",
    b"flatMap",
    b"flat_map",
    b"filter",
    b"filter_map",
    b"reduce",
    b"reduceRight",
    b"fold",
    b"some",
    b"every",
    b"find",
    b"findIndex",
    b"findLast",
    b"any",
    b"all",
    b"each",
    b"forEachIndexed",
    b"mapIndexed",
    b"mapNotNull",
    b"onEach",
    b"compactMap",
    b"sortBy",
    b"sortedBy",
    b"groupBy",
    b"associateBy",
    b"sumOf",
    b"count",
    b"retain",
    b"take_while",
    b"skip_while",
    b"try_for_each",
    b"par_iter_map",
    b"forEachOrdered",
];
const BRACE_LOOP_KEYWORDS: &[&[u8]] = &[b"for", b"while", b"foreach", b"do", b"repeat", b"loop"];
const JS_OPERAND_KEYWORDS: &[&[u8]] = &[
    b"return",
    b"typeof",
    b"void",
    b"delete",
    b"throw",
    b"new",
    b"in",
    b"of",
    b"instanceof",
    b"yield",
    b"await",
    b"case",
    b"else",
    b"do",
];
const JS_TYPE_PARAM_MODIFIERS: &[&[u8]] = &[b"const", b"in", b"out"];

fn has(set: &[&[u8]], w: &[u8]) -> bool {
    set.contains(&w)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    C,
    Js,
    Jsx,
}

#[derive(Clone)]
struct BraceFrame {
    kind: u8,
    is_loop: bool,
    label: Vec<u8>,
    open: usize,
}

#[derive(Clone, Copy)]
struct JsxState {
    depth: isize,
    frame: usize,
    in_tag: bool,
}

#[derive(PartialEq, Eq)]
enum JsxResult {
    Done,
    Expr,
    Fail,
}

struct Snapshot {
    pos: usize,
    out: usize,
    pend_at: usize,
    pend_depth: isize,
    low: usize,
    saved: Vec<BraceFrame>,
    pend_kw: Vec<u8>,
    pend_paren: bool,
}

struct Brace<'a> {
    src: &'a [u8],
    s: Scanner<'a>,
    stack: Vec<BraceFrame>,
    out: Vec<(Vec<u8>, usize, usize)>,
    pend_kw: Vec<u8>,
    pend_at: usize,
    pend_depth: isize,
    pend_paren: bool,
    last_ident: Vec<u8>,
    last_dot: bool,
    value: bool,
    jsx_wait: Vec<JsxState>,
    snap: Option<Snapshot>,
    fail_at: usize,
}

impl<'a> Brace<'a> {
    fn run_jsx(&mut self, mut st: JsxState, i: usize) {
        let (i, r) = jsx_scan(self.src, i, &mut st);
        self.s.pos = i;
        self.last_ident.clear();
        self.last_dot = false;
        self.value = true;
        match r {
            JsxResult::Expr => {
                st.frame = self.stack.len();
                self.jsx_wait.push(st);
                self.stack.push(BraceFrame { kind: b'{', is_loop: false, label: Vec::new(), open: i });
                self.s.pos += 1;
                self.value = false;
            }
            JsxResult::Fail => {
                self.fail_at = i;
                self.s.pos = self.src.len(); // rewind
            }
            JsxResult::Done => {
                if self.jsx_wait.is_empty() {
                    self.snap = None;
                }
            }
        }
    }

    fn pop(&mut self, kind: u8, end: usize) {
        for i in (0..self.stack.len()).rev() {
            if self.stack[i].kind == kind {
                for j in (i..self.stack.len()).rev() {
                    if self.stack[j].is_loop {
                        self.out.push((self.stack[j].label.clone(), self.stack[j].open, end));
                    }
                }
                if let Some(snap) = &mut self.snap {
                    while snap.low > i {
                        snap.saved.push(self.stack[snap.low - 1].clone());
                        snap.low -= 1;
                    }
                }
                self.stack.truncate(i);
                return;
            }
        }
    }
}

/// The loops of a brace language (C-like, JS, JSX).
fn scan_brace(src: &[u8], mode: Mode) -> Vec<Loop> {
    let js = mode != Mode::C;
    let jsx = mode == Mode::Jsx;
    let mut p = Brace {
        src,
        s: Scanner::new(src),
        stack: Vec::new(),
        out: Vec::new(),
        pend_kw: Vec::new(),
        pend_at: 0,
        pend_depth: -1,
        pend_paren: false,
        last_ident: Vec::new(),
        last_dot: false,
        value: false,
        jsx_wait: Vec::new(),
        snap: None,
        fail_at: src.len(),
    };
    let mut jsx_off = false;
    let mut jsx_budget = src.len() as isize;
    let mut stray_quote: [[isize; 2]; 2] = [[-1, -1], [-1, -1]];
    loop {
        if p.s.eof() {
            let Some(snap) = p.snap.take() else { break };
            p.stack.truncate(snap.low);
            for f in snap.saved.iter().rev() {
                p.stack.push(f.clone());
            }
            p.out.truncate(snap.out);
            p.pend_kw = snap.pend_kw;
            p.pend_at = snap.pend_at;
            p.pend_depth = snap.pend_depth;
            p.pend_paren = snap.pend_paren;
            jsx_budget -= p.fail_at as isize - snap.pos as isize;
            p.fail_at = src.len();
            p.s.pos = snap.pos + 1;
            p.last_ident.clear();
            p.last_dot = false;
            p.value = false;
            p.jsx_wait.clear();
            jsx_off = jsx_budget <= 0;
            continue;
        }
        let c = p.s.peek();
        let pos = p.s.pos;
        if c == b'/' && (p.s.peek_at(1) == b'/' || p.s.peek_at(1) == b'*') {
            cfamily_strings(&mut p.s);
        } else if js && !jsx_off && (c == b'"' || c == b'\'') {
            let q = if c == b'\'' { 1 } else { 0 };
            let f = stray_quote[q];
            if pos as isize > f[0] && (pos as isize) < f[1] {
                p.s.pos += 1;
            } else {
                let (end, ok) = js_string_end(src, pos);
                if ok {
                    p.s.pos = end;
                } else {
                    stray_quote[q] = [pos as isize, end as isize];
                    p.s.pos += 1;
                }
            }
            p.last_ident.clear();
            p.value = true;
        } else if jsx
            && !jsx_off
            && c == b'<'
            && !p.value
            && (pos == 0 || src[pos - 1] != b'<')
            && jsx_looks_like_tag(src, pos)
        {
            if p.snap.is_none() && p.jsx_wait.is_empty() {
                p.snap = Some(Snapshot {
                    pos,
                    out: p.out.len(),
                    pend_at: p.pend_at,
                    pend_depth: p.pend_depth,
                    low: p.stack.len(),
                    saved: Vec::new(),
                    pend_kw: p.pend_kw.clone(),
                    pend_paren: p.pend_paren,
                });
            }
            p.run_jsx(JsxState { depth: 0, frame: 0, in_tag: true }, pos + 1);
        } else if c == b'"' || c == b'`' {
            cfamily_strings(&mut p.s);
            p.last_ident.clear();
            p.value = true;
        } else if c == b'\'' {
            let mut end = pos + 1;
            while end < src.len() && src[end] != b'\'' && src[end] != b'\n' {
                if src[end] == b'\\' {
                    end += 1;
                }
                end += 1;
            }
            if end < src.len() && src[end] == b'\'' && end - pos <= 12 {
                p.s.pos = end + 1;
            } else {
                p.s.pos += 1;
            }
            p.last_ident.clear();
            p.value = true;
        } else if c == b'/' && !p.value {
            if pos > 0 && src[pos - 1] == b'<' {
                p.s.pos += 1;
                p.last_ident.clear();
                p.value = false;
            } else if pos > 0 && src[pos - 1] == b'#' {
                match extended_regex_end(src, pos) {
                    Some(end) => {
                        p.s.pos = end;
                        p.value = true;
                    }
                    None => {
                        p.s.pos += 1;
                        p.last_ident.clear();
                        p.value = false;
                    }
                }
            } else if regex_closes_on_line(src, pos) {
                p.s.scan_slash_regex();
                p.value = true;
            } else {
                p.s.pos += 1;
                p.last_ident.clear();
                p.value = false;
            }
        } else if START[c as usize] {
            let start = pos;
            p.s.scan_ident_table(&START, &CONT);
            let word = &src[start..p.s.pos];
            if !p.last_dot && has(BRACE_LOOP_KEYWORDS, word) {
                if word != b"loop" && word != b"repeat" || next_non_space_at(src, p.s.pos) == b'{' {
                    p.pend_kw = word.to_vec();
                    p.pend_at = start;
                    p.pend_depth = p.stack.len() as isize;
                    p.pend_paren = next_non_space_at(src, p.s.pos) == b'(';
                }
                p.last_ident.clear();
                p.value = false;
            } else if js && !p.last_dot && has(JS_OPERAND_KEYWORDS, word) {
                p.last_ident.clear();
                p.value = false;
            } else {
                p.last_ident = word.to_vec();
                p.value = true;
            }
            if p.last_dot {
                let mut l = Vec::with_capacity(word.len() + 1);
                l.push(b'.');
                l.extend_from_slice(word);
                p.last_ident = l;
            }
            p.last_dot = false;
        } else if c == b'.' {
            p.s.pos += 1;
            p.last_dot = true;
            p.value = false;
        } else if c == b'(' || c == b'[' || c == b'{' {
            let mut f = BraceFrame { kind: c, is_loop: false, label: Vec::new(), open: pos };
            if c == b'{' && !p.pend_kw.is_empty() && p.pend_depth == p.stack.len() as isize {
                f.is_loop = true;
                f.label = std::mem::take(&mut p.pend_kw);
                f.open = p.pend_at;
            } else if c != b'['
                && p.last_ident.len() > 1
                && p.last_ident[0] == b'.'
                && has(BRACE_ITERATORS, &p.last_ident[1..])
            {
                f.is_loop = true;
                f.label = p.last_ident.clone();
            }
            p.stack.push(f);
            p.s.pos += 1;
            p.last_ident.clear();
            p.last_dot = false;
            p.value = false;
        } else if c == b')' || c == b']' || c == b'}' {
            p.s.pos += 1;
            let end = p.s.pos;
            match c {
                b')' => p.pop(b'(', end),
                b']' => p.pop(b'[', end),
                _ => p.pop(b'{', end),
            }
            if c == b'}' && p.pend_depth > p.stack.len() as isize {
                p.pend_kw.clear();
            }
            p.last_ident.clear();
            p.last_dot = false;
            p.value = c != b'}';
            if let Some(&st) = p.jsx_wait.last() {
                if p.stack.len() <= st.frame {
                    p.jsx_wait.pop();
                    let at = p.s.pos;
                    p.run_jsx(st, at);
                }
            }
        } else if c == b';' {
            p.s.pos += 1;
            if p.pend_depth == p.stack.len() as isize && p.pend_paren {
                p.pend_kw.clear();
            }
            p.last_ident.clear();
            p.last_dot = false;
            p.value = false;
        } else if c == b'\n' {
            p.s.next();
            if !p.pend_kw.is_empty()
                && !p.pend_paren
                && p.pend_depth == p.stack.len() as isize
                && next_non_space_at(src, p.s.pos) != b'{'
            {
                p.pend_kw.clear();
            }
        } else if c == b' ' || c == b'\t' || c == b'\r' {
            p.s.next();
        } else if is_digit(c) {
            while !p.s.eof() && (is_alnum(p.s.peek()) || p.s.peek() == b'_') {
                p.s.pos += 1;
            }
            p.last_ident.clear();
            p.value = true;
        } else if js && p.value && (c == b'+' || c == b'-') && p.s.peek_at(1) == c {
            p.s.pos += 2;
            p.last_ident.clear();
        } else {
            p.s.pos += 1;
            if c != b'?' && c != b'!' {
                p.last_ident.clear();
                p.value = false;
            } else if js && c == b'?' {
                p.value = false;
            }
        }
    }
    while let Some(top) = p.stack.last() {
        let k = top.kind;
        p.pop(k, src.len());
    }
    spans_to_loops(src, p.out)
}

fn next_non_space_at(src: &[u8], mut i: usize) -> u8 {
    while i < src.len() && matches!(src[i], b' ' | b'\t' | b'\n' | b'\r') {
        i += 1;
    }
    if i < src.len() {
        src[i]
    } else {
        0
    }
}

/// Just past the `/#` ending an extended regex, or None.
fn extended_regex_end(src: &[u8], mut i: usize) -> Option<usize> {
    i += 1;
    while i < src.len() {
        if src[i] == b'\\' {
            i += 1;
        } else if src[i] == b'/' && i + 1 < src.len() && src[i + 1] == b'#' {
            return Some(i + 2);
        }
        i += 1;
    }
    None
}

fn regex_closes_on_line(src: &[u8], mut i: usize) -> bool {
    let mut in_class = false;
    i += 1;
    while i < src.len() && src[i] != b'\n' {
        match src[i] {
            b'\\' => {
                if i + 1 < src.len() && src[i + 1] == b'\n' {
                    return false;
                }
                i += 1;
            }
            b'[' => in_class = true,
            b']' => in_class = false,
            b'/' if !in_class => return true,
            _ => {}
        }
        i += 1;
    }
    false
}

/// The end of a JS string literal: (end, ok).
fn js_string_end(src: &[u8], mut i: usize) -> (usize, bool) {
    let q = src[i];
    i += 1;
    while i < src.len() {
        let c = src[i];
        if c == b'\\' {
            i += 1;
            if i + 1 < src.len() && src[i] == b'\r' && src[i + 1] == b'\n' {
                i += 1;
            }
        } else if c == q {
            return (i + 1, true);
        } else if c == b'\n' {
            return (i, false);
        }
        i += 1;
    }
    (src.len(), false)
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.len() > hay.len() {
        return None;
    }
    (0..=hay.len() - needle.len()).find(|&i| &hay[i..i + needle.len()] == needle)
}

/// Steps through JSX from `i`, updating `st`.
fn jsx_scan(src: &[u8], mut i: usize, st: &mut JsxState) -> (usize, JsxResult) {
    while i < src.len() {
        let c = src[i];
        if st.in_tag {
            if c == b'{' {
                return (i, JsxResult::Expr);
            } else if c == b'>' {
                i += 1;
                st.in_tag = false;
                st.depth += 1;
            } else if c == b'/' && i + 1 < src.len() && src[i + 1] == b'>' {
                i += 2;
                st.in_tag = false;
                if st.depth == 0 {
                    return (i, JsxResult::Done);
                }
            } else if c == b'/' && i + 1 < src.len() && src[i + 1] == b'*' {
                match find(&src[i + 2..], b"*/") {
                    None => return (src.len(), JsxResult::Fail),
                    Some(k) => i += k + 4,
                }
            } else if c == b'/' && i + 1 < src.len() && src[i + 1] == b'/' {
                while i < src.len() && src[i] != b'\n' {
                    i += 1;
                }
            } else if c == b'"' || c == b'\'' {
                match src[i + 1..].iter().position(|&b| b == c) {
                    None => return (src.len(), JsxResult::Fail),
                    Some(k) => i += k + 2,
                }
            } else {
                i += 1;
            }
            continue;
        }
        match c {
            b'{' => return (i, JsxResult::Expr),
            b'<' => {
                let mut j = i + 1;
                while j < src.len() && matches!(src[j], b' ' | b'\t' | b'\r' | b'\n') {
                    j += 1;
                }
                if j < src.len() && src[j] == b'/' {
                    let mut k = skip_space(src, j + 1);
                    while k < src.len() && (CONT[src[k] as usize] || matches!(src[k], b'.' | b'-' | b':')) {
                        k += 1;
                    }
                    k = skip_space(src, k);
                    if k >= src.len() || src[k] != b'>' {
                        return (k, JsxResult::Fail);
                    }
                    i = k + 1;
                    st.depth -= 1;
                    if st.depth <= 0 {
                        return (i, JsxResult::Done);
                    }
                } else if j == i + 1 && j < src.len() && (src[j] == b'>' || START[src[j] as usize]) {
                    i += 1;
                    st.in_tag = true;
                } else {
                    i += 1;
                }
            }
            _ => i += 1,
        }
    }
    (src.len(), JsxResult::Fail)
}

/// Whether the `<` at `i` starts a JSX tag (not a type parameter list).
fn jsx_looks_like_tag(src: &[u8], mut i: usize) -> bool {
    i += 1;
    if i < src.len() && src[i] == b'>' {
        return true;
    }
    if i >= src.len() || !START[src[i] as usize] {
        return false;
    }
    let name = i;
    while i < src.len() && (CONT[src[i] as usize] || matches!(src[i], b'.' | b'-' | b':')) {
        i += 1;
    }
    let k = skip_space(src, i);
    if k >= src.len() {
        return false;
    }
    let c = src[k];
    if c == b',' || c == b'=' || START[c as usize] && has(JS_TYPE_PARAM_MODIFIERS, &src[name..i]) {
        return false; // `<T,>`, `<T = string>`; `<const T>`, `<in T>`, `<out T>`
    } else if c == b'>' {
        let m = skip_space(src, k + 1);
        return m >= src.len() || src[m] != b'(';
    } else if START[c as usize] {
        let mut e = k;
        while e < src.len() && CONT[src[e] as usize] {
            e += 1;
        }
        if &src[k..e] == b"extends" {
            let m = skip_space(src, e);
            if m < src.len() && src[m] != b'=' && src[m] != b'>' && src[m] != b'/' {
                return false;
            }
        }
    }
    true
}

fn skip_space(src: &[u8], mut i: usize) -> usize {
    while i < src.len() && matches!(src[i], b' ' | b'\t' | b'\r' | b'\n') {
        i += 1;
    }
    i
}

// ------------------------------------------------------------------- ruby

const RUBY_ITERATORS: &[&[u8]] = &[
    b"each",
    b"each_with_index",
    b"each_with_object",
    b"each_index",
    b"each_key",
    b"each_value",
    b"each_pair",
    b"each_char",
    b"each_line",
    b"each_byte",
    b"each_entry",
    b"each_cons",
    b"each_slice",
    b"reverse_each",
    b"with_index",
    b"with_object",
    b"each_child",
    b"map",
    b"map!",
    b"flat_map",
    b"collect",
    b"collect!",
    b"collect_concat",
    b"filter_map",
    b"select",
    b"select!",
    b"filter",
    b"filter!",
    b"reject",
    b"reject!",
    b"partition",
    b"times",
    b"upto",
    b"downto",
    b"step",
    b"cycle",
    b"loop",
    b"sum",
    b"count",
    b"group_by",
    b"sort_by",
    b"sort_by!",
    b"min_by",
    b"max_by",
    b"minmax_by",
    b"uniq",
    b"uniq!",
    b"to_h",
    b"find",
    b"detect",
    b"find_all",
    b"find_index",
    b"any?",
    b"all?",
    b"none?",
    b"one?",
    b"inject",
    b"reduce",
    b"zip",
    b"chunk_while",
    b"slice_when",
    b"take_while",
    b"drop_while",
    b"delete_if",
    b"keep_if",
];
const RB_EXPR_KEYWORDS: &[&[u8]] = &[
    b"and", b"or", b"not", b"then", b"else", b"elsif", b"when", b"in", b"unless", b"if", b"while", b"until", b"case",
    b"rescue", b"ensure",
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Prev {
    Expr,
    Value,
}

struct RbFrame {
    kind: u8,
    is_loop: bool,
    label: Vec<u8>,
    open: usize,
    save_ident: Vec<u8>,
    save_dot: bool,
}

struct Rb<'a> {
    s: Scanner<'a>,
    stack: Vec<RbFrame>,
    out: Vec<(Vec<u8>, usize, usize)>,
    prev: Prev,
    stmt_start: bool,
    last_ident: Vec<u8>,
    last_dot: bool,
    pend_dot: bool,
    do_pending: bool,
    heredocs: Vec<Vec<u8>>,
}

/// An interpolated string with Ruby's `#{`, the code inside skipped by
/// `rb_skip_interp`.
fn rb_scan_interp_string(s: &mut Scanner, quote: u8) {
    if s.pos >= s.src.len() || s.src[s.pos] != quote {
        return;
    }
    s.pos += 1;
    while s.pos < s.src.len() {
        let c = s.src[s.pos];
        if c == b'\\' && s.pos + 1 < s.src.len() {
            if s.src[s.pos + 1] == b'\n' {
                s.line += 1;
            }
            s.pos += 2;
            continue;
        }
        if c == b'\n' {
            s.line += 1;
            s.pos += 1;
            continue;
        }
        if c == quote {
            s.pos += 1;
            return;
        }
        if s.starts_with(b"#{") {
            s.advance(2);
            rb_skip_interp(s);
            continue;
        }
        s.pos += 1;
    }
}

/// Skips the code of a `#{…}` interpolation, up to its closing brace.
fn rb_skip_interp(s: &mut Scanner) {
    let mut depth = 1;
    while !s.eof() && depth > 0 {
        match s.peek() {
            b'{' => {
                depth += 1;
                s.pos += 1;
            }
            b'}' => {
                depth -= 1;
                s.pos += 1;
            }
            b'"' => rb_scan_interp_string(s, b'"'),
            _ => s.next(),
        }
    }
}

fn scan_ruby(src: &[u8]) -> Vec<Loop> {
    let mut p = Rb {
        s: Scanner::new(src),
        stack: Vec::new(),
        out: Vec::new(),
        prev: Prev::Expr,
        stmt_start: true,
        last_ident: Vec::new(),
        last_dot: false,
        pend_dot: false,
        do_pending: false,
        heredocs: Vec::new(),
    };
    p.run();
    while !p.stack.is_empty() {
        let i = p.stack.len() - 1;
        p.pop(i, src.len());
    }
    spans_to_loops(src, p.out)
}

fn index_byte(set: &[u8], c: u8) -> bool {
    set.contains(&c)
}

impl<'a> Rb<'a> {
    fn push(&mut self, kind: u8, open: usize, is_loop: bool, label: Vec<u8>) {
        self.stack.push(RbFrame {
            kind,
            is_loop,
            label,
            open,
            save_ident: self.last_ident.clone(),
            save_dot: self.last_dot,
        });
    }

    fn pop(&mut self, i: usize, end: usize) {
        for j in (i..self.stack.len()).rev() {
            let f = &self.stack[j];
            if f.is_loop {
                self.out.push((f.label.clone(), f.open, end));
            }
        }
        self.stack.truncate(i + 1);
        let f = self.stack.pop().unwrap();
        self.last_ident = f.save_ident;
        self.last_dot = f.save_dot;
    }

    fn pop_nearest(&mut self, kinds: &[u8], end: usize) {
        for i in (0..self.stack.len()).rev() {
            if kinds.contains(&self.stack[i].kind) {
                self.pop(i, end);
                return;
            }
        }
    }

    fn new_statement(&mut self) {
        self.stmt_start = true;
        self.prev = Prev::Expr;
        self.last_ident.clear();
        self.last_dot = false;
        self.pend_dot = false;
        self.do_pending = false;
    }

    fn value(&mut self) {
        self.prev = Prev::Value;
        self.stmt_start = false;
    }

    fn operator(&mut self) {
        self.prev = Prev::Expr;
        self.stmt_start = false;
    }

    fn is_iter(&self) -> bool {
        has(RUBY_ITERATORS, &self.last_ident)
    }

    fn label(&self) -> Vec<u8> {
        if self.last_dot {
            let mut l = vec![b'.'];
            l.extend_from_slice(&self.last_ident);
            l
        } else {
            self.last_ident.clone()
        }
    }

    fn run(&mut self) {
        while !self.s.eof() {
            let c = self.s.peek();
            let n1 = self.s.peek_at(1);
            if c == b' ' || c == b'\t' || c == b'\r' {
                self.s.pos += 1;
            } else if c == b'\\' && n1 == b'\n' {
                self.s.advance(2);
            } else if c == b'\n' {
                self.s.next();
                if !self.heredocs.is_empty() {
                    let hs = std::mem::take(&mut self.heredocs);
                    for h in hs {
                        self.skip_heredoc(&h);
                    }
                }
                if self.continues() {
                    continue;
                }
                self.new_statement();
                if self.at_line_start(b"=begin") {
                    self.skip_pod();
                } else if self.at_line_start(b"__END__") {
                    return;
                }
            } else if c == b';' {
                self.s.pos += 1;
                self.new_statement();
            } else if c == b'#' {
                self.s.skip_line_comment();
            } else if c == b'"' || c == b'`' {
                rb_scan_interp_string(&mut self.s, c);
                self.last_ident.clear();
                self.value();
            } else if c == b'\'' {
                self.s.scan_simple_string(b'\'');
                self.last_ident.clear();
                self.value();
            } else if c == b'/' && (self.prev == Prev::Expr || self.arg_start()) {
                self.s.scan_slash_regex();
                self.value();
            } else if c == b'%' && (self.prev == Prev::Expr || self.arg_start()) && self.percent_literal()
                || c == b'<' && n1 == b'<' && self.heredoc_start()
            {
                self.value();
            } else if c == b':' && n1 == b':' {
                self.s.advance(2);
                self.pend_dot = true;
                self.stmt_start = false;
            } else if c == b':' && (START[n1 as usize] || n1 == b'"' || n1 == b'\'') && self.symbol_ok() {
                self.s.pos += 1;
                match self.s.peek() {
                    b'"' => rb_scan_interp_string(&mut self.s, b'"'),
                    b'\'' => self.s.scan_simple_string(b'\''),
                    _ => {
                        self.s.scan_ident_table(&START, &CONT);
                        let b = self.s.peek();
                        if b == b'?' || b == b'!' || b == b'=' && self.s.peek_at(1) != b'>' && self.s.peek_at(1) != b'='
                        {
                            self.s.pos += 1;
                        }
                    }
                }
                self.last_ident.clear();
                self.value();
            } else if c == b'$' && n1 != 0 && !START[n1 as usize] {
                self.s.advance(2);
                if peek_rel(&self.s, -1) == b'-' {
                    self.s.pos += 1;
                }
                self.last_ident.clear();
                self.value();
            } else if c == b':' && index_byte(b"+-*/%<=>!~^&|[", n1) && n1 != 0 && self.symbol_ok() {
                self.s.pos += 1;
                while !self.s.eof() && index_byte(b"+-*/%<=>!~^&|[]@", self.s.peek()) {
                    self.s.pos += 1;
                }
                self.last_ident.clear();
                self.value();
            } else if c == b'?' && self.prev == Prev::Expr && self.char_literal() {
                self.last_ident.clear();
                self.value();
            } else if c == b'@' || c == b'$' {
                self.s.pos += 1;
                if self.s.peek() == b'@' {
                    self.s.pos += 1;
                }
                self.s.scan_ident_table(&START, &CONT);
                self.last_ident = b"@".to_vec();
                self.last_dot = false;
                self.value();
            } else if START[c as usize] {
                self.ident();
            } else if is_digit(c) {
                while !self.s.eof()
                    && (is_alnum(self.s.peek())
                        || self.s.peek() == b'_'
                        || self.s.peek() == b'.' && is_digit(self.s.peek_at(1)))
                {
                    self.s.pos += 1;
                }
                self.last_ident.clear();
                self.value();
            } else if c == b'.' || c == b'&' && n1 == b'.' {
                if c == b'&' {
                    self.s.pos += 1;
                }
                self.s.pos += 1;
                if self.s.peek() == b'.' {
                    while self.s.peek() == b'.' {
                        self.s.pos += 1;
                    }
                    self.last_ident.clear();
                    self.operator();
                    continue;
                }
                self.pend_dot = true;
                self.stmt_start = false;
            } else if c == b'(' || c == b'[' {
                let (mut is_loop, mut label) = (false, Vec::new());
                if c == b'(' && self.prev == Prev::Value && self.is_iter() && self.next_non_space(1) == b'&' {
                    is_loop = true;
                    label = self.label();
                }
                let open = self.s.pos;
                self.push(c, open, is_loop, label);
                self.s.pos += 1;
                self.last_ident.clear();
                self.operator();
            } else if c == b')' || c == b']' {
                self.s.pos += 1;
                let end = self.s.pos;
                self.pop_nearest(if c == b')' { b"(" } else { b"[" }, end);
                self.value();
            } else if c == b'{' {
                let (mut is_loop, mut label) = (false, Vec::new());
                if self.prev == Prev::Value && self.is_iter() {
                    is_loop = true;
                    label = self.label();
                }
                let open = self.s.pos;
                self.push(b'{', open, is_loop, label);
                self.s.pos += 1;
                self.last_ident.clear();
                self.operator();
                self.stmt_start = true;
            } else if c == b'}' {
                self.s.pos += 1;
                let end = self.s.pos;
                self.pop_nearest(b"{", end);
                self.value();
            } else if c == b'-' && n1 == b'>' {
                self.s.advance(2);
                self.last_ident = b"->".to_vec();
                self.value();
            } else {
                self.s.pos += 1;
                self.last_ident.clear();
                self.operator();
            }
        }
    }

    fn continues(&self) -> bool {
        let src = self.s.src;
        let mut i = self.s.pos;
        while i < src.len() && (src[i] == b' ' || src[i] == b'\t') {
            i += 1;
        }
        if i < src.len()
            && (src[i] == b'.' && (i + 1 >= src.len() || src[i + 1] != b'.')
                || src[i] == b'&' && i + 1 < src.len() && src[i + 1] == b'.')
        {
            return true;
        }
        if self.stmt_start || self.prev == Prev::Value {
            return false;
        }
        self.trailing_operator()
    }

    fn trailing_operator(&self) -> bool {
        let src = self.s.src;
        let mut i = self.s.pos as isize - 2;
        while i >= 0 && matches!(src[i as usize], b' ' | b'\t' | b'\r') {
            i -= 1;
        }
        if i < 0 {
            return false;
        }
        let i = i as usize;
        match src[i] {
            b',' | b'(' | b'[' | b'+' | b'-' | b'*' | b'=' | b'<' | b'>' | b'&' | b'?' | b':' | b'\\' => {
                !(src[i] == b'>' && i > 0 && src[i - 1] == b'%')
            }
            b'|' => i > 0 && src[i - 1] == b'|',
            _ => false,
        }
    }

    fn at_line_start(&self, word: &[u8]) -> bool {
        if !self.s.starts_with(word) {
            return false;
        }
        let n = self.s.pos + word.len();
        let src = self.s.src;
        n >= src.len() || src[n] == b'\n' || src[n] == b'\r' || src[n] == b' '
    }

    fn skip_pod(&mut self) {
        while !self.s.eof() {
            let start = self.s.pos;
            while !self.s.eof() && self.s.peek() != b'\n' {
                self.s.pos += 1;
            }
            let mut line = &self.s.src[start..self.s.pos];
            while let [rest @ .., b'\r' | b' '] = line {
                line = rest;
            }
            let done = line.starts_with(b"=end");
            self.s.next();
            if done {
                return;
            }
        }
    }

    fn symbol_ok(&self) -> bool {
        if self.prev == Prev::Expr || self.s.pos == 0 {
            return true;
        }
        let b = self.s.src[self.s.pos - 1];
        b == b' ' || b == b'\t' || b == b'(' || b == b','
    }

    fn char_literal(&mut self) -> bool {
        let src = self.s.src;
        let mut i = self.s.pos + 1;
        if i >= src.len() || matches!(src[i], b' ' | b'\t' | b'\n' | b'\r') {
            return false;
        }
        if src[i] == b'\\' {
            i += 2;
        } else {
            i += 1;
        }
        if i < src.len() && (CONT[src[i] as usize] || src[i] == b'\'' || src[i] == b'"') {
            return false;
        }
        self.s.pos = i;
        true
    }

    fn arg_start(&self) -> bool {
        if self.last_ident.is_empty() || self.s.pos == 0 || self.s.src[self.s.pos - 1] != b' ' {
            return false;
        }
        let n = self.s.peek_at(1);
        n != b' ' && n != b'=' && n != b'\n' && n != 0
    }

    fn next_non_space(&self, off: usize) -> u8 {
        let src = self.s.src;
        let mut i = self.s.pos + off;
        while i < src.len() && (src[i] == b' ' || src[i] == b'\t') {
            i += 1;
        }
        if i < src.len() {
            src[i]
        } else {
            0
        }
    }

    fn ident(&mut self) {
        let start = self.s.pos;
        self.s.scan_ident_table(&START, &CONT);
        let b = self.s.peek();
        if (b == b'?' || b == b'!') && self.s.peek_at(1) != b'=' {
            self.s.pos += 1;
        }
        let word = self.s.src[start..self.s.pos].to_vec();
        let dotted = self.pend_dot;
        self.pend_dot = false;

        let label = self.s.peek() == b':' && self.s.peek_at(1) != b':';
        if label || dotted {
            self.last_ident = word;
            self.last_dot = dotted;
            if label {
                self.s.pos += 1;
                self.last_ident.clear();
                self.operator();
                return;
            }
            self.value();
            return;
        }
        match word.as_slice() {
            b"def" => {
                if !endless_def(&self.s.src[self.s.pos..]) {
                    self.push(b'k', start, false, Vec::new());
                }
                self.operator();
                while self.s.peek() == b' ' || self.s.peek() == b'\t' {
                    self.s.pos += 1;
                }
                loop {
                    if START[self.s.peek() as usize] {
                        self.s.scan_ident_table(&START, &CONT);
                        let b = self.s.peek();
                        if b == b'?' || b == b'!' || b == b'=' && self.s.peek_at(1) == b'(' {
                            self.s.pos += 1;
                        }
                    } else {
                        while !self.s.eof() && index_byte(b"+-*/%<=>!~^&|[]@`", self.s.peek()) {
                            self.s.pos += 1;
                        }
                    }
                    if self.s.peek() != b'.' {
                        break;
                    }
                    self.s.pos += 1;
                }
                self.last_ident.clear();
                self.value();
            }
            b"class" | b"module" | b"begin" | b"case" => {
                self.push(b'k', start, false, Vec::new());
                self.operator();
                if word == b"class" {
                    while self.s.peek() == b' ' {
                        self.s.pos += 1;
                    }
                    if self.s.starts_with(b"<<") {
                        self.s.advance(2);
                    }
                }
            }
            b"if" | b"unless" => {
                if self.prev == Prev::Expr {
                    self.push(b'k', start, false, Vec::new());
                }
                self.operator();
            }
            b"while" | b"until" | b"for" => {
                if self.prev == Prev::Expr {
                    self.push(b'k', start, true, word.clone());
                    self.do_pending = true;
                }
                self.operator();
            }
            b"do" => {
                if self.do_pending {
                    self.do_pending = false;
                } else {
                    let (mut is_loop, mut label) = (false, Vec::new());
                    if self.is_iter() {
                        is_loop = true;
                        label = self.label();
                    }
                    self.push(b'd', start, is_loop, label);
                }
                self.last_ident.clear();
                self.operator();
                self.stmt_start = true;
            }
            b"end" => {
                let end = self.s.pos;
                self.pop_nearest(b"kd", end);
                self.value();
            }
            b"self" | b"nil" | b"true" | b"false" | b"__method__" | b"return" | b"break" | b"next" | b"redo"
            | b"retry" | b"yield" | b"super" => {
                self.last_ident.clear();
                self.value();
            }
            w if has(RB_EXPR_KEYWORDS, w) => {
                self.last_ident.clear();
                self.operator();
            }
            _ => {
                self.last_ident = word;
                self.value();
            }
        }
    }

    fn heredoc_start(&mut self) -> bool {
        let src = self.s.src;
        let pos = self.s.pos;
        let mut j = pos + 2;
        if j < src.len() && (src[j] == b'~' || src[j] == b'-') {
            j += 1;
        }
        let mut quote = 0u8;
        if j < src.len() && (src[j] == b'\'' || src[j] == b'"' || src[j] == b'`') {
            quote = src[j];
            j += 1;
        }
        if j >= src.len() || !START[src[j] as usize] {
            return false;
        }
        if self.prev == Prev::Value {
            if pos == 0 || src[pos - 1] != b' ' {
                return false;
            }
            if quote == 0 && src[pos + 2] != b'~' && src[pos + 2] != b'-' && !src[j].is_ascii_uppercase() {
                return false;
            }
        }
        let tag_start = j;
        while j < src.len() && CONT[src[j] as usize] {
            j += 1;
        }
        let tag = src[tag_start..j].to_vec();
        if quote != 0 {
            if j >= src.len() || src[j] != quote {
                return false;
            }
            j += 1;
        }
        self.s.pos = j;
        self.heredocs.push(tag);
        self.last_ident.clear();
        true
    }

    fn skip_heredoc(&mut self, tag: &[u8]) {
        while !self.s.eof() {
            let start = self.s.pos;
            while !self.s.eof() && self.s.peek() != b'\n' {
                self.s.pos += 1;
            }
            let line = crate::textcompat::trim_space(&self.s.src[start..self.s.pos]);
            let done = line == tag;
            self.s.next();
            if done {
                return;
            }
        }
    }

    fn percent_literal(&mut self) -> bool {
        let src = self.s.src;
        let mut j = self.s.pos + 1;
        if j < src.len() && index_byte(b"qQwWiIrsx", src[j]) {
            j += 1;
        }
        if j >= src.len() {
            return false;
        }
        let open = src[j];
        if is_alnum(open) || open == b' ' || open == b'\n' || open == b'\t' || open == b'=' {
            return false;
        }
        let close = match open {
            b'(' => b')',
            b'[' => b']',
            b'{' => b'}',
            b'<' => b'>',
            o => o,
        };
        self.s.pos = j + 1;
        let mut depth = 1;
        while !self.s.eof() {
            let b = self.s.peek();
            if b == b'\\' {
                self.s.advance(2);
                continue;
            }
            if b == close && close != open {
                depth -= 1;
            } else if b == close {
                depth = 0;
            } else if b == open {
                depth += 1;
            }
            self.s.next();
            if depth == 0 {
                break;
            }
        }
        true
    }
}

/// Whether the rest of a `def` line is an endless method (`def f = …`).
fn endless_def(rest: &[u8]) -> bool {
    let rest = match rest.iter().position(|&b| b == b'\n') {
        Some(i) => &rest[..i],
        None => rest,
    };
    let mut i = 0;
    while i < rest.len() && (rest[i] == b' ' || rest[i] == b'\t') {
        i += 1;
    }
    if rest.len() - i >= 5 && &rest[i..i + 5] == b"self." {
        i += 5;
    }
    if i < rest.len() && START[rest[i] as usize] {
        while i < rest.len() && CONT[rest[i] as usize] {
            i += 1;
        }
        if i < rest.len() && (rest[i] == b'?' || rest[i] == b'!') {
            i += 1;
        }
        if i < rest.len() && rest[i] == b'=' {
            return false;
        }
    } else {
        while i < rest.len() && rest[i] != b' ' && rest[i] != b'(' {
            i += 1;
        }
    }
    while i < rest.len() && rest[i] == b' ' {
        i += 1;
    }
    if i < rest.len() && rest[i] == b'(' {
        let mut depth = 0;
        while i < rest.len() {
            if rest[i] == b'(' {
                depth += 1;
            } else if rest[i] == b')' {
                depth -= 1;
                if depth == 0 {
                    i += 1;
                    break;
                }
            }
            i += 1;
        }
    }
    while i < rest.len() && rest[i] == b' ' {
        i += 1;
    }
    if i >= rest.len() || rest[i] != b'=' {
        return false;
    }
    i + 1 >= rest.len() || !index_byte(b"=~>", rest[i + 1])
}

// ----------------------------------------------------------------- python

fn trim_right<'b>(mut s: &'b [u8], set: &[u8]) -> &'b [u8] {
    while let Some((&last, rest)) = s.split_last() {
        if !set.contains(&last) {
            break;
        }
        s = rest;
    }
    s
}

fn trim_left<'b>(mut s: &'b [u8], set: &[u8]) -> &'b [u8] {
    while let Some((&first, rest)) = s.split_first() {
        if !set.contains(&first) {
            break;
        }
        s = rest;
    }
    s
}

/// strings.Count for a non-empty needle (non-overlapping).
fn count(hay: &[u8], needle: &[u8]) -> usize {
    let mut n = 0;
    let mut i = 0;
    while i + needle.len() <= hay.len() {
        if &hay[i..i + needle.len()] == needle {
            n += 1;
            i += needle.len();
        } else {
            i += 1;
        }
    }
    n
}

fn open_triple(t: &[u8]) -> Option<&'static [u8]> {
    [&b"\"\"\""[..], &b"'''"[..]].into_iter().find(|q| count(t, q) % 2 == 1)
}

fn strip_py_comment(l: &[u8]) -> &[u8] {
    let l = match find(l, b" #") {
        Some(i) => &l[..i],
        None => l,
    };
    trim_right(l, b" \t\r")
}

fn brackets_balanced(s: &[u8]) -> bool {
    let mut d = 0i64;
    for &c in s {
        match c {
            b'(' | b'[' | b'{' => d += 1,
            b')' | b']' | b'}' => d -= 1,
            _ => {}
        }
    }
    d == 0
}

/// The loops of a Python file.
fn scan_python(src: &[u8]) -> Vec<Loop> {
    let lines: Vec<&[u8]> = src.split(|&b| b == b'\n').collect();
    let mut in_triple: Option<&[u8]> = None;
    let mut loops = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let line = trim_right(lines[i], b"\r");
        if let Some(q) = in_triple {
            if find(line, q).is_some() {
                in_triple = None;
            }
            i += 1;
            continue;
        }
        let t = trim_left(line, b" \t");
        let indent = line.len() - t.len();
        if let Some(q) = open_triple(t) {
            in_triple = Some(q);
            i += 1;
            continue;
        }
        let mut kw: &str = "";
        for (k, name) in [(&b"for "[..], "for"), (&b"while "[..], "while"), (&b"async for "[..], "for")] {
            if t.starts_with(k) {
                kw = name;
                break;
            }
        }
        if kw.is_empty() {
            i += 1;
            continue;
        }
        let mut h = i;
        while h < lines.len() && h - i < 6 && !strip_py_comment(lines[h]).ends_with(b":") {
            if let Some(colon) = find(lines[h], b": ") {
                if h == i && brackets_balanced(&lines[h][..colon]) {
                    break;
                }
            }
            h += 1;
        }
        if h >= lines.len() || h - i >= 6 {
            i += 1;
            continue;
        }
        let mut lp = Loop {
            kind: kw.to_string(),
            line: i as i64 + 1,
            col: indent as i64 + 1,
            end_line: h as i64 + 1,
            end_col: lines[h].len() as i64 + 1,
        };
        if !strip_py_comment(lines[h]).ends_with(b":") {
            loops.push(lp);
            i += 1;
            continue;
        }
        for (j, raw) in lines.iter().enumerate().skip(h + 1) {
            let l = trim_right(raw, b"\r");
            let bt = trim_left(l, b" \t");
            if bt.is_empty() || bt.starts_with(b"#") {
                continue;
            }
            if l.len() - bt.len() <= indent {
                break;
            }
            lp.end_line = j as i64 + 1;
            lp.end_col = l.len() as i64 + 1;
        }
        loops.push(lp);
        i += 1;
    }
    loops
}

// -------------------------------------------------------------------- erb

/// An ERB file as Ruby: the code inside `<% %>` kept, everything else
/// blanked (newlines kept, so positions stay).
fn erb_to_ruby(src: &[u8]) -> Vec<u8> {
    let mut out: Vec<u8> = src.iter().map(|&b| if b == b'\n' { b'\n' } else { b' ' }).collect();
    let s = src;
    let mut pos = 0;
    while let Some(i) = find(&s[pos..], b"<%") {
        let start = pos + i + 2;
        let j = find(&s[start..], b"%>");
        let end = match j {
            Some(j) => start + j,
            None => s.len(),
        };
        let next = if j.is_some() { end + 2 } else { end };
        if start < s.len() && (s[start] == b'#' || s[start] == b'%') {
            pos = next;
            continue;
        }
        let mut k = start;
        while k < end && (s[k] == b'=' || s[k] == b'-') {
            k += 1;
        }
        out[k..end].copy_from_slice(&src[k..end]);
        if end > k && src[end - 1] == b'-' {
            out[end - 1] = b' ';
        }
        if end < out.len() {
            out[end] = b';';
        }
        pos = next;
        if pos >= s.len() {
            break;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(path: &str, src: &str) -> Vec<(String, i64, i64, i64, i64)> {
        analyze(lang(path.as_bytes()).unwrap(), src.as_bytes())
            .into_iter()
            .map(|l| (l.kind, l.line, l.col, l.end_line, l.end_col))
            .collect()
    }

    #[test]
    fn basics() {
        assert_eq!(kinds("a.rb", "@photos.each do |p|\n  p.x\nend\n"), vec![(".each".into(), 1, 14, 3, 3)]);
        assert_eq!(kinds("a.go", "for i := 0; i < n; i++ {\n\tx()\n}\n"), vec![("for".into(), 1, 1, 3, 1)]);
        assert_eq!(kinds("a.py", "for x in y:\n    z()\nw()\n"), vec![("for".into(), 1, 1, 2, 8)]);
        assert_eq!(kinds("a.tsx", "xs.map(x => <p>{x}</p>)\n"), vec![(".map".into(), 1, 7, 1, 23)]);
        assert_eq!(
            kinds("a.html.erb", "<% xs.each do |x| %>\n<%= x %>\n<% end %>\n"),
            vec![(".each".into(), 1, 12, 3, 6)]
        );
        assert!(lang(b"x.txt").is_none());
        assert_eq!(lang(b"d/Rakefile"), Some(Lang::Ruby));
    }
}

#[cfg(test)]
mod cases;
