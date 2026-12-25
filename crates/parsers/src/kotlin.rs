//! The Kotlin parser.
use crate::lexkit::{Scanner, Scope, ScopeStack, DEFAULT_IDENT_CONT as IC, DEFAULT_IDENT_START as IS};
use crate::types::RawSym;

pub struct KotlinImport {
    pub path: Vec<u8>,
    pub line: i64,
}

pub struct KotlinResult {
    pub symbols: Vec<RawSym>,
    pub imports: Vec<KotlinImport>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Block,
    Class,
    Function,
}

struct KotlinParser<'a> {
    s: Scanner<'a>,
    stack: ScopeStack<Kind>,
    result: KotlinResult,
    pending_scope: Option<Scope<Kind>>,
    member_start: bool,
}

fn ksym(typ: &'static str, name: &[u8], start: i64, end: i64, parent: i64) -> RawSym {
    RawSym { typ, name: name.to_vec(), start_line: start, end_line: end, parent, receiver: Vec::new() }
}

pub fn parse_kotlin(src: &[u8]) -> KotlinResult {
    let mut p = KotlinParser {
        s: Scanner::new(src),
        stack: ScopeStack::new(),
        result: KotlinResult { symbols: Vec::new(), imports: Vec::new() },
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

/// An interpolated string scan with Kotlin's `"` and `${…}`, iterative with an
/// explicit brace-depth stack so arbitrarily deep nesting uses O(1) call stack.
fn scan_kotlin_string(s: &mut Scanner) {
    if s.pos >= s.src.len() || s.src[s.pos] != b'"' {
        return;
    }
    s.pos += 1;
    let mut depths: Vec<usize> = Vec::new();
    let mut in_str = true;
    while s.pos < s.src.len() {
        if in_str {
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
            if c == b'"' {
                s.pos += 1;
                if depths.is_empty() {
                    return;
                }
                in_str = false;
                continue;
            }
            if s.starts_with(b"${") {
                s.advance(2);
                depths.push(1);
                in_str = false;
                continue;
            }
            s.pos += 1;
        } else {
            let c = s.peek();
            match c {
                b'"' => {
                    if s.peek_at(1) == b'"' && s.peek_at(2) == b'"' {
                        scan_kotlin_raw_string(s);
                    } else {
                        s.pos += 1;
                        in_str = true;
                    }
                }
                b'\'' => s.scan_simple_string(b'\''),
                b'/' if s.peek_at(1) == b'/' => s.skip_line_comment(),
                b'/' if s.peek_at(1) == b'*' => {
                    s.advance(2);
                    s.skip_block_comment(b"*/");
                }
                b'{' => {
                    *depths.last_mut().unwrap() += 1;
                    s.pos += 1;
                }
                b'}' => {
                    let d = depths.last_mut().unwrap();
                    *d -= 1;
                    s.pos += 1;
                    if *d == 0 {
                        depths.pop();
                        in_str = true;
                    }
                }
                b'\n' => s.next(),
                _ => s.pos += 1,
            }
        }
    }
}

fn kotlin_string_scanner(s: &mut Scanner) -> bool {
    match s.peek() {
        b'"' => {
            if s.peek_at(1) == b'"' && s.peek_at(2) == b'"' {
                scan_kotlin_raw_string(s);
            } else {
                scan_kotlin_string(s);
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

fn scan_kotlin_raw_string(s: &mut Scanner) {
    s.advance(3);
    while !s.eof() {
        if s.peek() == b'"' && s.peek_at(1) == b'"' && s.peek_at(2) == b'"' {
            s.advance(3);
            return;
        }
        s.next();
    }
}

impl<'a> KotlinParser<'a> {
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
                        scan_kotlin_raw_string(&mut self.s);
                    } else {
                        scan_kotlin_string(&mut self.s);
                    }
                    self.member_start = false;
                }
                b'\'' => {
                    self.s.scan_simple_string(b'\'');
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
                if kotlin_string_scanner(&mut self.s) {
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
            self.s.skip_balanced(b'(', b')', Some(kotlin_string_scanner));
        }
    }

    fn handle_ident(&mut self, word: &[u8]) {
        match word {
            b"package" => {
                self.parse_package();
                return;
            }
            b"import" => {
                self.parse_import();
                return;
            }
            b"class" | b"object" => {
                if !self.in_function() {
                    self.parse_type_decl("class");
                    return;
                }
            }
            b"interface" => {
                if !self.in_function() {
                    self.parse_type_decl("interface");
                    return;
                }
            }
            b"enum" => {
                if !self.in_function() {
                    self.skip_ws_and_comments();
                    if !self.s.eof() && IS[self.s.peek() as usize] {
                        let save = self.s.pos;
                        let w = self.s.scan_ident_table(&IS, &IC);
                        if w != b"class" {
                            self.s.pos = save;
                        }
                    }
                    self.parse_type_decl("class");
                    return;
                }
            }
            b"data" | b"sealed" => {
                if !self.in_function() {
                    self.skip_ws_and_comments();
                    if !self.s.eof() && IS[self.s.peek() as usize] {
                        self.s.scan_ident_table(&IS, &IC);
                    }
                    self.parse_type_decl("class");
                    return;
                }
            }
            b"typealias" => {
                if !self.in_function() {
                    self.parse_typealias();
                    return;
                }
            }
            b"fun" => {
                if !self.in_function() {
                    self.parse_fun();
                    return;
                }
            }
            b"companion" => {
                if !self.in_function() {
                    self.skip_ws_and_comments();
                    if !self.s.eof() && IS[self.s.peek() as usize] {
                        let kw = self.s.scan_ident_table(&IS, &IC);
                        if kw == b"object" {
                            self.parse_companion_object();
                            return;
                        }
                    }
                }
            }
            b"public" | b"private" | b"protected" | b"internal" | b"open" | b"abstract" | b"override" | b"suspend"
            | b"inline" | b"infix" | b"operator" | b"tailrec" | b"external" | b"final" | b"const" | b"lateinit"
            | b"vararg" => return,
            b"val" | b"var" if !self.in_function() && self.current_kind() == Kind::Block => {
                self.parse_top_level_property();
                return;
            }
            _ => {}
        }
        self.member_start = false;
    }

    fn parse_package(&mut self) {
        while !self.s.eof() && self.s.peek() != b'\n' && self.s.peek() != b';' {
            self.s.pos += 1;
        }
        self.member_start = true;
    }

    fn skip_hspace(&mut self) {
        while !self.s.eof() && (self.s.peek() == b' ' || self.s.peek() == b'\t') {
            self.s.pos += 1;
        }
    }

    fn parse_import(&mut self) {
        let start_line = self.s.line;
        self.skip_hspace();
        let start = self.s.pos;
        while !self.s.eof() {
            let c = self.s.peek();
            if IS[c as usize] {
                self.s.scan_ident_table(&IS, &IC);
            } else if c == b'.' || c == b'*' {
                self.s.pos += 1;
            } else {
                break;
            }
        }
        let path = &self.s.src[start..self.s.pos];
        self.skip_hspace();
        if !self.s.eof() && IS[self.s.peek() as usize] {
            let save = self.s.pos;
            let kw = self.s.scan_ident_table(&IS, &IC);
            if kw == b"as" {
                self.skip_hspace();
                if !self.s.eof() && IS[self.s.peek() as usize] {
                    self.s.scan_ident_table(&IS, &IC);
                }
            } else {
                self.s.pos = save;
            }
        }
        if !path.is_empty() {
            self.result.imports.push(KotlinImport { path: path.to_vec(), line: start_line });
        }
        while !self.s.eof() && self.s.peek() != b'\n' && self.s.peek() != b';' {
            self.s.pos += 1;
        }
        self.member_start = true;
    }

    fn parse_type_decl(&mut self, kind: &'static str) {
        let start_line = self.s.line;
        self.skip_ws_and_comments();
        if self.s.eof() || !IS[self.s.peek() as usize] {
            return;
        }
        let name = self.s.scan_ident_table(&IS, &IC);
        let mut sym_idx: i64 = -1;
        let mut emit_class = |p: &mut Self| -> i64 {
            if sym_idx >= 0 {
                return sym_idx;
            }
            let parent = p.stack.nearest_sym();
            let idx = p.result.symbols.len() as i64;
            p.result.symbols.push(ksym(kind, name, start_line, start_line, parent));
            sym_idx = idx;
            idx
        };
        let mut saw_paren = false;
        while !self.s.eof() {
            let c = self.s.peek();
            match c {
                b'{' => {
                    let sym = emit_class(self);
                    self.pending_scope = Some(Scope { data: Kind::Class, sym_idx: sym, open_line: start_line });
                    return;
                }
                b'}' => {
                    emit_class(self);
                    return;
                }
                b';' => {
                    emit_class(self);
                    self.s.pos += 1;
                    return;
                }
                b'\n' => {
                    if saw_paren {
                        self.s.next();
                        self.skip_hspace();
                        let nc = self.s.peek();
                        if nc == b'{' || nc == b':' {
                            continue;
                        }
                        emit_class(self);
                        self.member_start = true;
                        return;
                    }
                    self.s.next();
                }
                b'<' => self.s.skip_angles(),
                b'(' => {
                    let parent = emit_class(self);
                    saw_paren = true;
                    self.parse_primary_ctor_params(parent);
                }
                b' ' | b'\t' | b'\r' => self.s.pos += 1,
                b'/' if self.s.peek_at(1) == b'/' => self.s.skip_line_comment(),
                b'/' if self.s.peek_at(1) == b'*' => {
                    self.s.advance(2);
                    self.s.skip_block_comment(b"*/");
                }
                _ => self.s.pos += 1,
            }
        }
        emit_class(self);
    }

    fn parse_primary_ctor_params(&mut self, parent: i64) {
        if self.s.eof() || self.s.peek() != b'(' {
            return;
        }
        self.s.pos += 1;
        let mut depth = 1;
        let mut expect_keyword = true;
        let mut want_name = false;
        let mut name_emitted = true;
        while !self.s.eof() && depth > 0 {
            if kotlin_string_scanner(&mut self.s) {
                continue;
            }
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
                b'<' if depth == 1 => self.s.skip_angles(),
                b',' if depth == 1 => {
                    expect_keyword = true;
                    want_name = false;
                    name_emitted = true;
                    self.s.pos += 1;
                }
                b'/' if self.s.peek_at(1) == b'/' => self.s.skip_line_comment(),
                b'/' if self.s.peek_at(1) == b'*' => {
                    self.s.advance(2);
                    self.s.skip_block_comment(b"*/");
                }
                b'@' => {
                    self.s.pos += 1;
                    if !self.s.eof() && IS[self.s.peek() as usize] {
                        self.s.scan_ident_table(&IS, &IC);
                    }
                    if !self.s.eof() && self.s.peek() == b'(' {
                        self.s.skip_balanced(b'(', b')', Some(kotlin_string_scanner));
                    }
                }
                _ if IS[c as usize] => {
                    let start_line = self.s.line;
                    let word = self.s.scan_ident_table(&IS, &IC);
                    if depth != 1 {
                        continue;
                    }
                    if expect_keyword {
                        match word {
                            b"val" | b"var" => {
                                want_name = true;
                                name_emitted = false;
                                expect_keyword = false;
                                continue;
                            }
                            b"vararg" | b"crossinline" | b"noinline" | b"private" | b"protected" | b"internal"
                            | b"public" | b"out" | b"in" => continue,
                            _ => {}
                        }
                        expect_keyword = false;
                        continue;
                    }
                    if want_name && !name_emitted {
                        self.result.symbols.push(ksym("field", word, start_line, start_line, parent));
                        name_emitted = true;
                        want_name = false;
                    }
                }
                _ => self.s.pos += 1,
            }
        }
    }

    fn parse_companion_object(&mut self) {
        let start_line = self.s.line;
        self.skip_ws_and_comments();
        let mut name: &[u8] = b"Companion";
        if !self.s.eof() && IS[self.s.peek() as usize] {
            let save = self.s.pos;
            let w = self.s.scan_ident_table(&IS, &IC);
            match w {
                b"class" | b"interface" | b"object" | b"fun" | b"val" | b"var" | b"override" | b"public"
                | b"private" | b"protected" | b"internal" => self.s.pos = save,
                _ => name = w,
            }
        }
        while !self.s.eof() {
            self.skip_ws_and_comments();
            let c = self.s.peek();
            if c == b'{' {
                break;
            }
            if c == b':' {
                self.s.pos += 1;
                continue;
            }
            self.s.pos += 1;
        }
        let parent = self.stack.nearest_sym();
        let sym = self.result.symbols.len() as i64;
        self.result.symbols.push(ksym("class", name, start_line, 0, parent));
        self.pending_scope = Some(Scope { data: Kind::Class, sym_idx: sym, open_line: start_line });
    }

    fn parse_fun(&mut self) {
        let start_line = self.s.line;
        self.skip_ws_and_comments();
        if self.s.eof() {
            return;
        }
        if self.s.peek() == b'<' {
            self.s.skip_angles();
            self.skip_ws_and_comments();
        }
        if self.s.eof() || !IS[self.s.peek() as usize] {
            return;
        }
        let mut name = self.s.scan_ident_table(&IS, &IC);
        self.skip_ws_and_comments();
        while !self.s.eof() && self.s.peek() == b'.' {
            self.s.pos += 1;
            self.skip_ws_and_comments();
            if self.s.eof() || !IS[self.s.peek() as usize] {
                break;
            }
            name = self.s.scan_ident_table(&IS, &IC);
            self.skip_ws_and_comments();
        }
        let mut saw_params = false;
        while !self.s.eof() {
            self.skip_ws_and_comments();
            let c = self.s.peek();
            match c {
                b'{' => {
                    let sym = self.record_function(name, start_line);
                    self.pending_scope = Some(Scope { data: Kind::Function, sym_idx: sym, open_line: start_line });
                    self.handle_open_brace();
                    return;
                }
                b'(' => {
                    saw_params = true;
                    self.s.skip_balanced(b'(', b')', Some(kotlin_string_scanner));
                }
                b'<' => self.s.skip_angles(),
                b'=' => {
                    let sym = self.record_function(name, start_line);
                    self.result.symbols[sym as usize].end_line = self.s.line;
                    self.member_start = true;
                    return;
                }
                b';' => {
                    self.record_function(name, start_line);
                    self.s.pos += 1;
                    self.member_start = true;
                    return;
                }
                b'}' => {
                    if saw_params {
                        self.record_function(name, start_line);
                    }
                    self.member_start = true;
                    return;
                }
                b':' => self.s.pos += 1,
                _ if IS[c as usize] => {
                    let w = self.s.scan_ident_table(&IS, &IC);
                    if saw_params {
                        match w {
                            b"fun" | b"class" | b"interface" | b"object" | b"enum" | b"val" | b"var" | b"companion"
                            | b"override" | b"data" | b"sealed" | b"abstract" | b"open" | b"public" | b"private"
                            | b"protected" | b"internal" | b"suspend" | b"inline" => {
                                self.s.pos -= w.len();
                                self.record_function(name, start_line);
                                self.member_start = true;
                                return;
                            }
                            _ => {}
                        }
                    }
                }
                _ => self.s.pos += 1,
            }
        }
        if saw_params {
            self.record_function(name, start_line);
        }
    }

    fn record_function(&mut self, name: &[u8], start_line: i64) -> i64 {
        let parent = self.stack.nearest_sym();
        let sym = self.result.symbols.len() as i64;
        self.result.symbols.push(ksym("function", name, start_line, 0, parent));
        sym
    }

    fn parse_top_level_property(&mut self) {
        let start_line = self.s.line;
        self.skip_ws_and_comments();
        if self.s.eof() || !IS[self.s.peek() as usize] {
            return;
        }
        let name = self.s.scan_ident_table(&IS, &IC);
        let end_line = self.s.statement_end_line(Some(kotlin_string_scanner));
        self.result.symbols.push(ksym("variable", name, start_line, end_line, -1));
        let mut depth = 0;
        while !self.s.eof() {
            if kotlin_string_scanner(&mut self.s) {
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
                        self.s.pos += 1;
                        continue;
                    }
                    return;
                }
                b'\n' => {
                    if depth == 0 {
                        return;
                    }
                    self.s.next();
                }
                b';' => {
                    if depth == 0 {
                        self.s.pos += 1;
                        return;
                    }
                    self.s.pos += 1;
                }
                _ => self.s.pos += 1,
            }
        }
    }

    fn parse_typealias(&mut self) {
        let start_line = self.s.line;
        self.skip_ws_and_comments();
        if self.s.eof() || !IS[self.s.peek() as usize] {
            return;
        }
        let name = self.s.scan_ident_table(&IS, &IC);
        let parent = self.stack.nearest_sym();
        self.result.symbols.push(ksym("type", name, start_line, start_line, parent));
        while !self.s.eof() && self.s.peek() != b'\n' && self.s.peek() != b';' {
            self.s.pos += 1;
        }
    }

    fn skip_ws_and_comments(&mut self) {
        self.s.skip_ws_and_cslash_comments();
    }
}
