//! Port of parse_java.go.
use crate::lexkit::{Scanner, Scope, ScopeStack, DEFAULT_IDENT_CONT as IC, DEFAULT_IDENT_START as IS};
use crate::types::RawSym;

pub struct JavaImport {
    pub path: Vec<u8>,
    pub line: i64,
}

pub struct JavaResult {
    pub symbols: Vec<RawSym>,
    pub imports: Vec<JavaImport>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Block,
    Class,
    Function,
}

struct JavaParser<'a> {
    s: Scanner<'a>,
    stack: ScopeStack<Kind>,
    result: JavaResult,
    pending_scope: Option<Scope<Kind>>,
    member_start: bool,
}

fn jsym(typ: &'static str, name: &[u8], start: i64, end: i64, parent: i64) -> RawSym {
    RawSym { typ, name: name.to_vec(), start_line: start, end_line: end, parent, receiver: Vec::new() }
}

pub fn parse_java(src: &[u8]) -> JavaResult {
    let mut p = JavaParser {
        s: Scanner::new(src),
        stack: ScopeStack::new(),
        result: JavaResult { symbols: Vec::new(), imports: Vec::new() },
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

fn java_string_scanner(s: &mut Scanner) -> bool {
    match s.peek() {
        b'"' => {
            if s.peek_at(1) == b'"' && s.peek_at(2) == b'"' {
                scan_java_text_block(s);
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

fn scan_java_text_block(s: &mut Scanner) {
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

const MODS_RUN: &[&[u8]] = &[
    b"public",
    b"private",
    b"protected",
    b"static",
    b"final",
    b"abstract",
    b"synchronized",
    b"native",
    b"strictfp",
    b"transient",
    b"volatile",
    b"default",
    b"sealed",
    b"non",
];
const MODS_METHOD: &[&[u8]] = &[
    b"public",
    b"private",
    b"protected",
    b"static",
    b"final",
    b"abstract",
    b"synchronized",
    b"native",
    b"default",
    b"volatile",
    b"transient",
    b"strictfp",
];

fn type_kw(w: &[u8]) -> Option<&'static str> {
    match w {
        b"class" => Some("class"),
        b"interface" => Some("interface"),
        b"enum" => Some("enum"),
        b"record" => Some("record"),
        _ => None,
    }
}

impl<'a> JavaParser<'a> {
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
                        scan_java_text_block(&mut self.s);
                    } else {
                        self.s.scan_simple_string(b'"');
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
                if java_string_scanner(&mut self.s) {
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
        let word = self.s.scan_ident_table(&IS, &IC);
        if word == b"interface" {
            self.parse_type_decl("interface");
            return;
        }
        self.skip_ws_and_comments();
        if !self.s.eof() && self.s.peek() == b'(' {
            self.s.skip_balanced(b'(', b')', Some(java_string_scanner));
        }
    }

    fn handle_ident(&mut self, word: &'a [u8]) {
        match word {
            b"package" => {
                self.parse_package();
                return;
            }
            b"import" => {
                self.parse_import();
                return;
            }
            b"void" => return,
            _ => {}
        }
        if let Some(k) = type_kw(word) {
            if !self.in_function() {
                self.parse_type_decl(k);
                return;
            }
        } else if MODS_RUN.contains(&word) {
            return;
        }
        if self.member_start && self.current_kind() == Kind::Class && !self.in_function() {
            self.try_parse_method(word);
            return;
        }
        self.member_start = false;
    }

    fn parse_package(&mut self) {
        while !self.s.eof() && self.s.peek() != b';' {
            self.s.pos += 1;
        }
        if !self.s.eof() {
            self.s.pos += 1;
        }
        self.member_start = true;
    }

    fn parse_import(&mut self) {
        let start_line = self.s.line;
        self.skip_ws_and_comments();
        if !self.s.eof() && IS[self.s.peek() as usize] {
            let save = self.s.pos;
            let w = self.s.scan_ident_table(&IS, &IC);
            if w != b"static" {
                self.s.pos = save;
            } else {
                self.skip_ws_and_comments();
            }
        }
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
        if !path.is_empty() {
            self.result.imports.push(JavaImport { path: path.to_vec(), line: start_line });
        }
        while !self.s.eof() && self.s.peek() != b';' && self.s.peek() != b'\n' {
            self.s.pos += 1;
        }
        if !self.s.eof() && self.s.peek() == b';' {
            self.s.pos += 1;
        }
        self.member_start = true;
    }

    fn parse_type_decl(&mut self, kind: &str) {
        let start_line = self.s.line;
        self.skip_ws_and_comments();
        if self.s.eof() || !IS[self.s.peek() as usize] {
            return;
        }
        let name = self.s.scan_ident_table(&IS, &IC);
        let components = if kind == "record" { self.parse_record_header() } else { Vec::new() };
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
        let sym = self.result.symbols.len() as i64;
        let typ = match kind {
            "interface" => "interface",
            "enum" => "enum",
            _ => "class",
        };
        self.result.symbols.push(jsym(typ, name, start_line, 0, parent));
        for (cname, cline) in components {
            self.result.symbols.push(jsym("field", cname, cline, cline, sym));
        }
        self.pending_scope = Some(Scope { data: Kind::Class, sym_idx: sym, open_line: start_line });
    }

    fn parse_record_header(&mut self) -> Vec<(&'a [u8], i64)> {
        self.skip_ws_and_comments();
        if !self.s.eof() && self.s.peek() == b'<' {
            self.s.skip_angles();
            self.skip_ws_and_comments();
        }
        if self.s.eof() || self.s.peek() != b'(' {
            return Vec::new();
        }
        self.s.pos += 1;
        let mut out = Vec::new();
        let mut depth = 1;
        let mut last: &'a [u8] = b"";
        let mut last_line = 0i64;
        while !self.s.eof() && depth > 0 {
            self.skip_ws_and_comments();
            if self.s.eof() {
                break;
            }
            let c = self.s.peek();
            if IS[c as usize] {
                let w = self.s.scan_ident_table(&IS, &IC);
                if depth == 1 {
                    last = w;
                    last_line = self.s.line;
                }
                continue;
            } else if c == b'"' || c == b'\'' {
                if java_string_scanner(&mut self.s) {
                    continue;
                }
            } else if c == b'(' || c == b'<' {
                depth += 1;
            } else if c == b')' || c == b'>' {
                depth -= 1;
                if depth == 0 && !last.is_empty() {
                    out.push((last, last_line));
                }
            } else if c == b',' && depth == 1 {
                if !last.is_empty() {
                    out.push((last, last_line));
                }
                last = b"";
            } else if c == b'\n' {
                self.s.next();
                continue;
            }
            self.s.pos += 1;
        }
        out
    }

    fn try_parse_method(&mut self, first_word: &'a [u8]) {
        let start_line = self.s.line;
        let mut last_name: &'a [u8] = first_word;
        let mut prev_name: &'a [u8] = b"";
        let mut saw_paren = false;
        while !self.s.eof() {
            self.skip_ws_and_comments();
            if self.s.eof() {
                return;
            }
            let c = self.s.peek();
            match c {
                b';' => {
                    self.s.pos += 1;
                    if saw_paren && !last_name.is_empty() {
                        let sym = self.record_method(last_name, start_line);
                        self.result.symbols[sym].end_line = self.s.line;
                    } else if !saw_paren && !last_name.is_empty() && !prev_name.is_empty() && self.at_class_scope() {
                        self.record_field(last_name, start_line);
                    }
                    self.member_start = true;
                    return;
                }
                b'{' => {
                    if saw_paren && !last_name.is_empty() {
                        let sym = self.record_method(last_name, start_line);
                        self.pending_scope =
                            Some(Scope { data: Kind::Function, sym_idx: sym as i64, open_line: start_line });
                        self.handle_open_brace();
                    } else {
                        self.handle_open_brace();
                    }
                    return;
                }
                b'(' => {
                    saw_paren = true;
                    self.s.skip_balanced(b'(', b')', Some(java_string_scanner));
                }
                b'<' => self.s.skip_angles(),
                b'=' => {
                    if !saw_paren && !last_name.is_empty() && !prev_name.is_empty() && self.at_class_scope() {
                        self.record_field(last_name, start_line);
                    }
                    self.skip_to_field_end();
                    return;
                }
                b'[' | b']' => self.s.pos += 1,
                b'.' => self.s.pos += 1,
                b',' => {
                    if !saw_paren && !last_name.is_empty() && !prev_name.is_empty() && self.at_class_scope() {
                        self.record_field(last_name, start_line);
                    }
                    self.skip_to_field_end();
                    return;
                }
                b'@' => self.handle_annotation(),
                _ if IS[c as usize] => {
                    let w = self.s.scan_ident_table(&IS, &IC);
                    if let Some(k) = type_kw(w) {
                        self.parse_type_decl(k);
                        return;
                    }
                    if w == b"throws" {
                        while !self.s.eof() {
                            self.skip_ws_and_comments();
                            let cc = self.s.peek();
                            if cc == b'{' || cc == b';' {
                                break;
                            }
                            if cc == b',' || cc == b'.' {
                                self.s.pos += 1;
                                continue;
                            }
                            if IS[cc as usize] {
                                self.s.scan_ident_table(&IS, &IC);
                                continue;
                            }
                            break;
                        }
                        continue;
                    }
                    if MODS_METHOD.contains(&w) {
                        continue;
                    }
                    prev_name = last_name;
                    last_name = w;
                }
                b'}' => return,
                b'\n' => self.s.next(),
                _ => self.s.pos += 1,
            }
        }
    }

    fn record_method(&mut self, name: &[u8], start_line: i64) -> usize {
        let parent = self.stack.nearest_sym();
        let sym = self.result.symbols.len();
        self.result.symbols.push(jsym("method", name, start_line, 0, parent));
        sym
    }

    fn record_field(&mut self, name: &[u8], start_line: i64) -> usize {
        let parent = self.stack.nearest_sym();
        let sym = self.result.symbols.len();
        self.result.symbols.push(jsym("field", name, start_line, self.s.line, parent));
        sym
    }

    fn at_class_scope(&self) -> bool {
        for e in self.stack.entries.iter().rev() {
            match e.data {
                Kind::Class => return true,
                Kind::Function => return false,
                Kind::Block => {}
            }
        }
        false
    }

    fn skip_to_field_end(&mut self) {
        let mut depth = 0;
        while !self.s.eof() {
            if java_string_scanner(&mut self.s) {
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
                b';' if depth == 0 => {
                    self.s.pos += 1;
                    self.member_start = true;
                    return;
                }
                b'\n' => self.s.next(),
                _ => self.s.pos += 1,
            }
        }
    }

    fn skip_ws_and_comments(&mut self) {
        self.s.skip_ws_and_cslash_comments();
    }
}
