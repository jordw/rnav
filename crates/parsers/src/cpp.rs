//! The C and C++ parser.
use crate::lexkit::{Scanner, Scope, ScopeStack, DEFAULT_IDENT_CONT as IC, DEFAULT_IDENT_START as IS};
use crate::types::RawSym;

pub struct CppImport {
    pub path: Vec<u8>,
    pub line: i64,
}

pub struct CppResult {
    pub symbols: Vec<RawSym>,
    pub imports: Vec<CppImport>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum K {
    Block,
    Namespace,
    Class,
    Function,
}

fn csym(typ: &'static str, name: &[u8], start: i64, end: i64, parent: i64) -> RawSym {
    RawSym { typ, name: name.to_vec(), start_line: start, end_line: end, parent, receiver: Vec::new() }
}

pub fn parse_cpp(src: &[u8]) -> CppResult {
    let mut p = CppParser {
        s: Scanner::new(src),
        stack: ScopeStack::new(),
        result: CppResult { symbols: Vec::new(), imports: Vec::new() },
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

struct CppParser<'a> {
    s: Scanner<'a>,
    stack: ScopeStack<K>,
    result: CppResult,
    pending_scope: Option<Scope<K>>,
}

fn cpp_string_scanner(s: &mut Scanner) -> bool {
    match s.peek() {
        b'"' => {
            s.scan_simple_string(b'"');
            true
        }
        b'\'' => {
            s.scan_simple_string(b'\'');
            true
        }
        b'R' if s.peek_at(1) == b'"' => {
            scan_cpp_raw_string(s);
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

fn scan_cpp_raw_string(s: &mut Scanner) {
    s.advance(2); // skip R"
    let start = s.pos;
    while !s.eof() && s.peek() != b'(' {
        s.pos += 1;
    }
    let mut closing = Vec::with_capacity(s.pos - start + 2);
    closing.push(b')');
    closing.extend_from_slice(&s.src[start..s.pos]);
    closing.push(b'"');
    if !s.eof() {
        s.pos += 1;
    }
    while !s.eof() {
        if s.starts_with(&closing) {
            s.advance(closing.len());
            return;
        }
        s.next();
    }
}

impl<'a> CppParser<'a> {
    fn push_sym(&mut self, typ: &'static str, name: &[u8], start: i64, end: i64, parent: i64) -> usize {
        self.result.symbols.push(csym(typ, name, start, end, parent));
        self.result.symbols.len() - 1
    }

    fn run(&mut self) {
        while !self.s.eof() {
            let c = self.s.peek();
            if c == b' ' || c == b'\t' || c == b'\r' || c == b'\n' {
                self.s.next();
            } else if c == b'#' {
                self.handle_preprocessor();
            } else if c == b'/' && self.s.peek_at(1) == b'/' {
                self.s.skip_line_comment();
            } else if c == b'/' && self.s.peek_at(1) == b'*' {
                self.s.advance(2);
                self.s.skip_block_comment(b"*/");
            } else if c == b'"' {
                self.s.scan_simple_string(b'"');
            } else if c == b'\'' {
                self.s.scan_simple_string(b'\'');
            } else if c == b'{' {
                self.handle_open_brace();
            } else if c == b'}' {
                self.handle_close_brace();
            } else if c == b';' {
                self.s.pos += 1;
            } else if c == b'~' && self.current_kind() == K::Class {
                self.s.pos += 1;
                self.skip_ws_and_comments();
                if !self.s.eof() && IS[self.s.peek() as usize] {
                    let name = self.s.scan_ident_table(&IS, &IC);
                    let mut w = vec![b'~'];
                    w.extend_from_slice(name);
                    self.try_parse_declaration(&w);
                }
            } else if IS[c as usize] {
                if c == b'R' && self.s.peek_at(1) == b'"' {
                    scan_cpp_raw_string(&mut self.s);
                    continue;
                }
                if (c == b'L' || c == b'u' || c == b'U') && self.s.peek_at(1) == b'"' {
                    self.s.pos += 1;
                    self.s.scan_simple_string(b'"');
                    continue;
                }
                if c == b'u' && self.s.peek_at(1) == b'8' && self.s.peek_at(2) == b'"' {
                    self.s.advance(2);
                    self.s.scan_simple_string(b'"');
                    continue;
                }
                let word = self.s.scan_ident_table(&IS, &IC);
                self.handle_ident(word);
            } else {
                self.s.pos += 1;
            }
        }
    }

    fn current_kind(&self) -> K {
        match self.stack.top() {
            Some(t) => t.data,
            None => K::Namespace,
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
                if cpp_string_scanner(&mut self.s) {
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
            if e.data == K::Class {
                self.skip_ws_and_comments();
                if !self.s.eof() && self.s.peek() == b';' {
                    self.s.pos += 1;
                }
            }
        }
    }

    fn handle_preprocessor(&mut self) {
        let line = self.s.line;
        self.s.pos += 1; // #
        self.s.skip_spaces();
        let word = self.s.scan_ident_table(&IS, &IC);
        if word == b"define" {
            self.s.skip_spaces();
            if !self.s.eof() && IS[self.s.peek() as usize] {
                let name = self.s.scan_ident_table(&IS, &IC);
                if !name.is_empty() {
                    let parent = self.stack.nearest_sym();
                    self.push_sym("constant", name, line, line, parent);
                }
            }
        }
        if word == b"include" {
            self.s.skip_spaces();
            if self.s.peek() == b'"' {
                self.s.pos += 1;
                let start = self.s.pos;
                while !self.s.eof() && self.s.peek() != b'"' && self.s.peek() != b'\n' {
                    self.s.pos += 1;
                }
                let path = &self.s.src[start..self.s.pos];
                if !path.is_empty() {
                    self.result.imports.push(CppImport { path: path.to_vec(), line });
                }
                if !self.s.eof() && self.s.peek() == b'"' {
                    self.s.pos += 1;
                }
            } else if self.s.peek() == b'<' {
                self.s.pos += 1;
                let start = self.s.pos;
                while !self.s.eof() && self.s.peek() != b'>' && self.s.peek() != b'\n' {
                    self.s.pos += 1;
                }
                let path = &self.s.src[start..self.s.pos];
                if !path.is_empty() {
                    self.result.imports.push(CppImport { path: path.to_vec(), line });
                }
                if !self.s.eof() && self.s.peek() == b'>' {
                    self.s.pos += 1;
                }
            }
        }
        while !self.s.eof() {
            if self.s.peek() == b'\\' && self.s.peek_at(1) == b'\n' {
                self.s.advance(2);
                continue;
            }
            if self.s.peek() == b'\\' && self.s.peek_at(1) == b'\r' && self.s.peek_at(2) == b'\n' {
                self.s.advance(3);
                continue;
            }
            if self.s.peek() == b'\n' {
                return;
            }
            self.s.pos += 1;
        }
    }

    fn handle_ident(&mut self, word: &[u8]) {
        let kind = self.current_kind();
        match word {
            b"namespace" => {
                self.parse_namespace();
                return;
            }
            b"class" | b"struct" | b"union" => {
                if kind == K::Function {
                    return;
                }
                self.parse_class_or_struct(word);
                return;
            }
            b"enum" => {
                if kind == K::Function {
                    return;
                }
                self.parse_enum();
                return;
            }
            b"template" => {
                self.skip_ws_and_comments();
                if !self.s.eof() && self.s.peek() == b'<' {
                    self.s.skip_angles();
                }
                return;
            }
            b"typedef" => {
                if kind == K::Function {
                    return;
                }
                self.parse_typedef();
                return;
            }
            b"using" => {
                if kind == K::Function {
                    return;
                }
                self.parse_using();
                return;
            }
            b"public" | b"protected" | b"private" => {
                self.skip_ws_and_comments();
                if !self.s.eof() && self.s.peek() == b':' {
                    self.s.pos += 1;
                }
                return;
            }
            b"virtual" | b"static" | b"inline" | b"explicit" | b"constexpr" | b"consteval" | b"extern" | b"friend"
            | b"const" | b"volatile" | b"mutable" | b"noexcept" | b"override" | b"final" | b"auto" | b"register"
            | b"thread_local" | b"constinit" | b"if" | b"else" | b"for" | b"while" | b"do" | b"switch" | b"case"
            | b"break" | b"continue" | b"return" | b"goto" | b"try" | b"catch" | b"throw" | b"new" | b"delete"
            | b"sizeof" | b"alignof" | b"static_assert" | b"static_cast" | b"dynamic_cast" | b"const_cast"
            | b"reinterpret_cast" | b"co_await" | b"co_return" | b"co_yield" | b"concept" | b"requires" => {
                return;
            }
            b"signed" | b"unsigned" | b"long" | b"short" | b"void" | b"bool" | b"char" | b"int" | b"float"
            | b"double" | b"wchar_t" | b"char8_t" | b"char16_t" | b"char32_t" | b"decltype" | b"typeof" => {
                if kind == K::Function {
                    return;
                }
            }
            b"operator" => {
                self.skip_operator_name();
                return;
            }
            _ => {}
        }
        if kind != K::Function {
            self.try_parse_declaration(word);
        }
    }

    fn parse_namespace(&mut self) {
        let start_line = self.s.line;
        self.skip_ws_and_comments();
        if self.s.eof() {
            return;
        }
        if self.s.peek() == b'{' {
            self.pending_scope = Some(Scope { data: K::Namespace, sym_idx: -1, open_line: start_line });
            return;
        }
        let mut name: Vec<u8> = Vec::new();
        while !self.s.eof() && IS[self.s.peek() as usize] {
            let part = self.s.scan_ident_table(&IS, &IC);
            if !name.is_empty() {
                name.extend_from_slice(b"::");
            }
            name.extend_from_slice(part);
            self.skip_ws_and_comments();
            if !self.s.eof() && self.s.peek() == b':' && self.s.peek_at(1) == b':' {
                self.s.advance(2);
                self.skip_ws_and_comments();
                continue;
            }
            break;
        }
        if name.is_empty() {
            return;
        }
        let parent = self.stack.nearest_sym();
        let sym = self.push_sym("namespace", &name, start_line, 0, parent);
        self.pending_scope = Some(Scope { data: K::Namespace, sym_idx: sym as i64, open_line: start_line });
    }

    fn parse_class_or_struct(&mut self, kind: &[u8]) {
        let start_line = self.s.line;
        self.skip_ws_and_comments();
        if self.s.eof() || !IS[self.s.peek() as usize] {
            return;
        }
        let name = self.s.scan_ident_table(&IS, &IC);
        if name == b"final" {
            self.skip_ws_and_comments();
            if self.s.eof() || (!IS[self.s.peek() as usize] && self.s.peek() != b':' && self.s.peek() != b'{') {
                return;
            }
        }
        let mut is_definition = true;
        let mut in_base_list = false;
        while !self.s.eof() {
            self.skip_ws_and_comments();
            let c = self.s.peek();
            if c == b'{' || c == b';' {
                break;
            }
            if !in_base_list {
                if c == b'*' || c == b'(' || c == b')' || c == b'=' || c == b'[' || c == b',' {
                    is_definition = false;
                    break;
                }
                if c == b'<' {
                    self.s.skip_angles();
                    continue;
                }
                if c == b':' {
                    in_base_list = true;
                    self.s.pos += 1;
                    continue;
                }
                if IS[c as usize] {
                    is_definition = false;
                    break;
                }
            }
            self.s.pos += 1;
        }
        if !is_definition {
            return;
        }
        let parent = self.stack.nearest_sym();
        let typ: &'static str = match kind {
            b"class" => "class",
            _ => "struct",
        };
        let sym = self.push_sym(typ, name, start_line, 0, parent);
        if !self.s.eof() && self.s.peek() == b'{' {
            self.pending_scope = Some(Scope { data: K::Class, sym_idx: sym as i64, open_line: start_line });
        } else {
            self.result.symbols[sym].end_line = self.s.line;
            if !self.s.eof() && self.s.peek() == b';' {
                self.s.pos += 1;
            }
        }
    }

    fn parse_enum(&mut self) {
        let start_line = self.s.line;
        self.skip_ws_and_comments();
        if self.s.eof() {
            return;
        }
        let mut name: &[u8] = &[];
        if IS[self.s.peek() as usize] {
            let kw = self.s.scan_ident_table(&IS, &IC);
            if kw == b"class" || kw == b"struct" {
                self.skip_ws_and_comments();
                if !self.s.eof() && IS[self.s.peek() as usize] {
                    name = self.s.scan_ident_table(&IS, &IC);
                }
            } else {
                name = kw;
            }
        }
        self.skip_ws_and_comments();
        if !self.s.eof() && self.s.peek() == b':' {
            self.s.pos += 1;
            while !self.s.eof() {
                self.skip_ws_and_comments();
                let c = self.s.peek();
                if c == b'{' || c == b';' {
                    break;
                }
                if IS[c as usize] {
                    self.s.scan_ident_table(&IS, &IC);
                    continue;
                }
                self.s.pos += 1;
            }
        }
        self.skip_ws_and_comments();
        let parent = self.stack.nearest_sym();
        if !self.s.eof() && self.s.peek() == b'{' {
            let mut enum_idx: i64 = -1;
            if !name.is_empty() {
                enum_idx = self.push_sym("enum", name, start_line, 0, parent) as i64;
            }
            self.s.pos += 1;
            self.parse_enum_body(enum_idx);
            self.skip_ws_and_comments();
            if !self.s.eof() && self.s.peek() == b';' {
                self.s.pos += 1;
            }
            if enum_idx >= 0 {
                self.result.symbols[enum_idx as usize].end_line = self.s.line;
            }
            return;
        }
        self.skip_to_brace_or_semicolon();
        if !name.is_empty() {
            let l = self.s.line;
            self.push_sym("enum", name, start_line, l, parent);
        }
    }

    fn parse_enum_body(&mut self, enum_idx: i64) {
        while !self.s.eof() {
            self.skip_ws_and_comments();
            let c = self.s.peek();
            if c == b'}' {
                self.s.pos += 1;
                return;
            }
            if c == b',' {
                self.s.pos += 1;
                continue;
            }
            if c == b'=' {
                self.s.pos += 1;
                let mut depth = 0i64;
                while !self.s.eof() {
                    if cpp_string_scanner(&mut self.s) {
                        continue;
                    }
                    let cc = self.s.peek();
                    if cc == b'(' || cc == b'[' || cc == b'{' {
                        depth += 1;
                        self.s.pos += 1;
                    } else if cc == b')' || cc == b']' {
                        if depth > 0 {
                            depth -= 1;
                        }
                        self.s.pos += 1;
                    } else if cc == b'}' {
                        if depth > 0 {
                            depth -= 1;
                            self.s.pos += 1;
                            continue;
                        }
                        self.s.pos += 1;
                        return;
                    } else if cc == b',' && depth == 0 {
                        break;
                    } else if cc == b'\n' {
                        self.s.next();
                    } else {
                        self.s.pos += 1;
                    }
                }
                continue;
            }
            if IS[c as usize] {
                let start_line = self.s.line;
                let word = self.s.scan_ident_table(&IS, &IC);
                self.push_sym("constant", word, start_line, start_line, enum_idx);
                continue;
            }
            if c == b'[' && self.s.peek_at(1) == b'[' {
                let mut depth = 0i64;
                while !self.s.eof() {
                    let cc = self.s.peek();
                    if cc == b'[' {
                        depth += 1;
                        self.s.pos += 1;
                    } else if cc == b']' {
                        depth -= 1;
                        self.s.pos += 1;
                        if depth == 0 {
                            break;
                        }
                    } else if cc == b'\n' {
                        self.s.next();
                    } else {
                        self.s.pos += 1;
                    }
                }
                continue;
            }
            self.s.pos += 1;
        }
    }

    fn emit_inner(&mut self, inner_name: &mut Vec<u8>, inner_kind: &'static str, inner_start: i64, end_line: i64) {
        if inner_name.is_empty() {
            return;
        }
        let parent = self.stack.nearest_sym();
        self.push_sym(inner_kind, inner_name, inner_start, end_line, parent);
        inner_name.clear();
    }

    fn parse_typedef(&mut self) {
        let start_line = self.s.line;
        let mut last_name: Vec<u8> = Vec::new();
        let mut inner_name: Vec<u8> = Vec::new();
        let mut inner_kind: &'static str = "";
        let mut inner_start: i64 = 0;
        while !self.s.eof() {
            self.skip_ws_and_comments();
            let c = self.s.peek();
            if c == b';' {
                self.s.pos += 1;
                let l = self.s.line;
                self.emit_inner(&mut inner_name, inner_kind, inner_start, l);
                if !last_name.is_empty() {
                    let parent = self.stack.nearest_sym();
                    self.push_sym("type", &last_name, start_line, l, parent);
                }
                return;
            }
            if c == b'{' {
                self.s.skip_balanced(b'{', b'}', Some(cpp_string_scanner));
                let l = self.s.line;
                self.emit_inner(&mut inner_name, inner_kind, inner_start, l);
                continue;
            }
            if c == b'(' {
                let saved_pos = self.s.pos;
                let saved_line = self.s.line;
                self.s.pos += 1;
                self.skip_ws_and_comments();
                while !self.s.eof() {
                    let cc = self.s.peek();
                    if cc == b'*' || cc == b'&' {
                        self.s.pos += 1;
                        self.skip_ws_and_comments();
                        continue;
                    }
                    if IS[cc as usize] {
                        let id = self.s.scan_ident_table(&IS, &IC);
                        self.skip_ws_and_comments();
                        if !self.s.eof() && self.s.peek() == b':' && self.s.peek_at(1) == b':' {
                            self.s.advance(2);
                            self.skip_ws_and_comments();
                            continue;
                        }
                        if !self.s.eof() && (self.s.peek() == b')' || self.s.peek() == b'[') {
                            last_name = id.to_vec();
                        }
                        break;
                    }
                    break;
                }
                self.s.pos = saved_pos;
                self.s.line = saved_line;
                self.s.skip_balanced(b'(', b')', Some(cpp_string_scanner));
                continue;
            }
            if c == b'<' {
                self.s.skip_angles();
                continue;
            }
            if IS[c as usize] {
                let word = self.s.scan_ident_table(&IS, &IC);
                if (word == b"struct" || word == b"class" || word == b"union" || word == b"enum")
                    && inner_name.is_empty()
                {
                    self.skip_ws_and_comments();
                    if !self.s.eof() && IS[self.s.peek() as usize] {
                        inner_start = self.s.line;
                        inner_name = self.s.scan_ident_table(&IS, &IC).to_vec();
                        inner_kind = match word {
                            b"struct" | b"union" => "struct",
                            b"class" => "class",
                            _ => "enum",
                        };
                    }
                    continue;
                }
                last_name = word.to_vec();
                continue;
            }
            self.s.pos += 1;
        }
    }

    fn parse_using(&mut self) {
        let start_line = self.s.line;
        self.skip_ws_and_comments();
        if self.s.eof() || !IS[self.s.peek() as usize] {
            self.skip_to_semicolon();
            return;
        }
        let word = self.s.scan_ident_table(&IS, &IC);
        if word == b"namespace" {
            self.skip_to_semicolon();
            return;
        }
        self.skip_ws_and_comments();
        if !self.s.eof() && self.s.peek() == b'=' {
            self.skip_to_semicolon();
            let parent = self.stack.nearest_sym();
            let l = self.s.line;
            self.push_sym("type", word, start_line, l, parent);
            return;
        }
        self.skip_to_semicolon();
    }

    fn emit_fn(&mut self, name: &[u8], start_line: i64, end_line: i64) -> usize {
        let parent = self.stack.nearest_sym();
        let kind = if self.current_kind() == K::Class { "method" } else { "function" };
        self.push_sym(kind, name, start_line, end_line, parent)
    }

    /// Records `Type name` as a field (class scope) or variable (namespace scope).
    fn emit_var(&mut self, name: &[u8], start_line: i64) {
        let ck = self.current_kind();
        let l = self.s.line;
        if ck == K::Class {
            let parent = self.stack.nearest_sym();
            self.push_sym("field", name, start_line, l, parent);
        } else if ck == K::Namespace {
            let parent = self.stack.nearest_sym();
            self.push_sym("variable", name, start_line, l, parent);
        }
    }

    fn try_parse_declaration(&mut self, first_word: &[u8]) {
        let start_line = self.s.line;
        let mut last_name: Vec<u8> = first_word.to_vec();
        let mut prev_name: Vec<u8> = Vec::new();
        let mut saw_paren = false;

        while !self.s.eof() {
            self.skip_ws_and_comments();
            if self.s.eof() {
                return;
            }
            let c = self.s.peek();
            if c == b';' {
                self.s.pos += 1;
                if saw_paren && !last_name.is_empty() {
                    let l = self.s.line;
                    self.emit_fn(&last_name, start_line, l);
                } else if !saw_paren && !last_name.is_empty() && !prev_name.is_empty() {
                    self.emit_var(&last_name, start_line);
                }
                return;
            } else if c == b'{' {
                if saw_paren && !last_name.is_empty() {
                    let sym = self.emit_fn(&last_name, start_line, 0);
                    self.pending_scope = Some(Scope { data: K::Function, sym_idx: sym as i64, open_line: start_line });
                    self.handle_open_brace();
                } else {
                    self.handle_open_brace();
                }
                return;
            } else if c == b'(' {
                saw_paren = true;
                self.s.skip_balanced(b'(', b')', Some(cpp_string_scanner));
            } else if c == b'<' {
                self.s.skip_angles();
            } else if c == b'=' {
                if saw_paren {
                    self.skip_to_semicolon();
                    if !last_name.is_empty() {
                        let l = self.s.line;
                        self.emit_fn(&last_name, start_line, l);
                    }
                    return;
                }
                if !last_name.is_empty() && !prev_name.is_empty() {
                    self.emit_var(&last_name, start_line);
                }
                self.skip_to_semicolon();
                return;
            } else if c == b':' && self.s.peek_at(1) == b':' {
                self.s.advance(2);
            } else if c == b':' && self.s.peek_at(1) != b':' {
                if saw_paren {
                    self.s.pos += 1;
                    let mut depth = 0i64;
                    while !self.s.eof() {
                        let cc = self.s.peek();
                        if cc == b'{' && depth == 0 {
                            break;
                        }
                        if cc == b'(' {
                            depth += 1;
                        } else if cc == b')' {
                            depth -= 1;
                        }
                        if cc == b'\n' {
                            self.s.next();
                        } else {
                            self.s.pos += 1;
                        }
                    }
                } else {
                    self.s.pos += 1;
                }
            } else if c == b',' {
                if !saw_paren && !last_name.is_empty() && !prev_name.is_empty() && self.current_kind() == K::Class {
                    let parent = self.stack.nearest_sym();
                    let l = self.s.line;
                    self.push_sym("field", &last_name, start_line, l, parent);
                    self.skip_to_semicolon();
                    return;
                }
                self.s.pos += 1;
            } else if c == b'*' || c == b'&' {
                self.s.pos += 1;
            } else if c == b'~' {
                self.s.pos += 1;
                self.skip_ws_and_comments();
                if !self.s.eof() && IS[self.s.peek() as usize] {
                    let name = self.s.scan_ident_table(&IS, &IC);
                    last_name.clear();
                    last_name.push(b'~');
                    last_name.extend_from_slice(name);
                }
            } else if c == b'}' {
                return;
            } else if c == b'[' {
                self.s.skip_balanced(b'[', b']', Some(cpp_string_scanner));
            } else if IS[c as usize] {
                let w = self.s.scan_ident_table(&IS, &IC);
                match w {
                    b"class" | b"struct" | b"enum" | b"namespace" | b"typedef" | b"using" => {
                        self.handle_ident(w);
                        return;
                    }
                    b"const" | b"volatile" | b"noexcept" | b"override" | b"final" | b"virtual" | b"static"
                    | b"inline" | b"explicit" | b"constexpr" | b"throw" | b"mutable" | b"register" => continue,
                    b"operator" => {
                        self.skip_operator_name();
                        return;
                    }
                    _ => {
                        prev_name = std::mem::replace(&mut last_name, w.to_vec());
                    }
                }
            } else if c == b'\n' {
                self.s.next();
            } else {
                self.s.pos += 1;
            }
        }
    }

    fn skip_operator_name(&mut self) {
        self.skip_ws_and_comments();
        while !self.s.eof() {
            let c = self.s.peek();
            if c == b'(' {
                break;
            }
            if matches!(
                c,
                b'<' | b'>'
                    | b'+'
                    | b'-'
                    | b'*'
                    | b'/'
                    | b'%'
                    | b'='
                    | b'!'
                    | b'&'
                    | b'|'
                    | b'^'
                    | b'~'
                    | b'['
                    | b']'
                    | b','
            ) {
                self.s.pos += 1;
                continue;
            }
            if IS[c as usize] {
                self.s.scan_ident_table(&IS, &IC);
                continue;
            }
            break;
        }
    }

    fn skip_ws_and_comments(&mut self) {
        self.s.skip_ws_and_cslash_comments();
    }

    fn skip_to_semicolon(&mut self) {
        let mut depth = 0i64;
        while !self.s.eof() {
            if cpp_string_scanner(&mut self.s) {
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

    fn skip_to_brace_or_semicolon(&mut self) {
        while !self.s.eof() {
            let c = self.s.peek();
            if c == b'{' {
                self.s.skip_balanced(b'{', b'}', Some(cpp_string_scanner));
                self.skip_ws_and_comments();
                if !self.s.eof() && self.s.peek() == b';' {
                    self.s.pos += 1;
                }
                return;
            }
            if c == b';' {
                self.s.pos += 1;
                return;
            }
            if c == b'\n' {
                self.s.next();
                continue;
            }
            self.s.pos += 1;
        }
    }
}
