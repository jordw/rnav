//! Structured edits: one value of a JSON or YAML document set (or
//! deleted, or inserted) by path, as a single splice of that value's bytes.
//! Both parsers are span trackers, not serializers; everything outside the
//! splice survives byte for byte.
//!
//! Text is bytes throughout: keys read from a file need not be UTF-8, and
//! messages cut at byte offsets. A parse error is a `Result` (`fail`). The
//! pieces of Go's encoding/json the rules rely on (json.Valid, json.Unmarshal
//! into a string, the string encoder) are reproduced below exactly.

use crate::textcompat::{decode_rune, json_string as gojson_string, quote, to_lower, trim_space};

// ------------------------------------------------------------------ errors

/// What `set` returns on failure (`text` is the message).
#[derive(Debug)]
pub enum SetError {
    Msg(Vec<u8>),
    NotFound(NotFound),
}

/// A path that does not resolve: how far it matched, and what is there.
#[derive(Debug, Default)]
pub struct NotFound {
    pub path: Vec<u8>,
    pub matched: Vec<u8>,
    #[allow(dead_code)] // set, read by nothing outside tests
    pub missing: Vec<u8>,
    pub detail: Vec<u8>,
}

impl SetError {
    pub fn text(&self) -> Vec<u8> {
        match self {
            SetError::Msg(m) => m.clone(),
            SetError::NotFound(e) => {
                let m: &[u8] = if e.matched.is_empty() { b"(root)" } else { &e.matched };
                [b"path ".as_slice(), quote(&e.path).as_bytes(), b" not found: ", m, b" ", &e.detail].concat()
            }
        }
    }
}

fn msg(s: impl Into<Vec<u8>>) -> SetError {
    SetError::Msg(s.into())
}

/// A parse failure: position and message, raised by `fail`.
struct ParseError {
    pos: usize,
    msg: Vec<u8>,
}

type PResult<T> = Result<T, ParseError>;

fn fail<T>(pos: usize, m: impl Into<Vec<u8>>) -> PResult<T> {
    Err(ParseError { pos, msg: m.into() })
}

/// strconv.QuoteRune(rune(b)): `%q` of a byte.
fn quote_byte(b: u8) -> String {
    match b {
        b'\'' => "'\\''".into(),
        b'"' => "'\"'".into(),
        _ => {
            let mut buf = [0u8; 4];
            let s = (b as char).encode_utf8(&mut buf);
            let q = quote(s.as_bytes());
            format!("'{}'", &q[1..q.len() - 1])
        }
    }
}

// --------------------------------------------------------------- the path

#[derive(Clone, Debug, Default)]
struct Seg {
    key: Vec<u8>,
    index: i64,
    is_index: bool,
    bracket: bool,
}

/// strconv.Atoi over bytes.
fn atoi(b: &[u8]) -> Option<i64> {
    std::str::from_utf8(b).ok().and_then(crate::textcompat::atoi)
}

fn index_byte(s: &[u8], c: u8) -> Option<usize> {
    memchr::memchr(c, s)
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    crate::edit::bytes_util::contains(hay, needle)
}

fn contains_any(s: &[u8], chars: &[u8]) -> bool {
    s.iter().any(|c| chars.contains(c))
}

fn trim_left_of<'a>(s: &'a [u8], cut: &[u8]) -> &'a [u8] {
    let i = s.iter().position(|c| !cut.contains(c)).unwrap_or(s.len());
    &s[i..]
}

/// Splits a path (`a.b[0]`, `a["k"]`, `steps[name]`, optional leading `$`)
/// into segments.
fn parse_path(path: &[u8]) -> Result<Vec<Seg>, SetError> {
    let s = path.strip_prefix(b"$").unwrap_or(path);
    if s.is_empty() || s == b"." {
        return Err(msg("empty path"));
    }
    let q = quote(s);
    let mut segs: Vec<Seg> = Vec::new();
    let mut i = 0;
    if s[0] == b'.' {
        i += 1;
    }
    while i < s.len() {
        let c = s[i];
        if c == b'[' {
            let j = i + 1;
            let sg;
            if j < s.len() && (s[j] == b'"' || s[j] == b'\'') {
                let end = quote_end(s, j + 1, s[j]);
                match end {
                    Some(end) if end + 1 < s.len() && s[end + 1] == b']' => {
                        sg = Seg { key: unquote(&s[j..end + 1]), bracket: true, ..Default::default() };
                        i = end + 2;
                    }
                    _ => {
                        let qc = s[j] as char;
                        return Err(msg(format!("path {q}: unterminated [{qc}…{qc}] at byte {i}")));
                    }
                }
            } else {
                let Some(end) = index_byte(&s[j..], b']') else {
                    return Err(msg(format!("path {q}: unclosed [ at byte {i}")));
                };
                let inner = &s[j..j + end];
                if inner.is_empty() {
                    return Err(msg(format!("path {q}: empty [] at byte {i}")));
                }
                if let Some(n) = atoi(inner) {
                    if n < 0 {
                        return Err(msg(format!("path {q}: negative index [{n}]")));
                    }
                    sg = Seg { key: inner.to_vec(), index: n, is_index: true, bracket: true };
                } else {
                    sg = Seg { key: inner.to_vec(), bracket: true, ..Default::default() };
                }
                i = j + end + 1;
            }
            segs.push(sg);
        } else if c == b'.' {
            i += 1;
            if i >= s.len() || s[i] == b'.' || s[i] == b'[' {
                return Err(msg(format!("path {q}: empty key at byte {i}")));
            }
            match read_key(s, i, &mut segs) {
                Some(n) => i = n,
                None => return Err(msg(format!("path {q}: unterminated quoted key"))),
            }
        } else {
            if !segs.is_empty() {
                return Err(msg(format!("path {q}: want '.' or '[' at byte {i}")));
            }
            match read_key(s, i, &mut segs) {
                Some(n) => i = n,
                None => return Err(msg(format!("path {q}: unterminated quoted key"))),
            }
        }
    }
    Ok(segs)
}

fn read_key(s: &[u8], i: usize, segs: &mut Vec<Seg>) -> Option<usize> {
    if s[i] == b'"' || s[i] == b'\'' {
        let end = quote_end(s, i + 1, s[i])?;
        segs.push(Seg { key: unquote(&s[i..end + 1]), ..Default::default() });
        return Some(end + 1);
    }
    let mut j = i;
    while j < s.len() && s[j] != b'.' && s[j] != b'[' {
        j += 1;
    }
    segs.push(Seg { key: s[i..j].to_vec(), ..Default::default() });
    Some(j)
}

/// Renders segments back as a path, quoting keys that need it.
fn format_path(segs: &[Seg]) -> Vec<u8> {
    let mut b = Vec::new();
    for (i, s) in segs.iter().enumerate() {
        if s.is_index && !s.key.is_empty() {
            b.push(b'[');
            b.extend_from_slice(&s.key);
            b.push(b']');
        } else if s.is_index {
            b.extend_from_slice(format!("[{}]", s.index).as_bytes());
        } else if s.bracket {
            b.push(b'[');
            if s.key.is_empty() || contains_any(&s.key, b"[]\"'") {
                b.extend_from_slice(quote(&s.key).as_bytes());
            } else {
                b.extend_from_slice(&s.key);
            }
            b.push(b']');
        } else {
            if i > 0 {
                b.push(b'.');
            }
            if s.key.is_empty() || contains_any(&s.key, b".[]\"' ") {
                b.extend_from_slice(quote(&s.key).as_bytes());
            } else {
                b.extend_from_slice(&s.key);
            }
        }
    }
    b
}

// --------------------------------------------------------------- the tree

/// The document syntax.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Format {
    Json,
    Yaml,
}

impl Format {
    fn name(self) -> &'static str {
        match self {
            Format::Yaml => "yaml",
            Format::Json => "json",
        }
    }
}

/// filepath.Ext.
fn ext(name: &str) -> &str {
    let b = name.as_bytes();
    let mut i = b.len();
    while i > 0 {
        let c = b[i - 1];
        if crate::pathrules::OS.is_sep(c) {
            break;
        }
        if c == b'.' {
            return &name[i - 1..];
        }
        i -= 1;
    }
    ""
}

/// The format by the extension, else the first significant byte.
pub fn format_for(name: &str, src: &[u8]) -> Format {
    match to_lower(ext(name).as_bytes()).as_slice() {
        b".json" | b".jsonc" | b".json5" | b".geojson" | b".webmanifest" => return Format::Json,
        b".yml" | b".yaml" => return Format::Yaml,
        _ => {}
    }
    let t = trim_left_of(src.strip_prefix(b"\xef\xbb\xbf").unwrap_or(src), b" \t\r\n");
    if !t.is_empty() && (t[0] == b'{' || t[0] == b'[') {
        return Format::Json;
    }
    Format::Yaml
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Scalar,
    Map,
    Seq,
}

/// One value and its byte span.
#[derive(Debug)]
struct Node {
    kind: Kind,
    start: usize,
    end: usize,
    block: bool,
    flow: bool,
    bscalar: bool,
    quote: u8,
    str: Vec<u8>,
    col: usize,
    pre: usize,
    entries: Vec<Entry>,
}

impl Node {
    fn new(kind: Kind, start: usize) -> Node {
        Node {
            kind,
            start,
            end: 0,
            block: false,
            flow: false,
            bscalar: false,
            quote: 0,
            str: Vec::new(),
            col: 0,
            pre: 0,
            entries: Vec::new(),
        }
    }

    fn scalar(start: usize, end: usize, str: Vec<u8>) -> Node {
        let mut n = Node::new(Kind::Scalar, start);
        n.end = end;
        n.str = str;
        n
    }

    fn is_null(&self) -> bool {
        self.kind == Kind::Scalar && self.start == self.end
    }
}

/// One map member or sequence item.
#[derive(Debug)]
struct Entry {
    key: Vec<u8>,
    label: Vec<u8>,
    start: usize,
    key_end: usize,
    sep: usize,
    last: usize,
    val: Box<Node>,
}

impl Entry {
    fn new(start: usize) -> Entry {
        Entry {
            key: Vec::new(),
            label: Vec::new(),
            start,
            key_end: 0,
            sep: 0,
            last: 0,
            val: Box::new(Node::new(Kind::Scalar, 0)),
        }
    }
}

/// strings.EqualFold(k, want) for an ASCII `want` none of whose letters has
/// a non-ASCII case partner (name, id): ASCII case folding, byte by byte.
fn eq_fold_ascii(k: &[u8], want: &[u8]) -> bool {
    k.len() == want.len() && k.iter().zip(want).all(|(a, b)| a.to_ascii_lowercase() == *b)
}

/// A sequence item's label: the scalar value of its `name` or `id` key.
fn item_label(n: &Node) -> Vec<u8> {
    if n.kind != Kind::Map {
        return Vec::new();
    }
    for k in [b"name".as_slice(), b"id"] {
        for e in &n.entries {
            if eq_fold_ascii(&e.key, k) && e.val.kind == Kind::Scalar && !e.val.str.is_empty() {
                return e.val.str.clone();
            }
        }
    }
    Vec::new()
}

fn line_of(src: &[u8], pos: usize) -> usize {
    let pos = pos.min(src.len());
    1 + memchr::memchr_iter(b'\n', &src[..pos]).count()
}

/// The span tree; a YAML document with no content is None.
fn parse(src: &[u8], f: Format) -> Result<Option<Node>, SetError> {
    let r = if f == Format::Yaml {
        YamlParser::new(src).document()
    } else {
        let mut p = FlowParser { src, pos: 0, yaml: false };
        if src.starts_with(b"\xef\xbb\xbf") {
            p.pos = 3;
        }
        (|| {
            let root = p.value()?;
            p.ws()?;
            if p.pos < src.len() {
                return fail(p.pos, format!("unexpected {} after the document", quote_byte(src[p.pos])));
            }
            Ok(Some(root))
        })()
    };
    r.map_err(|pe| {
        let mut m = format!("{} parse error at line {}: ", f.name(), line_of(src, pe.pos)).into_bytes();
        m.extend_from_slice(&pe.msg);
        SetError::Msg(m)
    })
}

// ------------------------------------------------------- the flow parser

/// The flow parser: JSON (with // and /* */ comments and trailing commas), and
/// with `yaml` YAML flow collections.
struct FlowParser<'a> {
    src: &'a [u8],
    pos: usize,
    yaml: bool,
}

fn is_sp(c: u8) -> bool {
    c == b' ' || c == b'\t' || c == b'\n' || c == b'\r'
}

impl FlowParser<'_> {
    fn ws(&mut self) -> PResult<()> {
        let src = self.src;
        while self.pos < src.len() {
            let c = src[self.pos];
            if is_sp(c) {
                self.pos += 1;
            } else if !self.yaml && c == b'/' && self.pos + 1 < src.len() && src[self.pos + 1] == b'/' {
                self.skip_line();
            } else if !self.yaml && c == b'/' && self.pos + 1 < src.len() && src[self.pos + 1] == b'*' {
                match crate::edit::bytes_util::index(&src[self.pos + 2..], b"*/") {
                    None => return fail(self.pos, "unterminated /* comment"),
                    Some(end) => self.pos += 2 + end + 2,
                }
            } else if self.yaml && c == b'#' && (self.pos == 0 || is_sp(src[self.pos - 1])) {
                self.skip_line();
            } else {
                return Ok(());
            }
        }
        Ok(())
    }

    fn skip_line(&mut self) {
        while self.pos < self.src.len() && self.src[self.pos] != b'\n' {
            self.pos += 1;
        }
    }

    fn value(&mut self) -> PResult<Node> {
        self.ws()?;
        if self.pos >= self.src.len() {
            return fail(self.pos, "unexpected end of input, want a value");
        }
        let c = self.src[self.pos];
        if c == b'{' {
            self.collection(Kind::Map, b'}')
        } else if c == b'[' {
            self.collection(Kind::Seq, b']')
        } else if c == b'"' || (self.yaml && c == b'\'') {
            self.quoted()
        } else if self.yaml {
            self.plain()
        } else {
            self.literal()
        }
    }

    fn collection(&mut self, k: Kind, close: u8) -> PResult<Node> {
        let mut n = Node::new(k, self.pos);
        n.flow = true;
        self.pos += 1;
        loop {
            self.ws()?;
            if self.pos >= self.src.len() {
                return fail(n.start, format!("unclosed {}", quote_byte(self.src[n.start])));
            }
            if self.src[self.pos] == close {
                self.pos += 1;
                n.end = self.pos;
                return Ok(n);
            }
            let mut e = Entry::new(self.pos);
            if k == Kind::Map {
                let key = self.map_key()?;
                e.key = key.str;
                e.key_end = key.end;
                self.ws()?;
                if self.pos >= self.src.len() || self.src[self.pos] != b':' {
                    return fail(self.pos, format!("want ':' after key {}", quote(&e.key)));
                }
                self.pos += 1;
                e.sep = self.pos;
                e.val = Box::new(self.value()?);
            } else {
                e.val = Box::new(self.value()?);
                e.sep = e.val.start;
                e.label = item_label(&e.val);
            }
            n.entries.push(e);
            self.ws()?;
            if self.pos < self.src.len() && self.src[self.pos] == b',' {
                self.pos += 1;
                continue;
            }
            if self.pos < self.src.len() && self.src[self.pos] == close {
                continue;
            }
            return fail(self.pos, format!("want ',' or {}", quote_byte(close)));
        }
    }

    fn map_key(&mut self) -> PResult<Node> {
        let c = self.src[self.pos];
        if c == b'"' || (self.yaml && c == b'\'') {
            return self.quoted();
        }
        if !self.yaml {
            return fail(self.pos, "want a quoted key");
        }
        self.plain()
    }

    fn quoted(&mut self) -> PResult<Node> {
        let src = self.src;
        let q = src[self.pos];
        let start = self.pos;
        let mut i = self.pos + 1;
        while i < src.len() {
            let c = src[i];
            if q == b'"' && c == b'\\' {
                i += 2;
                continue;
            }
            if c == q {
                if q == b'\'' && i + 1 < src.len() && src[i + 1] == b'\'' {
                    i += 2;
                    continue;
                }
                break;
            }
            i += 1;
        }
        if i >= src.len() {
            return fail(start, "unterminated string");
        }
        self.pos = i + 1;
        let mut n = Node::scalar(start, self.pos, unquote(&src[start..self.pos]));
        n.quote = q;
        Ok(n)
    }

    /// A JSON number, true, false or null.
    fn literal(&mut self) -> PResult<Node> {
        let src = self.src;
        let start = self.pos;
        while self.pos < src.len() && !b",]}: \t\r\n/".contains(&src[self.pos]) {
            self.pos += 1;
        }
        let s = &src[start..self.pos];
        if s.is_empty() {
            return fail(start, format!("unexpected {}", quote_byte(src[start])));
        }
        if s != b"true" && s != b"false" && s != b"null" && !is_json_number(s) {
            let mut m = b"invalid JSON value ".to_vec();
            m.extend_from_slice(quote(s).as_bytes());
            m.extend_from_slice(b" (strings need double quotes)");
            return fail(start, m);
        }
        Ok(Node::scalar(start, self.pos, s.to_vec()))
    }

    /// A YAML plain scalar inside a flow collection.
    fn plain(&mut self) -> PResult<Node> {
        let src = self.src;
        let start = self.pos;
        let mut end = start;
        while self.pos < src.len() {
            let c = src[self.pos];
            if c == b',' || c == b']' || c == b'}' || c == b'\n' || c == b'\r' {
                break;
            }
            if c == b':' && (self.pos + 1 == src.len() || b" \t\r\n,]}".contains(&src[self.pos + 1])) {
                break;
            }
            if c == b'#' && self.pos > start && is_sp(src[self.pos - 1]) {
                break;
            }
            self.pos += 1;
            if !is_sp(c) {
                end = self.pos;
            }
        }
        if end == start {
            return fail(start, "want a value");
        }
        self.pos = end;
        Ok(Node::scalar(start, end, src[start..end].to_vec()))
    }
}

/// The text of a JSON / YAML double-quoted or YAML single-quoted scalar.
fn unquote(s: &[u8]) -> Vec<u8> {
    if s.len() < 2 {
        return s.to_vec();
    }
    if s[0] == b'\'' {
        return crate::edit::bytes_util::replace_all(&s[1..s.len() - 1], b"''", b"'");
    }
    if json_valid(s) {
        if let Some(out) = json_unquote(s) {
            return out;
        }
    }
    s[1..s.len() - 1].to_vec()
}

fn is_json_number(s: &[u8]) -> bool {
    let mut i = 0;
    if i < s.len() && s[i] == b'-' {
        i += 1;
    }
    if i >= s.len() {
        return false;
    }
    if s[i] == b'0' {
        i += 1;
    } else if (b'1'..=b'9').contains(&s[i]) {
        while i < s.len() && s[i].is_ascii_digit() {
            i += 1;
        }
    } else {
        return false;
    }
    if i < s.len() && s[i] == b'.' {
        i += 1;
        let d = i;
        while i < s.len() && s[i].is_ascii_digit() {
            i += 1;
        }
        if i == d {
            return false;
        }
    }
    if i < s.len() && (s[i] == b'e' || s[i] == b'E') {
        i += 1;
        if i < s.len() && (s[i] == b'+' || s[i] == b'-') {
            i += 1;
        }
        let d = i;
        while i < s.len() && s[i].is_ascii_digit() {
            i += 1;
        }
        if i == d {
            return false;
        }
    }
    i == s.len()
}

// ------------------------------------------------- encoding/json, exactly

/// json.Valid: Go's scanner (strings may hold any byte >= 0x20, invalid
/// UTF-8 included; nesting deeper than 10000 is an error).
pub fn json_valid(s: &[u8]) -> bool {
    let mut i = 0;
    let skip_ws = |i: &mut usize| {
        while *i < s.len() && is_sp(s[*i]) {
            *i += 1;
        }
    };
    // Explicit stack: b'{' (object) or b'[' (array).
    let mut stack: Vec<u8> = Vec::new();
    skip_ws(&mut i);
    loop {
        // A value at i.
        if i >= s.len() {
            return false;
        }
        match s[i] {
            b'{' | b'[' => {
                let open = s[i];
                stack.push(open);
                if stack.len() > 10000 {
                    return false;
                }
                i += 1;
                skip_ws(&mut i);
                let close = if open == b'{' { b'}' } else { b']' };
                if i < s.len() && s[i] == close {
                    stack.pop();
                    i += 1;
                } else {
                    if open == b'{' {
                        // key
                        if i >= s.len() || s[i] != b'"' {
                            return false;
                        }
                        match json_scan_string(s, i) {
                            Some(n) => i = n,
                            None => return false,
                        }
                        skip_ws(&mut i);
                        if i >= s.len() || s[i] != b':' {
                            return false;
                        }
                        i += 1;
                        skip_ws(&mut i);
                    }
                    continue;
                }
            }
            b'"' => match json_scan_string(s, i) {
                Some(n) => i = n,
                None => return false,
            },
            b't' | b'f' | b'n' => {
                let lit: &[u8] = match s[i] {
                    b't' => b"true",
                    b'f' => b"false",
                    _ => b"null",
                };
                if !s[i..].starts_with(lit) {
                    return false;
                }
                i += lit.len();
            }
            b'-' | b'0'..=b'9' => {
                if s[i] == b'-' {
                    i += 1;
                }
                if i >= s.len() {
                    return false;
                }
                if s[i] == b'0' {
                    i += 1;
                } else if (b'1'..=b'9').contains(&s[i]) {
                    while i < s.len() && s[i].is_ascii_digit() {
                        i += 1;
                    }
                } else {
                    return false;
                }
                if i < s.len() && s[i] == b'.' {
                    i += 1;
                    let d = i;
                    while i < s.len() && s[i].is_ascii_digit() {
                        i += 1;
                    }
                    if i == d {
                        return false;
                    }
                }
                if i < s.len() && (s[i] == b'e' || s[i] == b'E') {
                    i += 1;
                    if i < s.len() && (s[i] == b'+' || s[i] == b'-') {
                        i += 1;
                    }
                    let d = i;
                    while i < s.len() && s[i].is_ascii_digit() {
                        i += 1;
                    }
                    if i == d {
                        return false;
                    }
                }
            }
            _ => return false,
        }
        // After a value: close containers, or a comma.
        loop {
            skip_ws(&mut i);
            let Some(&top) = stack.last() else {
                return i == s.len();
            };
            let close = if top == b'{' { b'}' } else { b']' };
            if i >= s.len() {
                return false;
            }
            if s[i] == close {
                stack.pop();
                i += 1;
                continue;
            }
            if s[i] != b',' {
                return false;
            }
            i += 1;
            skip_ws(&mut i);
            if top == b'{' {
                if i >= s.len() || s[i] != b'"' {
                    return false;
                }
                match json_scan_string(s, i) {
                    Some(n) => i = n,
                    None => return false,
                }
                skip_ws(&mut i);
                if i >= s.len() || s[i] != b':' {
                    return false;
                }
                i += 1;
                skip_ws(&mut i);
            }
            break;
        }
    }
}

/// One JSON string starting at s[i] == '"': the index past its close quote.
fn json_scan_string(s: &[u8], mut i: usize) -> Option<usize> {
    i += 1;
    while i < s.len() {
        match s[i] {
            b'"' => return Some(i + 1),
            b'\\' => {
                i += 1;
                match *s.get(i)? {
                    b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't' => i += 1,
                    b'u' => {
                        for k in 1..=4 {
                            if !s.get(i + k)?.is_ascii_hexdigit() {
                                return None;
                            }
                        }
                        i += 5;
                    }
                    _ => return None,
                }
            }
            c if c < 0x20 => return None,
            _ => i += 1,
        }
    }
    None
}

/// getu4: the \uXXXX at s, or -1.
fn getu4(s: &[u8]) -> i32 {
    if s.len() < 6 || s[0] != b'\\' || s[1] != b'u' {
        return -1;
    }
    let mut r: i32 = 0;
    for &c in &s[2..6] {
        let d = match c {
            b'0'..=b'9' => c - b'0',
            b'a'..=b'f' => c - b'a' + 10,
            b'A'..=b'F' => c - b'A' + 10,
            _ => return -1,
        };
        r = r * 16 + d as i32;
    }
    r
}

fn push_rune(b: &mut Vec<u8>, r: u32) {
    let c = char::from_u32(r).unwrap_or('\u{FFFD}');
    let mut buf = [0u8; 4];
    b.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
}

/// encoding/json's unquoteBytes (the input already passed json_valid).
fn json_unquote(s: &[u8]) -> Option<Vec<u8>> {
    if s.len() < 2 || s[0] != b'"' || s[s.len() - 1] != b'"' {
        return None;
    }
    let s = &s[1..s.len() - 1];
    let mut b = Vec::with_capacity(s.len() + 8);
    let mut r = 0;
    while r < s.len() {
        let c = s[r];
        if c == b'\\' {
            r += 1;
            if r >= s.len() {
                return None;
            }
            match s[r] {
                b'"' | b'\\' | b'/' | b'\'' => {
                    b.push(s[r]);
                    r += 1;
                }
                b'b' => {
                    b.push(8);
                    r += 1;
                }
                b'f' => {
                    b.push(12);
                    r += 1;
                }
                b'n' => {
                    b.push(b'\n');
                    r += 1;
                }
                b'r' => {
                    b.push(b'\r');
                    r += 1;
                }
                b't' => {
                    b.push(b'\t');
                    r += 1;
                }
                b'u' => {
                    r -= 1;
                    let mut rr = getu4(&s[r..]);
                    if rr < 0 {
                        return None;
                    }
                    r += 6;
                    if (0xD800..0xE000).contains(&rr) {
                        let rr1 = getu4(&s[r..]);
                        if (0xD800..0xDC00).contains(&rr) && (0xDC00..0xE000).contains(&rr1) {
                            r += 6;
                            push_rune(&mut b, (((rr - 0xD800) << 10) | (rr1 - 0xDC00)) as u32 + 0x10000);
                            continue;
                        }
                        rr = 0xFFFD;
                    }
                    push_rune(&mut b, rr as u32);
                }
                _ => return None,
            }
        } else if c == b'"' || c < b' ' {
            return None;
        } else if c < 0x80 {
            b.push(c);
            r += 1;
        } else {
            let (rr, size) = decode_rune(&s[r..]);
            match rr {
                Some(ch) => push_rune(&mut b, ch as u32),
                None => push_rune(&mut b, 0xFFFD),
            }
            r += size;
        }
    }
    Some(b)
}

fn json_string(s: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len() + 2);
    gojson_string(&mut out, s);
    out
}

// ------------------------------------------------------- the YAML parser

#[derive(Clone, Copy, Debug)]
struct YLine {
    start: usize,
    end: usize,
    indent: usize,
}

/// The YAML parser: block structure from indentation alone.
struct YamlParser<'a> {
    src: &'a [u8],
    lines: Vec<YLine>,
}

fn is_dash(t: &[u8]) -> bool {
    !t.is_empty() && t[0] == b'-' && (t.len() == 1 || t[1] == b' ' || t[1] == b'\t')
}

impl<'a> YamlParser<'a> {
    fn new(src: &'a [u8]) -> Self {
        let mut lines = Vec::new();
        let mut start = 0;
        for i in 0..=src.len() {
            if i == src.len() || src[i] == b'\n' {
                let mut end = i;
                if end > start && src[end - 1] == b'\r' {
                    end -= 1;
                }
                let mut ind = 0;
                while start + ind < end && (src[start + ind] == b' ' || src[start + ind] == b'\t') {
                    ind += 1;
                }
                lines.push(YLine { start, end, indent: ind });
                start = i + 1;
            }
        }
        YamlParser { src, lines }
    }

    fn text(&self, li: usize) -> &'a [u8] {
        let l = self.lines[li];
        &self.src[l.start..l.end]
    }

    fn off(&self, li: usize, col: usize) -> usize {
        self.lines[li].start + col
    }

    fn is_marker(&self, li: usize) -> bool {
        let t = self.text(li);
        (t.starts_with(b"---") || t.starts_with(b"...")) && (t.len() == 3 || t[3] == b' ' || t[3] == b'\t')
    }

    /// Where the first YAML document ends (a `...` or second `---` marker), else
    /// the end of the source.
    fn first_doc_end(&self) -> usize {
        let mut started = false;
        for li in 0..self.lines.len() {
            if !self.is_marker(li) {
                if self.is_content(li) && !self.text(li).starts_with(b"%") {
                    started = true;
                }
                continue;
            }
            if self.text(li).starts_with(b"...") || started {
                return self.lines[li].start;
            }
            started = true;
        }
        self.src.len()
    }

    fn is_content(&self, li: usize) -> bool {
        let l = self.lines[li];
        let body = &self.src[l.start + l.indent..l.end];
        !body.is_empty() && body[0] != b'#'
    }

    fn next(&self, mut li: usize) -> usize {
        while li < self.lines.len() {
            if self.is_marker(li) {
                return self.lines.len();
            }
            if self.is_content(li) {
                return li;
            }
            li += 1;
        }
        self.lines.len()
    }

    fn line_at(&self, pos: usize) -> usize {
        let (mut lo, mut hi) = (0usize, self.lines.len() - 1);
        while lo < hi {
            let mid = (lo + hi).div_ceil(2);
            if self.lines[mid].start <= pos {
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
        lo
    }

    fn document(&self) -> PResult<Option<Node>> {
        let mut li = 0;
        while li < self.lines.len() {
            let t = self.text(li);
            if self.is_marker(li) && t.starts_with(b"---") {
                li += 1;
                break;
            }
            if self.is_content(li) && !t.starts_with(b"%") {
                break;
            }
            li += 1;
        }
        li = self.next(li);
        if li >= self.lines.len() {
            return Ok(None);
        }
        let (n, _) = self.node(li, self.lines[li].indent, -1)?;
        Ok(Some(n))
    }

    fn node(&self, li: usize, col: usize, owner: i64) -> PResult<(Node, usize)> {
        let t = &self.text(li)[col..];
        if is_dash(t) {
            return self.seq(li, col);
        }
        if yaml_key(t).is_some() {
            return self.mapping(li, col);
        }
        self.inline(li, self.off(li, col), owner)
    }

    fn mapping(&self, mut li: usize, col: usize) -> PResult<(Node, usize)> {
        let mut n = Node::new(Kind::Map, self.off(li, col));
        n.block = true;
        n.col = col;
        let mut last = li;
        loop {
            let t = &self.text(li)[col..];
            if is_dash(t) {
                break;
            }
            let Some((key, rest)) = yaml_key(t) else { break };
            let mut e = Entry::new(self.off(li, col));
            e.key = key;
            e.sep = self.off(li, col) + rest;
            e.key_end = e.sep - 1;
            let (v, l) = self.after(li, e.sep, col as i64, true)?;
            e.val = Box::new(v);
            last = self.finish(&mut e, l, col);
            n.end = if e.val.is_null() { e.sep } else { e.val.end };
            n.entries.push(e);
            li = self.next(last + 1);
            if li >= self.lines.len() || self.lines[li].indent != col {
                break;
            }
        }
        Ok((n, last))
    }

    fn seq(&self, mut li: usize, col: usize) -> PResult<(Node, usize)> {
        let mut n = Node::new(Kind::Seq, self.off(li, col));
        n.block = true;
        n.col = col;
        let mut last = li;
        loop {
            let t = &self.text(li)[col..];
            if !is_dash(t) {
                break;
            }
            let dash = self.off(li, col);
            let mut e = Entry::new(dash);
            e.sep = dash + 1;
            let line = self.text(li);
            let mut j = col + 1;
            while j < line.len() && (line[j] == b' ' || line[j] == b'\t') {
                j += 1;
            }
            let rest = &line[j..];
            let (v, l) = if !rest.is_empty() && (is_dash(rest) || yaml_key(rest).is_some()) {
                self.node(li, j, col as i64)?
            } else {
                self.after(li, e.sep, col as i64, false)?
            };
            e.val = Box::new(v);
            last = self.finish(&mut e, l, col);
            e.label = item_label(&e.val);
            n.end = if e.val.is_null() { e.sep } else { e.val.end };
            n.entries.push(e);
            li = self.next(last + 1);
            if li >= self.lines.len() || self.lines[li].indent != col {
                break;
            }
        }
        Ok((n, last))
    }

    /// The value following a key's ':' or an item's '-' at byte sep.
    fn after(&self, li: usize, sep: usize, owner: i64, same_col_seq: bool) -> PResult<(Node, usize)> {
        let src = self.src;
        let end = self.lines[li].end;
        let mut v = sep;
        while v < end && (src[v] == b' ' || src[v] == b'\t') {
            v += 1;
        }
        let mut pre = 0;
        while v < end && (src[v] == b'&' || src[v] == b'!') {
            while v < end && src[v] != b' ' && src[v] != b'\t' {
                v += 1;
            }
            pre = v;
            while v < end && (src[v] == b' ' || src[v] == b'\t') {
                v += 1;
            }
        }
        if v < end && src[v] != b'#' {
            return self.inline(li, v, owner);
        }
        let nl = self.next(li + 1);
        if nl < self.lines.len() {
            let ind = self.lines[nl].indent;
            let r = if ind as i64 > owner {
                Some(self.node(nl, ind, owner)?)
            } else if same_col_seq && ind as i64 == owner && is_dash(&self.text(nl)[ind..]) {
                Some(self.seq(nl, ind)?)
            } else {
                None
            };
            if let Some((mut n, last)) = r {
                n.pre = pre;
                return Ok((n, last));
            }
        }
        let mut n = Node::new(Kind::Scalar, sep);
        n.end = sep;
        n.pre = pre;
        Ok((n, li))
    }

    /// A scalar or flow collection starting at byte v on line li.
    fn inline(&self, li: usize, v: usize, owner: i64) -> PResult<(Node, usize)> {
        let src = self.src;
        let end = self.lines[li].end;
        match src[v] {
            b'|' | b'>' => {
                let mut last = li;
                let mut l = li + 1;
                while l < self.lines.len() && !self.is_marker(l) {
                    let ln = self.lines[l];
                    if ln.start + ln.indent == ln.end {
                        l += 1;
                        continue;
                    }
                    if ln.indent as i64 <= owner {
                        break;
                    }
                    last = l;
                    l += 1;
                }
                let mut n = Node::new(Kind::Scalar, v);
                n.bscalar = true;
                n.end = self.lines[last].end;
                return Ok((n, last));
            }
            b'[' | b'{' | b'"' | b'\'' => {
                let mut fp = FlowParser { src, pos: v, yaml: true };
                let mut n = fp.value()?;
                let mut j = n.end;
                while j < src.len() && (src[j] == b' ' || src[j] == b'\t' || src[j] == b'\r') {
                    j += 1;
                }
                if j < src.len() && src[j] != b'\n' && (src[j] != b'#' || j == n.end) {
                    return fail(j, format!("unexpected {} after a flow value", quote_byte(src[j])));
                }
                if n.kind != Kind::Scalar {
                    for e in n.entries.iter_mut() {
                        if e.val.kind == Kind::Map {
                            e.label = item_label(&e.val);
                        }
                    }
                }
                let last = self.line_at(n.end - 1);
                return Ok((n, last));
            }
            _ => {}
        }
        let mut e = end;
        for i in v..end {
            if src[i] == b'#' && i > v && (src[i - 1] == b' ' || src[i - 1] == b'\t') {
                e = i;
                break;
            }
        }
        while e > v && (src[e - 1] == b' ' || src[e - 1] == b'\t') {
            e -= 1;
        }
        Ok((Node::scalar(v, e, src[v..e].to_vec()), li))
    }

    /// Continuation lines past col belong to the entry.
    fn finish(&self, e: &mut Entry, last: usize, col: usize) -> usize {
        let ext = self.skip_deeper(last, col);
        if ext > last && e.val.kind == Kind::Scalar && !e.val.is_null() && !e.val.bscalar && e.val.quote == 0 {
            e.val.end = self.lines[ext].end;
        }
        e.last = ext;
        ext
    }

    fn skip_deeper(&self, mut last: usize, col: usize) -> usize {
        let mut l = self.next(last + 1);
        while l < self.lines.len() && self.lines[l].indent > col {
            last = l;
            l = self.next(l + 1);
        }
        last
    }
}

/// "key: value" split into the key and the offset in t of the
/// text after the colon; None for anything that is not a block-mapping key.
fn yaml_key(t: &[u8]) -> Option<(Vec<u8>, usize)> {
    if t.is_empty() {
        return None;
    }
    if t[0] == b'"' || t[0] == b'\'' {
        let end = quote_end(t, 1, t[0])?;
        let after = trim_left_of(&t[end + 1..], b" \t");
        if after.is_empty() || after[0] != b':' || (after.len() > 1 && after[1] != b' ' && after[1] != b'\t') {
            return None;
        }
        return Some((unquote(&t[..end + 1]), t.len() - after.len() + 1));
    }
    if b"[{&*!|>%@`?#,".contains(&t[0]) {
        return None;
    }
    for i in 0..t.len() {
        match t[i] {
            b'#' => {
                if i > 0 && (t[i - 1] == b' ' || t[i - 1] == b'\t') {
                    return None;
                }
            }
            b':' if i + 1 == t.len() || t[i + 1] == b' ' || t[i + 1] == b'\t' => {
                let key = trim_space(&t[..i]);
                if key.is_empty() {
                    return None;
                }
                return Some((key.to_vec(), i + 1));
            }
            _ => {}
        }
    }
    None
}

fn quote_end(s: &[u8], mut i: usize, q: u8) -> Option<usize> {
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

// ----------------------------------------------------- the value argument

/// The parsed command-line value: string, bool, null, number, list, map.
#[derive(Clone, Debug)]
enum Value {
    Null,
    Bool(bool),
    Num(Vec<u8>),
    Str(Vec<u8>),
    List(Vec<Value>),
    Map(Vec<(Vec<u8>, Value)>),
}

/// The parsed value argument, with how it was written.
struct Literal {
    raw: Vec<u8>,
    v: Value,
    flow: bool,
    block: bool,
    forced: bool,
}

/// Parses the value argument: a flow literal, a multi-line block, or a typed
/// scalar; with `as_string`, the raw text as a string.
fn parse_literal(raw: &[u8], as_string: bool) -> Literal {
    if as_string {
        return Literal { raw: raw.to_vec(), v: Value::Str(raw.to_vec()), flow: false, block: false, forced: true };
    }
    let t = trim_space(raw);
    let mut lit = Literal { raw: t.to_vec(), v: Value::Null, flow: false, block: false, forced: false };
    if !t.is_empty() && b"[{\"'".contains(&t[0]) {
        if let Some(v) = parse_flow_literal(t) {
            lit.v = v;
            lit.flow = true;
            return lit;
        }
    }
    if t.contains(&b'\n') {
        lit.block = true;
        lit.v = Value::Str(t.to_vec());
        return lit;
    }
    if t.is_empty() {
        lit.v = Value::Str(Vec::new());
        return lit;
    }
    lit.v = typed_scalar(t);
    lit
}

fn parse_flow_literal(t: &[u8]) -> Option<Value> {
    let mut fp = FlowParser { src: t, pos: 0, yaml: true };
    let n = fp.value().ok()?;
    fp.ws().ok()?;
    if fp.pos != t.len() {
        return None;
    }
    Some(to_value(&n))
}

fn to_value(n: &Node) -> Value {
    match n.kind {
        Kind::Map => Value::Map(n.entries.iter().map(|e| (e.key.clone(), to_value(&e.val))).collect()),
        Kind::Seq => Value::List(n.entries.iter().map(|e| to_value(&e.val)).collect()),
        Kind::Scalar => {
            if n.quote != 0 {
                Value::Str(n.str.clone())
            } else {
                typed_scalar(&n.str)
            }
        }
    }
}

fn typed_scalar(s: &[u8]) -> Value {
    match s {
        b"true" => Value::Bool(true),
        b"false" => Value::Bool(false),
        b"null" | b"~" | b"" => Value::Null,
        _ if is_json_number(s) => Value::Num(s.to_vec()),
        _ => Value::Str(s.to_vec()),
    }
}

/// A value as JSON.
fn write_json(b: &mut Vec<u8>, v: &Value) {
    match v {
        Value::Null => b.extend_from_slice(b"null"),
        Value::Bool(x) => b.extend_from_slice(if *x { b"true" } else { b"false" }),
        Value::Num(n) => b.extend_from_slice(n),
        Value::Str(s) => gojson_string(b, s),
        Value::List(xs) => {
            b.push(b'[');
            for (i, e) in xs.iter().enumerate() {
                if i > 0 {
                    b.extend_from_slice(b", ");
                }
                write_json(b, e);
            }
            b.push(b']');
        }
        Value::Map(xs) => {
            b.push(b'{');
            for (i, (k, e)) in xs.iter().enumerate() {
                if i > 0 {
                    b.extend_from_slice(b", ");
                }
                gojson_string(b, k);
                b.extend_from_slice(b": ");
                write_json(b, e);
            }
            b.push(b'}');
        }
    }
}

/// The value's text for a JSON document.
fn render_json(lit: &Literal) -> Result<Vec<u8>, SetError> {
    if lit.forced {
        return Ok(json_string(&lit.raw));
    }
    if lit.block {
        return Err(msg("value is multi-line but not a JSON literal"));
    }
    if !lit.raw.is_empty() && json_valid(&lit.raw) {
        return Ok(lit.raw.clone());
    }
    let mut b = Vec::new();
    write_json(&mut b, &lit.v);
    Ok(b)
}

/// The value's text for a YAML document, keeping single quotes when the
/// old value had them.
fn render_yaml(lit: &Literal, old_quote: u8) -> Vec<u8> {
    let s: Option<&[u8]> = match &lit.v {
        Value::Str(s) => Some(s),
        _ => None,
    };
    if lit.block {
        return lit.raw.clone();
    }
    if lit.forced || (s.is_some() && !lit.flow) {
        let s = s.unwrap_or_default();
        if old_quote == b'\'' {
            return [b"'".as_slice(), &crate::edit::bytes_util::replace_all(s, b"'", b"''"), b"'"].concat();
        }
        if old_quote == 0 && plain_safe(s) && (!lit.forced || !looks_typed(s)) {
            return s.to_vec();
        }
        return json_string(s);
    }
    lit.raw.clone()
}

/// A key as YAML: plain when safe, else double-quoted.
fn yaml_key_text(k: &[u8]) -> Vec<u8> {
    if plain_safe(k) {
        k.to_vec()
    } else {
        json_string(k)
    }
}

/// Whether `s` can be written as a YAML plain scalar unchanged.
fn plain_safe(s: &[u8]) -> bool {
    if s.is_empty() || s != trim_space(s) || contains_any(s, b"\n\r\t") {
        return false;
    }
    if b"?:,[]{}#&*!|>'\"%@`".contains(&s[0]) {
        return false;
    }
    if contains_any(s, b",[]{}") {
        return false;
    }
    if s[0] == b'-' && (s.len() == 1 || s[1] == b' ' || s.starts_with(b"---")) {
        return false;
    }
    !contains(s, b": ") && !contains(s, b" #") && !s.ends_with(b":")
}

/// Whether YAML would read `s` as something other than a string (a bool,
/// null or number).
fn looks_typed(s: &[u8]) -> bool {
    match to_lower(s).as_slice() {
        b"true" | b"false" | b"yes" | b"no" | b"on" | b"off" | b"y" | b"n" | b"null" | b"~" | b".inf" | b"-.inf"
        | b".nan" => return true,
        _ => {}
    }
    if is_json_number(s) {
        return true;
    }
    let t = trim_left_of(s, b"+-");
    if t.is_empty() {
        return false;
    }
    if t.starts_with(b"0x") || t.starts_with(b"0o") {
        return true;
    }
    let mut digits = 0;
    for &c in t {
        match c {
            b'0'..=b'9' => digits += 1,
            b'.' | b'_' | b'e' | b'E' => {}
            _ => return false,
        }
    }
    digits > 0
}

fn split_lines(s: &[u8]) -> Vec<&[u8]> {
    s.split(|&c| c == b'\n').collect()
}

/// Prefixes every line after the first.
fn indent_lines(s: &[u8], prefix: &[u8]) -> Vec<u8> {
    if !s.contains(&b'\n') {
        return s.to_vec();
    }
    let mut out = Vec::new();
    for (i, l) in split_lines(s).into_iter().enumerate() {
        if i > 0 {
            out.push(b'\n');
            if !l.is_empty() {
                out.extend_from_slice(prefix);
            }
        }
        out.extend_from_slice(l);
    }
    out
}

/// Prefixes every non-blank line.
fn indent_block(s: &[u8], prefix: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for (i, l) in split_lines(s).into_iter().enumerate() {
        if i > 0 {
            out.push(b'\n');
        }
        if !trim_space(l).is_empty() {
            out.extend_from_slice(prefix);
        }
        out.extend_from_slice(l);
    }
    out
}

/// Drops the indentation common to every non-blank line.
fn dedent(s: &[u8]) -> Vec<u8> {
    let lines = split_lines(s);
    let mut common: i64 = -1;
    for l in &lines {
        if trim_space(l).is_empty() {
            continue;
        }
        let n = (l.len() - trim_left_of(l, b" ").len()) as i64;
        if common < 0 || n < common {
            common = n;
        }
    }
    if common <= 0 {
        return s.to_vec();
    }
    let common = common as usize;
    let mut out = Vec::new();
    for (i, l) in lines.into_iter().enumerate() {
        if i > 0 {
            out.push(b'\n');
        }
        if l.len() >= common {
            out.extend_from_slice(&l[common..]);
        } else {
            out.extend_from_slice(trim_left_of(l, b" "));
        }
    }
    out
}

// -------------------------------------------------------------- the edit

/// One set (or delete) by path.
pub struct Op {
    pub path: Vec<u8>,
    pub value: Vec<u8>,
    pub string: bool,
    pub delete: bool,
    pub create: bool,
}

/// The splice: replace src[start..end] with text.
#[derive(Debug, Default, Clone)]
pub struct SetResult {
    pub start: usize,
    pub end: usize,
    pub text: Vec<u8>,
    pub action: &'static str,
    pub old: Vec<u8>,
    pub path: Vec<u8>,
}

impl SetResult {
    pub fn apply(&self, src: &[u8]) -> Vec<u8> {
        [&src[..self.start], self.text.as_slice(), &src[self.end..]].concat()
    }
}

fn res(start: usize, end: usize, text: Vec<u8>, action: &'static str) -> SetResult {
    SetResult { start, end, text, action, ..Default::default() }
}

struct Editor<'a> {
    src: &'a [u8],
    f: Format,
    lit: Literal,
    yp: Option<YamlParser<'a>>,
    unit: usize,
    junit: Vec<u8>,
}

/// The splice that sets (or deletes) the value at op.path in src.
pub fn set(src: &[u8], f: Format, op: &Op) -> Result<SetResult, SetError> {
    if std::str::from_utf8(&op.path).is_err() || std::str::from_utf8(&op.value).is_err() {
        return Err(msg("path and value must be valid UTF-8"));
    }
    let segs = parse_path(&op.path)?;
    let root = parse(src, f)?;
    let mut ed = Editor { src, f, lit: parse_literal(&op.value, op.string), yp: None, unit: 0, junit: Vec::new() };
    if f == Format::Yaml {
        let yp = YamlParser::new(src);
        ed.unit = yaml_unit(&yp);
        ed.yp = Some(yp);
    } else {
        ed.junit = json_unit(src);
    }
    let r = ed.set(root.as_ref(), &segs, op);
    let mut r = match r {
        Err(SetError::NotFound(mut nf)) => {
            nf.path = op.path.clone();
            return Err(SetError::NotFound(nf));
        }
        Err(e) => return Err(e),
        Ok(r) => r,
    };
    r.path = format_path(&segs);
    r.old = src[r.start..r.end].to_vec();
    Ok(r)
}

fn spaces(n: usize) -> Vec<u8> {
    vec![b' '; n]
}

fn all_keys(segs: &[Seg]) -> bool {
    segs.iter().all(|s| !s.is_index)
}

/// The entry s names in cur (its index).
fn child(cur: &Node, s: &Seg) -> Option<usize> {
    match cur.kind {
        Kind::Map => cur.entries.iter().position(|e| e.key == s.key),
        Kind::Seq => {
            if s.is_index {
                if (s.index as u64) < cur.entries.len() as u64 {
                    return Some(s.index as usize);
                }
                return None;
            }
            cur.entries.iter().position(|e| !e.label.is_empty() && e.label == s.key)
        }
        Kind::Scalar => None,
    }
}

fn cap_list(xs: &[Vec<u8>]) -> Vec<u8> {
    const MAX: usize = 20;
    if xs.len() > MAX {
        let mut out = xs[..MAX].join(b", ".as_slice());
        out.extend_from_slice(format!(", … (+{} more)", xs.len() - MAX).as_bytes());
        return out;
    }
    xs.join(b", ".as_slice())
}

fn excerpt(s: &[u8]) -> Vec<u8> {
    let s = crate::edit::bytes_util::replace_all(s, b"\n", "⏎".as_bytes());
    if s.len() > 40 {
        return [&s[..37], "…".as_bytes()].concat();
    }
    s
}

/// The not-found error for segment i, which `cur` does not hold.
fn not_found(segs: &[Seg], i: usize, cur: &Node, src: &[u8]) -> NotFound {
    let s = &segs[i];
    let mut nf =
        NotFound { matched: format_path(&segs[..i]), missing: format_path(&segs[i..i + 1]), ..Default::default() };
    match cur.kind {
        Kind::Map => {
            let keys: Vec<Vec<u8>> = cur.entries.iter().map(|e| e.key.clone()).collect();
            let what = if s.is_index {
                format!("is a map, not a list (no [{}])", s.index)
            } else {
                format!("has no key {}", quote(&s.key))
            };
            nf.detail = if keys.is_empty() {
                format!("{what} — it is empty").into_bytes()
            } else {
                [format!("{what} — keys there: ").as_bytes(), &cap_list(&keys)].concat()
            };
        }
        Kind::Seq => {
            let n = cur.entries.len();
            let labels: Vec<Vec<u8>> = cur
                .entries
                .iter()
                .enumerate()
                .filter(|(_, e)| !e.label.is_empty())
                .map(|(k, e)| [format!("[{k}] ").as_bytes(), &e.label].concat())
                .collect();
            let what = if s.is_index {
                format!("has no [{}]", s.index)
            } else {
                format!("has no item named {}", quote(&s.key))
            };
            nf.detail = if n == 0 {
                format!("{what} — the list is empty").into_bytes()
            } else if !labels.is_empty() {
                [format!("{what} — {n} item(s) [0]-[{}]; named: ", n - 1).as_bytes(), &cap_list(&labels)].concat()
            } else {
                format!("{what} — {n} item(s) [0]-[{}]", n - 1).into_bytes()
            };
        }
        Kind::Scalar => {
            let mut v = trim_space(&src[cur.start..cur.end]).to_vec();
            if v.is_empty() {
                v = b"empty".to_vec();
            }
            nf.detail = [b"is a scalar (".as_slice(), &excerpt(&v), b"), not a map or list"].concat();
        }
    }
    nf
}

/// The text from pos's line start to pos, and whether it is
/// pure indentation.
fn line_prefix(src: &[u8], pos: usize) -> (&[u8], bool) {
    let mut ls = pos;
    while ls > 0 && src[ls - 1] != b'\n' {
        ls -= 1;
    }
    let p = &src[ls..pos];
    (p, trim_left_of(p, b" \t").is_empty())
}

fn indent_of(src: &[u8], pos: usize) -> Vec<u8> {
    let (p, _) = line_prefix(src, pos);
    p[..p.len() - trim_left_of(p, b" \t").len()].to_vec()
}

/// The smallest positive indentation of a content line (2 if none).
fn yaml_unit(p: &YamlParser) -> usize {
    let mut unit = 0;
    for (i, l) in p.lines.iter().enumerate() {
        if l.indent > 0 && p.is_content(i) && (unit == 0 || l.indent < unit) {
            unit = l.indent;
        }
    }
    if unit == 0 {
        2
    } else {
        unit
    }
}

/// The whitespace indenting the first indented line.
fn json_unit(src: &[u8]) -> Vec<u8> {
    for l in split_lines(src) {
        let t = trim_left_of(l, b" \t");
        if !t.is_empty() && t.len() < l.len() {
            return l[..l.len() - t.len()].to_vec();
        }
    }
    Vec::new()
}

impl Editor<'_> {
    fn yp(&self) -> &YamlParser<'_> {
        self.yp.as_ref().expect("YAML parser")
    }

    fn set(&self, root: Option<&Node>, segs: &[Seg], op: &Op) -> Result<SetResult, SetError> {
        let del = op.delete;
        let Some(root) = root else {
            if del || !all_keys(segs) {
                return Err(SetError::NotFound(NotFound { detail: b"is empty".to_vec(), ..Default::default() }));
            }
            if segs.len() > 1 && !op.create {
                return Err(SetError::NotFound(NotFound {
                    detail: b"is empty (--create adds the missing maps)".to_vec(),
                    ..Default::default()
                }));
            }
            let mut text = self.yaml_entry(segs, 0)?;
            let at = self.yp().first_doc_end();
            if at > 0 && self.src[at - 1] != b'\n' {
                text.insert(0, b'\n');
            }
            text.push(b'\n');
            return Ok(res(at, at, text, "insert"));
        };
        let mut cur = root;
        let mut owner: Option<&Entry> = None;
        for (i, s) in segs.iter().enumerate() {
            let Some(ei) = child(cur, s) else {
                if !del && self.insertable(cur, owner) && all_keys(&segs[i..]) && (op.create || i == segs.len() - 1) {
                    return self.insert(cur, owner, &segs[i..]);
                }
                let mut nf = not_found(segs, i, cur, self.src);
                if !del && self.insertable(cur, owner) && all_keys(&segs[i..]) {
                    nf.detail.extend_from_slice(b" (--create adds the missing maps)");
                }
                return Err(SetError::NotFound(nf));
            };
            if i == segs.len() - 1 {
                if del {
                    return Ok(self.remove(cur, ei));
                }
                return self.replace(cur, &cur.entries[ei]);
            }
            owner = Some(&cur.entries[ei]);
            cur = &cur.entries[ei].val;
        }
        unreachable!("set: empty path")
    }

    fn insertable(&self, cur: &Node, owner: Option<&Entry>) -> bool {
        if cur.kind == Kind::Map {
            return true;
        }
        self.f == Format::Yaml && owner.is_some_and(|o| cur.is_null() && cur.start == o.sep)
    }

    fn flow_context(&self, parent: &Node) -> bool {
        self.f == Format::Json || parent.flow
    }

    fn render_flow(&self, old: Option<&Node>) -> Result<Vec<u8>, SetError> {
        if self.f == Format::Json {
            return render_json(&self.lit);
        }
        if self.lit.block {
            return Err(msg(
                "a multi-line block value can't go inside a flow collection ([…] / {…}); pass a flow literal",
            ));
        }
        Ok(render_yaml(&self.lit, old.map_or(0, |o| o.quote)))
    }

    fn replace(&self, parent: &Node, e: &Entry) -> Result<SetResult, SetError> {
        let v = &e.val;
        if self.flow_context(parent) {
            let text = self.render_flow(Some(v))?;
            let text = indent_lines(&text, &indent_of(self.src, e.start));
            return Ok(res(v.start, v.end, text, "replace"));
        }
        let yp = self.yp();
        let owner = e.start - yp.lines[yp.line_at(e.start)].start;
        let inner = spaces(owner + self.unit);
        let start = if v.pre > 0 { v.pre } else { e.sep };
        let end = if v.is_null() { start } else { v.end };
        if self.lit.block {
            let body = indent_block(&dedent(&self.lit.raw), &inner);
            return Ok(res(start, end, [b"\n".as_slice(), &body].concat(), "replace"));
        }
        let text = indent_lines(&render_yaml(&self.lit, v.quote), &inner);
        if v.block || v.is_null() {
            return Ok(res(start, end, [b" ".as_slice(), &text].concat(), "replace"));
        }
        Ok(res(v.start, v.end, text, "replace"))
    }

    fn remove(&self, parent: &Node, idx: usize) -> SetResult {
        let e = &parent.entries[idx];
        let n = parent.entries.len();
        if self.flow_context(parent) {
            return if n == 1 {
                res(parent.start + 1, parent.end - 1, Vec::new(), "delete")
            } else if idx < n - 1 {
                res(e.start, parent.entries[idx + 1].start, Vec::new(), "delete")
            } else {
                res(parent.entries[idx - 1].val.end, e.val.end, Vec::new(), "delete")
            };
        }
        let yp = self.yp();
        let last_end = yp.lines[e.last].end;
        if !line_prefix(self.src, e.start).1 {
            if n > 1 && idx == 0 {
                return res(e.start, parent.entries[1].start, Vec::new(), "delete");
            }
            return res(e.start, last_end, Vec::new(), "delete");
        }
        let start = yp.lines[yp.line_at(e.start)].start;
        let mut end = last_end;
        if let Some(i) = index_byte(&self.src[end..], b'\n') {
            end += i + 1;
        }
        res(start, end, Vec::new(), "delete")
    }

    fn key_text(&self, k: &[u8]) -> Vec<u8> {
        if self.f == Format::Json {
            json_string(k)
        } else {
            yaml_key_text(k)
        }
    }

    fn insert(&self, cur: &Node, owner: Option<&Entry>, rest: &[Seg]) -> Result<SetResult, SetError> {
        if self.f == Format::Yaml && cur.kind != Kind::Map {
            let owner = owner.expect("insertable null has an owner");
            let yp = self.yp();
            let col = owner.start - yp.lines[yp.line_at(owner.start)].start + self.unit;
            let text = self.yaml_entry(rest, col)?;
            let pos = yp.lines[yp.line_at(owner.sep)].end;
            return Ok(res(pos, pos, [b"\n".as_slice(), &spaces(col), &text].concat(), "insert"));
        }
        if !self.flow_context(cur) {
            let last = cur.entries.last().expect("block map has entries");
            let text = self.yaml_entry(rest, cur.col)?;
            let pos = self.yp().lines[last.last].end;
            return Ok(res(pos, pos, [b"\n".as_slice(), &spaces(cur.col), &text].concat(), "insert"));
        }
        let val = self.render_flow(None)?;
        if cur.entries.is_empty() {
            let base = indent_of(self.src, cur.start);
            if self.f == Format::Json && !self.junit.is_empty() {
                let inn = [base.as_slice(), &self.junit].concat();
                let body =
                    [self.key_text(&rest[0].key), b": ".to_vec(), self.flow_nested(&rest[1..], &val, &inn, true)]
                        .concat();
                let text = [b"\n".as_slice(), &inn, &body, b"\n", &base].concat();
                return Ok(res(cur.start + 1, cur.end - 1, text, "insert"));
            }
            let body = [self.key_text(&rest[0].key), b": ".to_vec(), self.flow_nested(&rest[1..], &val, &base, false)]
                .concat();
            return Ok(res(cur.start + 1, cur.end - 1, body, "insert"));
        }
        let last = cur.entries.last().unwrap();
        let sep_text: Vec<u8> =
            if self.f == Format::Json { self.src[last.key_end..last.val.start].to_vec() } else { b": ".to_vec() };
        let multi = line_of(self.src, cur.start) != line_of(self.src, last.start);
        if multi {
            let (p, pure) = line_prefix(self.src, last.start);
            let inn = if pure { p.to_vec() } else { [indent_of(self.src, cur.start), self.indent_step()].concat() };
            let body = [self.key_text(&rest[0].key), sep_text, self.flow_nested(&rest[1..], &val, &inn, true)].concat();
            return Ok(res(last.val.end, last.val.end, [b",\n".as_slice(), &inn, &body].concat(), "insert"));
        }
        let mut between: Vec<u8> = if sep_text.contains(&b' ') { b", ".to_vec() } else { b",".to_vec() };
        if cur.entries.len() >= 2 {
            between = self.src[cur.entries[0].val.end..cur.entries[1].start].to_vec();
        }
        let body = [self.key_text(&rest[0].key), sep_text, self.flow_nested(&rest[1..], &val, b"", false)].concat();
        Ok(res(last.val.end, last.val.end, [between, body].concat(), "insert"))
    }

    fn indent_step(&self) -> Vec<u8> {
        if self.f == Format::Json {
            if !self.junit.is_empty() {
                return self.junit.clone();
            }
            return b"  ".to_vec();
        }
        spaces(self.unit)
    }

    /// `val` wrapped in one object per remaining key.
    fn flow_nested(&self, segs: &[Seg], val: &[u8], inn: &[u8], multi: bool) -> Vec<u8> {
        if segs.is_empty() {
            if multi {
                return indent_lines(val, inn);
            }
            return val.to_vec();
        }
        if !multi {
            return [
                b"{".as_slice(),
                &self.key_text(&segs[0].key),
                b": ",
                &self.flow_nested(&segs[1..], val, inn, false),
                b"}",
            ]
            .concat();
        }
        let inner = [inn, &self.indent_step()].concat();
        [
            b"{\n".as_slice(),
            &inner,
            &self.key_text(&segs[0].key),
            b": ",
            &self.flow_nested(&segs[1..], val, &inner, true),
            b"\n",
            inn,
            b"}",
        ]
        .concat()
    }

    /// "key: value" (nested per remaining key) for a block map at
    /// column col; the first line carries no indent.
    fn yaml_entry(&self, segs: &[Seg], col: usize) -> Result<Vec<u8>, SetError> {
        let key = yaml_key_text(&segs[0].key);
        let inner = spaces(col + self.unit);
        if segs.len() > 1 {
            let rest = self.yaml_entry(&segs[1..], col + self.unit)?;
            return Ok([key.as_slice(), b":\n", &inner, &rest].concat());
        }
        if self.lit.block {
            return Ok([key.as_slice(), b":\n", &indent_block(&dedent(&self.lit.raw), &inner)].concat());
        }
        Ok([key.as_slice(), b": ", &indent_lines(&render_yaml(&self.lit, 0), &inner)].concat())
    }
}

// ----------------------------------------------------- the test hook

/// `rnav __setdump <cases> <out>`: every case through `set`, one framed
/// result each. A field is a u32 little-endian length and its bytes; a case
/// is name, source, path, value, flags (1 string, 2 delete, 4 create); a
/// result is P (panic), E and the message, or O and start, end, text,
/// action, old value, path.
pub fn dump(input: &std::path::Path, output: &std::path::Path) -> i32 {
    let data = match crate::fsx::read(input) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("{e}");
            return 1;
        }
    };
    let mut pos = 0;
    let mut field = || -> Option<Vec<u8>> {
        let n = u32::from_le_bytes(data.get(pos..pos + 4)?.try_into().ok()?) as usize;
        let b = data.get(pos + 4..pos + 4 + n)?.to_vec();
        pos += 4 + n;
        Some(b)
    };
    let mut out = Vec::new();
    let put = |out: &mut Vec<u8>, b: &[u8]| {
        out.extend_from_slice(&(b.len() as u32).to_le_bytes());
        out.extend_from_slice(b);
    };
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    while let Some(name) = field() {
        let (Some(src), Some(path), Some(value), Some(flags)) = (field(), field(), field(), field()) else {
            eprintln!("setdump: bad input");
            return 1;
        };
        let op = Op { path, value, string: flags[0] & 1 != 0, delete: flags[0] & 2 != 0, create: flags[0] & 4 != 0 };
        let name = String::from_utf8_lossy(&name).into_owned();
        let r = std::panic::catch_unwind(|| set(&src, format_for(&name, &src), &op));
        match r {
            Err(_) => put(&mut out, b"P"),
            Ok(Err(e)) => {
                put(&mut out, b"E");
                put(&mut out, &e.text());
            }
            Ok(Ok(r)) => {
                put(&mut out, b"O");
                put(&mut out, r.start.to_string().as_bytes());
                put(&mut out, r.end.to_string().as_bytes());
                put(&mut out, &r.text);
                put(&mut out, r.action.as_bytes());
                put(&mut out, &r.old);
                put(&mut out, &r.path);
            }
        }
    }
    std::panic::set_hook(prev);
    match std::fs::write(output, out) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("{e}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str, f: Format, path: &str, value: &str) -> String {
        let op = Op { path: path.into(), value: value.into(), string: false, delete: false, create: false };
        match set(src.as_bytes(), f, &op) {
            Ok(r) => String::from_utf8(r.apply(src.as_bytes())).unwrap(),
            Err(e) => format!("ERR {}", String::from_utf8_lossy(&e.text())),
        }
    }

    #[test]
    fn json_basics() {
        assert_eq!(run("{\"a\": 1}", Format::Json, "a", "2"), "{\"a\": 2}");
        assert_eq!(run("{\"a\": 1}", Format::Json, "b", "x"), "{\"a\": 1, \"b\": \"x\"}");
        assert_eq!(run("{\n  \"a\": {}\n}", Format::Json, "a.b", "true"), "{\n  \"a\": {\n    \"b\": true\n  }\n}");
        assert!(run("{\"a\": [1]}", Format::Json, "a[3]", "1").starts_with("ERR path \"a[3]\" not found"));
    }

    #[test]
    fn yaml_basics() {
        assert_eq!(run("a: 1\nb:\n  c: x # k\n", Format::Yaml, "b.c", "y"), "a: 1\nb:\n  c: y # k\n");
        assert_eq!(run("a: 'q'\n", Format::Yaml, "a", "it's"), "a: 'it''s'\n");
        assert_eq!(run("", Format::Yaml, "a", "1"), "a: 1\n");
    }

    #[test]
    fn json_unquote_rules() {
        assert_eq!(unquote(b"\"a\\u00e9\""), "a\u{e9}".as_bytes());
        assert_eq!(unquote(b"\"\\ud83d\\ude00\""), "\u{1F600}".as_bytes());
        assert_eq!(unquote(br#""\ud83dx""#), "\u{FFFD}x".as_bytes());
        assert_eq!(unquote(br#""a\x41""#), br"a\x41");
        assert_eq!(unquote(b"\"a\xffb\""), "a\u{FFFD}b".as_bytes());
        assert!(json_valid(b" [1, {\"a\": [true, null]}] "));
        assert!(!json_valid(b"[1,]"));
        assert!(!json_valid(b"01"));
        assert!(json_valid(b"\"\xff\""));
        assert!(!json_valid(b"\"\x01\""));
    }

    #[test]
    fn quote_bytes() {
        assert_eq!(quote_byte(b'}'), "'}'");
        assert_eq!(quote_byte(b'\''), "'\\''");
        assert_eq!(quote_byte(0xff), "'ÿ'");
        assert_eq!(quote_byte(0xad), "'\\u00ad'");
        assert_eq!(quote_byte(0), "'\\x00'");
    }
}

#[cfg(test)]
#[path = "structedit_tests.rs"]
mod cases;
