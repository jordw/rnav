//! The Swift parser.
use crate::lexkit::{Scanner, Scope, ScopeStack, DEFAULT_IDENT_CONT as IC, DEFAULT_IDENT_START as IS};
use crate::types::RawSym;

pub struct SwiftImport {
    pub path: Vec<u8>,
    pub line: i64,
}

pub struct SwiftResult {
    pub symbols: Vec<RawSym>,
    pub imports: Vec<SwiftImport>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Block,
    TypeDecl,
    Function,
    Enum,
}

fn sym(typ: &'static str, name: &[u8], start: i64, end: i64, parent: i64) -> RawSym {
    RawSym { typ, name: name.to_vec(), start_line: start, end_line: end, parent, receiver: Vec::new() }
}

pub fn parse_swift(src: &[u8]) -> SwiftResult {
    let mut p = SwiftParser {
        s: Scanner::new(src),
        stack: ScopeStack::new(),
        result: SwiftResult { symbols: Vec::new(), imports: Vec::new() },
        pending_scope: None,
        member_start: true,
    };
    p.run();
    while let Some(e) = p.stack.pop() {
        if e.sym_idx >= 0 && p.result.symbols[e.sym_idx as usize].end_line == 0 {
            p.result.symbols[e.sym_idx as usize].end_line = p.s.line;
        }
    }
    p.result
}

struct SwiftParser<'a> {
    s: Scanner<'a>,
    stack: ScopeStack<Kind>,
    result: SwiftResult,
    pending_scope: Option<Scope<Kind>>,
    member_start: bool,
}

fn swift_string_scanner(s: &mut Scanner) -> bool {
    match s.peek() {
        b'"' => {
            if s.peek_at(1) == b'"' && s.peek_at(2) == b'"' {
                scan_multiline_string(s);
            } else {
                s.scan_simple_string(b'"');
            }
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
        _ => {}
    }
    false
}

fn scan_multiline_string(s: &mut Scanner) {
    s.advance(3);
    while !s.eof() {
        if s.peek() == b'"' && s.peek_at(1) == b'"' && s.peek_at(2) == b'"' {
            s.advance(3);
            return;
        }
        if s.peek() == b'\\' && s.pos + 1 < s.src.len() {
            s.advance(2);
            continue;
        }
        s.next();
    }
}

impl<'a> SwiftParser<'a> {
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
                b'/' if self.s.peek_at(1) == b'*' => {
                    self.s.advance(2);
                    self.s.skip_block_comment(b"*/");
                }
                b'"' => {
                    if self.s.peek_at(1) == b'"' && self.s.peek_at(2) == b'"' {
                        scan_multiline_string(&mut self.s);
                    } else {
                        self.s.scan_simple_string(b'"');
                    }
                    self.member_start = false;
                }
                b'{' => self.handle_open_brace(),
                b'}' => self.handle_close_brace(),
                b';' => {
                    self.s.pos += 1;
                    self.member_start = true;
                }
                b'<' => self.s.skip_angles(),
                b'@' => self.handle_annotation(),
                b'#' => self.s.skip_line_comment(),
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
                if swift_string_scanner(&mut self.s) {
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

    fn handle_annotation(&mut self) {
        self.s.pos += 1;
        if self.s.eof() || !IS[self.s.peek() as usize] {
            return;
        }
        self.s.scan_ident_table(&IS, &IC);
        self.skip_ws_and_comments();
        if !self.s.eof() && self.s.peek() == b'(' {
            self.s.skip_balanced(b'(', b')', Some(swift_string_scanner));
        }
    }

    fn handle_ident(&mut self, word: &[u8]) {
        match word {
            b"import" => {
                self.parse_import();
                return;
            }
            b"class" | b"struct" | b"enum" | b"protocol" => {
                if !self.in_function() {
                    self.parse_type_decl(word, "class");
                    return;
                }
            }
            b"extension" => {
                if !self.in_function() {
                    self.parse_type_decl(b"extension", "impl");
                    return;
                }
            }
            b"func" => {
                if !self.in_function() {
                    self.parse_func();
                    return;
                }
            }
            b"init" => {
                if !self.in_function() {
                    self.parse_init_or_deinit(b"init");
                    return;
                }
            }
            b"deinit" => {
                if !self.in_function() {
                    self.parse_deinit();
                    return;
                }
            }
            b"subscript" => {
                if !self.in_function() {
                    self.parse_subscript();
                    return;
                }
            }
            b"public" | b"private" | b"fileprivate" | b"internal" | b"open" | b"final" | b"static" | b"override"
            | b"mutating" | b"nonmutating" | b"lazy" | b"weak" | b"unowned" | b"dynamic" | b"required"
            | b"convenience" | b"indirect" | b"nonisolated" | b"isolated" => return,
            b"var" | b"let" => {
                if !self.in_function() && self.current_kind() == Kind::TypeDecl {
                    self.parse_property_name();
                    return;
                }
                self.member_start = false;
                return;
            }
            // A failed guard falls through to `_`.
            b"case" if self.current_kind() == Kind::Enum && !self.in_function() => {
                self.parse_enum_cases();
                return;
            }
            _ => {}
        }
        self.member_start = false;
    }

    fn parse_property_name(&mut self) {
        let parent = self.stack.nearest_sym();
        'outer: loop {
            self.skip_ws_and_comments();
            if self.s.eof() {
                return;
            }
            let c = self.s.peek();
            if c == b'(' {
                self.s.pos += 1;
                let mut depth = 1;
                while !self.s.eof() && depth > 0 {
                    let c = self.s.peek();
                    match c {
                        b'(' => {
                            depth += 1;
                            self.s.pos += 1;
                        }
                        b')' => {
                            depth -= 1;
                            self.s.pos += 1;
                        }
                        _ if IS[c as usize] => {
                            let start_line = self.s.line;
                            let name = self.s.scan_ident_table(&IS, &IC);
                            self.result.symbols.push(sym("field", name, start_line, start_line, parent));
                        }
                        _ => self.s.next(),
                    }
                }
                self.member_start = false;
                return;
            }
            if !IS[c as usize] {
                self.member_start = false;
                return;
            }
            let start_line = self.s.line;
            let name = self.s.scan_ident_table(&IS, &IC);
            self.result.symbols.push(sym("field", name, start_line, start_line, parent));
            let mut depth = 0;
            while !self.s.eof() {
                match self.s.peek() {
                    b'(' | b'[' | b'<' => {
                        depth += 1;
                        self.s.pos += 1;
                    }
                    b')' | b']' | b'>' => {
                        if depth > 0 {
                            depth -= 1;
                        }
                        self.s.pos += 1;
                    }
                    b',' => {
                        if depth == 0 {
                            self.s.pos += 1;
                            continue 'outer;
                        }
                        self.s.pos += 1;
                    }
                    b'=' | b':' | b'{' | b'\n' | b';' | b'}' => {
                        if depth == 0 {
                            self.member_start = false;
                            return;
                        }
                        self.s.next();
                    }
                    _ => self.s.next(),
                }
            }
            return;
        }
    }

    fn parse_enum_cases(&mut self) {
        let parent = self.stack.nearest_sym();
        'outer: loop {
            self.skip_ws_and_comments();
            if self.s.eof() {
                return;
            }
            let c = self.s.peek();
            if !IS[c as usize] {
                return;
            }
            let start_line = self.s.line;
            let name = self.s.scan_ident_table(&IS, &IC);
            self.result.symbols.push(sym("constant", name, start_line, start_line, parent));
            let mut depth = 0;
            while !self.s.eof() {
                match self.s.peek() {
                    b'(' | b'[' => {
                        depth += 1;
                        self.s.pos += 1;
                    }
                    b')' | b']' => {
                        if depth > 0 {
                            depth -= 1;
                        }
                        self.s.pos += 1;
                    }
                    b',' => {
                        if depth == 0 {
                            self.s.pos += 1;
                            continue 'outer;
                        }
                        self.s.pos += 1;
                    }
                    b'\n' | b';' | b'}' => {
                        if depth == 0 {
                            return;
                        }
                        self.s.next();
                    }
                    _ => self.s.next(),
                }
            }
            return;
        }
    }

    fn parse_import(&mut self) {
        let start_line = self.s.line;
        self.skip_ws_and_comments();
        if !self.s.eof() && IS[self.s.peek() as usize] {
            let save = self.s.pos;
            let w = self.s.scan_ident_table(&IS, &IC);
            match w {
                b"class" | b"struct" | b"enum" | b"protocol" | b"func" | b"var" | b"typealias" => {
                    self.skip_ws_and_comments()
                }
                _ => self.s.pos = save,
            }
        }
        let start = self.s.pos;
        while !self.s.eof() {
            if IS[self.s.peek() as usize] {
                self.s.scan_ident_table(&IS, &IC);
            } else if self.s.peek() == b'.' {
                self.s.pos += 1;
            } else {
                break;
            }
        }
        let path = &self.s.src[start..self.s.pos];
        if !path.is_empty() {
            self.result.imports.push(SwiftImport { path: path.to_vec(), line: start_line });
        }
        while !self.s.eof() && self.s.peek() != b'\n' {
            self.s.pos += 1;
        }
        self.member_start = true;
    }

    fn parse_type_decl(&mut self, keyword: &[u8], sym_type: &'static str) {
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
            if c == b'<' {
                self.s.skip_angles();
                continue;
            }
            if c == b';' {
                self.s.pos += 1;
                return;
            }
            self.s.pos += 1;
        }
        let parent = self.stack.nearest_sym();
        let idx = self.result.symbols.len() as i64;
        self.result.symbols.push(sym(sym_type, name, start_line, 0, parent));
        let scope_kind = if keyword == b"enum" { Kind::Enum } else { Kind::TypeDecl };
        self.pending_scope = Some(Scope { data: scope_kind, sym_idx: idx, open_line: start_line });
    }

    fn parse_func(&mut self) {
        let start_line = self.s.line;
        self.skip_ws_and_comments();
        if self.s.eof() || !IS[self.s.peek() as usize] {
            self.skip_to_func_body_or_end(-1);
            return;
        }
        let name = self.s.scan_ident_table(&IS, &IC);
        let idx = self.record_func(name, "function", start_line);
        self.skip_to_func_body_or_end(idx);
    }

    fn parse_init_or_deinit(&mut self, keyword: &[u8]) {
        let start_line = self.s.line;
        if !self.s.eof() && (self.s.peek() == b'?' || self.s.peek() == b'!') {
            self.s.pos += 1;
        }
        let idx = self.record_func(keyword, "method", start_line);
        self.skip_to_func_body_or_end(idx);
    }

    fn parse_deinit(&mut self) {
        let start_line = self.s.line;
        let idx = self.record_func(b"deinit", "method", start_line);
        self.skip_to_func_body_or_end(idx);
    }

    fn parse_subscript(&mut self) {
        let start_line = self.s.line;
        let idx = self.record_func(b"subscript", "function", start_line);
        self.skip_to_func_body_or_end(idx);
    }

    fn record_func(&mut self, name: &[u8], sym_type: &'static str, start_line: i64) -> i64 {
        let parent = self.stack.nearest_sym();
        let idx = self.result.symbols.len() as i64;
        self.result.symbols.push(sym(sym_type, name, start_line, 0, parent));
        idx
    }

    fn skip_to_func_body_or_end(&mut self, idx: i64) {
        let mut past_params = false;
        while !self.s.eof() {
            self.skip_hspace_and_comments();
            if self.s.eof() {
                return;
            }
            let c = self.s.peek();
            match c {
                b'{' => {
                    self.pending_scope = Some(Scope { data: Kind::Function, sym_idx: idx, open_line: self.s.line });
                    self.handle_open_brace();
                    return;
                }
                b'(' => {
                    self.s.skip_balanced(b'(', b')', Some(swift_string_scanner));
                    past_params = true;
                }
                b'<' => self.s.skip_angles(),
                b'-' if self.s.peek_at(1) == b'>' => self.s.advance(2),
                b';' => {
                    if idx >= 0 {
                        self.result.symbols[idx as usize].end_line = self.s.line;
                    }
                    self.s.pos += 1;
                    self.member_start = true;
                    return;
                }
                b'\n' => {
                    if past_params {
                        let end_line = self.s.line;
                        let (save_pos, save_line) = (self.s.pos, self.s.line);
                        self.s.next();
                        self.skip_ws_and_comments();
                        if !self.s.eof() && self.s.peek() == b'{' {
                            continue;
                        }
                        self.s.pos = save_pos;
                        self.s.line = save_line;
                        if idx >= 0 {
                            self.result.symbols[idx as usize].end_line = end_line;
                        }
                        self.s.next();
                        self.member_start = true;
                        return;
                    }
                    self.s.next();
                    self.member_start = true;
                }
                b'}' => {
                    if idx >= 0 {
                        self.result.symbols[idx as usize].end_line = self.s.line;
                    }
                    return;
                }
                _ if IS[c as usize] => {
                    self.s.scan_ident_table(&IS, &IC);
                }
                _ => self.s.pos += 1,
            }
        }
    }

    fn skip_hspace_and_comments(&mut self) {
        while !self.s.eof() {
            match self.s.peek() {
                b' ' | b'\t' | b'\r' => self.s.pos += 1,
                b'/' if self.s.peek_at(1) == b'/' => self.s.skip_line_comment(),
                b'/' if self.s.peek_at(1) == b'*' => {
                    self.s.advance(2);
                    self.s.skip_block_comment(b"*/");
                }
                _ => return,
            }
        }
    }

    fn skip_ws_and_comments(&mut self) {
        self.s.skip_ws_and_cslash_comments()
    }
}
