//! Port of parse_zig.go.
use crate::lexkit::{Scanner, Scope, ScopeStack, DEFAULT_IDENT_CONT as IC, DEFAULT_IDENT_START as IS};
use crate::types::RawSym;

pub struct ZigImport {
    pub path: Vec<u8>,
    pub line: i64,
}

pub struct ZigResult {
    pub symbols: Vec<RawSym>,
    pub imports: Vec<ZigImport>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum K {
    Block,
    Struct,
    Function,
}

pub fn parse_zig(src: &[u8]) -> ZigResult {
    let mut p = ZigParser {
        s: Scanner::new(src),
        stack: ScopeStack::new(),
        result: ZigResult { symbols: Vec::new(), imports: Vec::new() },
        pending_scope: None,
        member_start: true,
        is_pub: false,
    };
    p.run();
    while let Some(e) = p.stack.pop() {
        if e.sym_idx >= 0 && p.result.symbols[e.sym_idx as usize].end_line == 0 {
            p.result.symbols[e.sym_idx as usize].end_line = p.s.line;
        }
    }
    p.result
}

struct ZigParser<'a> {
    s: Scanner<'a>,
    stack: ScopeStack<K>,
    result: ZigResult,
    pending_scope: Option<Scope<K>>,
    // Written as in Go, never read back there either.
    #[allow(dead_code)]
    member_start: bool,
    #[allow(dead_code)]
    is_pub: bool,
}

fn zig_string_scanner(s: &mut Scanner) -> bool {
    match s.peek() {
        b'"' => {
            s.scan_simple_string(b'"');
            true
        }
        b'/' if s.peek_at(1) == b'/' => {
            s.skip_line_comment();
            true
        }
        _ => false,
    }
}

impl<'a> ZigParser<'a> {
    fn push_sym(&mut self, typ: &'static str, name: &[u8], start: i64, end: i64, parent: i64) -> usize {
        self.result.symbols.push(RawSym {
            typ,
            name: name.to_vec(),
            start_line: start,
            end_line: end,
            parent,
            receiver: Vec::new(),
        });
        self.result.symbols.len() - 1
    }

    fn run(&mut self) {
        while !self.s.eof() {
            let c = self.s.peek();
            if c == b' ' || c == b'\t' || c == b'\r' {
                self.s.pos += 1;
            } else if c == b'\n' {
                self.s.next();
                self.member_start = true;
            } else if c == b'/' && self.s.peek_at(1) == b'/' {
                self.s.skip_line_comment();
            } else if c == b'"' {
                self.s.scan_simple_string(b'"');
                self.member_start = false;
            } else if c == b'\\' && self.s.peek_at(1) == b'\\' {
                self.s.skip_line_comment();
            } else if c == b'@' {
                self.handle_builtin();
                self.member_start = false;
            } else if c == b'{' {
                self.handle_open_brace();
            } else if c == b'}' {
                self.handle_close_brace();
            } else if c == b';' {
                self.s.pos += 1;
                self.member_start = true;
                self.is_pub = false;
            } else if IS[c as usize] {
                let word = self.s.scan_ident_table(&IS, &IC);
                self.handle_ident(word);
            } else {
                self.s.pos += 1;
                self.member_start = false;
            }
        }
    }

    fn in_function(&self) -> bool {
        self.stack.entries.iter().any(|e| e.data == K::Function)
    }

    fn in_container(&self) -> bool {
        self.stack.entries.iter().any(|e| e.data == K::Function || e.data == K::Struct)
    }

    fn handle_open_brace(&mut self) {
        self.s.pos += 1;
        let mut entry = Scope { data: K::Block, sym_idx: -1, open_line: self.s.line };
        if let Some(ps) = self.pending_scope.take() {
            entry = ps;
        }
        if entry.data == K::Function {
            let mut depth = 1;
            while !self.s.eof() && depth > 0 {
                if zig_string_scanner(&mut self.s) {
                    continue;
                }
                match self.s.peek() {
                    b'{' => {
                        depth += 1;
                        self.s.pos += 1;
                    }
                    b'}' => {
                        depth -= 1;
                        self.s.pos += 1;
                    }
                    b'\n' => self.s.next(),
                    _ => self.s.pos += 1,
                }
            }
            if entry.sym_idx >= 0 {
                self.result.symbols[entry.sym_idx as usize].end_line = self.s.line;
            }
            self.member_start = true;
            return;
        }
        self.stack.push(entry);
        self.member_start = true;
    }

    fn handle_close_brace(&mut self) {
        self.s.pos += 1;
        if let Some(e) = self.stack.pop() {
            if e.sym_idx >= 0 && self.result.symbols[e.sym_idx as usize].end_line == 0 {
                self.result.symbols[e.sym_idx as usize].end_line = self.s.line;
            }
        }
        self.member_start = true;
        self.is_pub = false;
    }

    fn handle_builtin(&mut self) {
        self.s.pos += 1; // '@'
        if self.s.eof() || !IS[self.s.peek() as usize] {
            return;
        }
        let name = self.s.scan_ident_table(&IS, &IC);
        if name == b"import" {
            self.parse_at_import();
            return;
        }
        self.skip_ws_inline();
        if !self.s.eof() && self.s.peek() == b'(' {
            self.s.skip_balanced(b'(', b')', Some(zig_string_scanner));
        }
    }

    fn skip_to_close_paren(&mut self) {
        while !self.s.eof() && self.s.peek() != b')' && self.s.peek() != b'\n' {
            self.s.pos += 1;
        }
        if !self.s.eof() && self.s.peek() == b')' {
            self.s.pos += 1;
        }
    }

    fn parse_at_import(&mut self) {
        let line = self.s.line;
        self.skip_ws_inline();
        if self.s.eof() || self.s.peek() != b'(' {
            return;
        }
        self.s.pos += 1;
        self.skip_ws_inline();
        if self.s.eof() || self.s.peek() != b'"' {
            self.skip_to_close_paren();
            return;
        }
        self.s.pos += 1;
        let start = self.s.pos;
        while !self.s.eof() {
            let ch = self.s.peek();
            if ch == b'"' {
                let path = self.s.src[start..self.s.pos].to_vec();
                self.s.pos += 1;
                self.result.imports.push(ZigImport { path, line });
                break;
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
        self.skip_to_close_paren();
    }

    fn handle_ident(&mut self, word: &[u8]) {
        match word {
            b"pub" => {
                self.is_pub = true;
                return;
            }
            b"fn" => {
                if !self.in_function() {
                    self.parse_fn();
                }
                self.is_pub = false;
                return;
            }
            b"const" => {
                if !self.in_container() {
                    self.parse_const();
                }
                self.is_pub = false;
                return;
            }
            b"test" => {
                if !self.in_function() {
                    self.parse_test();
                }
                self.is_pub = false;
                return;
            }
            b"var" => {
                self.is_pub = false;
                return;
            }
            _ => {}
        }
        self.member_start = false;
        self.is_pub = false;
    }

    fn parse_fn(&mut self) {
        let start_line = self.s.line;
        self.skip_ws_and_comments();
        if self.s.eof() || !IS[self.s.peek() as usize] {
            return;
        }
        let name = self.s.scan_ident_table(&IS, &IC);
        self.skip_ws_and_comments();
        if !self.s.eof() && self.s.peek() == b'(' {
            self.s.skip_balanced(b'(', b')', Some(zig_string_scanner));
        }
        while !self.s.eof() {
            self.skip_ws_and_comments();
            let c = self.s.peek();
            if c == b'{' {
                let parent = self.stack.nearest_sym();
                let sym = self.push_sym("function", name, start_line, 0, parent);
                self.pending_scope = Some(Scope { data: K::Function, sym_idx: sym as i64, open_line: start_line });
                return;
            }
            if c == b';' {
                let parent = self.stack.nearest_sym();
                let l = self.s.line;
                self.push_sym("function", name, start_line, l, parent);
                return;
            }
            if c == b'\n' {
                self.s.next();
                continue;
            }
            if c == b'(' {
                self.s.skip_balanced(b'(', b')', Some(zig_string_scanner));
                continue;
            }
            if c == b'[' {
                self.s.skip_balanced(b'[', b']', Some(zig_string_scanner));
                continue;
            }
            if c == b'@' {
                self.handle_builtin();
                continue;
            }
            if IS[c as usize] {
                self.s.scan_ident_table(&IS, &IC);
                continue;
            }
            self.s.pos += 1;
        }
    }

    fn parse_const(&mut self) {
        let start_line = self.s.line;
        self.skip_ws_and_comments();
        if self.s.eof() || !IS[self.s.peek() as usize] {
            return;
        }
        let name = self.s.scan_ident_table(&IS, &IC);
        self.skip_ws_and_comments();
        if !self.s.eof() && self.s.peek() == b':' {
            self.s.pos += 1;
            while !self.s.eof() {
                self.skip_ws_and_comments();
                let c = self.s.peek();
                if c == b'=' || c == b';' || c == b'\n' {
                    break;
                }
                if c == b'(' {
                    self.s.skip_balanced(b'(', b')', Some(zig_string_scanner));
                    continue;
                }
                if c == b'[' {
                    self.s.skip_balanced(b'[', b']', Some(zig_string_scanner));
                    continue;
                }
                self.s.pos += 1;
            }
        }
        self.skip_ws_and_comments();
        if self.s.eof() || self.s.peek() != b'=' {
            return;
        }
        self.s.pos += 1;
        self.skip_ws_and_comments();
        if self.s.eof() {
            return;
        }
        if IS[self.s.peek() as usize] {
            let kw_save = self.s.pos;
            let kw = self.s.scan_ident_table(&IS, &IC);
            let typ: Option<&'static str> = match kw {
                b"struct" => Some("struct"),
                b"enum" => Some("enum"),
                b"union" | b"error" => Some("type"),
                _ => None,
            };
            match typ {
                Some(typ) => {
                    self.skip_ws_and_comments();
                    if kw != b"error" && !self.s.eof() && self.s.peek() == b'(' {
                        self.s.skip_balanced(b'(', b')', Some(zig_string_scanner));
                        self.skip_ws_and_comments();
                    }
                    if !self.s.eof() && self.s.peek() == b'{' {
                        let parent = self.stack.nearest_sym();
                        let sym = self.push_sym(typ, name, start_line, 0, parent);
                        self.pending_scope =
                            Some(Scope { data: K::Struct, sym_idx: sym as i64, open_line: start_line });
                    }
                    return;
                }
                None => self.s.pos = kw_save,
            }
        }
        if !self.s.eof() && self.s.peek() == b'@' {
            self.handle_builtin();
        }
        let parent = self.stack.nearest_sym();
        let idx = self.push_sym("constant", name, start_line, 0, parent);
        self.skip_to_semicolon();
        // Go indexes the last symbol, which handle_builtin cannot have
        // added to (it only records imports): idx is that symbol.
        if !self.s.eof() && self.result.symbols[idx].end_line == 0 {
            self.result.symbols[idx].end_line = self.s.line;
        }
    }

    fn parse_test(&mut self) {
        let start_line = self.s.line;
        self.skip_ws_and_comments();
        if self.s.eof() {
            return;
        }
        if self.s.peek() != b'"' {
            while !self.s.eof() && self.s.peek() != b'{' && self.s.peek() != b'\n' {
                self.s.pos += 1;
            }
            if !self.s.eof() && self.s.peek() == b'{' {
                self.skip_brace_block();
            }
            return;
        }
        self.s.pos += 1;
        let start = self.s.pos;
        while !self.s.eof() {
            let ch = self.s.peek();
            if ch == b'"' {
                let name = &self.s.src[start..self.s.pos];
                self.s.pos += 1;
                self.skip_ws_and_comments();
                if !self.s.eof() && self.s.peek() == b'{' {
                    let parent = self.stack.nearest_sym();
                    let sym = self.push_sym("function", name, start_line, 0, parent);
                    self.pending_scope = Some(Scope { data: K::Function, sym_idx: sym as i64, open_line: start_line });
                }
                return;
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
    }

    fn skip_brace_block(&mut self) {
        if self.s.eof() || self.s.peek() != b'{' {
            return;
        }
        self.s.skip_balanced(b'{', b'}', Some(zig_string_scanner));
    }

    fn skip_to_semicolon(&mut self) {
        let mut depth = 0i64;
        while !self.s.eof() {
            if zig_string_scanner(&mut self.s) {
                continue;
            }
            let c = self.s.peek();
            if c == b'(' || c == b'[' || c == b'{' {
                depth += 1;
                self.s.pos += 1;
            } else if c == b')' || c == b']' || c == b'}' {
                if depth == 0 {
                    return;
                }
                depth -= 1;
                self.s.pos += 1;
            } else if c == b';' && depth == 0 {
                self.s.pos += 1;
                return;
            } else if c == b'\n' {
                self.s.next();
            } else {
                self.s.pos += 1;
            }
        }
    }

    fn skip_ws_inline(&mut self) {
        while !self.s.eof() {
            let c = self.s.peek();
            if c == b' ' || c == b'\t' || c == b'\r' {
                self.s.pos += 1;
                continue;
            }
            break;
        }
    }

    fn skip_ws_and_comments(&mut self) {
        while !self.s.eof() {
            let c = self.s.peek();
            if c == b' ' || c == b'\t' || c == b'\r' || c == b'\n' {
                self.s.next();
                continue;
            }
            if c == b'/' && self.s.peek_at(1) == b'/' {
                self.s.skip_line_comment();
                continue;
            }
            break;
        }
    }
}
