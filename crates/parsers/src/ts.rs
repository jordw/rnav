//! The TypeScript/JavaScript (and JSX) symbol + import extractor.
use crate::lexkit::{is_default_ident_start, Scanner, Scope, ScopeStack, TS_IDENT_CONT as TC, TS_IDENT_START as TS};
use crate::types::RawSym;

pub struct TSImport {
    pub path: Vec<u8>,
    pub line: i64,
}

pub struct TSResult {
    pub symbols: Vec<RawSym>,
    pub imports: Vec<TSImport>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum K {
    File,
    Block,
    Class,
    #[allow(dead_code)]
    Interface,
    Namespace,
    Function,
}

#[inline]
fn ts_ident_start(c: u8) -> bool {
    TS[c as usize]
}
#[inline]
fn ts_ident_cont(c: u8) -> bool {
    TC[c as usize]
}

pub fn parse_ts(src: &[u8]) -> TSResult {
    parse(src, false)
}
pub fn parse_tsx(src: &[u8]) -> TSResult {
    parse(src, true)
}

/// A regex literal at the cursor (a `/` after an operator or an opening
/// bracket, closed on the same line), skipped so a quote or bracket inside it
/// doesn't count. False, with the cursor unmoved, when it is a division.
fn ts_stmt_regex(s: &mut Scanner) -> bool {
    let mut b = s.pos;
    while b > 0 && matches!(s.src[b - 1], b' ' | b'\t') {
        b -= 1;
    }
    if b > 0
        && !matches!(
            s.src[b - 1],
            b'=' | b'(' | b',' | b':' | b'[' | b'!' | b'&' | b'|' | b'?' | b'{' | b'}' | b';' | b'\n'
        )
    {
        return false;
    }
    let src = s.src;
    let mut i = s.pos + 1;
    let mut class = false;
    while i < src.len() && src[i] != b'\n' {
        match src[i] {
            b'\\' => i += 1,
            b'[' => class = true,
            b']' => class = false,
            b'/' if !class => {
                s.pos = i + 1;
                return true;
            }
            _ => {}
        }
        i += 1;
    }
    false
}

/// The string and comment tokens of the statement-end lookahead
/// (`Scanner::statement_end_line`): quotes, template literals (with their
/// `${…}` holes) and comments, so brackets inside them don't count.
fn ts_stmt_strings(s: &mut Scanner) -> bool {
    match s.peek() {
        q @ (b'\'' | b'"') => {
            // A string ends on its line: an unclosed quote is an apostrophe
            // in JSX text or the like, and is stepped over.
            let src = s.src;
            let mut i = s.pos + 1;
            while i < src.len() && src[i] != b'\n' {
                match src[i] {
                    b'\\' => i += 1,
                    c if c == q => {
                        s.pos = i + 1;
                        return true;
                    }
                    _ => {}
                }
                i += 1;
            }
            false
        }
        b'`' => {
            s.pos += 1;
            let mut depths: Vec<usize> = Vec::new();
            let mut in_tmpl = true;
            while !s.eof() {
                if in_tmpl {
                    match s.peek() {
                        b'`' => {
                            s.pos += 1;
                            if depths.is_empty() {
                                break;
                            }
                            in_tmpl = false;
                        }
                        b'\\' => s.advance(2),
                        b'$' if s.peek_at(1) == b'{' => {
                            s.advance(2);
                            depths.push(1);
                            in_tmpl = false;
                        }
                        _ => s.next(),
                    }
                } else {
                    match s.peek() {
                        b'`' => {
                            s.pos += 1;
                            in_tmpl = true;
                        }
                        b'\'' | b'"' => {
                            if ts_stmt_strings(s) {
                                continue;
                            }
                            s.next();
                        }
                        b'/' if s.peek_at(1) == b'/' => s.skip_line_comment(),
                        b'/' if s.peek_at(1) == b'*' => {
                            s.advance(2);
                            s.skip_block_comment(b"*/");
                        }
                        b'/' if ts_stmt_regex(s) => {}
                        b'{' => {
                            *depths.last_mut().unwrap() += 1;
                            s.next();
                        }
                        b'}' => {
                            let d = depths.last_mut().unwrap();
                            *d -= 1;
                            s.next();
                            if *d == 0 {
                                depths.pop();
                                in_tmpl = true;
                            }
                        }
                        _ => s.next(),
                    }
                }
            }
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
        b'/' => ts_stmt_regex(s),
        _ => false,
    }
}

fn tsym(typ: &'static str, name: &[u8], start: i64, end: i64, parent: i64) -> RawSym {
    RawSym { typ, name: name.to_vec(), start_line: start, end_line: end, parent, receiver: Vec::new() }
}

fn parse(src: &[u8], jsx: bool) -> TSResult {
    let budget = 4 * src.len() as i64 + 4096;
    let mut p = P {
        s: Scanner::new(src),
        stack: ScopeStack::new(),
        result: TSResult { symbols: Vec::new(), imports: Vec::new() },
        pending_scope: None,
        regex_ok: true,
        member_start: true,
        jsx,
        probe_budget: budget,
        probing: false,
        star_ok: false,
        jsx_open: Vec::new(),
        regex_no_close_from: 0,
        regex_no_close: 0,
        var_sym: -1,
        var_depth: 0,
        decl_kind: "",
        decl_depth: 0,
        decl_angle_end: 0,
        decl_cont_to: 0,
        angle_no_from: 0,
        angle_no_to: 0,
        decl_budget: budget,
        deco_budget: budget,
    };
    p.run();
    while let Some(e) = p.stack.pop() {
        if e.sym_idx >= 0 && p.result.symbols[e.sym_idx as usize].end_line == 0 {
            p.result.symbols[e.sym_idx as usize].end_line = p.s.line;
        }
    }
    p.result
}

struct P<'a> {
    s: Scanner<'a>,
    stack: ScopeStack<K>,
    result: TSResult,
    pending_scope: Option<Scope<K>>,
    regex_ok: bool,
    member_start: bool,
    jsx: bool,
    probe_budget: i64,
    probing: bool,
    star_ok: bool,
    jsx_open: Vec<&'a [u8]>,
    regex_no_close_from: usize,
    regex_no_close: usize,
    var_sym: i64,
    var_depth: i64,
    decl_kind: &'static str,
    decl_depth: i64,
    decl_angle_end: usize,
    decl_cont_to: usize,
    angle_no_from: usize,
    angle_no_to: usize,
    decl_budget: i64,
    deco_budget: i64,
}

fn is_class_modifier(word: &[u8]) -> bool {
    matches!(
        word,
        b"static"
            | b"public"
            | b"private"
            | b"protected"
            | b"readonly"
            | b"override"
            | b"async"
            | b"abstract"
            | b"declare"
            | b"get"
            | b"set"
    )
}

fn operand_after_word(word: &[u8]) -> bool {
    matches!(
        word,
        b"return"
            | b"typeof"
            | b"void"
            | b"delete"
            | b"throw"
            | b"new"
            | b"in"
            | b"of"
            | b"instanceof"
            | b"yield"
            | b"await"
            | b"case"
            | b"else"
            | b"do"
    )
}

#[inline]
fn jsx_name_cont(c: u8) -> bool {
    ts_ident_cont(c) || c == b'.' || c == b'-' || c == b':'
}

fn skip_space(src: &[u8], mut i: usize) -> usize {
    while i < src.len() && matches!(src[i], b' ' | b'\t' | b'\r' | b'\n') {
        i += 1;
    }
    i
}

fn looks_like_jsx(src: &[u8], pos: usize) -> bool {
    let mut i = pos + 1;
    if i >= src.len() {
        return false;
    }
    if src[i] == b'>' {
        return true;
    }
    if !ts_ident_start(src[i]) {
        return false;
    }
    while i < src.len() && jsx_name_cont(src[i]) {
        i += 1;
    }
    let k = skip_space(src, i);
    if k >= src.len() {
        return false;
    }
    let c = src[k];
    if c == b',' {
        return false;
    } else if c == b'>' {
        let m = skip_space(src, k + 1);
        return m >= src.len() || src[m] != b'(' || !params_then_arrow(src, m);
    } else if ts_ident_start(c) {
        let mut e = k;
        while e < src.len() && ts_ident_cont(src[e]) {
            e += 1;
        }
        if &src[k..e] == b"extends" {
            let m = skip_space(src, e);
            if m < src.len() && src[m] != b'=' && src[m] != b'>' && src[m] != b'/' {
                return false;
            }
        }
    }
    true
}

fn params_then_arrow(src: &[u8], mut i: usize) -> bool {
    let end = src.len().min(i + 512);
    let mut depth = 0i64;
    while i < end {
        match src[i] {
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    let k = skip_space(src, i + 1);
                    return k < src.len()
                        && (src[k] == b':' || src[k] == b'=' && k + 1 < src.len() && src[k + 1] == b'>');
                }
            }
            _ => {}
        }
        i += 1;
    }
    false
}

impl<'a> P<'a> {
    fn track_var_init(&mut self, c: u8) {
        match c {
            b'(' | b'[' => self.var_depth += 1,
            b')' | b']' => {
                self.var_depth -= 1;
                if self.var_depth < 0 {
                    self.var_sym = -1;
                }
            }
            b',' | b'\n' => {
                if self.var_depth == 0 {
                    self.var_sym = -1;
                }
            }
            b';' | b'{' | b'}' => self.var_sym = -1,
            _ => {}
        }
    }

    fn run(&mut self) {
        while !self.s.eof() {
            let c = self.s.peek();
            if self.var_sym >= 0 {
                self.track_var_init(c);
            }
            if !self.decl_kind.is_empty() && self.track_decl(c) {
                continue;
            }
            let star_ok = self.star_ok;
            self.star_ok = false;
            if c == b' ' || c == b'\t' || c == b'\r' {
                self.s.pos += 1;
                self.star_ok = star_ok;
            } else if c == b'\n' {
                self.s.next();
                self.member_start = true;
                self.regex_ok = true;
                self.star_ok = star_ok;
            } else if c == b'/' && self.s.peek_at(1) == b'/' {
                self.s.skip_line_comment();
                self.star_ok = star_ok;
            } else if c == b'/' && self.s.peek_at(1) == b'*' {
                self.s.advance(2);
                self.s.skip_block_comment(b"*/");
                self.star_ok = star_ok;
            } else if c == b'/' && self.regex_ok {
                if self.regex_closes_on_line() {
                    self.s.scan_slash_regex();
                    self.regex_ok = false;
                } else {
                    self.s.pos += 1;
                    self.regex_ok = true;
                }
                self.member_start = false;
            } else if c == b'<' && self.jsx && self.regex_ok {
                if self.skip_jsx() {
                    self.regex_ok = false;
                } else {
                    self.s.pos += 1;
                    self.regex_ok = true;
                }
                self.member_start = false;
            } else if c == b'\'' || c == b'"' {
                self.s.scan_simple_string(c);
                self.regex_ok = false;
                self.member_start = false;
            } else if c == b'`' {
                self.skip_template();
                self.regex_ok = false;
                self.member_start = false;
            } else if c == b'{' {
                self.handle_open_brace();
            } else if c == b'}' {
                self.handle_close_brace();
            } else if c == b';' {
                self.s.pos += 1;
                self.pending_scope = None;
                self.member_start = true;
                self.regex_ok = true;
                self.star_ok = true;
            } else if c == b'=' && self.s.peek_at(1) == b'>' {
                self.s.advance(2);
                let save = self.s.pos;
                let save_line = self.s.line;
                self.skip_ws();
                if !self.s.eof() && self.s.peek() == b'{' {
                    self.pending_scope = Some(Scope { data: K::Function, sym_idx: -1, open_line: self.s.line });
                } else {
                    self.s.pos = save;
                    self.s.line = save_line;
                }
                self.regex_ok = true;
                self.member_start = false;
            } else if c == b'@' {
                let (member_start, regex_ok) = (self.member_start, self.regex_ok);
                let (at, at_line) = (self.s.pos, self.s.line);
                if self.deco_budget > 0 && self.skip_decorator() {
                    self.member_start = member_start;
                    self.regex_ok = regex_ok;
                    self.star_ok = star_ok || member_start;
                    continue;
                }
                self.deco_budget -= self.s.pos as i64 - at as i64;
                self.s.pos = at + 1;
                self.s.line = at_line;
                self.regex_ok = false;
                self.member_start = false;
            } else if is_default_ident_start(c) || c == b'$' {
                let word = self.s.scan_ident_table(&TS, &TC);
                self.handle_ident(word);
            } else if c.is_ascii_digit() {
                while !self.s.eof() {
                    let cc = self.s.peek();
                    if !cc.is_ascii_digit() && cc != b'.' && cc != b'_' && cc != b'x' && cc != b'e' && cc != b'n' {
                        break;
                    }
                    self.s.pos += 1;
                }
                self.regex_ok = false;
                self.member_start = false;
            } else if c == b')' || c == b']' {
                self.s.pos += 1;
                self.regex_ok = false;
                self.member_start = false;
            } else if c == b'*' && star_ok && self.current_kind() == K::Class {
                self.s.pos += 1;
            } else {
                self.s.pos += 1;
                self.regex_ok = true;
                self.member_start = false;
            }
        }
    }

    fn handle_open_brace(&mut self) {
        self.s.pos += 1;
        let mut entry = Scope { data: K::Block, sym_idx: -1, open_line: self.s.line };
        if let Some(ps) = self.pending_scope.take() {
            entry = ps;
        }
        self.stack.push(entry);
        self.member_start = true;
        self.regex_ok = true;
        self.star_ok = true;
    }

    fn handle_close_brace(&mut self) {
        self.s.pos += 1;
        if let Some(e) = self.stack.pop() {
            if e.sym_idx >= 0 {
                self.result.symbols[e.sym_idx as usize].end_line = self.s.line;
            }
        }
        self.member_start = true;
        self.regex_ok = false;
        self.star_ok = true;
    }

    fn current_kind(&self) -> K {
        match self.stack.top() {
            Some(t) => t.data,
            None => K::File,
        }
    }

    fn in_function(&self) -> bool {
        self.stack.entries.iter().any(|e| e.data == K::Function)
    }

    fn handle_ident(&mut self, word: &'a [u8]) {
        let kind = self.current_kind();
        let at_member = self.member_start;

        if self.var_sym >= 0
            && matches!(
                word,
                b"class"
                    | b"interface"
                    | b"enum"
                    | b"namespace"
                    | b"module"
                    | b"type"
                    | b"import"
                    | b"export"
                    | b"const"
                    | b"let"
                    | b"var"
                    | b"if"
                    | b"else"
                    | b"for"
                    | b"while"
                    | b"do"
                    | b"switch"
                    | b"try"
                    | b"return"
                    | b"throw"
            )
        {
            self.var_sym = -1;
        }
        if !self.decl_kind.is_empty() && self.decl_depth == 0 {
            match word {
                b"interface" | b"enum" | b"export" | b"const" | b"let" | b"var" | b"if" | b"else" | b"for"
                | b"while" | b"do" | b"switch" | b"try" | b"return" | b"throw" => {
                    self.decl_kind = "";
                }
                b"import" => {
                    let src = self.s.src;
                    let mut i = self.s.pos;
                    while i < src.len() && (src[i] == b' ' || src[i] == b'\t') {
                        i += 1;
                    }
                    if i >= src.len() || (src[i] != b'(' && src[i] != b'.') {
                        self.decl_kind = "";
                    }
                }
                _ => {}
            }
        }

        match word {
            b"function" => return self.parse_function(),
            b"class" => return self.parse_class(),
            b"interface" => return self.parse_interface(),
            b"enum" => return self.parse_enum(),
            b"namespace" | b"module" => {
                if at_member {
                    return self.parse_namespace();
                }
            }
            b"type" => {
                if at_member && self.looks_like_type_alias() {
                    return self.parse_type_alias();
                }
            }
            b"const" | b"let" | b"var" => {
                if at_member && (kind == K::File || kind == K::Namespace) {
                    if word == b"const" && self.next_ident_is(b"enum") {
                        self.skip_ws();
                        self.s.scan_ident_table(&TS, &TC);
                        return self.parse_enum();
                    }
                    let k: &'static str = match word {
                        b"const" => "const",
                        b"let" => "let",
                        _ => "var",
                    };
                    return self.parse_var_decl(k);
                }
            }
            b"import" => {
                if at_member && kind == K::File {
                    return self.parse_import();
                }
            }
            b"export" => {
                if at_member && kind == K::File {
                    self.maybe_parse_re_export();
                }
                self.regex_ok = true;
                return;
            }
            b"default" | b"declare" | b"abstract" => {
                self.regex_ok = true;
                return;
            }
            _ => {}
        }

        if at_member && kind == K::Class {
            if word == b"constructor" {
                return self.parse_method(b"constructor");
            }
            if is_class_modifier(word) && !self.modifier_is_name() {
                self.regex_ok = true;
                self.star_ok = true;
                return;
            }
            if self.looks_like_method_after_name() {
                return self.parse_method(word);
            }
            self.skip_to_stmt_end();
            return;
        }

        self.regex_ok = matches!(
            word,
            b"return"
                | b"typeof"
                | b"void"
                | b"delete"
                | b"throw"
                | b"new"
                | b"in"
                | b"of"
                | b"instanceof"
                | b"yield"
                | b"await"
        );
        self.member_start = false;
    }

    fn modifier_is_name(&mut self) -> bool {
        let (save, save_line) = (self.s.pos, self.s.line);
        self.skip_ws();
        let c = self.s.peek();
        self.s.pos = save;
        self.s.line = save_line;
        matches!(c, b'(' | b'<' | b'=' | b';' | b':' | b'?' | b'!' | b'}')
    }

    fn next_ident_is(&mut self, want: &[u8]) -> bool {
        let (save, save_line) = (self.s.pos, self.s.line);
        self.skip_ws();
        let r = if self.s.eof() || !ts_ident_start(self.s.peek()) {
            false
        } else {
            self.s.scan_ident_table(&TS, &TC) == want
        };
        self.s.pos = save;
        self.s.line = save_line;
        r
    }

    fn looks_like_type_alias(&mut self) -> bool {
        let (save, save_line) = (self.s.pos, self.s.line);
        self.skip_ws();
        if self.s.eof() || !ts_ident_start(self.s.peek()) {
            self.s.pos = save;
            self.s.line = save_line;
            return false;
        }
        self.s.scan_ident_table(&TS, &TC);
        self.skip_ws();
        if !self.s.eof() && self.s.peek() == b'<' {
            self.s.skip_angles();
        }
        self.skip_ws();
        let ok = !self.s.eof() && self.s.peek() == b'=';
        self.s.pos = save;
        self.s.line = save_line;
        ok
    }

    fn looks_like_method_after_name(&mut self) -> bool {
        let (save, save_line) = (self.s.pos, self.s.line);
        self.skip_ws();
        if !self.s.eof() && self.s.peek() == b'<' {
            self.s.skip_angles();
        }
        self.skip_ws();
        let ok = !self.s.eof() && self.s.peek() == b'(';
        self.s.pos = save;
        self.s.line = save_line;
        ok
    }

    fn scan_name(&mut self) -> &'a [u8] {
        if !self.s.eof() && ts_ident_start(self.s.peek()) {
            self.s.scan_ident_table(&TS, &TC)
        } else {
            &[]
        }
    }

    fn parse_function(&mut self) {
        let start_line = self.s.line;
        self.skip_ws();
        if !self.s.eof() && self.s.peek() == b'*' {
            self.s.pos += 1;
            self.skip_ws();
        }
        let name = self.scan_name();
        let mut sym = -1i64;
        if !name.is_empty()
            && !self.in_function()
            && self.var_sym >= 0
            && self.result.symbols[self.var_sym as usize].name == name
            && self.result.symbols[self.var_sym as usize].parent == self.stack.nearest_sym()
        {
            sym = self.var_sym;
            self.result.symbols[sym as usize].typ = "function";
            self.var_sym = -1;
        } else if !name.is_empty() && !self.in_function() {
            let parent = self.stack.nearest_sym();
            sym = self.result.symbols.len() as i64;
            self.result.symbols.push(tsym("function", name, start_line, start_line, parent));
        }
        // Past the generics and parameter list, so a `{` in a parameter type
        // is not taken for the body.
        self.skip_ws();
        self.s.skip_angles();
        self.skip_ws();
        self.s.skip_balanced(b'(', b')', Some(ts_stmt_strings));
        self.pending_scope = Some(Scope { data: K::Function, sym_idx: sym, open_line: start_line });
        self.member_start = false;
        self.regex_ok = false;
    }

    fn parse_class(&mut self) {
        let start_line = self.s.line;
        self.skip_ws();
        let name = self.scan_name();
        let mut sym = -1i64;
        if !name.is_empty() && !self.in_function() {
            let parent = self.stack.nearest_sym();
            sym = self.result.symbols.len() as i64;
            self.result.symbols.push(tsym("class", name, start_line, 0, parent));
        }
        self.pending_scope = Some(Scope { data: K::Class, sym_idx: sym, open_line: start_line });
        self.member_start = false;
        self.regex_ok = false;
    }

    fn parse_braced_decl(&mut self, typ: &'static str) {
        let start_line = self.s.line;
        self.skip_ws();
        let name = self.scan_name();
        let mut sym = -1i64;
        if !name.is_empty() && !self.in_function() {
            let parent = self.stack.nearest_sym();
            sym = self.result.symbols.len() as i64;
            self.result.symbols.push(tsym(typ, name, start_line, 0, parent));
        }
        self.skip_to_brace_end();
        if sym >= 0 {
            self.result.symbols[sym as usize].end_line = self.s.line;
        }
        self.member_start = false;
        self.regex_ok = false;
    }

    fn parse_interface(&mut self) {
        self.parse_braced_decl("interface")
    }

    fn parse_enum(&mut self) {
        self.parse_braced_decl("enum")
    }

    fn parse_namespace(&mut self) {
        let start_line = self.s.line;
        self.skip_ws();
        let name = self.scan_name();
        let mut sym = -1i64;
        if !name.is_empty() && !self.in_function() {
            let parent = self.stack.nearest_sym();
            sym = self.result.symbols.len() as i64;
            self.result.symbols.push(tsym("namespace", name, start_line, 0, parent));
        }
        self.pending_scope = Some(Scope { data: K::Namespace, sym_idx: sym, open_line: start_line });
        self.member_start = false;
        self.regex_ok = false;
    }

    fn parse_type_alias(&mut self) {
        let start_line = self.s.line;
        self.skip_ws();
        let name = self.scan_name();
        if !name.is_empty() && !self.in_function() {
            let parent = self.stack.nearest_sym();
            self.result.symbols.push(tsym("type", name, start_line, start_line, parent));
        }
        self.member_start = false;
        self.regex_ok = true;
    }

    fn parse_var_decl(&mut self, kind: &'static str) {
        if !self.in_function() {
            self.decl_kind = kind;
            self.decl_depth = 0;
            self.parse_declarator(self.s.line, true);
        }
        self.member_start = false;
        self.regex_ok = true;
    }

    fn parse_declarator(&mut self, mut start_line: i64, first: bool) {
        self.skip_ws();
        if self.s.eof() {
            return;
        }
        let (save, save_line) = (self.s.pos, self.s.line);
        if !first {
            start_line = save_line;
        }
        let parent = self.stack.nearest_sym();
        let c = self.s.peek();
        if ts_ident_start(c) {
            let name = self.s.scan_ident_table(&TS, &TC);
            let src = self.s.src;
            let mut after = self.s.pos;
            while after < src.len() && (src[after] == b' ' || src[after] == b'\t' || src[after] == b'\r') {
                after += 1;
            }
            let mut next = b'\n';
            if after < src.len() {
                next = src[after];
            }
            if next == b'!' && after + 1 < src.len() && src[after + 1] == b':' {
                next = b':';
                after += 1;
            }
            match next {
                b'=' | b',' | b';' | b':' | b'\n' => {}
                _ => {
                    if !first {
                        self.s.pos = save;
                        self.s.line = save_line;
                        return;
                    }
                }
            }
            self.var_sym = self.result.symbols.len() as i64;
            self.var_depth = 0;
            let end_line = self.s.statement_end_line(Some(ts_stmt_strings));
            self.result.symbols.push(tsym(self.decl_kind, name, start_line, end_line, parent));
            if next == b':' && self.decl_budget > 0 {
                self.s.pos = after + 1;
                self.skip_type_annotation();
            }
        } else if (c == b'{' || c == b'[') && self.decl_budget > 0 {
            let mut names: Vec<&'a [u8]> = Vec::new();
            let mut ok = self.parse_pattern(&mut names, 0);
            let end_line = self.s.line;
            if ok {
                ok = self.pattern_init_follows();
            }
            if !ok {
                self.decl_budget -= self.s.pos as i64 - save as i64;
                self.s.pos = save;
                self.s.line = save_line;
                return;
            }
            self.var_sym = -1;
            for name in names {
                self.result.symbols.push(tsym(self.decl_kind, name, start_line, end_line, parent));
            }
        }
    }

    fn pattern_init_follows(&mut self) -> bool {
        self.skip_ws();
        if !self.s.eof() && self.s.peek() == b':' {
            self.s.pos += 1;
            if !self.skip_type_annotation() {
                return false;
            }
        }
        !self.s.eof() && self.s.peek() == b'=' && self.s.peek_at(1) != b'='
    }

    fn parse_pattern(&mut self, names: &mut Vec<&'a [u8]>, depth: i64) -> bool {
        if depth > 64 {
            return false;
        }
        let open = self.s.peek();
        let close = if open == b'[' { b']' } else { b'}' };
        self.s.pos += 1;
        loop {
            self.skip_ws();
            if self.s.eof() {
                return false;
            }
            let c = self.s.peek();
            if c == close {
                self.s.pos += 1;
                return true;
            }
            if open == b'[' && c == b',' {
                self.s.pos += 1;
                continue;
            }
            let mut target = true;
            if c == b'.' && self.s.peek_at(1) == b'.' && self.s.peek_at(2) == b'.' {
                self.s.advance(3);
            } else if open == b'{' {
                if ts_ident_start(c) {
                    let key = self.s.scan_ident_table(&TS, &TC);
                    self.skip_ws();
                    if self.s.eof() || self.s.peek() != b':' {
                        names.push(key);
                        target = false;
                    }
                } else if c == b'\'' || c == b'"' {
                    self.s.scan_simple_string(c);
                } else if c.is_ascii_digit() {
                    while !self.s.eof() && (ts_ident_cont(self.s.peek()) || self.s.peek() == b'.') {
                        self.s.pos += 1;
                    }
                } else if c == b'[' {
                    self.s.pos += 1;
                    if !self.skip_expr(b']') {
                        return false;
                    }
                } else {
                    return false;
                }
                if target {
                    self.skip_ws();
                    if self.s.eof() || self.s.peek() != b':' {
                        return false;
                    }
                    self.s.pos += 1;
                }
            }
            if target {
                self.skip_ws();
                if self.s.eof() {
                    return false;
                }
                let c = self.s.peek();
                if ts_ident_start(c) {
                    let n = self.s.scan_ident_table(&TS, &TC);
                    names.push(n);
                } else if c == b'{' || c == b'[' {
                    if !self.parse_pattern(names, depth + 1) {
                        return false;
                    }
                } else {
                    return false;
                }
            }
            self.skip_ws();
            if self.s.eof() {
                return false;
            }
            let c = self.s.peek();
            if c == b'=' && self.s.peek_at(1) != b'=' && self.s.peek_at(1) != b'>' {
                self.s.pos += 1;
                if !self.skip_expr(b',') && (self.s.eof() || self.s.peek() != close) {
                    return false;
                }
            } else if c == b',' {
                self.s.pos += 1;
            } else if c != close {
                return false;
            }
        }
    }

    fn skip_type_annotation(&mut self) -> bool {
        let (save, save_line) = (self.s.pos, self.s.line);
        let mut depth = 0i64;
        let mut last = b':';
        while !self.s.eof() {
            let c = self.s.peek();
            if c == b'=' && self.s.peek_at(1) == b'>' {
                self.s.advance(2);
                last = b'>';
                continue;
            } else if depth == 0 && (c == b'=' || c == b',' || c == b';') {
                return true;
            } else if c == b'(' || c == b'[' || c == b'{' || c == b'<' {
                depth += 1;
                self.s.pos += 1;
            } else if c == b')' || c == b']' || c == b'}' || c == b'>' {
                if depth == 0 {
                    return true;
                }
                depth -= 1;
                self.s.pos += 1;
            } else if c == b'\n' {
                if depth == 0 && last != b'|' && last != b'&' && last != b':' {
                    let (nl, nl_line) = (self.s.pos, self.s.line);
                    self.skip_ws();
                    let next = self.s.peek();
                    if next != b'|' && next != b'&' {
                        self.s.pos = nl;
                        self.s.line = nl_line;
                        return true;
                    }
                    continue;
                }
                self.s.next();
                continue;
            } else if c == b' ' || c == b'\t' || c == b'\r' {
                self.s.pos += 1;
                continue;
            } else if c == b'/' && self.s.peek_at(1) == b'/' {
                self.s.skip_line_comment();
                continue;
            } else if c == b'/' && self.s.peek_at(1) == b'*' {
                self.s.advance(2);
                self.s.skip_block_comment(b"*/");
                continue;
            } else if c == b'\'' || c == b'"' {
                self.s.scan_simple_string(c);
            } else if c == b'`' {
                self.skip_template();
            } else {
                self.s.pos += 1;
            }
            last = c;
        }
        self.decl_budget -= self.s.pos as i64 - save as i64;
        self.s.pos = save;
        self.s.line = save_line;
        false
    }

    fn track_decl(&mut self, c: u8) -> bool {
        match c {
            b'<' => {
                let src = self.s.src;
                let i = self.s.pos;
                if self.decl_depth != 0
                    || i < self.decl_angle_end
                    || (i > 0 && src[i - 1] == b'<')
                    || self.s.peek_at(1) == b'<'
                    || self.s.peek_at(1) == b'='
                {
                    return false;
                }
                if self.angle_no_from < i && i < self.angle_no_to {
                    self.decl_angle_end = self.angle_no_to;
                    return false;
                }
                if let Some(end) = self.angle_end() {
                    self.decl_angle_end = end;
                }
            }
            b'(' | b'[' | b'{' => self.decl_depth += 1,
            b')' | b']' | b'}' => {
                self.decl_depth -= 1;
                if self.decl_depth < 0 {
                    self.decl_kind = "";
                }
            }
            b';' => {
                if self.decl_depth == 0 {
                    self.decl_kind = "";
                }
            }
            b'\n' => {
                if self.decl_depth == 0
                    && self.s.pos >= self.decl_cont_to
                    && self.s.pos >= self.decl_angle_end
                    && !self.decl_continues()
                {
                    self.decl_kind = "";
                }
            }
            b',' if self.decl_depth == 0 && self.s.pos >= self.decl_angle_end => {
                self.s.pos += 1;
                self.parse_declarator(self.s.line, false);
                self.member_start = false;
                self.regex_ok = true;
                return true;
            }
            _ => {}
        }
        false
    }

    fn decl_continues(&mut self) -> bool {
        let src = self.s.src;
        let mut i = self.s.pos as i64 - 1;
        while i >= 0 && matches!(src[i as usize], b' ' | b'\t' | b'\r') {
            i -= 1;
        }
        if i >= 0 {
            let iu = i as usize;
            match src[iu] {
                b'=' | b',' | b'?' | b':' | b'|' | b'&' | b'*' | b'%' | b'.' => return true,
                b'+' | b'-' => return i == 0 || src[iu - 1] != src[iu],
                b'>' => return i > 0 && src[iu - 1] == b'=',
                _ => {}
            }
        }
        let (save, save_line) = (self.s.pos, self.s.line);
        self.skip_ws();
        let (next, next_pos) = (self.s.peek(), self.s.pos);
        self.s.pos = save;
        self.s.line = save_line;
        if matches!(next, b',' | b'.' | b'?' | b':' | b'|' | b'&' | b'*' | b'=' | b'%') {
            self.decl_cont_to = next_pos;
            return true;
        }
        false
    }

    fn angle_end(&mut self) -> Option<usize> {
        let src = self.s.src;
        let start = self.s.pos;
        let (mut angles, mut depth) = (0i64, 0i64);
        let mut last = 0u8;
        let mut i = start;
        'scan: while i < src.len() {
            let c = src[i];
            match c {
                b'<' => angles += 1,
                b'>' => {
                    if last == b'=' && src[i - 1] == b'=' {
                        // '=>'
                    } else {
                        if i + 1 < src.len() && src[i + 1] == b'=' {
                            break 'scan;
                        }
                        angles -= 1;
                        if angles == 0 {
                            return Some(i + 1);
                        }
                    }
                }
                b'(' | b'[' | b'{' => depth += 1,
                b')' | b']' | b'}' => {
                    depth -= 1;
                    if depth < 0 {
                        break 'scan;
                    }
                }
                b';' => {
                    if depth == 0 {
                        break 'scan;
                    }
                }
                b'&' | b'|' => {
                    if i + 1 < src.len() && src[i + 1] == c {
                        break 'scan;
                    }
                }
                b'\n' => {
                    if depth == 0 && last != b',' && last != b'<' && last != b'|' && last != b'&' {
                        break 'scan;
                    }
                }
                b'\'' | b'"' | b'`' => {
                    i += 1;
                    while i < src.len() && src[i] != c {
                        if src[i] == b'\n' && c != b'`' {
                            i -= 1;
                            break;
                        }
                        if src[i] == b'\\' {
                            i += 1;
                        }
                        i += 1;
                    }
                }
                b'/' => {
                    if i + 1 < src.len() && src[i + 1] == b'/' {
                        while i < src.len() && src[i] != b'\n' {
                            i += 1;
                        }
                        i -= 1;
                        i += 1;
                        continue;
                    }
                    if i + 1 < src.len() && src[i + 1] == b'*' {
                        i += 2;
                        while i + 1 < src.len() && !(src[i] == b'*' && src[i + 1] == b'/') {
                            i += 1;
                        }
                        i += 1;
                        i += 1;
                        continue;
                    }
                }
                _ => {}
            }
            if c != b' ' && c != b'\t' && c != b'\r' && c != b'\n' {
                last = c;
            }
            i += 1;
        }
        self.angle_no_from = start;
        self.angle_no_to = i.min(src.len());
        None
    }

    fn parse_method(&mut self, name: &[u8]) {
        let start_line = self.s.line;
        self.skip_ws();
        if !self.s.eof() && self.s.peek() == b'<' {
            self.s.skip_angles();
        }
        self.skip_ws();
        if self.s.eof() || self.s.peek() != b'(' {
            self.skip_to_stmt_end();
            return;
        }
        let parent = self.stack.nearest_sym();
        let sym = self.result.symbols.len();
        self.result.symbols.push(tsym("method", name, start_line, 0, parent));
        self.s.pos += 1;
        if !self.skip_to_close(b')') {
            self.result.symbols[sym].end_line = self.s.line;
            return;
        }
        while !self.s.eof() {
            let c = self.s.peek();
            if c == b'{' {
                self.pending_scope = Some(Scope { data: K::Function, sym_idx: sym as i64, open_line: start_line });
                self.member_start = false;
                self.regex_ok = false;
                return;
            } else if c == b';' || c == b'\n' {
                self.result.symbols[sym].end_line = self.s.line;
                return;
            } else if c == b'/' && self.s.peek_at(1) == b'/' {
                self.s.skip_line_comment();
            } else if c == b'/' && self.s.peek_at(1) == b'*' {
                self.s.advance(2);
                self.s.skip_block_comment(b"*/");
            } else if c == b'\'' || c == b'"' {
                self.s.scan_simple_string(c);
            } else if c == b'`' {
                self.skip_template();
            } else {
                self.s.pos += 1;
            }
        }
    }

    fn maybe_parse_re_export(&mut self) {
        let (saved_pos, saved_line) = (self.s.pos, self.s.line);
        self.skip_ws();
        if self.s.eof() {
            self.s.pos = saved_pos;
            self.s.line = saved_line;
            return;
        }
        let src = self.s.src;
        if self.s.pos + 4 < src.len() && &src[self.s.pos..self.s.pos + 4] == b"type" {
            let mut next = self.s.pos + 4;
            while next < src.len() && (src[next] == b' ' || src[next] == b'\t') {
                next += 1;
            }
            if next < src.len() && src[next] == b'{' {
                self.s.pos = next;
            }
        }
        let c = self.s.peek();
        if c != b'{' && c != b'*' {
            self.s.pos = saved_pos;
            self.s.line = saved_line;
            return;
        }
        let mut depth = 0i64;
        while !self.s.eof() {
            let c = self.s.peek();
            if c == b';' || (c == b'\n' && depth == 0) {
                break;
            }
            if c == b'{' {
                depth += 1;
                self.s.pos += 1;
                continue;
            }
            if c == b'}' {
                depth -= 1;
                self.s.pos += 1;
                continue;
            }
            if c == b'\'' || c == b'"' {
                let quote = c;
                self.s.pos += 1;
                let start = self.s.pos;
                while !self.s.eof() && self.s.peek() != quote && self.s.peek() != b'\n' {
                    self.s.pos += 1;
                }
                let path = src[start..self.s.pos].to_vec();
                if !self.s.eof() && self.s.peek() == quote {
                    self.s.pos += 1;
                }
                self.result.imports.push(TSImport { path, line: saved_line });
                return;
            }
            self.s.pos += 1;
        }
        self.s.pos = saved_pos;
        self.s.line = saved_line;
    }

    fn parse_import(&mut self) {
        let start_line = self.s.line;
        while !self.s.eof() {
            let c = self.s.peek();
            if c == b';' {
                return;
            }
            if c == b'\n' {
                self.s.next();
                continue;
            }
            if c == b'/' && self.s.peek_at(1) == b'/' {
                self.s.skip_line_comment();
                continue;
            }
            if c == b'\'' || c == b'"' {
                let quote = c;
                self.s.pos += 1;
                let start = self.s.pos;
                while !self.s.eof() && self.s.peek() != quote && self.s.peek() != b'\n' {
                    self.s.pos += 1;
                }
                let path = self.s.src[start..self.s.pos].to_vec();
                if !self.s.eof() && self.s.peek() == quote {
                    self.s.pos += 1;
                }
                self.result.imports.push(TSImport { path, line: start_line });
                return;
            }
            self.s.pos += 1;
        }
    }

    fn skip_decorator(&mut self) -> bool {
        self.s.pos += 1;
        if self.s.peek() == b'(' {
            self.s.pos += 1;
            return self.skip_to_close(b')');
        }
        loop {
            if self.s.eof() || !ts_ident_start(self.s.peek()) {
                return true;
            }
            self.s.scan_ident_table(&TS, &TC);
            if self.s.peek() != b'.' || !ts_ident_start(self.s.peek_at(1)) {
                break;
            }
            self.s.pos += 1;
        }
        let (save, save_line) = (self.s.pos, self.s.line);
        while self.s.peek() == b' ' || self.s.peek() == b'\t' {
            self.s.pos += 1;
        }
        let angles = self.s.peek() == b'<';
        if angles {
            self.s.skip_angles();
        }
        if self.s.peek() != b'(' {
            if angles {
                return false;
            }
            self.s.pos = save;
            self.s.line = save_line;
            return true;
        }
        self.s.pos += 1;
        self.skip_to_close(b')')
    }

    fn skip_to_brace_end(&mut self) {
        while !self.s.eof() {
            let c = self.s.peek();
            if c == b'{' {
                self.s.pos += 1;
                self.skip_to_close(b'}');
                return;
            }
            if c == b';' || c == b'\n' {
                self.s.next();
                return;
            }
            self.s.pos += 1;
        }
    }

    fn skip_to_stmt_end(&mut self) {
        if self.skip_expr(0) {
            self.member_start = true;
            self.star_ok = self.s.src[self.s.pos - 1] == b';';
        }
    }

    fn skip_expr(&mut self, close: u8) -> bool {
        self.run_skip(SkipFrame::Expr { close, depth: 0, operand: close != 0 })
    }

    fn skip_to_close(&mut self, close: u8) -> bool {
        while !self.skip_expr(close) {
            if self.s.eof() || self.s.peek() == b'}' {
                return false;
            }
            self.s.pos += 1;
        }
        true
    }

    fn skip_template(&mut self) -> bool {
        self.s.pos += 1;
        self.run_skip(SkipFrame::Template)
    }

    /// Iterative state machine unifying `skip_expr`, `skip_template`, and
    /// `skip_jsx_element` so arbitrarily nested `${…}` / JSX uses O(1) stack.
    fn run_skip(&mut self, initial: SkipFrame<'a>) -> bool {
        let outer_jsx_base = self.jsx_open.len();
        let mut stack = vec![initial];
        let mut last_ok = true;
        while let Some(frame) = stack.last_mut() {
            match frame {
                SkipFrame::Expr { close, depth, operand } => {
                    let close = *close;
                    let mut done: Option<bool> = None;
                    let mut push: Option<SkipFrame<'a>> = None;
                    while !self.s.eof() {
                        let c = self.s.peek();
                        if (close == 0 && *depth == 0 && (c == b';' || c == b'\n'))
                            || (close == b',' && *depth == 0 && c == b',')
                        {
                            self.s.next();
                            done = Some(true);
                            break;
                        } else if c == b' ' || c == b'\t' || c == b'\r' || c == b'\n' {
                            self.s.next();
                        } else if c == b'{' || c == b'(' || c == b'[' {
                            *depth += 1;
                            self.s.pos += 1;
                            *operand = true;
                        } else if c == b'}' || c == b')' || c == b']' {
                            if *depth == 0 {
                                if c != close {
                                    done = Some(false);
                                    break;
                                }
                                self.s.pos += 1;
                                done = Some(true);
                                break;
                            }
                            *depth -= 1;
                            self.s.pos += 1;
                            *operand = false;
                        } else if c == b'\'' || c == b'"' {
                            self.s.scan_simple_string(c);
                            *operand = false;
                        } else if c == b'`' {
                            self.s.pos += 1;
                            *operand = false;
                            push = Some(SkipFrame::Template);
                            break;
                        } else if c == b'/' && self.s.peek_at(1) == b'/' {
                            self.s.skip_line_comment();
                        } else if c == b'/' && self.s.peek_at(1) == b'*' {
                            self.s.advance(2);
                            self.s.skip_block_comment(b"*/");
                        } else if c == b'/' && *operand && self.regex_closes_on_line() {
                            self.s.scan_slash_regex();
                            *operand = false;
                        } else if c == b'<' && *operand && self.jsx {
                            if self.probing && looks_like_jsx(self.s.src, self.s.pos) {
                                *operand = false;
                                push = Some(SkipFrame::JsxTags { base: self.jsx_open.len(), phase: JsxPhase::Tag });
                                break;
                            } else if !self.probing && self.skip_jsx() {
                                *operand = false;
                            } else {
                                self.s.pos += 1;
                            }
                        } else if ts_ident_start(c) {
                            let w = self.s.scan_ident_table(&TS, &TC);
                            *operand = operand_after_word(w);
                        } else if c.is_ascii_digit() {
                            while !self.s.eof() && (ts_ident_cont(self.s.peek()) || self.s.peek() == b'.') {
                                self.s.pos += 1;
                            }
                            *operand = false;
                        } else {
                            self.s.pos += 1;
                            *operand = true;
                        }
                    }
                    if let Some(p) = push {
                        stack.push(p);
                        continue;
                    }
                    let ok = done.unwrap_or(false);
                    stack.pop();
                    last_ok = ok;
                    if !ok && self.probing {
                        self.jsx_open.truncate(outer_jsx_base);
                        return false;
                    }
                }
                SkipFrame::Template => {
                    let mut done: Option<bool> = None;
                    let mut push: Option<SkipFrame<'a>> = None;
                    while !self.s.eof() {
                        let c = self.s.peek();
                        if c == b'`' {
                            self.s.pos += 1;
                            done = Some(true);
                            break;
                        } else if c == b'\\' {
                            self.s.next();
                            self.s.next();
                        } else if c == b'$' && self.s.peek_at(1) == b'{' {
                            self.s.advance(2);
                            push = Some(SkipFrame::Expr { close: b'}', depth: 0, operand: true });
                            break;
                        } else {
                            self.s.next();
                        }
                    }
                    if let Some(p) = push {
                        stack.push(p);
                        continue;
                    }
                    let ok = done.unwrap_or(false);
                    stack.pop();
                    last_ok = ok;
                    if !ok && self.probing {
                        self.jsx_open.truncate(outer_jsx_base);
                        return false;
                    }
                }
                SkipFrame::JsxTags { base, phase } => {
                    let base = *base;
                    match *phase {
                        JsxPhase::Tag => {
                            self.s.pos += 1;
                            self.skip_jsx_space();
                            if !self.s.eof() && self.s.peek() == b'/' {
                                self.s.pos += 1;
                                self.skip_jsx_space();
                                let name = self.scan_jsx_name();
                                self.skip_jsx_space();
                                let n = self.jsx_open.len();
                                if self.s.eof() || self.s.peek() != b'>' || n == base || self.jsx_open[n - 1] != name {
                                    self.jsx_open.truncate(outer_jsx_base);
                                    return false;
                                }
                                self.s.pos += 1;
                                self.jsx_open.truncate(n - 1);
                                *phase = JsxPhase::AfterTag;
                            } else {
                                let name = self.scan_jsx_name();
                                if !name.is_empty() {
                                    self.skip_jsx_space();
                                    if !self.s.eof() && self.s.peek() == b'<' && !self.skip_jsx_type_args() {
                                        self.jsx_open.truncate(outer_jsx_base);
                                        return false;
                                    }
                                }
                                *phase = JsxPhase::AfterTag;
                                stack.push(SkipFrame::JsxTag { name });
                            }
                        }
                        JsxPhase::AfterTag => {
                            if self.jsx_open.len() == base {
                                stack.pop();
                                last_ok = true;
                            } else {
                                *phase = JsxPhase::Text;
                            }
                        }
                        JsxPhase::Text => {
                            let mut push = None;
                            loop {
                                if self.s.eof() {
                                    self.jsx_open.truncate(outer_jsx_base);
                                    return false;
                                }
                                let c = self.s.peek();
                                if c == b'<' {
                                    *phase = JsxPhase::Tag;
                                    break;
                                }
                                if c == b'{' {
                                    self.s.pos += 1;
                                    push = Some(SkipFrame::Expr { close: b'}', depth: 0, operand: true });
                                    break;
                                }
                                self.s.next();
                            }
                            if let Some(p) = push {
                                stack.push(p);
                            }
                        }
                    }
                }
                SkipFrame::JsxTag { name } => {
                    let name = *name;
                    let mut done = false;
                    let mut push: Option<SkipFrame<'a>> = None;
                    loop {
                        self.skip_jsx_space();
                        if self.s.eof() {
                            self.jsx_open.truncate(outer_jsx_base);
                            return false;
                        }
                        let c = self.s.peek();
                        if c == b'/' && self.s.peek_at(1) == b'*' {
                            self.s.advance(2);
                            self.s.skip_block_comment(b"*/");
                        } else if c == b'/' && self.s.peek_at(1) == b'/' {
                            self.s.skip_line_comment();
                        } else if c == b'>' {
                            self.s.pos += 1;
                            self.jsx_open.push(name);
                            done = true;
                            break;
                        } else if c == b'/' && self.s.peek_at(1) == b'>' {
                            self.s.pos += 2;
                            done = true;
                            break;
                        } else if c == b'{' {
                            self.s.pos += 1;
                            push = Some(SkipFrame::Expr { close: b'}', depth: 0, operand: true });
                            break;
                        } else if ts_ident_start(c) {
                            self.scan_jsx_name();
                            self.skip_jsx_space();
                            if self.s.eof() || self.s.peek() != b'=' {
                                continue;
                            }
                            self.s.pos += 1;
                            self.skip_jsx_space();
                            if self.s.eof() {
                                self.jsx_open.truncate(outer_jsx_base);
                                return false;
                            }
                            let v = self.s.peek();
                            match v {
                                b'"' | b'\'' => {
                                    self.s.pos += 1;
                                    while !self.s.eof() && self.s.peek() != v {
                                        self.s.next();
                                    }
                                    if self.s.eof() {
                                        self.jsx_open.truncate(outer_jsx_base);
                                        return false;
                                    }
                                    self.s.pos += 1;
                                }
                                b'{' => {
                                    self.s.pos += 1;
                                    push = Some(SkipFrame::Expr { close: b'}', depth: 0, operand: true });
                                    break;
                                }
                                b'<' => {
                                    if !looks_like_jsx(self.s.src, self.s.pos) {
                                        self.jsx_open.truncate(outer_jsx_base);
                                        return false;
                                    }
                                    push = Some(SkipFrame::JsxTags { base: self.jsx_open.len(), phase: JsxPhase::Tag });
                                    break;
                                }
                                _ => {
                                    self.jsx_open.truncate(outer_jsx_base);
                                    return false;
                                }
                            }
                        } else {
                            self.jsx_open.truncate(outer_jsx_base);
                            return false;
                        }
                    }
                    if let Some(p) = push {
                        stack.push(p);
                    } else if done {
                        stack.pop();
                        last_ok = true;
                    }
                }
            }
        }
        last_ok
    }

    fn skip_ws(&mut self) {
        while !self.s.eof() {
            let c = self.s.peek();
            if c == b' ' || c == b'\t' || c == b'\r' {
                self.s.pos += 1;
                continue;
            }
            if c == b'\n' {
                self.s.next();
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

    fn regex_closes_on_line(&mut self) -> bool {
        let src = self.s.src;
        let pos = self.s.pos;
        if self.regex_no_close_from < pos && pos < self.regex_no_close {
            let mut i = pos + 1;
            while i < self.regex_no_close {
                match src[i] {
                    b'\\' => i += 1,
                    b'[' | b']' => return false,
                    b'/' => return true,
                    _ => {}
                }
                i += 1;
            }
            return false;
        }
        let mut in_class = false;
        let mut i = pos + 1;
        while i < src.len() {
            match src[i] {
                b'\n' => {
                    self.regex_no_close_from = pos;
                    self.regex_no_close = i;
                    return false;
                }
                b'\\' => {
                    if i + 1 < src.len() && src[i + 1] == b'\n' {
                        self.regex_no_close_from = pos;
                        self.regex_no_close = i;
                        return false;
                    }
                    i += 1;
                }
                b'[' => in_class = true,
                b']' => in_class = false,
                b'/' if !in_class => {
                    return true;
                }
                _ => {}
            }
            i += 1;
        }
        self.regex_no_close_from = pos;
        self.regex_no_close = src.len();
        false
    }

    fn skip_jsx(&mut self) -> bool {
        if self.probe_budget <= 0 || !looks_like_jsx(self.s.src, self.s.pos) {
            return false;
        }
        let (save, save_line) = (self.s.pos, self.s.line);
        let base = self.jsx_open.len();
        self.probing = true;
        let ok = self.run_skip(SkipFrame::JsxTags { base, phase: JsxPhase::Tag });
        self.jsx_open.truncate(base);
        self.probing = false;
        if ok {
            return true;
        }
        self.probe_budget -= self.s.pos as i64 - save as i64;
        self.s.pos = save;
        self.s.line = save_line;
        false
    }

    fn scan_jsx_name(&mut self) -> &'a [u8] {
        let start = self.s.pos;
        while !self.s.eof() && jsx_name_cont(self.s.peek()) {
            self.s.pos += 1;
        }
        &self.s.src[start..self.s.pos]
    }

    fn skip_jsx_type_args(&mut self) -> bool {
        let mut depth = 0i64;
        while !self.s.eof() {
            let c = self.s.peek();
            if c == b'<' {
                depth += 1;
            } else if c == b'>' && self.s.src[self.s.pos - 1] != b'=' {
                depth -= 1;
                if depth == 0 {
                    self.s.pos += 1;
                    return true;
                }
            }
            self.s.next();
        }
        false
    }

    fn skip_jsx_space(&mut self) {
        while !self.s.eof() {
            match self.s.peek() {
                b' ' | b'\t' | b'\r' | b'\n' => self.s.next(),
                _ => return,
            }
        }
    }
}

#[derive(Clone, Copy)]
enum JsxPhase {
    Tag,
    AfterTag,
    Text,
}

enum SkipFrame<'a> {
    Expr { close: u8, depth: i64, operand: bool },
    Template,
    JsxTags { base: usize, phase: JsxPhase },
    JsxTag { name: &'a [u8] },
}
