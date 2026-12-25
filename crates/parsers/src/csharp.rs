//! The C# parser.
use crate::lexkit::{Scanner, Scope, ScopeStack, DEFAULT_IDENT_CONT as IC, DEFAULT_IDENT_START as IS};
use crate::types::RawSym;

pub struct CSharpImport {
    pub path: Vec<u8>,
    pub line: i64,
}

pub struct CSharpResult {
    pub symbols: Vec<RawSym>,
    pub imports: Vec<CSharpImport>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Block,
    Class,
    Function,
    Namespace,
    Enum,
}

fn sym(typ: &'static str, name: &[u8], start: i64, end: i64, parent: i64) -> RawSym {
    RawSym { typ, name: name.to_vec(), start_line: start, end_line: end, parent, receiver: Vec::new() }
}

pub fn parse_csharp(src: &[u8]) -> CSharpResult {
    let mut p = CsParser {
        s: Scanner::new(src),
        stack: ScopeStack::new(),
        result: CSharpResult { symbols: Vec::new(), imports: Vec::new() },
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

struct CsParser<'a> {
    s: Scanner<'a>,
    stack: ScopeStack<Kind>,
    result: CSharpResult,
    pending_scope: Option<Scope<Kind>>,
    member_start: bool,
}

fn cs_string_scanner(s: &mut Scanner) -> bool {
    let c = s.peek();
    match c {
        b'"' => {
            if s.peek_at(1) == b'"' && s.peek_at(2) == b'"' {
                scan_raw_string(s);
                return true;
            }
            s.scan_simple_string(b'"');
            return true;
        }
        b'\'' => {
            s.scan_simple_string(b'\'');
            return true;
        }
        b'@' => {
            if s.peek_at(1) == b'"' {
                s.advance(2);
                scan_verbatim_body(s);
                return true;
            }
            if s.peek_at(1) == b'$' && s.peek_at(2) == b'"' {
                s.advance(3);
                scan_verbatim_body(s);
                return true;
            }
        }
        b'$' => {
            if s.peek_at(1) == b'"' && s.peek_at(2) == b'"' && s.peek_at(3) == b'"' {
                s.advance(4);
                scan_raw_string_body(s);
                return true;
            }
            if s.peek_at(1) == b'"' {
                s.advance(2);
                s.scan_simple_string(b'"');
                return true;
            }
            if s.peek_at(1) == b'@' && s.peek_at(2) == b'"' {
                s.advance(3);
                scan_verbatim_body(s);
                return true;
            }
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

fn scan_verbatim_body(s: &mut Scanner) {
    while !s.eof() {
        if s.peek() == b'"' {
            s.pos += 1;
            if !s.eof() && s.peek() == b'"' {
                s.pos += 1;
                continue;
            }
            return;
        }
        s.next();
    }
}

fn scan_raw_string(s: &mut Scanner) {
    s.advance(3);
    scan_raw_string_body(s);
}

fn scan_raw_string_body(s: &mut Scanner) {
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

fn is_modifier(w: &[u8], with_fixed: bool) -> bool {
    matches!(
        w,
        b"public"
            | b"private"
            | b"protected"
            | b"internal"
            | b"static"
            | b"abstract"
            | b"sealed"
            | b"partial"
            | b"virtual"
            | b"override"
            | b"async"
            | b"readonly"
            | b"new"
            | b"extern"
            | b"unsafe"
            | b"volatile"
    ) || (with_fixed && w == b"fixed")
}

impl<'a> CsParser<'a> {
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
                        scan_raw_string(&mut self.s);
                    } else {
                        self.s.scan_simple_string(b'"');
                    }
                    self.member_start = false;
                }
                b'\'' => {
                    self.s.scan_simple_string(b'\'');
                    self.member_start = false;
                }
                b'@' if self.s.peek_at(1) == b'"' => {
                    self.s.advance(2);
                    scan_verbatim_body(&mut self.s);
                    self.member_start = false;
                }
                b'@' if self.s.peek_at(1) == b'$' && self.s.peek_at(2) == b'"' => {
                    self.s.advance(3);
                    scan_verbatim_body(&mut self.s);
                    self.member_start = false;
                }
                b'$' if self.s.peek_at(1) == b'"' && self.s.peek_at(2) == b'"' && self.s.peek_at(3) == b'"' => {
                    self.s.advance(4);
                    scan_raw_string_body(&mut self.s);
                    self.member_start = false;
                }
                b'$' if self.s.peek_at(1) == b'"' => {
                    self.s.advance(2);
                    self.s.scan_simple_string(b'"');
                    self.member_start = false;
                }
                b'$' if self.s.peek_at(1) == b'@' && self.s.peek_at(2) == b'"' => {
                    self.s.advance(3);
                    scan_verbatim_body(&mut self.s);
                    self.member_start = false;
                }
                b'{' => self.handle_open_brace(),
                b'}' => self.handle_close_brace(),
                b';' => {
                    self.s.pos += 1;
                    self.member_start = true;
                }
                b'<' => {
                    self.s.skip_angles();
                    self.member_start = false;
                }
                b'[' => self.s.skip_balanced(b'[', b']', Some(cs_string_scanner)),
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
                if cs_string_scanner(&mut self.s) {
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
            b"using" => {
                self.parse_using();
                return;
            }
            b"class" | b"struct" | b"interface" | b"enum" | b"record" => {
                if !self.in_function() {
                    self.parse_type_decl(word);
                    return;
                }
            }
            b"void" | b"var" | b"dynamic" => return,
            b"event" => {
                if self.member_start && self.current_kind() == Kind::Class && !self.in_function() {
                    self.parse_event_decl();
                    return;
                }
            }
            _ if is_modifier(word, true) => return,
            _ => {}
        }
        if self.member_start && self.current_kind() == Kind::Class && !self.in_function() {
            self.try_parse_member(word);
            return;
        }
        if self.member_start && self.current_kind() == Kind::Enum && !self.in_function() {
            self.parse_enum_member(word);
            return;
        }
        self.member_start = false;
    }

    fn parse_enum_member(&mut self, name: &[u8]) {
        let start_line = self.s.line;
        let parent = self.stack.nearest_sym();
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
                        self.member_start = true;
                        return;
                    }
                    self.s.pos += 1;
                }
                b'}' => {
                    if depth == 0 {
                        return;
                    }
                    self.s.pos += 1;
                }
                _ => self.s.next(),
            }
        }
    }

    fn parse_namespace(&mut self) {
        let start_line = self.s.line;
        self.skip_ws_and_comments();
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
        let name = &self.s.src[start..self.s.pos];
        self.skip_ws_and_comments();

        if !self.s.eof() && self.s.peek() == b';' {
            self.s.pos += 1;
            if !name.is_empty() {
                let idx = self.result.symbols.len() as i64;
                self.result.symbols.push(sym("class", name, start_line, 0, -1));
                self.stack.push(Scope { data: Kind::Namespace, sym_idx: idx, open_line: start_line });
            }
            self.member_start = true;
            return;
        }

        if !name.is_empty() {
            let idx = self.result.symbols.len() as i64;
            self.result.symbols.push(sym("class", name, start_line, 0, -1));
            self.pending_scope = Some(Scope { data: Kind::Namespace, sym_idx: idx, open_line: start_line });
        }
    }

    fn parse_using(&mut self) {
        let start_line = self.s.line;
        self.skip_ws_and_comments();
        if !self.s.eof() && IS[self.s.peek() as usize] {
            let save = self.s.pos;
            let w = self.s.scan_ident_table(&IS, &IC);
            if w == b"static" || w == b"global" {
                self.skip_ws_and_comments();
                if !self.s.eof() && self.s.peek() == b':' {
                    self.s.pos += 1;
                    if !self.s.eof() && self.s.peek() == b':' {
                        self.s.pos += 1;
                    }
                    self.skip_ws_and_comments();
                }
            } else {
                self.s.pos = save;
            }
        }
        let start = self.s.pos;
        while !self.s.eof() {
            let c = self.s.peek();
            if IS[c as usize] {
                self.s.scan_ident_table(&IS, &IC);
            } else if c == b'.' || c == b'*' {
                self.s.pos += 1;
            } else if c == b'=' {
                while !self.s.eof() && self.s.peek() != b';' && self.s.peek() != b'\n' {
                    self.s.pos += 1;
                }
                break;
            } else {
                break;
            }
        }
        let path = &self.s.src[start..self.s.pos];
        if !path.is_empty() {
            self.result.imports.push(CSharpImport { path: path.to_vec(), line: start_line });
        }
        while !self.s.eof() && self.s.peek() != b';' && self.s.peek() != b'\n' {
            self.s.pos += 1;
        }
        if !self.s.eof() && self.s.peek() == b';' {
            self.s.pos += 1;
        }
        self.member_start = true;
    }

    fn emit_class(&mut self, class_idx: &mut i64, name: &[u8], start_line: i64, end_line: i64) -> i64 {
        if *class_idx >= 0 {
            return *class_idx;
        }
        let parent = self.stack.nearest_sym();
        let idx = self.result.symbols.len() as i64;
        self.result.symbols.push(sym("class", name, start_line, end_line, parent));
        *class_idx = idx;
        idx
    }

    fn parse_type_decl(&mut self, kind: &[u8]) {
        let start_line = self.s.line;
        self.skip_ws_and_comments();

        let is_record = kind == b"record";
        if is_record && !self.s.eof() && IS[self.s.peek() as usize] {
            let save = self.s.pos;
            let w = self.s.scan_ident_table(&IS, &IC);
            if w != b"struct" && w != b"class" {
                self.s.pos = save;
            } else {
                self.skip_ws_and_comments();
            }
        }

        if self.s.eof() || !IS[self.s.peek() as usize] {
            return;
        }
        let name = self.s.scan_ident_table(&IS, &IC);

        let mut class_idx: i64 = -1;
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
            if c == b'(' && is_record {
                let parent = self.emit_class(&mut class_idx, name, start_line, start_line);
                self.parse_record_positional_params(parent);
                continue;
            }
            if c == b';' {
                self.s.pos += 1;
                let l = self.s.line;
                self.emit_class(&mut class_idx, name, start_line, l);
                return;
            }
            self.s.pos += 1;
        }

        let idx = self.emit_class(&mut class_idx, name, start_line, start_line);
        let scope_kind = if kind == b"enum" { Kind::Enum } else { Kind::Class };
        self.pending_scope = Some(Scope { data: scope_kind, sym_idx: idx, open_line: start_line });
    }

    fn parse_record_positional_params(&mut self, parent: i64) {
        if self.s.eof() || self.s.peek() != b'(' {
            return;
        }
        self.s.pos += 1;
        let mut depth = 1;
        let mut last_ident: &[u8] = &[];
        let mut last_ident_line: i64 = 0;
        while !self.s.eof() && depth > 0 {
            if cs_string_scanner(&mut self.s) {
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
                    if depth == 0 && !last_ident.is_empty() {
                        self.result.symbols.push(sym("field", last_ident, last_ident_line, last_ident_line, parent));
                        last_ident = &[];
                    }
                }
                b'<' if depth == 1 => {
                    self.s.skip_angles();
                    last_ident = &[];
                }
                b',' if depth == 1 => {
                    if !last_ident.is_empty() {
                        self.result.symbols.push(sym("field", last_ident, last_ident_line, last_ident_line, parent));
                        last_ident = &[];
                    }
                    self.s.pos += 1;
                }
                b'=' if depth == 1 => {
                    if !last_ident.is_empty() {
                        self.result.symbols.push(sym("field", last_ident, last_ident_line, last_ident_line, parent));
                        last_ident = &[];
                    }
                    self.s.pos += 1;
                }
                b'/' if self.s.peek_at(1) == b'/' => self.s.skip_line_comment(),
                b'/' if self.s.peek_at(1) == b'*' => {
                    self.s.advance(2);
                    self.s.skip_block_comment(b"*/");
                }
                b'[' => self.s.skip_balanced(b'[', b']', Some(cs_string_scanner)),
                b'@' => self.s.pos += 1,
                _ if IS[c as usize] => {
                    let start_line = self.s.line;
                    let word = self.s.scan_ident_table(&IS, &IC);
                    if depth == 1 {
                        if matches!(word, b"ref" | b"out" | b"in" | b"params" | b"this") {
                            continue;
                        }
                        last_ident = word;
                        last_ident_line = start_line;
                    }
                }
                _ => self.s.pos += 1,
            }
        }
    }

    fn try_parse_member(&mut self, first_word: &[u8]) {
        let start_line = self.s.line;
        let mut last_name: &[u8] = first_word;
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
                        self.record_method(last_name, start_line);
                    }
                    self.member_start = true;
                    return;
                }
                b'{' => {
                    if !last_name.is_empty() {
                        let idx = self.record_method(last_name, start_line);
                        self.pending_scope = Some(Scope { data: Kind::Function, sym_idx: idx, open_line: start_line });
                        self.handle_open_brace();
                    } else {
                        self.handle_open_brace();
                    }
                    return;
                }
                b'(' => {
                    saw_paren = true;
                    self.s.skip_balanced(b'(', b')', Some(cs_string_scanner));
                }
                b'<' => self.s.skip_angles(),
                b'=' => {
                    if !last_name.is_empty() && self.s.peek_at(1) == b'>' {
                        self.s.advance(2);
                        let idx = self.record_method(last_name, start_line);
                        self.skip_to_member_end();
                        self.result.symbols[idx as usize].end_line = self.s.line;
                        return;
                    }
                    self.skip_to_member_end();
                    return;
                }
                // `[` || `]` come before the attribute case, so `[` never
                // reaches skip_balanced here.
                b'[' | b']' => self.s.pos += 1,
                b'.' => self.s.pos += 1,
                b',' => {
                    self.skip_to_member_end();
                    return;
                }
                _ if IS[c as usize] => {
                    let w = self.s.scan_ident_table(&IS, &IC);
                    match w {
                        b"class" | b"struct" | b"interface" | b"enum" | b"record" => {
                            self.parse_type_decl(w);
                            return;
                        }
                        b"void" | b"var" | b"dynamic" => continue,
                        _ if is_modifier(w, false) => continue,
                        _ => last_name = w,
                    }
                }
                b'}' => return,
                b'\n' => self.s.next(),
                _ => self.s.pos += 1,
            }
        }
    }

    fn record_method(&mut self, name: &[u8], start_line: i64) -> i64 {
        let parent = self.stack.nearest_sym();
        let idx = self.result.symbols.len() as i64;
        self.result.symbols.push(sym("method", name, start_line, 0, parent));
        idx
    }

    fn parse_event_decl(&mut self) {
        let start_line = self.s.line;
        self.skip_ws_and_comments();
        if self.s.eof() || !IS[self.s.peek() as usize] {
            return;
        }
        self.s.scan_ident_table(&IS, &IC);
        self.skip_ws_and_comments();
        if !self.s.eof() && self.s.peek() == b'<' {
            self.s.skip_angles();
        }
        self.skip_ws_and_comments();
        if self.s.eof() || !IS[self.s.peek() as usize] {
            return;
        }
        let name = self.s.scan_ident_table(&IS, &IC);
        let idx = self.record_method(name, start_line) as usize;
        while !self.s.eof() {
            let c = self.s.peek();
            if c == b';' {
                self.result.symbols[idx].end_line = self.s.line;
                self.s.pos += 1;
                self.member_start = true;
                return;
            }
            if c == b'{' {
                self.result.symbols[idx].end_line = self.s.line;
                self.handle_open_brace();
                return;
            }
            self.s.pos += 1;
        }
    }

    fn skip_to_member_end(&mut self) {
        let mut depth = 0;
        while !self.s.eof() {
            if cs_string_scanner(&mut self.s) {
                continue;
            }
            match self.s.peek() {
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
        self.s.skip_ws_and_cslash_comments()
    }
}
