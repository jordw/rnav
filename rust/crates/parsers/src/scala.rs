//! Port of parse_scala.go.
use crate::lexkit::{Scanner, Scope, ScopeStack, DEFAULT_IDENT_CONT as IC, DEFAULT_IDENT_START as IS};
use crate::types::RawSym;

pub struct ScalaImport {
    pub path: Vec<u8>,
    pub line: i64,
}

pub struct ScalaResult {
    pub symbols: Vec<RawSym>,
    pub imports: Vec<ScalaImport>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Block,
    Class,
    Trait,
    Function,
}

struct ScalaParser<'a> {
    s: Scanner<'a>,
    stack: ScopeStack<Kind>,
    result: ScalaResult,
    pending_scope: Option<Scope<Kind>>,
}

fn ssym(typ: &'static str, name: &[u8], start: i64, end: i64, parent: i64) -> RawSym {
    RawSym { typ, name: name.to_vec(), start_line: start, end_line: end, parent, receiver: Vec::new() }
}

// Go's scalaParser also keeps a memberStart flag; it is written but never
// read, so the port drops it. (scalaObject is likewise never used.)
pub fn parse_scala(src: &[u8]) -> ScalaResult {
    let mut p = ScalaParser {
        s: Scanner::new(src),
        stack: ScopeStack::new(),
        result: ScalaResult { symbols: Vec::new(), imports: Vec::new() },
        pending_scope: None,
    };
    p.run();
    while let Some(e) = p.stack.pop() {
        if e.sym_idx >= 0 && p.result.symbols[e.sym_idx as usize].end_line == 0 {
            p.result.symbols[e.sym_idx as usize].end_line = p.s.line;
        }
    }
    p.result
}

fn scan_triple(s: &mut Scanner) {
    s.advance(3);
    while !s.eof() {
        if s.peek() == b'"' && s.peek_at(1) == b'"' && s.peek_at(2) == b'"' {
            s.advance(3);
            return;
        }
        s.next();
    }
}

fn scala_string_scanner(s: &mut Scanner) -> bool {
    match s.peek() {
        b'"' => {
            if s.peek_at(1) == b'"' && s.peek_at(2) == b'"' {
                scan_triple(s);
            } else {
                s.scan_simple_string(b'"');
            }
            true
        }
        b'\'' => {
            s.scan_simple_string(b'\'');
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

impl<'a> ScalaParser<'a> {
    fn run(&mut self) {
        while !self.s.eof() {
            let c = self.s.peek();
            match c {
                b' ' | b'\t' | b'\r' => self.s.pos += 1,
                b'\n' => self.s.next(),
                b'/' if self.s.peek_at(1) == b'/' => self.s.skip_line_comment(),
                b'/' if self.s.peek_at(1) == b'*' => {
                    self.s.advance(2);
                    self.s.skip_block_comment(b"*/");
                }
                b'"' => {
                    if self.s.peek_at(1) == b'"' && self.s.peek_at(2) == b'"' {
                        scan_triple(&mut self.s);
                    } else {
                        self.s.scan_simple_string(b'"');
                    }
                }
                b'\'' => self.s.scan_simple_string(b'\''),
                b'{' => self.handle_open_brace(),
                b'}' => self.handle_close_brace(),
                b';' => self.s.pos += 1,
                b'@' => {
                    self.s.pos += 1;
                    if !self.s.eof() && IS[self.s.peek() as usize] {
                        self.s.scan_ident_table(&IS, &IC);
                    }
                    if !self.s.eof() && self.s.peek() == b'(' {
                        self.s.skip_balanced(b'(', b')', Some(scala_string_scanner));
                    }
                }
                _ if IS[c as usize] => {
                    let word = self.s.scan_ident_table(&IS, &IC);
                    self.handle_ident(word);
                }
                _ => self.s.pos += 1,
            }
        }
    }

    fn in_function(&self) -> bool {
        self.stack.entries.iter().any(|e| e.data == Kind::Function)
    }

    fn handle_open_brace(&mut self) {
        self.s.pos += 1;
        let mut entry = Scope { data: Kind::Block, sym_idx: -1, open_line: self.s.line };
        if let Some(ps) = self.pending_scope.take() {
            entry = ps;
        }
        if entry.data == Kind::Function {
            let mut depth = 1;
            while !self.s.eof() && depth > 0 {
                if scala_string_scanner(&mut self.s) {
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
            return;
        }
        self.stack.push(entry);
    }

    fn handle_close_brace(&mut self) {
        self.s.pos += 1;
        if let Some(e) = self.stack.pop() {
            if e.sym_idx >= 0 {
                self.result.symbols[e.sym_idx as usize].end_line = self.s.line;
            }
        }
    }

    fn handle_ident(&mut self, word: &[u8]) {
        match word {
            b"class" | b"object" => {
                if !self.in_function() {
                    self.parse_type_decl("class");
                }
            }
            b"trait" => {
                if !self.in_function() {
                    self.parse_type_decl("interface");
                }
            }
            b"def" => {
                if !self.in_function() {
                    self.parse_def();
                }
            }
            b"type" => {
                if !self.in_function() {
                    self.parse_type_alias();
                }
            }
            b"import" => self.parse_import(),
            b"package" => self.parse_package(),
            b"case" => {
                self.skip_ws_and_comments();
                if !self.s.eof() && IS[self.s.peek() as usize] {
                    let next = self.s.scan_ident_table(&IS, &IC);
                    if (next == b"class" || next == b"object") && !self.in_function() {
                        self.parse_type_decl("class");
                    }
                }
            }
            _ => {}
        }
    }

    fn parse_type_decl(&mut self, kind: &'static str) {
        let start_line = self.s.line;
        self.skip_ws_and_comments();
        if self.s.eof() || !IS[self.s.peek() as usize] {
            return;
        }
        let name = self.s.scan_ident_table(&IS, &IC);
        let parent = self.stack.nearest_sym();
        let sym = self.result.symbols.len();
        self.result.symbols.push(ssym(kind, name, start_line, 0, parent));
        let scope_kind = if kind == "interface" { Kind::Trait } else { Kind::Class };
        self.pending_scope = Some(Scope { data: scope_kind, sym_idx: sym as i64, open_line: start_line });
        while !self.s.eof() {
            self.skip_ws_and_comments();
            let c = self.s.peek();
            if c == b'{' {
                return;
            }
            if c == b'[' {
                self.s.skip_balanced(b'[', b']', Some(scala_string_scanner));
                continue;
            }
            if c == b'(' {
                self.s.skip_balanced(b'(', b')', Some(scala_string_scanner));
                continue;
            }
            if c == b'\n' {
                self.result.symbols[sym].end_line = self.s.line;
                self.pending_scope = None;
                return;
            }
            self.s.pos += 1;
        }
    }

    fn parse_def(&mut self) {
        let start_line = self.s.line;
        self.skip_ws_and_comments();
        if self.s.eof() || !IS[self.s.peek() as usize] {
            return;
        }
        let name = self.s.scan_ident_table(&IS, &IC);
        let parent = self.stack.nearest_sym();
        let sym = self.result.symbols.len();
        self.result.symbols.push(ssym("function", name, start_line, 0, parent));
        while !self.s.eof() {
            self.skip_ws_and_comments();
            let c = self.s.peek();
            if c == b'{' {
                self.pending_scope = Some(Scope { data: Kind::Function, sym_idx: sym as i64, open_line: start_line });
                return;
            }
            if c == b'=' {
                self.s.pos += 1;
                self.skip_ws_and_comments();
                if !self.s.eof() && self.s.peek() == b'{' {
                    self.pending_scope =
                        Some(Scope { data: Kind::Function, sym_idx: sym as i64, open_line: start_line });
                    return;
                }
                self.skip_to_expr_end();
                self.result.symbols[sym].end_line = self.s.line;
                return;
            }
            if c == b'[' {
                self.s.skip_balanced(b'[', b']', Some(scala_string_scanner));
                continue;
            }
            if c == b'(' {
                self.s.skip_balanced(b'(', b')', Some(scala_string_scanner));
                continue;
            }
            if c == b':' {
                self.s.pos += 1;
                continue;
            }
            if c == b'\n' || c == b'}' || c == b';' {
                self.result.symbols[sym].end_line = self.s.line;
                return;
            }
            if IS[c as usize] {
                self.s.scan_ident_table(&IS, &IC);
                continue;
            }
            self.s.pos += 1;
        }
    }

    fn parse_type_alias(&mut self) {
        let start_line = self.s.line;
        self.skip_ws_and_comments();
        if self.s.eof() || !IS[self.s.peek() as usize] {
            return;
        }
        let name = self.s.scan_ident_table(&IS, &IC);
        self.skip_to_expr_end();
        let parent = self.stack.nearest_sym();
        self.result.symbols.push(ssym("type", name, start_line, self.s.line, parent));
    }

    fn parse_import(&mut self) {
        let start_line = self.s.line;
        self.s.skip_spaces();
        let start = self.s.pos;
        while !self.s.eof() {
            let c = self.s.peek();
            if c == b'\n' || c == b';' || c == b'{' {
                break;
            }
            self.s.pos += 1;
        }
        let mut path = &self.s.src[start..self.s.pos];
        while let [rest @ .., b' ' | b'\t'] = path {
            path = rest;
        }
        if !self.s.eof() && self.s.peek() == b'{' {
            self.s.skip_balanced(b'{', b'}', Some(scala_string_scanner));
        }
        if !path.is_empty() {
            self.result.imports.push(ScalaImport { path: path.to_vec(), line: start_line });
        }
    }

    fn parse_package(&mut self) {
        while !self.s.eof() && self.s.peek() != b'\n' {
            self.s.pos += 1;
        }
    }

    fn skip_to_expr_end(&mut self) {
        let mut depth = 0;
        while !self.s.eof() {
            if scala_string_scanner(&mut self.s) {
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
                        return;
                    }
                    depth -= 1;
                    self.s.pos += 1;
                }
                b'\n' | b';' if depth == 0 => return,
                b'\n' => self.s.next(),
                _ => self.s.pos += 1,
            }
        }
    }

    fn skip_ws_and_comments(&mut self) {
        while !self.s.eof() {
            let c = self.s.peek();
            if c == b' ' || c == b'\t' || c == b'\r' {
                self.s.pos += 1;
                continue;
            }
            if c == b'/' && self.s.peek_at(1) == b'/' {
                self.s.skip_line_comment();
                continue;
            }
            if c == b'/' && self.s.peek_at(1) == b'*' {
                self.s.advance(2);
                self.s.skip_block_comment(b"*/");
                continue;
            }
            break;
        }
    }
}
