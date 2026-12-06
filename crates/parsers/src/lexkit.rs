//! A byte cursor with line tracking plus the shared
//! string/comment/balanced-delimiter scanners. Lines are i64.

pub struct Scanner<'a> {
    pub src: &'a [u8],
    pub pos: usize,
    pub line: i64,
}

#[cfg(feature = "simd")]
#[inline]
fn index_byte(s: &[u8], b: u8) -> Option<usize> {
    memchr::memchr(b, s)
}

#[cfg(feature = "simd")]
fn index_bytes(hay: &[u8], needle: &[u8]) -> Option<usize> {
    memchr::memmem::find(hay, needle)
}

#[cfg(not(feature = "simd"))]
#[inline]
fn index_byte(s: &[u8], b: u8) -> Option<usize> {
    s.iter().position(|&c| c == b)
}

#[cfg(not(feature = "simd"))]
fn index_bytes(hay: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() {
        return Some(0);
    }
    if needle.len() > hay.len() {
        return None;
    }
    let first = needle[0];
    let mut i = 0;
    while i + needle.len() <= hay.len() {
        {
            let off = index_byte(&hay[i..=hay.len() - needle.len()], first)?;
            i += off;
            if &hay[i..i + needle.len()] == needle {
                return Some(i);
            }
            i += 1;
        }
    }
    None
}

#[cfg(feature = "simd")]
fn count_nl_simd(s: &[u8]) -> i64 {
    memchr::memchr_iter(b'\n', s).count() as i64
}
#[cfg(not(feature = "simd"))]
fn count_nl_simd(_: &[u8]) -> i64 {
    unreachable!()
}

#[inline]
fn count_nl(s: &[u8]) -> i64 {
    if cfg!(feature = "simd") {
        count_nl_simd(s)
    } else {
        s.iter().filter(|&&c| c == b'\n').count() as i64
    }
}

pub type StringScanner = fn(&mut Scanner) -> bool;

impl<'a> Scanner<'a> {
    pub fn new(src: &'a [u8]) -> Self {
        Scanner { src, pos: 0, line: 1 }
    }
    #[inline]
    pub fn eof(&self) -> bool {
        self.pos >= self.src.len()
    }
    #[inline]
    pub fn peek(&self) -> u8 {
        if self.pos >= self.src.len() {
            0
        } else {
            self.src[self.pos]
        }
    }
    #[inline]
    pub fn peek_at(&self, n: usize) -> u8 {
        let i = self.pos + n;
        if i >= self.src.len() {
            0
        } else {
            self.src[i]
        }
    }
    #[inline]
    pub fn next(&mut self) {
        if self.pos < self.src.len() {
            if self.src[self.pos] == b'\n' {
                self.line += 1;
            }
            self.pos += 1;
        }
    }
    pub fn advance(&mut self, n: usize) {
        let mut i = 0;
        while i < n && self.pos < self.src.len() {
            if self.src[self.pos] == b'\n' {
                self.line += 1;
            }
            self.pos += 1;
            i += 1;
        }
    }
    pub fn starts_with(&self, prefix: &[u8]) -> bool {
        self.src.len() >= self.pos + prefix.len() && &self.src[self.pos..self.pos + prefix.len()] == prefix
    }
    pub fn skip_spaces(&mut self) {
        while self.pos < self.src.len() {
            let c = self.src[self.pos];
            if c == b' ' || c == b'\t' || c == b'\r' {
                self.pos += 1;
                continue;
            }
            return;
        }
    }
    pub fn skip_line_comment(&mut self) {
        match index_byte(&self.src[self.pos..], b'\n') {
            Some(i) => self.pos += i,
            None => self.pos = self.src.len(),
        }
    }
    pub fn skip_block_comment(&mut self, close: &[u8]) {
        if self.pos < self.src.len() {
            let rest = &self.src[self.pos..];
            match index_bytes(rest, close) {
                None => {
                    self.line += count_nl(rest);
                    self.pos = self.src.len();
                }
                Some(i) => {
                    self.line += count_nl(&rest[..i]);
                    self.pos += i + close.len();
                }
            }
        }
    }
    pub fn skip_ws_and_cslash_comments(&mut self) {
        while !self.eof() {
            let c = self.peek();
            if c == b' ' || c == b'\t' || c == b'\r' || c == b'\n' {
                self.next();
                continue;
            }
            if c == b'/' && self.peek_at(1) == b'/' {
                self.skip_line_comment();
                continue;
            }
            if c == b'/' && self.peek_at(1) == b'*' {
                self.advance(2);
                self.skip_block_comment(b"*/");
                continue;
            }
            break;
        }
    }
    /// Scans the identifier at the cursor (first byte from `start`, the rest
    /// from `cont`) and returns it; empty when none starts here.
    #[inline]
    pub fn scan_ident_table(&mut self, start: &[bool; 256], cont: &[bool; 256]) -> &'a [u8] {
        if self.pos >= self.src.len() || !start[self.src[self.pos] as usize] {
            return &[];
        }
        let s = self.pos;
        self.pos += 1;
        while self.pos < self.src.len() && cont[self.src[self.pos] as usize] {
            self.pos += 1;
        }
        &self.src[s..self.pos]
    }
    pub fn skip_balanced(&mut self, open: u8, close: u8, strs: Option<StringScanner>) {
        if self.pos >= self.src.len() || self.src[self.pos] != open {
            return;
        }
        self.pos += 1;
        let mut depth = 1;
        while self.pos < self.src.len() && depth > 0 {
            if let Some(f) = strs {
                if f(self) {
                    continue;
                }
            }
            let c = self.src[self.pos];
            if c == open {
                depth += 1;
                self.pos += 1;
            } else if c == close {
                depth -= 1;
                self.pos += 1;
            } else if c == b'\n' {
                self.line += 1;
                self.pos += 1;
            } else {
                self.pos += 1;
            }
        }
    }
    pub fn skip_angles(&mut self) {
        if self.pos >= self.src.len() || self.src[self.pos] != b'<' {
            return;
        }
        self.pos += 1;
        let mut depth = 1;
        while self.pos < self.src.len() && depth > 0 {
            match self.src[self.pos] {
                b'<' => depth += 1,
                b'>' => depth -= 1,
                b'\n' => self.line += 1,
                _ => {}
            }
            self.pos += 1;
        }
    }
    pub fn scan_simple_string(&mut self, quote: u8) {
        if self.pos >= self.src.len() || self.src[self.pos] != quote {
            return;
        }
        self.pos += 1;
        while self.pos < self.src.len() {
            let rest = &self.src[self.pos..];
            let qi = match index_byte(rest, quote) {
                None => {
                    self.pos += rest.len();
                    self.line += count_nl(rest);
                    return;
                }
                Some(q) => q,
            };
            let head = &rest[..qi];
            let mut first = qi;
            if let Some(bi) = index_byte(head, b'\\') {
                if bi < first {
                    first = bi;
                }
            }
            if let Some(ni) = index_byte(head, b'\n') {
                if ni < first {
                    first = ni;
                }
            }
            if first == qi {
                self.pos += qi + 1;
                return;
            }
            self.pos += first;
            let c = self.src[self.pos];
            if c == b'\\' && self.pos + 1 < self.src.len() {
                if self.src[self.pos + 1] == b'\n' {
                    self.line += 1;
                }
                self.pos += 2;
            } else if c == b'\n' {
                self.line += 1;
                self.pos += 1;
            }
        }
    }
    pub fn scan_slash_regex(&mut self) {
        if self.pos >= self.src.len() || self.src[self.pos] != b'/' {
            return;
        }
        self.pos += 1;
        let mut in_class = false;
        while self.pos < self.src.len() {
            let c = self.src[self.pos];
            if c == b'\\' && self.pos + 1 < self.src.len() {
                self.pos += 2;
                continue;
            }
            if c == b'[' {
                in_class = true;
                self.pos += 1;
                continue;
            }
            if c == b']' {
                in_class = false;
                self.pos += 1;
                continue;
            }
            if c == b'\n' {
                self.line += 1;
                self.pos += 1;
                continue;
            }
            if c == b'/' && !in_class {
                self.pos += 1;
                while self.pos < self.src.len() && self.src[self.pos].is_ascii_alphabetic() {
                    self.pos += 1;
                }
                return;
            }
            self.pos += 1;
        }
    }
}

const fn ident_tables(dollar: bool) -> ([bool; 256], [bool; 256]) {
    let mut start = [false; 256];
    let mut cont = [false; 256];
    let mut i = 0;
    while i < 256 {
        let c = i as u8;
        let s = c == b'_' || (dollar && c == b'$') || (c >= b'a' && c <= b'z') || (c >= b'A' && c <= b'Z') || c >= 0x80;
        start[i] = s;
        cont[i] = s || (c >= b'0' && c <= b'9');
        i += 1;
    }
    (start, cont)
}

const DEFAULT_TABLES: ([bool; 256], [bool; 256]) = ident_tables(false);
pub static DEFAULT_IDENT_START: [bool; 256] = DEFAULT_TABLES.0;
pub static DEFAULT_IDENT_CONT: [bool; 256] = DEFAULT_TABLES.1;
const TS_TABLES: ([bool; 256], [bool; 256]) = ident_tables(true);
pub static TS_IDENT_START: [bool; 256] = TS_TABLES.0;
pub static TS_IDENT_CONT: [bool; 256] = TS_TABLES.1;

#[inline]
pub fn is_default_ident_start(c: u8) -> bool {
    DEFAULT_IDENT_START[c as usize]
}
#[inline]
pub fn is_ascii_digit(c: u8) -> bool {
    c.is_ascii_digit()
}

/// An open scope and the stack of them.
#[derive(Clone, Copy)]
pub struct Scope<T: Copy> {
    pub data: T,
    pub sym_idx: i64,
    pub open_line: i64,
}

pub struct ScopeStack<T: Copy> {
    pub entries: Vec<Scope<T>>,
}

impl<T: Copy> ScopeStack<T> {
    pub fn new() -> Self {
        ScopeStack { entries: Vec::new() }
    }
    pub fn push(&mut self, e: Scope<T>) {
        self.entries.push(e)
    }
    pub fn pop(&mut self) -> Option<Scope<T>> {
        self.entries.pop()
    }
    pub fn top(&self) -> Option<&Scope<T>> {
        self.entries.last()
    }
    pub fn depth(&self) -> usize {
        self.entries.len()
    }
    pub fn nearest_sym(&self) -> i64 {
        for e in self.entries.iter().rev() {
            if e.sym_idx >= 0 {
                return e.sym_idx;
            }
        }
        -1
    }
}

impl<T: Copy> Default for ScopeStack<T> {
    fn default() -> Self {
        Self::new()
    }
}
