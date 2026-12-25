//! The Ruby parser and its DSL/declared-symbol readers. Their quirks are
//! part of the expected output (the goldens).

use crate::lexkit::{is_ascii_digit, Scanner, Scope, ScopeStack, DEFAULT_IDENT_CONT, DEFAULT_IDENT_START};

pub struct RubySymbol {
    pub typ: &'static str,
    pub name: Vec<u8>,
    pub start_line: i64,
    pub end_line: i64,
    pub parent: i64,
}

pub struct RubyImport {
    pub kind: &'static str,
    pub path: Vec<u8>,
    pub line: i64,
}

#[derive(Default)]
pub struct RubyResult {
    pub symbols: Vec<RubySymbol>,
    pub imports: Vec<RubyImport>,
}

#[inline]
fn is_start(c: u8) -> bool {
    DEFAULT_IDENT_START[c as usize]
}
#[inline]
fn is_cont(c: u8) -> bool {
    DEFAULT_IDENT_CONT[c as usize]
}

pub fn parse_ruby(src: &[u8]) -> RubyResult {
    let mut p = RbParser {
        s: Scanner::new(src),
        stack: ScopeStack::new(),
        result: RubyResult::default(),
        regex_ok: true,
        stmt_start: true,
        pending_heredocs: Vec::new(),
    };
    p.run();
    while p.stack.depth() > 0 {
        let e = p.stack.pop().unwrap();
        if e.sym_idx >= 0 && p.result.symbols[e.sym_idx as usize].end_line == 0 {
            p.result.symbols[e.sym_idx as usize].end_line = p.s.line;
        }
    }
    p.result
}

struct RbHeredoc {
    tag: Vec<u8>,
}

struct RbParser<'a> {
    s: Scanner<'a>,
    stack: ScopeStack<()>,
    result: RubyResult,
    regex_ok: bool,
    stmt_start: bool,
    pending_heredocs: Vec<RbHeredoc>,
}

/// An interpolated string scan with `#{…}` interpolations, iterative with an
/// explicit `(quote, brace_depth)` stack so deep nesting uses O(1) call stack.
pub(crate) fn rb_scan_interp_string(s: &mut Scanner, quote: u8) {
    if s.pos >= s.src.len() || s.src[s.pos] != quote {
        return;
    }
    s.pos += 1;
    let mut frames: Vec<(u8, usize)> = Vec::new();
    let mut cur_quote = quote;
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
            if c == cur_quote {
                s.pos += 1;
                if frames.is_empty() {
                    return;
                }
                in_str = false;
                continue;
            }
            if s.starts_with(b"#{") {
                s.advance(2);
                frames.push((cur_quote, 1));
                in_str = false;
                continue;
            }
            s.pos += 1;
        } else {
            match s.peek() {
                b'{' => {
                    frames.last_mut().unwrap().1 += 1;
                    s.pos += 1;
                }
                b'}' => {
                    let f = frames.last_mut().unwrap();
                    f.1 -= 1;
                    s.pos += 1;
                    if f.1 == 0 {
                        cur_quote = frames.pop().unwrap().0;
                        in_str = true;
                    }
                }
                b'"' => {
                    s.pos += 1;
                    cur_quote = b'"';
                    in_str = true;
                }
                b'\'' => s.scan_simple_string(b'\''),
                b'\n' => s.next(),
                _ => s.pos += 1,
            }
        }
    }
}

fn rb_string_scanner(s: &mut Scanner) -> bool {
    match s.peek() {
        b'"' => {
            rb_scan_interp_string(s, b'"');
            true
        }
        b'\'' => {
            s.scan_simple_string(b'\'');
            true
        }
        b'#' => {
            s.skip_line_comment();
            true
        }
        _ => false,
    }
}

fn trim_right_cr(b: &[u8]) -> &[u8] {
    let mut e = b.len();
    while e > 0 && b[e - 1] == b'\r' {
        e -= 1;
    }
    &b[..e]
}

impl<'a> RbParser<'a> {
    fn scan_ident(&mut self) -> &'a [u8] {
        self.s.scan_ident_table(&DEFAULT_IDENT_START, &DEFAULT_IDENT_CONT)
    }

    fn push_scope(&mut self, sym_idx: i64, open_line: i64) {
        self.stack.push(Scope { data: (), sym_idx, open_line });
    }

    fn run(&mut self) {
        while !self.s.eof() {
            let c = self.s.peek();
            if c == b' ' || c == b'\t' || c == b'\r' {
                self.s.pos += 1;
            } else if c == b'\\' && self.s.peek_at(1) == b'\n' {
                self.s.advance(2);
            } else if c == b'\n' {
                if !self.pending_heredocs.is_empty() {
                    self.s.next();
                    let hs = std::mem::take(&mut self.pending_heredocs);
                    for h in &hs {
                        self.read_heredoc_body(h);
                    }
                } else {
                    self.s.next();
                }
                self.stmt_start = true;
                self.regex_ok = true;
            } else if c == b';' {
                self.s.pos += 1;
                self.stmt_start = true;
                self.regex_ok = true;
            } else if c == b'#' {
                self.s.skip_line_comment();
            } else if c == b'"' {
                rb_scan_interp_string(&mut self.s, b'"');
                self.regex_ok = false;
                self.stmt_start = false;
            } else if c == b'\'' {
                self.s.scan_simple_string(b'\'');
                self.regex_ok = false;
                self.stmt_start = false;
            } else if c == b'`' {
                rb_scan_interp_string(&mut self.s, b'`');
                self.regex_ok = false;
                self.stmt_start = false;
            } else if c == b'/' && self.regex_ok {
                self.s.scan_slash_regex();
                self.regex_ok = false;
                self.stmt_start = false;
            } else if c == b'<' && self.s.peek_at(1) == b'<' && self.regex_ok {
                if !self.try_heredoc_tag() {
                    self.s.advance(2);
                    self.regex_ok = true;
                    self.stmt_start = false;
                }
            } else if c == b':'
                && (is_start(self.s.peek_at(1)) || self.s.peek_at(1) == b'"' || self.s.peek_at(1) == b'\'')
            {
                self.s.pos += 1;
                match self.s.peek() {
                    b'"' => rb_scan_interp_string(&mut self.s, b'"'),
                    b'\'' => self.s.scan_simple_string(b'\''),
                    _ => {
                        self.scan_ident();
                    }
                }
                self.regex_ok = false;
                self.stmt_start = false;
            } else if is_start(c) {
                let word = self.scan_ident();
                self.handle_ident(word);
            } else if is_ascii_digit(c) {
                while !self.s.eof() {
                    let cc = self.s.peek();
                    if !is_ascii_digit(cc) && cc != b'_' && cc != b'.' {
                        break;
                    }
                    self.s.pos += 1;
                }
                self.regex_ok = false;
                self.stmt_start = false;
            } else if c == b')' || c == b']' || c == b'}' {
                self.s.pos += 1;
                self.regex_ok = false;
                self.stmt_start = false;
            } else if c == b'=' && self.stmt_start {
                let src = self.s.src;
                let pos = self.s.pos;
                let mut end = pos;
                while end < src.len() && src[end] != b'\n' {
                    end += 1;
                }
                let line = trim_right_cr(&src[pos..end]);
                if line == b"=begin" {
                    self.s.pos = end;
                    if self.s.pos < src.len() {
                        self.s.pos += 1;
                    }
                    while !self.s.eof() {
                        let line_start = self.s.pos;
                        let mut line_end = line_start;
                        while line_end < src.len() && src[line_end] != b'\n' {
                            line_end += 1;
                        }
                        let line_text = trim_right_cr(&src[line_start..line_end]);
                        self.s.pos = line_end;
                        if self.s.pos < src.len() {
                            self.s.pos += 1;
                        }
                        if line_text == b"=end" {
                            break;
                        }
                    }
                    self.stmt_start = true;
                    self.regex_ok = true;
                } else {
                    self.s.pos += 1;
                    self.regex_ok = true;
                    self.stmt_start = false;
                }
            } else {
                self.s.pos += 1;
                self.regex_ok = true;
                self.stmt_start = false;
            }
        }
    }

    fn handle_ident(&mut self, word: &'a [u8]) {
        if self.stmt_start {
            match word {
                b"class" => {
                    self.parse_class_or_module("class");
                    return;
                }
                b"module" => {
                    self.parse_class_or_module("module");
                    return;
                }
                b"def" => {
                    self.parse_def();
                    return;
                }
                b"if" | b"unless" | b"while" | b"until" | b"case" | b"begin" | b"for" => {
                    self.push_scope(-1, self.s.line);
                    self.stmt_start = false;
                    self.regex_ok = true;
                    return;
                }
                b"end" => {
                    self.pop_block();
                    self.stmt_start = false;
                    self.regex_ok = false;
                    return;
                }
                b"require" | b"require_relative" | b"load" => {
                    let kind = match word {
                        b"require" => "require",
                        b"require_relative" => "require_relative",
                        _ => "load",
                    };
                    self.parse_require(kind);
                    return;
                }
                b"attr_accessor" | b"attr_reader" | b"attr_writer" => {
                    self.parse_attrs();
                    return;
                }
                _ => {}
            }
            if let Some(kind) = rb_dsl_kind(word) {
                if self.parse_dsl(kind) {
                    self.stmt_start = false;
                    self.regex_ok = true;
                    return;
                }
            }
            if self.parse_symbol_decl(word) {
                self.stmt_start = false;
                self.regex_ok = true;
                return;
            }
            if !word.is_empty() && word[0].is_ascii_uppercase() && self.constant_allowed_here() {
                self.maybe_parse_module_constant(word);
            }
        } else {
            match word {
                b"do" => {
                    self.push_scope(-1, self.s.line);
                    self.regex_ok = true;
                    return;
                }
                b"end" => {
                    self.pop_block();
                    self.regex_ok = false;
                    return;
                }
                _ => {}
            }
        }
        self.regex_ok = matches!(
            word,
            b"return" | b"and" | b"or" | b"not" | b"in" | b"then" | b"else" | b"elsif" | b"when" | b"yield"
        );
        self.stmt_start = false;
    }

    fn sym_type(&self, idx: i64) -> &'static str {
        self.result.symbols[idx as usize].typ
    }

    fn constant_allowed_here(&self) -> bool {
        let parent = self.stack.nearest_sym();
        if parent < 0 {
            return true;
        }
        matches!(self.sym_type(parent), "class" | "module")
    }

    fn maybe_parse_module_constant(&mut self, name: &[u8]) {
        let start_line = self.s.line;
        let saved_pos = self.s.pos;
        while !self.s.eof() {
            let c = self.s.peek();
            if c == b' ' || c == b'\t' {
                self.s.pos += 1;
                continue;
            }
            break;
        }
        if self.s.eof() || self.s.peek() != b'=' {
            self.s.pos = saved_pos;
            return;
        }
        let next = self.s.peek_at(1);
        if next == b'=' || next == b'~' {
            self.s.pos = saved_pos;
            return;
        }
        self.s.pos = saved_pos;
        let end_line = self.s.statement_end_line(Some(rb_string_scanner));
        let idx = self.result.symbols.len() as i64;
        self.result.symbols.push(RubySymbol {
            typ: "constant",
            name: name.to_vec(),
            start_line,
            end_line,
            parent: self.stack.nearest_sym(),
        });
        self.parse_value_class_members(idx);
    }

    fn parse_value_class_members(&mut self, parent: i64) {
        let (saved_pos, saved_line) = (self.s.pos, self.s.line);
        self.value_class_members_inner(parent);
        self.s.pos = saved_pos;
        self.s.line = saved_line;
    }

    fn value_class_members_inner(&mut self, parent: i64) {
        self.s.skip_spaces();
        if self.s.eof() || self.s.peek() != b'=' {
            return;
        }
        self.s.pos += 1;
        self.s.skip_spaces();
        if self.s.peek_at(0) == b':' && self.s.peek_at(1) == b':' {
            self.s.pos += 2;
        }
        let recv = self.scan_ident();
        if self.s.eof() || self.s.peek() != b'.' {
            return;
        }
        self.s.pos += 1;
        let meth = self.scan_ident();
        let value_class = (recv == b"Data" && meth == b"define") || (recv == b"Struct" && meth == b"new");
        if !value_class {
            return;
        }
        let paren = !self.s.eof() && self.s.peek() == b'(';
        if paren {
            self.s.pos += 1;
        }
        while !self.s.eof() {
            let c = self.s.peek();
            let ends = if paren { c == b')' } else { c == b'\n' || c == b'#' };
            if ends {
                return;
            } else if c == b'\n' {
                self.s.next();
            } else if c == b':' && self.s.peek_at(1) != b':' {
                self.s.pos += 1;
                if self.s.eof() || !is_start(self.s.peek()) {
                    continue;
                }
                let line = self.s.line;
                let member = self.scan_ident().to_vec();
                self.result.symbols.push(RubySymbol {
                    typ: "field",
                    name: member,
                    start_line: line,
                    end_line: line,
                    parent,
                });
            } else if is_start(c) {
                self.scan_ident();
                if !self.s.eof() && self.s.peek() == b':' {
                    self.s.pos += 1;
                }
            } else if c == b'"' || c == b'\'' {
                let q = c;
                self.s.pos += 1;
                while !self.s.eof() && self.s.peek() != q && self.s.peek() != b'\n' {
                    if self.s.peek() == b'\\' {
                        self.s.pos += 1;
                    }
                    self.s.pos += 1;
                }
                if !self.s.eof() && self.s.peek() == q {
                    self.s.pos += 1;
                }
            } else {
                self.s.pos += 1;
            }
        }
    }

    fn pop_block(&mut self) {
        if let Some(e) = self.stack.pop() {
            if e.sym_idx >= 0 {
                self.result.symbols[e.sym_idx as usize].end_line = self.s.line;
            }
        }
    }

    fn parse_class_or_module(&mut self, kind: &'static str) {
        let start_line = self.s.line;
        self.s.skip_spaces();
        let mut name = self.scan_qualified_ident();
        if name.is_empty() {
            self.stmt_start = false;
            self.regex_ok = false;
            return;
        }
        if let Some(i) = name.windows(2).rposition(|w| w == b"::") {
            name = &name[i + 2..];
        }
        if name.is_empty() {
            self.stmt_start = false;
            self.regex_ok = false;
            return;
        }
        let parent = self.stack.nearest_sym();
        let idx = self.result.symbols.len() as i64;
        self.result.symbols.push(RubySymbol { typ: kind, name: name.to_vec(), start_line, end_line: 0, parent });
        self.push_scope(idx, start_line);
        self.stmt_start = false;
        self.regex_ok = true;
    }

    fn parse_def(&mut self) {
        let start_line = self.s.line;
        self.s.skip_spaces();
        let save = self.s.pos;
        if !self.s.eof() && is_start(self.s.peek()) {
            self.scan_ident();
            let src = self.s.src;
            let mut ws = 0;
            while self.s.pos + ws < src.len() && (src[self.s.pos + ws] == b' ' || src[self.s.pos + ws] == b'\t') {
                ws += 1;
            }
            if self.s.pos + ws < src.len() && src[self.s.pos + ws] == b'.' {
                self.s.advance(ws + 1);
                self.s.skip_spaces();
            } else {
                let mut name = src[save..self.s.pos].to_vec();
                if !self.s.eof() && (self.s.peek() == b'?' || self.s.peek() == b'!') {
                    name.push(self.s.peek());
                    self.s.pos += 1;
                } else if self.s.peek() == b'=' && self.s.peek_at(1) == b'(' {
                    name.push(b'=');
                    self.s.pos += 1;
                }
                self.finalize_def(name, start_line);
                return;
            }
        }
        let name = self.scan_method_name();
        if name.is_empty() {
            self.stmt_start = false;
            self.regex_ok = false;
            return;
        }
        self.finalize_def(name, start_line);
    }

    fn scan_method_name(&mut self) -> Vec<u8> {
        if self.s.eof() || !is_start(self.s.peek()) {
            return Vec::new();
        }
        let start = self.s.pos;
        self.s.pos += 1;
        while !self.s.eof() && is_cont(self.s.peek()) {
            self.s.pos += 1;
        }
        if !self.s.eof() {
            let c = self.s.peek();
            if c == b'?' || c == b'!' || (c == b'=' && self.s.peek_at(1) == b'(') {
                self.s.pos += 1;
            }
        }
        self.s.src[start..self.s.pos].to_vec()
    }

    fn parse_attrs(&mut self) {
        let start_line = self.s.line;
        let parent = self.stack.nearest_sym();
        while !self.s.eof() {
            self.s.skip_spaces();
            if self.s.eof() {
                break;
            }
            let c = self.s.peek();
            if c == b'\n' || c == b';' || c == b'#' {
                break;
            }
            match c {
                b':' => {
                    self.s.pos += 1;
                    if self.s.eof() || !is_start(self.s.peek()) {
                        continue;
                    }
                    let mut name = self.scan_ident().to_vec();
                    if !self.s.eof() {
                        let nc = self.s.peek();
                        if nc == b'?' || nc == b'!' {
                            self.s.pos += 1;
                            name.push(nc);
                        }
                    }
                    if !name.is_empty() {
                        self.result.symbols.push(RubySymbol {
                            typ: "field",
                            name,
                            start_line,
                            end_line: start_line,
                            parent,
                        });
                    }
                }
                b'\'' | b'"' => {
                    let quote = c;
                    self.s.pos += 1;
                    let start = self.s.pos;
                    while !self.s.eof() && self.s.peek() != quote {
                        if self.s.peek() == b'\\' && self.s.pos + 1 < self.s.src.len() {
                            self.s.pos += 2;
                            continue;
                        }
                        self.s.pos += 1;
                    }
                    if !self.s.eof() && self.s.peek() == quote {
                        let name = &self.s.src[start..self.s.pos];
                        self.s.pos += 1;
                        if !name.is_empty() && valid_ruby_ident(name) {
                            self.result.symbols.push(RubySymbol {
                                typ: "field",
                                name: name.to_vec(),
                                start_line,
                                end_line: start_line,
                                parent,
                            });
                        }
                    }
                }
                _ => self.s.pos += 1,
            }
        }
        self.stmt_start = false;
        self.regex_ok = false;
    }

    fn finalize_def(&mut self, name: Vec<u8>, start_line: i64) {
        let parent = self.stack.nearest_sym();
        self.s.skip_spaces();
        if !self.s.eof() && self.s.peek() == b'(' {
            self.s.skip_balanced(b'(', b')', Some(rb_string_scanner));
        }
        self.s.skip_spaces();
        if !self.s.eof() && self.s.peek() == b'=' && self.s.peek_at(1) != b'=' && self.s.peek_at(1) != b'>' {
            self.result.symbols.push(RubySymbol { typ: "method", name, start_line, end_line: start_line, parent });
            self.s.pos += 1;
            self.stmt_start = false;
            self.regex_ok = true;
            return;
        }
        let idx = self.result.symbols.len() as i64;
        self.result.symbols.push(RubySymbol { typ: "method", name, start_line, end_line: 0, parent });
        self.push_scope(idx, start_line);
        self.stmt_start = false;
        self.regex_ok = true;
    }

    fn parse_require(&mut self, kind: &'static str) {
        let start_line = self.s.line;
        self.s.skip_spaces();
        if !self.s.eof() && self.s.peek() == b'(' {
            self.s.pos += 1;
            self.s.skip_spaces();
        }
        if self.s.eof() {
            return;
        }
        let c = self.s.peek();
        if c != b'\'' && c != b'"' {
            self.stmt_start = false;
            self.regex_ok = false;
            return;
        }
        self.s.pos += 1;
        let start = self.s.pos;
        while !self.s.eof() && self.s.peek() != c && self.s.peek() != b'\n' {
            self.s.pos += 1;
        }
        let path = self.s.src[start..self.s.pos].to_vec();
        if !self.s.eof() && self.s.peek() == c {
            self.s.pos += 1;
        }
        if !path.is_empty() {
            self.result.imports.push(RubyImport { kind, path, line: start_line });
        }
        self.stmt_start = false;
        self.regex_ok = false;
    }

    fn try_heredoc_tag(&mut self) -> bool {
        let src = self.s.src;
        let mut j = self.s.pos + 2;
        if j < src.len() && (src[j] == b'~' || src[j] == b'-') {
            j += 1;
        }
        let mut quote = 0u8;
        if j < src.len() && (src[j] == b'\'' || src[j] == b'"') {
            quote = src[j];
            j += 1;
        }
        if j >= src.len() || !is_start(src[j]) {
            return false;
        }
        let tag_start = j;
        while j < src.len() && is_cont(src[j]) {
            j += 1;
        }
        let tag = src[tag_start..j].to_vec();
        if quote != 0 {
            if j >= src.len() || src[j] != quote {
                return false;
            }
            j += 1;
        }
        self.s.pos = j;
        self.pending_heredocs.push(RbHeredoc { tag });
        self.regex_ok = false;
        self.stmt_start = false;
        true
    }

    fn read_heredoc_body(&mut self, h: &RbHeredoc) {
        while !self.s.eof() {
            let line_start = self.s.pos;
            while !self.s.eof() && self.s.peek() != b'\n' {
                self.s.pos += 1;
            }
            let mut a = line_start;
            let mut b = self.s.pos;
            let src = self.s.src;
            while a < b && (src[a] == b' ' || src[a] == b'\t') {
                a += 1;
            }
            while b > a && matches!(src[b - 1], b' ' | b'\t' | b'\r') {
                b -= 1;
            }
            if !self.s.eof() {
                self.s.next();
            }
            if src[a..b] == h.tag[..] {
                return;
            }
        }
    }

    fn scan_qualified_ident(&mut self) -> &'a [u8] {
        let start = self.s.pos;
        while !self.s.eof() {
            if !is_start(self.s.peek()) {
                break;
            }
            while !self.s.eof() && is_cont(self.s.peek()) {
                self.s.pos += 1;
            }
            if self.s.pos + 1 < self.s.src.len() && self.s.peek() == b':' && self.s.peek_at(1) == b':' {
                self.s.pos += 2;
                continue;
            }
            break;
        }
        let src = self.s.src;
        &src[start..self.s.pos]
    }

    // ---- DSL and declared-symbol readers ----

    fn parse_dsl(&mut self, kind: &'static str) -> bool {
        let parent = self.stack.nearest_sym();
        let in_class = parent >= 0 && matches!(self.sym_type(parent), "class" | "module");
        let (toks, end_line) = rb_statement_tokens(self.s.src, self.s.pos, self.s.line, false);
        let mut toks = &toks[..];
        let mut arg_depth = 0;
        if !toks.is_empty() && toks[0].kind == b'p' && toks[0].text == b"(" {
            arg_depth = 1;
            toks = &toks[1..];
        }
        if toks.is_empty() {
            return false;
        }
        let start = self.s.line;
        let first = &toks[0];
        let mut name: &[u8] = b"";
        if first.depth == arg_depth && (first.kind == b's' || first.kind == b'q') {
            name = &first.text;
        }
        if !in_class || name.is_empty() || !valid_ruby_ident(name) {
            return false;
        }
        self.result.symbols.push(RubySymbol { typ: kind, name: name.to_vec(), start_line: start, end_line, parent });
        true
    }

    fn parse_symbol_decl(&mut self, word: &[u8]) -> bool {
        if rb_not_decl(word) || !valid_ruby_ident(word) || !word[0].is_ascii_lowercase() {
            return false;
        }
        let parent = self.stack.nearest_sym();
        match self.stack.top() {
            Some(top)
                if parent >= 0 && top.sym_idx == parent && matches!(self.sym_type(parent), "class" | "module") => {}
            _ => return false,
        }
        let src = self.s.src;
        let mut i = self.s.pos;
        while i < src.len() && (src[i] == b' ' || src[i] == b'\t') {
            i += 1;
        }
        if i == self.s.pos && (i >= src.len() || src[i] != b'(') {
            return false;
        }
        if i < src.len() && src[i] == b'(' {
            i += 1;
        }
        if i + 1 >= src.len() || src[i] != b':' || src[i + 1] == b':' {
            return false;
        }
        let (toks, end_line) = rb_statement_tokens(src, self.s.pos, self.s.line, false);
        let mut toks = &toks[..];
        let mut arg_depth = 0;
        if !toks.is_empty() && toks[0].kind == b'p' && toks[0].text == b"(" {
            arg_depth = 1;
            toks = &toks[1..];
        }
        let start = self.s.line;
        let mut emitted = false;
        let mut k = 0;
        while k < toks.len() {
            let t = &toks[k];
            let trimmed = t.text.strip_suffix(b"=").unwrap_or(&t.text);
            if t.kind != b's' || t.depth != arg_depth || !valid_ruby_ident(trimmed) {
                break;
            }
            self.result.symbols.push(RubySymbol {
                typ: "declared",
                name: t.text.clone(),
                start_line: start,
                end_line,
                parent,
            });
            emitted = true;
            if k + 1 >= toks.len() || toks[k + 1].kind != b'p' || toks[k + 1].text != b"," {
                break;
            }
            k += 2;
        }
        emitted
    }
}

fn valid_ruby_ident(s: &[u8]) -> bool {
    if s.is_empty() {
        return false;
    }
    let c = s[0];
    if !(c.is_ascii_alphabetic() || c == b'_') {
        return false;
    }
    let mut end = s.len();
    let last = s[end - 1];
    if last == b'?' || last == b'!' {
        end -= 1;
    }
    for &c in &s[1..end.max(1)] {
        if !(c.is_ascii_alphanumeric() || c == b'_') {
            return false;
        }
    }
    true
}

fn rb_dsl_kind(word: &[u8]) -> Option<&'static str> {
    match word {
        b"define_method" | b"alias_method" => Some("method"),
        _ => None,
    }
}

fn rb_not_decl(word: &[u8]) -> bool {
    matches!(
        word,
        b"private"
            | b"public"
            | b"protected"
            | b"module_function"
            | b"private_class_method"
            | b"public_class_method"
            | b"private_constant"
            | b"public_constant"
            | b"deprecate_constant"
            | b"remove_method"
            | b"undef_method"
            | b"remove_const"
            | b"instance_method"
            | b"method"
            | b"send"
            | b"public_send"
    )
}

struct RbTok {
    kind: u8,
    text: Vec<u8>,
    depth: i64,
}

fn rb_statement_tokens(src: &[u8], pos: usize, mut line: i64, one_line: bool) -> (Vec<RbTok>, i64) {
    let mut toks = Vec::new();
    let mut depth: i64 = 0;
    let mut cont = false;
    let mut line_start = false;
    let mut i = pos;
    while i < src.len() {
        let c = src[i];
        if c == b'\n' {
            if one_line || (depth == 0 && !cont) {
                return (toks, line);
            }
            line += 1;
            i += 1;
            line_start = true;
            continue;
        } else if c == b' ' || c == b'\t' || c == b'\r' {
            i += 1;
            continue;
        } else if c == b'\\' && i + 1 < src.len() && src[i + 1] == b'\n' {
            line += 1;
            i += 2;
            continue;
        } else if c == b'#' {
            while i < src.len() && src[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        let at_line_start = line_start;
        line_start = false;
        cont = false;
        if c == b'"' || c == b'\'' || c == b'`' {
            let (mut j, text, interp, nl) = rb_scan_quoted(src, i);
            line += nl;
            let mut k = if interp { b'i' } else { b'q' };
            if j < src.len() && src[j] == b':' && (j + 1 >= src.len() || src[j + 1] != b':') {
                k = b'l';
                j += 1;
            }
            toks.push(RbTok { kind: k, text, depth });
            i = j;
        } else if c == b':' && i + 1 < src.len() && (is_start(src[i + 1]) || src[i + 1] == b'"' || src[i + 1] == b'\'')
        {
            if src[i + 1] == b'"' || src[i + 1] == b'\'' {
                let (j, text, interp, nl) = rb_scan_quoted(src, i + 1);
                line += nl;
                if !interp {
                    toks.push(RbTok { kind: b's', text, depth });
                }
                i = j;
                continue;
            }
            let j = rb_ident_end(src, i + 1);
            toks.push(RbTok { kind: b's', text: src[i + 1..j].to_vec(), depth });
            i = j;
        } else if c == b'%'
            && i + 2 < src.len()
            && (src[i + 1] == b'i' || src[i + 1] == b'w')
            && b"[({<".contains(&src[i + 2])
        {
            let closer = match src[i + 2] {
                b'[' => b']',
                b'(' => b')',
                b'{' => b'}',
                _ => b'>',
            };
            let mut j = i + 3;
            while j < src.len() && src[j] != closer {
                if src[j] == b'\n' {
                    line += 1;
                }
                j += 1;
            }
            toks.push(RbTok { kind: b'W', text: src[i + 3..j].to_vec(), depth });
            i = j + 1;
        } else if is_start(c) {
            let j = rb_ident_end(src, i);
            let w = &src[i..j];
            if j < src.len() && src[j] == b':' && (j + 1 >= src.len() || src[j + 1] != b':') {
                toks.push(RbTok { kind: b'l', text: w.to_vec(), depth });
                i = j + 1;
                cont = true;
                continue;
            }
            i = j;
            match w {
                b"do" => {
                    toks.push(RbTok { kind: b'w', text: w.to_vec(), depth });
                    depth += 1;
                    continue;
                }
                b"end" => {
                    if depth > 0 {
                        depth -= 1;
                    }
                }
                b"if" | b"unless" | b"while" | b"until" | b"case" | b"begin" | b"def" if at_line_start => {
                    depth += 1;
                }
                _ => {}
            }
            toks.push(RbTok { kind: b'w', text: w.to_vec(), depth });
        } else if c == b'(' || c == b'[' || c == b'{' {
            toks.push(RbTok { kind: b'p', text: vec![c], depth });
            depth += 1;
            i += 1;
        } else if c == b')' || c == b']' || c == b'}' {
            if depth > 0 {
                depth -= 1;
            }
            toks.push(RbTok { kind: b'p', text: vec![c], depth });
            i += 1;
        } else if c == b'=' && i + 1 < src.len() && src[i + 1] == b'>' {
            toks.push(RbTok { kind: b'p', text: b"=>".to_vec(), depth });
            i += 2;
            cont = true;
        } else if c == b',' {
            toks.push(RbTok { kind: b'p', text: b",".to_vec(), depth });
            i += 1;
            cont = true;
        } else {
            cont = b"-+*/|&.=<>?".contains(&c);
            i += 1;
        }
    }
    (toks, line)
}

fn rb_ident_end(src: &[u8], i: usize) -> usize {
    let mut j = i;
    while j < src.len() && is_cont(src[j]) {
        j += 1;
    }
    if j < src.len() && (src[j] == b'?' || src[j] == b'!') && (j + 1 >= src.len() || src[j + 1] != b'=') {
        j += 1;
    }
    j
}

fn rb_scan_quoted(src: &[u8], i: usize) -> (usize, Vec<u8>, bool, i64) {
    let q = src[i];
    let mut j = i + 1;
    let mut b = Vec::new();
    let mut interp = false;
    let mut newlines = 0;
    while j < src.len() && src[j] != q {
        if src[j] == b'\\' && j + 1 < src.len() {
            b.push(src[j + 1]);
            j += 2;
            continue;
        } else if q != b'\'' && src[j] == b'#' && j + 1 < src.len() && src[j + 1] == b'{' {
            interp = true;
        } else if src[j] == b'\n' {
            newlines += 1;
        }
        b.push(src[j]);
        j += 1;
    }
    if j < src.len() {
        j += 1;
    }
    (j, b, interp, newlines)
}
