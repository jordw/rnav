//! Port of internal/codeindex/ondemand/parse_lua.go (ParseLua). Faithful,
//! quirks included; Go is the oracle (docs/port/SPIKE-parsers.md).

use crate::lexkit::{Scanner, Scope, ScopeStack, DEFAULT_IDENT_CONT, DEFAULT_IDENT_START};
use crate::types::RawSym;

pub struct LuaImport {
    pub path: Vec<u8>,
    pub line: i64,
}

pub struct LuaResult {
    pub symbols: Vec<RawSym>,
    pub imports: Vec<LuaImport>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    #[allow(dead_code)]
    Block,
    Function,
}

struct P<'a> {
    s: Scanner<'a>,
    stack: ScopeStack<Kind>,
    syms: Vec<RawSym>,
    imports: Vec<LuaImport>,
    block_depth: i64,
}

pub fn parse_lua(src: &[u8]) -> LuaResult {
    let mut p =
        P { s: Scanner::new(src), stack: ScopeStack::new(), syms: Vec::new(), imports: Vec::new(), block_depth: 0 };
    p.run();
    while let Some(e) = p.stack.pop() {
        if e.sym_idx >= 0 && p.syms[e.sym_idx as usize].end_line == 0 {
            p.syms[e.sym_idx as usize].end_line = p.s.line;
        }
    }
    LuaResult { symbols: p.syms, imports: p.imports }
}

/// luaStringScanner: Lua strings and comments for SkipBalanced.
fn lua_string_scanner(s: &mut Scanner) -> bool {
    match s.peek() {
        b'"' => {
            s.scan_simple_string(b'"');
            return true;
        }
        b'\'' => {
            s.scan_simple_string(b'\'');
            return true;
        }
        b'[' => {
            if (s.peek_at(1) == b'[' || s.peek_at(1) == b'=') && scan_lua_long_string(s) {
                return true;
            }
        }
        b'-' if s.peek_at(1) == b'-' => {
            s.advance(2);
            if !s.eof() && s.peek() == b'[' {
                let save = s.pos;
                if scan_lua_long_string(s) {
                    return true;
                }
                s.pos = save;
            }
            s.skip_line_comment();
            return true;
        }
        _ => {}
    }
    false
}

/// scanLuaLongString: past a long string/comment starting at '['. True if it
/// looked like a long bracket and was consumed (an unclosed one runs to EOF).
fn scan_lua_long_string(s: &mut Scanner) -> bool {
    if s.eof() || s.peek() != b'[' {
        return false;
    }
    s.pos += 1;
    let mut level = 0usize;
    while !s.eof() && s.peek() == b'=' {
        level += 1;
        s.pos += 1;
    }
    if s.eof() || s.peek() != b'[' {
        s.pos -= level + 1;
        return false;
    }
    s.pos += 1;
    while !s.eof() {
        if s.peek() == b'\n' {
            s.next();
            continue;
        }
        if s.peek() == b']' {
            s.pos += 1;
            let mut cnt = 0usize;
            while !s.eof() && s.peek() == b'=' {
                cnt += 1;
                s.pos += 1;
            }
            if !s.eof() && s.peek() == b']' && cnt == level {
                s.pos += 1;
                return true;
            }
            continue;
        }
        s.pos += 1;
    }
    true
}

impl<'a> P<'a> {
    /// The token loop shared by run and skipFunctionBody, minus identifiers.
    /// Returns Some(word) for an identifier, None when it consumed something else.
    #[inline]
    fn step(&mut self) -> Option<&'a [u8]> {
        let c = self.s.peek();
        if c == b' ' || c == b'\t' || c == b'\r' {
            self.s.pos += 1;
        } else if c == b'\n' {
            self.s.next();
        } else if c == b'-' && self.s.peek_at(1) == b'-' {
            self.s.advance(2);
            if !self.s.eof() && self.s.peek() == b'[' {
                let save = self.s.pos;
                if scan_lua_long_string(&mut self.s) {
                    return None;
                }
                self.s.pos = save;
            }
            self.s.skip_line_comment();
        } else if c == b'"' {
            self.s.scan_simple_string(b'"');
        } else if c == b'\'' {
            self.s.scan_simple_string(b'\'');
        } else if c == b'[' && (self.s.peek_at(1) == b'[' || self.s.peek_at(1) == b'=') {
            let save = self.s.pos;
            if !scan_lua_long_string(&mut self.s) {
                self.s.pos = save;
                self.s.pos += 1;
            }
        } else if DEFAULT_IDENT_START[c as usize] {
            return Some(self.s.scan_ident_table(&DEFAULT_IDENT_START, &DEFAULT_IDENT_CONT));
        } else {
            self.s.pos += 1;
        }
        None
    }

    fn run(&mut self) {
        while !self.s.eof() {
            if let Some(word) = self.step() {
                self.handle_ident(word);
            }
        }
    }

    fn in_function(&self) -> bool {
        self.stack.entries.iter().any(|e| e.data == Kind::Function)
    }

    fn handle_ident(&mut self, word: &[u8]) {
        match word {
            b"function" => self.parse_function(),
            b"local" => self.handle_local(),
            b"require" => self.parse_require(),
            b"if" | b"do" | b"repeat" => self.block_depth += 1,
            b"until" => {
                if self.block_depth > 0 {
                    self.block_depth -= 1;
                }
            }
            b"end" => self.handle_end(),
            _ => {}
        }
    }

    fn handle_local(&mut self) {
        self.skip_ws_and_comments();
        if self.s.eof() || !DEFAULT_IDENT_START[self.s.peek() as usize] {
            return;
        }
        let save = self.s.pos;
        let w = self.s.scan_ident_table(&DEFAULT_IDENT_START, &DEFAULT_IDENT_CONT);
        if w == b"function" {
            self.parse_function();
        } else {
            self.s.pos = save;
        }
    }

    fn parse_function(&mut self) {
        let start_line = self.s.line;
        self.skip_ws_and_comments();
        if self.s.eof() {
            return;
        }
        if self.s.peek() == b'(' {
            self.s.skip_balanced(b'(', b')', Some(lua_string_scanner));
            self.skip_function_body();
            return;
        }
        if !DEFAULT_IDENT_START[self.s.peek() as usize] {
            return;
        }
        let mut name = self.s.scan_ident_table(&DEFAULT_IDENT_START, &DEFAULT_IDENT_CONT);
        let mut receiver: &[u8] = b"";
        let mut last_sep = 0u8;
        while !self.s.eof() && (self.s.peek() == b'.' || self.s.peek() == b':') {
            last_sep = self.s.peek();
            self.s.pos += 1;
            if self.s.eof() || !DEFAULT_IDENT_START[self.s.peek() as usize] {
                break;
            }
            receiver = name;
            name = self.s.scan_ident_table(&DEFAULT_IDENT_START, &DEFAULT_IDENT_CONT);
        }
        let typ = if last_sep == b':' { "method" } else { "function" };
        self.skip_ws_and_comments();
        if !self.s.eof() && self.s.peek() == b'(' {
            self.s.skip_balanced(b'(', b')', Some(lua_string_scanner));
        }
        if self.in_function() {
            self.skip_function_body();
            return;
        }
        let parent = self.stack.nearest_sym();
        let sym = self.syms.len() as i64;
        self.syms.push(RawSym {
            typ,
            name: name.to_vec(),
            start_line,
            end_line: 0,
            parent,
            receiver: receiver.to_vec(),
        });
        self.stack.push(Scope { data: Kind::Function, sym_idx: sym, open_line: start_line });
    }

    fn skip_function_body(&mut self) {
        let mut depth = 1i64;
        while !self.s.eof() && depth > 0 {
            if let Some(w) = self.step() {
                match w {
                    b"function" | b"if" | b"do" | b"repeat" => depth += 1,
                    b"until" | b"end" => depth -= 1,
                    _ => {}
                }
            }
        }
    }

    fn handle_end(&mut self) {
        if self.block_depth > 0 {
            self.block_depth -= 1;
            return;
        }
        if let Some(e) = self.stack.pop() {
            if e.sym_idx >= 0 && self.syms[e.sym_idx as usize].end_line == 0 {
                self.syms[e.sym_idx as usize].end_line = self.s.line;
            }
        }
    }

    fn parse_require(&mut self) {
        let line = self.s.line;
        self.skip_ws_and_comments();
        if self.s.eof() {
            return;
        }
        let c = self.s.peek();
        let mut path: &[u8] = b"";
        if c == b'(' {
            self.s.pos += 1;
            self.skip_ws_and_comments();
            if !self.s.eof() {
                path = self.scan_string_literal();
            }
            while !self.s.eof() && self.s.peek() != b')' && self.s.peek() != b'\n' {
                self.s.pos += 1;
            }
            if !self.s.eof() && self.s.peek() == b')' {
                self.s.pos += 1;
            }
        } else if c == b'"' || c == b'\'' {
            path = self.scan_string_literal();
        }
        if !path.is_empty() {
            self.imports.push(LuaImport { path: path.to_vec(), line });
        }
    }

    fn scan_string_literal(&mut self) -> &'a [u8] {
        if self.s.eof() {
            return b"";
        }
        let quote = self.s.peek();
        if quote != b'"' && quote != b'\'' {
            return b"";
        }
        self.s.pos += 1;
        let start = self.s.pos;
        while !self.s.eof() {
            let ch = self.s.peek();
            if ch == quote {
                let end = self.s.pos;
                self.s.pos += 1;
                return &self.s.src[start..end];
            }
            if ch == b'\\' {
                self.s.pos += 2;
                continue;
            }
            if ch == b'\n' {
                break;
            }
            self.s.pos += 1;
        }
        b""
    }

    fn skip_ws_and_comments(&mut self) {
        while !self.s.eof() {
            let c = self.s.peek();
            if c == b' ' || c == b'\t' || c == b'\r' {
                self.s.pos += 1;
                continue;
            }
            if c == b'-' && self.s.peek_at(1) == b'-' {
                self.s.advance(2);
                if !self.s.eof() && self.s.peek() == b'[' {
                    let save = self.s.pos;
                    if scan_lua_long_string(&mut self.s) {
                        continue;
                    }
                    self.s.pos = save;
                }
                self.s.skip_line_comment();
                continue;
            }
            break;
        }
    }
}
