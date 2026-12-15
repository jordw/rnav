//! The Go parser.
use crate::lexkit::{Scanner, DEFAULT_IDENT_CONT as IC, DEFAULT_IDENT_START as IS};
use crate::types::RawSym;

pub struct GoImport {
    pub path: Vec<u8>,
    pub alias: Vec<u8>,
    pub line: i64,
}

pub struct GoResult {
    pub symbols: Vec<RawSym>,
    pub imports: Vec<GoImport>,
}

pub fn parse_go(src: &[u8]) -> GoResult {
    let mut p = GoParser { s: Scanner::new(src), result: GoResult { symbols: Vec::new(), imports: Vec::new() } };
    p.run();
    p.result
}

/// Parse a free function starting at its name. Excludes the outer braces.
pub fn function_body(src: &[u8], name: usize) -> Option<std::ops::Range<usize>> {
    let mut p = GoParser { s: Scanner::new(src), result: GoResult { symbols: Vec::new(), imports: Vec::new() } };
    p.s.pos = name;
    p.parse_func()
}

struct GoParser<'a> {
    s: Scanner<'a>,
    result: GoResult,
}

/// Skips a Go string, rune, raw string or comment at the cursor (true when
/// it did).
pub fn go_string_scanner(s: &mut Scanner) -> bool {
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
            s.pos += 1;
            while !s.eof() && s.peek() != b'`' {
                s.next();
            }
            if !s.eof() {
                s.pos += 1;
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

const GS: Option<fn(&mut Scanner) -> bool> = Some(go_string_scanner);

fn sym(typ: &'static str, name: &[u8], recv: &[u8], start: i64, end: i64) -> RawSym {
    RawSym { typ, name: name.to_vec(), start_line: start, end_line: end, parent: -1, receiver: recv.to_vec() }
}

impl<'a> GoParser<'a> {
    fn run(&mut self) {
        while !self.s.eof() {
            if go_string_scanner(&mut self.s) {
                continue;
            }
            let c = self.s.peek();
            if c == b' ' || c == b'\t' || c == b'\r' || c == b'\n' {
                self.s.next();
            } else if IS[c as usize] {
                let word = self.s.scan_ident_table(&IS, &IC);
                self.handle_keyword(word);
            } else {
                self.s.pos += 1;
            }
        }
    }

    fn handle_keyword(&mut self, word: &[u8]) {
        match word {
            b"import" => self.parse_import(),
            b"func" => {
                self.parse_func();
            }
            b"type" => self.parse_type(),
            b"const" => self.parse_const_or_var("constant"),
            b"var" => self.parse_const_or_var("variable"),
            _ => {}
        }
    }

    fn parse_import(&mut self) {
        self.s.skip_spaces();
        if self.s.eof() {
            return;
        }
        if self.s.peek() == b'(' {
            self.s.pos += 1;
            while !self.s.eof() {
                self.s.skip_ws_and_cslash_comments();
                if self.s.eof() {
                    return;
                }
                if self.s.peek() == b')' {
                    self.s.pos += 1;
                    return;
                }
                self.parse_one_import();
            }
            return;
        }
        self.parse_one_import();
    }

    fn parse_one_import(&mut self) {
        let line = self.s.line;
        self.s.skip_spaces();
        let mut alias: &[u8] = b"";
        if !self.s.eof() {
            let c = self.s.peek();
            if c == b'.' {
                alias = b".";
                self.s.pos += 1;
                self.s.skip_spaces();
            } else if c == b'_' {
                alias = b"_";
                self.s.pos += 1;
                self.s.skip_spaces();
            } else if IS[c as usize] {
                let save = self.s.pos;
                let id = self.s.scan_ident_table(&IS, &IC);
                self.s.skip_spaces();
                if !self.s.eof() && self.s.peek() == b'"' {
                    alias = id;
                } else {
                    self.s.pos = save;
                }
            }
        }
        if !self.s.eof() && self.s.peek() == b'"' {
            self.s.pos += 1;
            let start = self.s.pos;
            while !self.s.eof() && self.s.peek() != b'"' && self.s.peek() != b'\n' {
                self.s.pos += 1;
            }
            let path = &self.s.src[start..self.s.pos];
            if !self.s.eof() && self.s.peek() == b'"' {
                self.s.pos += 1;
            }
            if !path.is_empty() {
                self.result.imports.push(GoImport { path: path.to_vec(), alias: alias.to_vec(), line });
            }
        }
        while !self.s.eof() && self.s.peek() != b'\n' {
            self.s.pos += 1;
        }
    }

    /// Whether a `{` following `before` opens a `struct` or `interface` type
    /// literal (after optional spaces), as in `func f() map[string]struct{} {`.
    fn go_type_literal_brace(before: &[u8]) -> bool {
        let mut end = before.len();
        while end > 0 && (before[end - 1] == b' ' || before[end - 1] == b'\t') {
            end -= 1;
        }
        for kw in [&b"struct"[..], b"interface"] {
            if end >= kw.len() && &before[end - kw.len()..end] == kw {
                let i = end - kw.len();
                if i == 0 || !IC[before[i - 1] as usize] {
                    return true;
                }
            }
        }
        false
    }

    fn parse_func(&mut self) -> Option<std::ops::Range<usize>> {
        let start_line = self.s.line;
        self.s.skip_spaces();
        let mut receiver: Vec<u8> = Vec::new();
        if !self.s.eof() && self.s.peek() == b'(' {
            let recv_start = self.s.pos;
            self.s.skip_balanced(b'(', b')', GS);
            receiver = extract_receiver_type(&self.s.src[recv_start..self.s.pos]);
            self.s.skip_spaces();
        }
        if self.s.eof() || !IS[self.s.peek() as usize] {
            return None;
        }
        let name = self.s.scan_ident_table(&IS, &IC);
        self.s.skip_spaces();
        if !self.s.eof() && self.s.peek() == b'[' {
            self.s.skip_balanced(b'[', b']', GS);
        }
        self.s.skip_spaces();
        if !self.s.eof() && self.s.peek() == b'(' {
            self.s.skip_balanced(b'(', b')', GS);
        }
        while !self.s.eof() {
            let c = self.s.peek();
            if c == b'{' && Self::go_type_literal_brace(&self.s.src[..self.s.pos]) {
                // `struct{}` or `interface{…}` in the result type, not the body.
                self.s.skip_balanced(b'{', b'}', GS);
                continue;
            }
            if c == b'{' || c == b'\n' {
                break;
            }
            if c == b'/' && self.s.peek_at(1) == b'/' {
                self.s.skip_line_comment();
                break;
            }
            if c == b'(' {
                self.s.skip_balanced(b'(', b')', GS);
                continue;
            }
            if c == b'[' {
                self.s.skip_balanced(b'[', b']', GS);
                continue;
            }
            if go_string_scanner(&mut self.s) {
                continue;
            }
            self.s.pos += 1;
        }
        let mut end_line = self.s.line;
        let mut body = None;
        if !self.s.eof() && self.s.peek() == b'{' {
            let start = self.s.pos + 1;
            self.s.skip_balanced(b'{', b'}', GS);
            if self.s.pos > start && self.s.src.get(self.s.pos - 1) == Some(&b'}') {
                body = Some(start..self.s.pos - 1);
            }
            end_line = self.s.line;
        }
        let kind = if receiver.is_empty() { "function" } else { "method" };
        self.result.symbols.push(sym(kind, name, &receiver, start_line, end_line));
        body
    }

    fn parse_type(&mut self) {
        self.s.skip_spaces();
        if self.s.eof() {
            return;
        }
        if self.s.peek() == b'(' {
            self.s.pos += 1;
            while !self.s.eof() {
                self.s.skip_ws_and_cslash_comments();
                if self.s.eof() {
                    return;
                }
                if self.s.peek() == b')' {
                    self.s.pos += 1;
                    return;
                }
                let before = self.s.pos;
                self.parse_one_type();
                if self.s.pos == before {
                    while !self.s.eof() && self.s.peek() != b'\n' {
                        self.s.pos += 1;
                    }
                    if !self.s.eof() {
                        self.s.next();
                    }
                }
            }
            return;
        }
        self.parse_one_type();
    }

    fn parse_one_type(&mut self) {
        let start_line = self.s.line;
        self.s.skip_spaces();
        if self.s.eof() || !IS[self.s.peek() as usize] {
            return;
        }
        let name = self.s.scan_ident_table(&IS, &IC);
        self.s.skip_spaces();
        if !self.s.eof() && self.s.peek() == b'[' {
            self.s.skip_balanced(b'[', b']', GS);
        }
        self.s.skip_spaces();
        if !self.s.eof() && self.s.peek() == b'=' {
            self.s.pos += 1;
            self.s.skip_spaces();
        }
        let mut kind = "type";
        if !self.s.eof() && IS[self.s.peek() as usize] {
            let save = self.s.pos;
            let save_line = self.s.line;
            let kwd = self.s.scan_ident_table(&IS, &IC);
            match kwd {
                b"struct" => kind = "struct",
                b"interface" => kind = "interface",
                _ => {}
            }
            self.s.pos = save;
            self.s.line = save_line;
        }
        if kind == "interface" {
            self.parse_interface_members(name);
        }
        let end_line = self.skip_to_decl_end();
        self.result.symbols.push(sym(kind, name, b"", start_line, end_line));
    }

    fn parse_interface_members(&mut self, iface: &[u8]) {
        self.s.scan_ident_table(&IS, &IC);
        self.s.skip_ws_and_cslash_comments();
        if self.s.eof() || self.s.peek() != b'{' {
            return;
        }
        self.s.pos += 1;
        while !self.s.eof() {
            self.s.skip_ws_and_cslash_comments();
            if self.s.eof() {
                return;
            }
            if self.s.peek() == b'}' {
                self.s.pos += 1;
                return;
            }
            if !IS[self.s.peek() as usize] {
                while !self.s.eof() && self.s.peek() != b'\n' {
                    self.s.pos += 1;
                }
                continue;
            }
            let member_line = self.s.line;
            let ident = self.s.scan_ident_table(&IS, &IC);
            self.s.skip_spaces();
            if !self.s.eof() && self.s.peek() == b'.' {
                while !self.s.eof() && self.s.peek() != b'\n' && self.s.peek() != b'}' {
                    self.s.pos += 1;
                }
                continue;
            }
            if self.s.eof() || self.s.peek() != b'(' {
                continue;
            }
            self.s.skip_balanced(b'(', b')', GS);
            while !self.s.eof() {
                let c = self.s.peek();
                if c == b'\n' || c == b'}' {
                    break;
                }
                if c == b'/' && self.s.peek_at(1) == b'/' {
                    self.s.skip_line_comment();
                    break;
                }
                if c == b'(' {
                    self.s.skip_balanced(b'(', b')', GS);
                    continue;
                }
                if c == b'[' {
                    self.s.skip_balanced(b'[', b']', GS);
                    continue;
                }
                if c == b'{' {
                    self.s.skip_balanced(b'{', b'}', GS);
                    continue;
                }
                if go_string_scanner(&mut self.s) {
                    continue;
                }
                self.s.pos += 1;
            }
            let end_line = self.s.line;
            self.result.symbols.push(sym("method", ident, iface, member_line, end_line));
        }
    }

    fn parse_const_or_var(&mut self, kind: &'static str) {
        self.s.skip_spaces();
        if self.s.eof() {
            return;
        }
        if self.s.peek() == b'(' {
            self.s.pos += 1;
            while !self.s.eof() {
                self.s.skip_ws_and_cslash_comments();
                if self.s.eof() {
                    return;
                }
                if self.s.peek() == b')' {
                    self.s.pos += 1;
                    return;
                }
                let before = self.s.pos;
                self.parse_one_const_or_var(kind);
                if self.s.pos == before {
                    while !self.s.eof() && self.s.peek() != b'\n' {
                        self.s.pos += 1;
                    }
                    if !self.s.eof() {
                        self.s.next();
                    }
                }
            }
            return;
        }
        self.parse_one_const_or_var(kind);
    }

    fn parse_one_const_or_var(&mut self, kind: &'static str) {
        let start_line = self.s.line;
        self.s.skip_spaces();
        if self.s.eof() || !IS[self.s.peek() as usize] {
            return;
        }
        let name = self.s.scan_ident_table(&IS, &IC);
        let end_line = self.skip_to_decl_end();
        self.result.symbols.push(sym(kind, name, b"", start_line, end_line));
    }

    fn skip_to_decl_end(&mut self) -> i64 {
        let mut depth = 0;
        while !self.s.eof() {
            if go_string_scanner(&mut self.s) {
                continue;
            }
            let c = self.s.peek();
            match c {
                b'(' | b'[' | b'{' => {
                    depth += 1;
                    self.s.pos += 1;
                }
                b')' | b']' | b'}' => {
                    if depth == 0 {
                        return self.s.line;
                    }
                    depth -= 1;
                    self.s.pos += 1;
                }
                b'\n' => {
                    if depth == 0 {
                        let line = self.s.line;
                        self.s.next();
                        return line;
                    }
                    self.s.next();
                }
                _ => self.s.pos += 1,
            }
        }
        self.s.line
    }
}

/// The receiver's type name: "(r *Type[T])" -> "Type".
fn extract_receiver_type(b: &[u8]) -> Vec<u8> {
    let mut s = trim_space(b);
    if s.first() == Some(&b'(') {
        s = &s[1..];
    }
    if s.last() == Some(&b')') {
        s = &s[..s.len() - 1];
    }
    s = trim_space(s);
    if let Some(i) = s.iter().rposition(|&c| c == b' ') {
        s = trim_space(&s[i + 1..]);
    }
    if s.first() == Some(&b'*') {
        s = &s[1..];
    }
    if let Some(i) = s.iter().position(|&c| c == b'[') {
        s = &s[..i];
    }
    s.to_vec()
}

/// strings.TrimSpace on bytes interpreted as Go would (Unicode whitespace
/// included; invalid UTF-8 is not space).
pub fn trim_space(b: &[u8]) -> &[u8] {
    let mut start = 0;
    while start < b.len() {
        match space_len_fwd(&b[start..]) {
            Some(n) => start += n,
            None => break,
        }
    }
    let mut end = b.len();
    while end > start {
        match space_len_back(&b[start..end]) {
            Some(n) => end -= n,
            None => break,
        }
    }
    &b[start..end]
}

fn is_unicode_space(r: char) -> bool {
    // unicode.IsSpace
    match r {
        '\t' | '\n' | '\u{0B}' | '\u{0C}' | '\r' | ' ' | '\u{85}' | '\u{A0}' => true,
        _ => (r as u32) > 0xff && r.is_whitespace(),
    }
}

fn decode_first(b: &[u8]) -> Option<(char, usize)> {
    let n = match b[0] {
        0x00..=0x7f => 1,
        0xc0..=0xdf => 2,
        0xe0..=0xef => 3,
        0xf0..=0xf7 => 4,
        _ => return None,
    };
    if b.len() < n {
        return None;
    }
    std::str::from_utf8(&b[..n]).ok().and_then(|s| s.chars().next()).map(|c| (c, n))
}

fn space_len_fwd(b: &[u8]) -> Option<usize> {
    let (c, n) = decode_first(b)?;
    if is_unicode_space(c) {
        Some(n)
    } else {
        None
    }
}

fn space_len_back(b: &[u8]) -> Option<usize> {
    for n in 1..=4.min(b.len()) {
        let tail = &b[b.len() - n..];
        if let Ok(s) = std::str::from_utf8(tail) {
            let c = s.chars().next()?;
            if s.chars().count() == 1 {
                return if is_unicode_space(c) { Some(n) } else { None };
            }
        }
    }
    None
}
