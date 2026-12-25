//! The Rust parser.
use crate::lexkit::{Scanner, Scope, ScopeStack, DEFAULT_IDENT_CONT as IC, DEFAULT_IDENT_START as IS};
use crate::types::RawSym;

pub struct RustImport {
    pub path: Vec<u8>,
    pub line: i64,
}

pub struct RustResult {
    pub symbols: Vec<RawSym>,
    pub imports: Vec<RustImport>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum K {
    Block,
    Mod,
    Impl,
    Trait,
    Function,
}

pub fn parse_rust(src: &[u8]) -> RustResult {
    let mut p = RustParser {
        s: Scanner::new(src),
        stack: ScopeStack::new(),
        result: RustResult { symbols: Vec::new(), imports: Vec::new() },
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

struct RustParser<'a> {
    s: Scanner<'a>,
    stack: ScopeStack<K>,
    result: RustResult,
    pending_scope: Option<Scope<K>>,
}

fn rust_string_scanner(s: &mut Scanner) -> bool {
    match s.peek() {
        b'"' => {
            s.scan_simple_string(b'"');
            true
        }
        b'\'' => {
            if s.peek_at(2) == b'\'' || s.peek_at(1) == b'\\' {
                s.scan_simple_string(b'\'');
            } else {
                s.pos += 1;
                if IS[s.peek() as usize] {
                    s.scan_ident_table(&IS, &IC);
                }
            }
            true
        }
        b'r' if s.peek_at(1) == b'"' || s.peek_at(1) == b'#' => {
            scan_rust_raw_string(s);
            true
        }
        b'b' if s.peek_at(1) == b'"' => {
            s.pos += 1;
            s.scan_simple_string(b'"');
            true
        }
        b'b' if s.peek_at(1) == b'\'' => {
            s.pos += 1;
            s.scan_simple_string(b'\'');
            true
        }
        b'b' if s.peek_at(1) == b'r' && (s.peek_at(2) == b'"' || s.peek_at(2) == b'#') => {
            s.pos += 1;
            scan_rust_raw_string(s);
            true
        }
        b'/' if s.peek_at(1) == b'/' => {
            s.skip_line_comment();
            true
        }
        b'/' if s.peek_at(1) == b'*' => {
            s.advance(2);
            s.skip_block_comment(b"*/");
            true
        }
        _ => false,
    }
}

fn scan_rust_raw_string(s: &mut Scanner) {
    s.pos += 1; // 'r'
    let mut hashes = 0;
    while !s.eof() && s.peek() == b'#' {
        hashes += 1;
        s.pos += 1;
    }
    if s.eof() || s.peek() != b'"' {
        return;
    }
    s.pos += 1;
    while !s.eof() {
        if s.peek() == b'"' {
            s.pos += 1;
            let mut count = 0;
            while count < hashes && !s.eof() && s.peek() == b'#' {
                count += 1;
                s.pos += 1;
            }
            if count == hashes {
                return;
            }
        } else {
            s.next();
        }
    }
}

/// Cfg-family macro names whose body is normal Rust code.
fn is_cfg_macro(w: &[u8]) -> bool {
    if w == b"cfg" || w == b"cfg_if" || w == b"cfg_attr" {
        return true;
    }
    w.len() > 4 && &w[..4] == b"cfg_"
}

impl<'a> RustParser<'a> {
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
            if c == b' ' || c == b'\t' || c == b'\r' || c == b'\n' {
                self.s.next();
            } else if c == b'/' && self.s.peek_at(1) == b'/' {
                self.s.skip_line_comment();
            } else if c == b'/' && self.s.peek_at(1) == b'*' {
                self.s.advance(2);
                self.s.skip_block_comment(b"*/");
            } else if c == b'"' {
                self.s.scan_simple_string(b'"');
            } else if c == b'\'' {
                if self.s.peek_at(2) == b'\'' || self.s.peek_at(1) == b'\\' {
                    self.s.scan_simple_string(b'\'');
                } else {
                    self.s.pos += 1;
                    if !self.s.eof() && IS[self.s.peek() as usize] {
                        self.s.scan_ident_table(&IS, &IC);
                    }
                }
            } else if c == b'r' && (self.s.peek_at(1) == b'"' || self.s.peek_at(1) == b'#') {
                scan_rust_raw_string(&mut self.s);
            } else if c == b'b'
                && (self.s.peek_at(1) == b'"'
                    || self.s.peek_at(1) == b'\''
                    || (self.s.peek_at(1) == b'r' && (self.s.peek_at(2) == b'"' || self.s.peek_at(2) == b'#')))
            {
                self.s.pos += 1;
                if self.s.peek() == b'r' {
                    scan_rust_raw_string(&mut self.s);
                } else {
                    let q = self.s.peek();
                    self.s.scan_simple_string(q);
                }
            } else if c == b'#' {
                self.handle_attribute();
            } else if c == b'{' {
                self.handle_open_brace();
            } else if c == b'}' {
                self.handle_close_brace();
            } else if c == b';' {
                self.s.pos += 1;
            } else if IS[c as usize] {
                let word = self.s.scan_ident_table(&IS, &IC);
                if is_cfg_macro(word) && self.try_cfg_macro_brace() {
                    continue;
                }
                self.handle_ident(word);
            } else {
                self.s.pos += 1;
            }
        }
    }

    fn current_kind(&self) -> K {
        match self.stack.top() {
            Some(t) => t.data,
            None => K::Mod,
        }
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
                if rust_string_scanner(&mut self.s) {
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

    fn handle_attribute(&mut self) {
        self.s.pos += 1; // #
        if !self.s.eof() && self.s.peek() == b'!' {
            self.s.pos += 1;
        }
        if !self.s.eof() && self.s.peek() == b'[' {
            self.s.skip_balanced(b'[', b']', Some(rust_string_scanner));
        }
    }

    fn try_cfg_macro_brace(&mut self) -> bool {
        let save = self.s.pos;
        let save_line = self.s.line;
        self.skip_ws_and_comments();
        if self.s.eof() || self.s.peek() != b'!' {
            self.s.pos = save;
            self.s.line = save_line;
            return false;
        }
        self.s.pos += 1;
        self.skip_ws_and_comments();
        if self.s.eof() || self.s.peek() != b'{' {
            self.s.pos = save;
            self.s.line = save_line;
            return false;
        }
        self.handle_open_brace();
        true
    }

    fn handle_ident(&mut self, word: &[u8]) {
        let kind = self.current_kind();
        match word {
            b"fn" => {
                if kind != K::Function {
                    self.parse_fn();
                }
            }
            b"struct" => {
                if kind != K::Function {
                    self.parse_struct();
                }
            }
            b"enum" => {
                if kind != K::Function {
                    self.parse_enum();
                }
            }
            b"trait" => {
                if kind != K::Function {
                    self.parse_trait();
                }
            }
            b"impl" => {
                if kind != K::Function {
                    self.parse_impl();
                }
            }
            b"mod" => {
                if kind != K::Function {
                    self.parse_mod();
                }
            }
            b"type" => {
                if kind != K::Function {
                    self.parse_type_alias();
                }
            }
            b"const" => {
                self.skip_ws_and_comments();
                if !self.s.eof() && IS[self.s.peek() as usize] {
                    let save = self.s.pos;
                    let save_line = self.s.line;
                    let w = self.s.scan_ident_table(&IS, &IC);
                    if w == b"fn" {
                        self.parse_fn();
                        return;
                    }
                    self.s.pos = save;
                    self.s.line = save_line;
                }
                if kind != K::Function {
                    self.parse_const_or_static("constant");
                }
            }
            b"static" => {
                if kind != K::Function {
                    self.parse_const_or_static("variable");
                }
            }
            b"use" => {
                if kind != K::Function {
                    self.parse_use();
                }
            }
            b"macro_rules" => {
                if kind != K::Function {
                    self.parse_macro_rules();
                }
            }
            b"pub" => self.skip_pub(),
            _ => {}
        }
    }

    fn parse_fn(&mut self) {
        let start_line = self.s.line;
        self.skip_ws_and_comments();
        if self.s.eof() || !IS[self.s.peek() as usize] {
            return;
        }
        let name = self.s.scan_ident_table(&IS, &IC);
        let parent = self.stack.nearest_sym();
        let sym = self.push_sym("function", name, start_line, 0, parent);
        while !self.s.eof() {
            self.skip_ws_and_comments();
            let c = self.s.peek();
            if c == b'{' {
                self.pending_scope = Some(Scope { data: K::Function, sym_idx: sym as i64, open_line: start_line });
                return;
            }
            if c == b';' {
                self.s.pos += 1;
                self.result.symbols[sym].end_line = self.s.line;
                return;
            }
            if c == b'(' {
                self.s.skip_balanced(b'(', b')', Some(rust_string_scanner));
                continue;
            }
            if c == b'<' {
                self.s.skip_angles();
                continue;
            }
            if c == b'[' {
                self.s.skip_balanced(b'[', b']', Some(rust_string_scanner));
                continue;
            }
            self.s.pos += 1;
        }
    }

    fn parse_struct(&mut self) {
        let start_line = self.s.line;
        self.skip_ws_and_comments();
        if self.s.eof() || !IS[self.s.peek() as usize] {
            return;
        }
        let name = self.s.scan_ident_table(&IS, &IC);
        let parent = self.stack.nearest_sym();
        let sym = self.push_sym("struct", name, start_line, 0, parent);
        while !self.s.eof() {
            self.skip_ws_and_comments();
            let c = self.s.peek();
            if c == b'{' {
                self.s.skip_balanced(b'{', b'}', Some(rust_string_scanner));
                self.result.symbols[sym].end_line = self.s.line;
                return;
            }
            if c == b'(' {
                self.s.skip_balanced(b'(', b')', Some(rust_string_scanner));
                continue;
            }
            if c == b';' {
                self.s.pos += 1;
                self.result.symbols[sym].end_line = self.s.line;
                return;
            }
            if c == b'<' {
                self.s.skip_angles();
                continue;
            }
            self.s.pos += 1;
        }
    }

    fn parse_enum(&mut self) {
        let start_line = self.s.line;
        self.skip_ws_and_comments();
        if self.s.eof() || !IS[self.s.peek() as usize] {
            return;
        }
        let name = self.s.scan_ident_table(&IS, &IC);
        let parent = self.stack.nearest_sym();
        let sym = self.push_sym("type", name, start_line, 0, parent);
        while !self.s.eof() {
            self.skip_ws_and_comments();
            let c = self.s.peek();
            if c == b'{' {
                self.s.skip_balanced(b'{', b'}', Some(rust_string_scanner));
                self.result.symbols[sym].end_line = self.s.line;
                return;
            }
            if c == b';' {
                self.s.pos += 1;
                self.result.symbols[sym].end_line = self.s.line;
                return;
            }
            if c == b'<' {
                self.s.skip_angles();
                continue;
            }
            self.s.pos += 1;
        }
    }

    fn parse_trait(&mut self) {
        let start_line = self.s.line;
        self.skip_ws_and_comments();
        if self.s.eof() || !IS[self.s.peek() as usize] {
            return;
        }
        let name = self.s.scan_ident_table(&IS, &IC);
        let parent = self.stack.nearest_sym();
        let sym = self.push_sym("interface", name, start_line, 0, parent);
        self.pending_scope = Some(Scope { data: K::Trait, sym_idx: sym as i64, open_line: start_line });
        while !self.s.eof() {
            self.skip_ws_and_comments();
            let c = self.s.peek();
            if c == b'{' {
                return;
            }
            if c == b'<' {
                self.s.skip_angles();
                continue;
            }
            self.s.pos += 1;
        }
    }

    fn parse_impl(&mut self) {
        let start_line = self.s.line;
        self.skip_ws_and_comments();
        if !self.s.eof() && self.s.peek() == b'<' {
            self.s.skip_angles();
            self.skip_ws_and_comments();
        }
        let mut last_name: &[u8] = &[];
        while !self.s.eof() {
            self.skip_ws_and_comments();
            let c = self.s.peek();
            if c == b'{' || c == b';' {
                break;
            }
            if c == b'<' {
                self.s.skip_angles();
                continue;
            }
            if IS[c as usize] {
                let w = self.s.scan_ident_table(&IS, &IC);
                if w == b"for" {
                    self.skip_ws_and_comments();
                    if !self.s.eof() && IS[self.s.peek() as usize] {
                        last_name = self.s.scan_ident_table(&IS, &IC);
                    }
                    continue;
                }
                last_name = w;
                continue;
            }
            if c == b':' && self.s.peek_at(1) == b':' {
                self.s.advance(2);
                continue;
            }
            self.s.pos += 1;
        }
        let mut sym: i64 = -1;
        if !last_name.is_empty() {
            let parent = self.stack.nearest_sym();
            sym = self.push_sym("impl", last_name, start_line, 0, parent) as i64;
        }
        if !self.s.eof() && self.s.peek() == b'{' {
            self.pending_scope = Some(Scope { data: K::Impl, sym_idx: sym, open_line: start_line });
        } else if !self.s.eof() && self.s.peek() == b';' {
            self.s.pos += 1;
            if sym >= 0 {
                self.result.symbols[sym as usize].end_line = self.s.line;
            }
        }
    }

    fn parse_mod(&mut self) {
        let start_line = self.s.line;
        self.skip_ws_and_comments();
        if self.s.eof() || !IS[self.s.peek() as usize] {
            return;
        }
        let name = self.s.scan_ident_table(&IS, &IC);
        let parent = self.stack.nearest_sym();
        self.skip_ws_and_comments();
        if !self.s.eof() && self.s.peek() == b';' {
            self.s.pos += 1;
            let l = self.s.line;
            self.push_sym("class", name, start_line, l, parent);
            let mut path = b"mod:".to_vec();
            path.extend_from_slice(name);
            self.result.imports.push(RustImport { path, line: start_line });
            return;
        }
        let sym = self.push_sym("class", name, start_line, 0, parent);
        self.pending_scope = Some(Scope { data: K::Mod, sym_idx: sym as i64, open_line: start_line });
    }

    fn parse_type_alias(&mut self) {
        let start_line = self.s.line;
        self.skip_ws_and_comments();
        if self.s.eof() || !IS[self.s.peek() as usize] {
            return;
        }
        let name = self.s.scan_ident_table(&IS, &IC);
        self.skip_to_semicolon();
        let parent = self.stack.nearest_sym();
        let l = self.s.line;
        self.push_sym("type", name, start_line, l, parent);
    }

    fn parse_const_or_static(&mut self, kind: &'static str) {
        let start_line = self.s.line;
        self.skip_ws_and_comments();
        if self.s.eof() || !IS[self.s.peek() as usize] {
            return;
        }
        let name = self.s.scan_ident_table(&IS, &IC);
        self.skip_to_semicolon();
        let parent = self.stack.nearest_sym();
        let l = self.s.line;
        self.push_sym(kind, name, start_line, l, parent);
    }

    fn parse_use(&mut self) {
        let start_line = self.s.line;
        self.skip_ws_and_comments();
        let start = self.s.pos;
        while !self.s.eof() {
            let c = self.s.peek();
            if c == b';' {
                self.s.pos += 1;
                break;
            }
            if c == b'{' {
                break;
            }
            if c == b'\n' {
                self.s.next();
                continue;
            }
            self.s.pos += 1;
        }
        let mut path = &self.s.src[start..self.s.pos];
        while let Some(&l) = path.last() {
            if l == b';' || l == b' ' || l == b'\n' || l == b'\r' || l == b'\t' {
                path = &path[..path.len() - 1];
            } else {
                break;
            }
        }
        if !self.s.eof() && self.s.peek() == b'{' {
            self.s.skip_balanced(b'{', b'}', Some(rust_string_scanner));
            self.skip_ws_and_comments();
            if !self.s.eof() && self.s.peek() == b';' {
                self.s.pos += 1;
            }
        }
        if !path.is_empty() {
            self.result.imports.push(RustImport { path: path.to_vec(), line: start_line });
        }
    }

    fn parse_macro_rules(&mut self) {
        self.skip_ws_and_comments();
        if self.s.eof() || self.s.peek() != b'!' {
            return;
        }
        self.s.pos += 1;
        let start_line = self.s.line;
        self.skip_ws_and_comments();
        if self.s.eof() || !IS[self.s.peek() as usize] {
            return;
        }
        let name = self.s.scan_ident_table(&IS, &IC);
        self.skip_ws_and_comments();
        let parent = self.stack.nearest_sym();
        let sym = self.push_sym("macro", name, start_line, 0, parent);
        if !self.s.eof() {
            match self.s.peek() {
                b'{' => self.s.skip_balanced(b'{', b'}', Some(rust_string_scanner)),
                b'(' => {
                    self.s.skip_balanced(b'(', b')', Some(rust_string_scanner));
                    self.skip_ws_and_comments();
                    if !self.s.eof() && self.s.peek() == b';' {
                        self.s.pos += 1;
                    }
                }
                b'[' => {
                    self.s.skip_balanced(b'[', b']', Some(rust_string_scanner));
                    self.skip_ws_and_comments();
                    if !self.s.eof() && self.s.peek() == b';' {
                        self.s.pos += 1;
                    }
                }
                _ => {}
            }
        }
        self.result.symbols[sym].end_line = self.s.line;
    }

    fn skip_pub(&mut self) {
        self.skip_ws_and_comments();
        if !self.s.eof() && self.s.peek() == b'(' {
            self.s.skip_balanced(b'(', b')', Some(rust_string_scanner));
        }
    }

    fn skip_to_semicolon(&mut self) {
        let mut depth = 0i64;
        while !self.s.eof() {
            if rust_string_scanner(&mut self.s) {
                continue;
            }
            let c = self.s.peek();
            if c == b'(' || c == b'[' || c == b'{' {
                depth += 1;
                self.s.pos += 1;
            } else if c == b')' || c == b']' || c == b'}' {
                if depth > 0 {
                    depth -= 1;
                }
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

    fn skip_ws_and_comments(&mut self) {
        self.s.skip_ws_and_cslash_comments();
    }
}
