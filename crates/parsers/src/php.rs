//! The PHP parser.
use crate::lexkit::{Scanner, Scope, ScopeStack, DEFAULT_IDENT_CONT as IC, DEFAULT_IDENT_START as IS};
use crate::types::RawSym;

pub struct PhpImport {
    pub path: Vec<u8>,
    pub line: i64,
}

pub struct PhpResult {
    pub symbols: Vec<RawSym>,
    pub imports: Vec<PhpImport>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Block,
    Class,
    Function,
}

fn sym(typ: &'static str, name: &[u8], start: i64, end: i64, parent: i64) -> RawSym {
    RawSym { typ, name: name.to_vec(), start_line: start, end_line: end, parent, receiver: Vec::new() }
}

pub fn parse_php(src: &[u8]) -> PhpResult {
    let mut p = PhpParser {
        s: Scanner::new(src),
        stack: ScopeStack::new(),
        result: PhpResult { symbols: Vec::new(), imports: Vec::new() },
        pending_scope: None,
        member_start: true,
        property_mode: false,
    };
    p.run();
    while let Some(e) = p.stack.pop() {
        if e.sym_idx >= 0 && p.result.symbols[e.sym_idx as usize].end_line == 0 {
            p.result.symbols[e.sym_idx as usize].end_line = p.s.line;
        }
    }
    p.result
}

struct PhpParser<'a> {
    s: Scanner<'a>,
    stack: ScopeStack<Kind>,
    result: PhpResult,
    pending_scope: Option<Scope<Kind>>,
    member_start: bool,
    property_mode: bool,
}

fn php_string_scanner(s: &mut Scanner) -> bool {
    match s.peek() {
        b'"' => {
            s.scan_simple_string(b'"');
            return true;
        }
        b'\'' => {
            s.scan_simple_string(b'\'');
            return true;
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
        }
        b'#' => {
            if s.peek_at(1) == b'[' {
                s.pos += 1;
                s.skip_balanced(b'[', b']', None);
            } else {
                s.skip_line_comment();
            }
            return true;
        }
        _ => {}
    }
    false
}

/// A heredoc or nowdoc: call after consuming the three '<'.
fn scan_heredoc(s: &mut Scanner) {
    if !s.eof() && (s.peek() == b'\'' || s.peek() == b'"') {
        s.pos += 1;
    }
    if s.eof() || !IS[s.peek() as usize] {
        return;
    }
    let label_start = s.pos;
    s.scan_ident_table(&IS, &IC);
    let label = &s.src[label_start..s.pos];
    if !s.eof() && (s.peek() == b'\'' || s.peek() == b'"') {
        s.pos += 1;
    }
    while !s.eof() {
        while !s.eof() && s.src[s.pos] != b'\n' {
            s.pos += 1;
        }
        if s.eof() {
            return;
        }
        s.next();
        let end = s.pos + label.len();
        if end > s.src.len() {
            continue;
        }
        if &s.src[s.pos..end] == label {
            let mut after = end;
            if after < s.src.len() && s.src[after] == b';' {
                after += 1;
            }
            if after >= s.src.len() || s.src[after] == b'\n' || s.src[after] == b'\r' {
                s.pos = after;
                return;
            }
        }
    }
}

impl<'a> PhpParser<'a> {
    fn run(&mut self) {
        while !self.s.eof() {
            let c = self.s.peek();
            match c {
                b' ' | b'\t' | b'\r' => self.s.pos += 1,
                b'\n' => {
                    self.s.next();
                    self.member_start = true;
                }
                b'/' if self.s.peek_at(1) == b'/' => self.s.skip_line_comment(),
                b'#' => {
                    if self.s.peek_at(1) == b'[' {
                        self.s.pos += 1;
                        self.s.skip_balanced(b'[', b']', Some(php_string_scanner));
                    } else {
                        self.s.skip_line_comment();
                    }
                }
                b'/' if self.s.peek_at(1) == b'*' => {
                    self.s.advance(2);
                    self.s.skip_block_comment(b"*/");
                }
                b'"' => {
                    self.s.scan_simple_string(b'"');
                    self.member_start = false;
                }
                b'\'' => {
                    self.s.scan_simple_string(b'\'');
                    self.member_start = false;
                }
                b'<' if self.s.peek_at(1) == b'<' && self.s.peek_at(2) == b'<' => {
                    self.s.advance(3);
                    scan_heredoc(&mut self.s);
                    self.member_start = false;
                }
                b'<' if self.s.peek_at(1) == b'?' => {
                    self.s.advance(2);
                    if !self.s.eof() && (self.s.peek() == b'p' || self.s.peek() == b'=') {
                        while !self.s.eof() && self.s.peek() != b' ' && self.s.peek() != b'\t' && self.s.peek() != b'\n'
                        {
                            self.s.pos += 1;
                        }
                    }
                }
                b'{' => self.handle_open_brace(),
                b'}' => self.handle_close_brace(),
                b';' => {
                    self.s.pos += 1;
                    self.member_start = true;
                }
                b'$' => {
                    self.s.pos += 1;
                    if !self.s.eof() && IS[self.s.peek() as usize] {
                        let start_line = self.s.line;
                        let name = self.s.scan_ident_table(&IS, &IC);
                        if self.property_mode && self.current_kind() == Kind::Class {
                            let parent = self.stack.nearest_sym();
                            self.result.symbols.push(sym("field", name, start_line, start_line, parent));
                        }
                    }
                    self.property_mode = false;
                    self.member_start = false;
                }
                _ if IS[c as usize] => {
                    let word = self.s.scan_ident_table(&IS, &IC);
                    self.handle_ident(word);
                }
                _ => {
                    self.s.pos += 1;
                    self.member_start = false;
                }
            }
        }
    }

    fn current_kind(&self) -> Kind {
        match self.stack.top() {
            Some(t) => t.data,
            None => Kind::Block,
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
                if php_string_scanner(&mut self.s) {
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
        self.member_start = true;
    }

    fn handle_close_brace(&mut self) {
        self.s.pos += 1;
        if let Some(e) = self.stack.pop() {
            if e.sym_idx >= 0 {
                self.result.symbols[e.sym_idx as usize].end_line = self.s.line;
            }
        }
        self.member_start = true;
    }

    fn handle_ident(&mut self, word: &[u8]) {
        match word {
            b"namespace" => {
                self.parse_namespace();
                return;
            }
            b"use" => {
                self.parse_use();
                return;
            }
            b"class" | b"interface" | b"trait" | b"enum" => {
                if !self.in_function() {
                    self.parse_type_decl();
                    return;
                }
            }
            b"function" => {
                if !self.in_function() {
                    self.property_mode = false;
                    self.parse_function();
                    return;
                }
            }
            b"const" => {
                if !self.in_function() {
                    self.property_mode = false;
                    self.parse_const();
                    return;
                }
            }
            b"public" | b"private" | b"protected" | b"static" | b"var" | b"readonly" => {
                if self.current_kind() == Kind::Class {
                    self.property_mode = true;
                }
                return;
            }
            b"abstract" | b"final" => return,
            b"new" | b"instanceof" | b"return" | b"echo" | b"print" | b"if" | b"else" | b"elseif" | b"while"
            | b"for" | b"foreach" | b"switch" | b"case" | b"default" | b"break" | b"continue" | b"try" | b"catch"
            | b"finally" | b"throw" | b"match" | b"yield" | b"do" => {
                self.member_start = false;
                return;
            }
            _ => {}
        }
        self.member_start = false;
    }

    fn parse_namespace(&mut self) {
        self.skip_ws_and_comments();
        while !self.s.eof() {
            let c = self.s.peek();
            if c == b';' || c == b'{' || c == b'\n' {
                if c == b';' {
                    self.s.pos += 1;
                }
                break;
            }
            self.s.pos += 1;
        }
        self.member_start = true;
    }

    fn parse_use(&mut self) {
        let start_line = self.s.line;
        self.skip_ws_and_comments();
        if !self.s.eof() && IS[self.s.peek() as usize] {
            let save = self.s.pos;
            let w = self.s.scan_ident_table(&IS, &IC);
            match w {
                b"function" | b"const" => self.skip_ws_and_comments(),
                _ => self.s.pos = save,
            }
        }
        let start = self.s.pos;
        while !self.s.eof() {
            let c = self.s.peek();
            if IS[c as usize] {
                self.s.scan_ident_table(&IS, &IC);
            } else if c == b'\\' {
                self.s.pos += 1;
            } else {
                break;
            }
        }
        let path = &self.s.src[start..self.s.pos];

        self.skip_ws_and_comments();
        if !self.s.eof() && IS[self.s.peek() as usize] {
            let save = self.s.pos;
            let w = self.s.scan_ident_table(&IS, &IC);
            if w != b"as" {
                self.s.pos = save;
            } else {
                self.skip_ws_and_comments();
                if !self.s.eof() && IS[self.s.peek() as usize] {
                    self.s.scan_ident_table(&IS, &IC);
                }
            }
        }

        if !path.is_empty() {
            self.result.imports.push(PhpImport { path: path.to_vec(), line: start_line });
        }
        while !self.s.eof() && self.s.peek() != b';' && self.s.peek() != b'\n' {
            self.s.pos += 1;
        }
        if !self.s.eof() && self.s.peek() == b';' {
            self.s.pos += 1;
        }
        self.member_start = true;
    }

    fn parse_type_decl(&mut self) {
        let start_line = self.s.line;
        self.skip_ws_and_comments();
        if self.s.eof() || !IS[self.s.peek() as usize] {
            return;
        }
        let name = self.s.scan_ident_table(&IS, &IC);
        while !self.s.eof() {
            self.skip_ws_and_comments();
            let c = self.s.peek();
            if c == b'{' {
                break;
            }
            if c == b';' {
                self.s.pos += 1;
                return;
            }
            if IS[c as usize] {
                self.s.scan_ident_table(&IS, &IC);
                continue;
            }
            // `\\` and `,` advance one byte, like every other byte.
            self.s.pos += 1;
        }
        let parent = self.stack.nearest_sym();
        let idx = self.result.symbols.len() as i64;
        self.result.symbols.push(sym("class", name, start_line, 0, parent));
        self.pending_scope = Some(Scope { data: Kind::Class, sym_idx: idx, open_line: start_line });
    }

    fn parse_function(&mut self) {
        let start_line = self.s.line;
        self.skip_ws_and_comments();
        if !self.s.eof() && self.s.peek() == b'&' {
            self.s.pos += 1;
            self.skip_ws_and_comments();
        }
        if self.s.eof() || !IS[self.s.peek() as usize] {
            return;
        }
        let name = self.s.scan_ident_table(&IS, &IC);
        let sym_type = "function";
        while !self.s.eof() {
            self.skip_ws_and_comments();
            let c = self.s.peek();
            if c == b'{' {
                break;
            }
            if c == b'}' {
                return;
            }
            if c == b';' {
                self.s.pos += 1;
                let parent = self.stack.nearest_sym();
                self.result.symbols.push(sym(sym_type, name, start_line, 0, parent));
                self.member_start = true;
                return;
            }
            if c == b'(' {
                self.s.skip_balanced(b'(', b')', Some(php_string_scanner));
                continue;
            }
            if IS[c as usize] {
                self.s.scan_ident_table(&IS, &IC);
                continue;
            }
            // `:`, `?`, `\\`, `|`, `&` and anything else: one byte.
            self.s.pos += 1;
        }
        let parent = self.stack.nearest_sym();
        let idx = self.result.symbols.len() as i64;
        self.result.symbols.push(sym(sym_type, name, start_line, 0, parent));
        self.pending_scope = Some(Scope { data: Kind::Function, sym_idx: idx, open_line: start_line });
    }

    fn parse_const(&mut self) {
        'outer: loop {
            self.skip_ws_and_comments();
            if self.s.eof() {
                return;
            }
            let start_line = self.s.line;
            if !IS[self.s.peek() as usize] {
                return;
            }
            let first = self.s.scan_ident_table(&IS, &IC);
            self.skip_ws_and_comments();
            let mut name = first;
            if !self.s.eof() && IS[self.s.peek() as usize] {
                name = self.s.scan_ident_table(&IS, &IC);
                self.skip_ws_and_comments();
            }
            if self.s.eof() || self.s.peek() != b'=' {
                return;
            }
            let parent = self.stack.nearest_sym();
            self.result.symbols.push(sym("constant", name, start_line, start_line, parent));
            let mut depth = 0;
            while !self.s.eof() {
                if php_string_scanner(&mut self.s) {
                    continue;
                }
                match self.s.peek() {
                    b'(' | b'[' | b'{' => {
                        depth += 1;
                        self.s.pos += 1;
                    }
                    b')' | b']' | b'}' => {
                        if depth > 0 {
                            depth -= 1;
                        }
                        self.s.pos += 1;
                    }
                    b',' => {
                        self.s.pos += 1;
                        if depth == 0 {
                            continue 'outer;
                        }
                    }
                    b';' => {
                        self.s.pos += 1;
                        if depth == 0 {
                            return;
                        }
                    }
                    _ => self.s.next(),
                }
            }
            return;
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
            if c == b'#' {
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
