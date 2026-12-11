//! The Python parser.
use crate::lexkit::{Scanner, DEFAULT_IDENT_CONT as IC, DEFAULT_IDENT_START as IS};
use crate::types::RawSym;

pub struct PyImport {
    pub path: Vec<u8>,
    pub line: i64,
}

pub struct PyResult {
    pub symbols: Vec<RawSym>,
    pub imports: Vec<PyImport>,
}

struct PyScope {
    indent: i64,
    sym_idx: i64,
}

struct PyParser<'a> {
    s: Scanner<'a>,
    result: PyResult,
    stack: Vec<PyScope>,
    at_line_start: bool,
}

fn psym(typ: &'static str, name: &[u8], start: i64, end: i64, parent: i64) -> RawSym {
    RawSym { typ, name: name.to_vec(), start_line: start, end_line: end, parent, receiver: Vec::new() }
}

pub fn parse_python(src: &[u8]) -> PyResult {
    let mut p = PyParser {
        s: Scanner::new(src),
        result: PyResult { symbols: Vec::new(), imports: Vec::new() },
        stack: Vec::new(),
        at_line_start: true,
    };
    p.run();
    let last_line = p.last_code_line(src.len(), p.s.line);
    while let Some(sc) = p.stack.pop() {
        if sc.sym_idx >= 0 && p.result.symbols[sc.sym_idx as usize].end_line == 0 {
            let sym = &mut p.result.symbols[sc.sym_idx as usize];
            sym.end_line = if last_line < sym.start_line { sym.start_line } else { last_line };
        }
    }
    p.result
}

impl<'a> PyParser<'a> {
    fn last_code_line(&self, pos: usize, mut line: i64) -> i64 {
        let src = self.s.src;
        let mut end = pos;
        loop {
            let mut start = end;
            while start > 0 && src[start - 1] != b'\n' {
                start -= 1;
            }
            let mut j = start;
            while j < end && matches!(src[j], b' ' | b'\t' | b'\r' | 0x0c) {
                j += 1;
            }
            if j < end && src[j] != b'#' {
                return line;
            }
            if start == 0 {
                return line;
            }
            end = start - 1;
            line -= 1;
        }
    }

    fn run(&mut self) {
        while !self.s.eof() {
            if self.at_line_start {
                self.handle_line_start();
                continue;
            }
            let c = self.s.peek();
            if c == b'\n' {
                self.s.next();
                self.at_line_start = true;
            } else if c == b'#' {
                self.s.skip_line_comment();
            } else if c == b'\'' || c == b'"' {
                self.scan_py_string();
            } else if IS[c as usize] {
                self.s.pos += 1;
                while self.s.pos < self.s.src.len() && IC[self.s.src[self.s.pos] as usize] {
                    self.s.pos += 1;
                }
            } else if c.is_ascii_digit() {
                while !self.s.eof()
                    && (self.s.peek().is_ascii_digit() || self.s.peek() == b'.' || self.s.peek() == b'_')
                {
                    self.s.pos += 1;
                }
            } else {
                self.s.pos += 1;
            }
        }
    }

    fn scan_py_string(&mut self) {
        let c = self.s.peek();
        if c != b'"' && c != b'\'' {
            return;
        }
        if self.s.peek_at(1) == c && self.s.peek_at(2) == c {
            let quote = c;
            self.s.advance(3);
            while !self.s.eof() {
                if self.s.peek() == quote && self.s.peek_at(1) == quote && self.s.peek_at(2) == quote {
                    self.s.advance(3);
                    return;
                }
                if self.s.peek() == b'\\' && self.s.pos + 1 < self.s.src.len() {
                    if self.s.peek_at(1) == b'\n' {
                        self.s.line += 1;
                    }
                    self.s.pos += 2;
                    continue;
                }
                self.s.next();
            }
            return;
        }
        self.s.scan_simple_string(c);
    }

    fn handle_line_start(&mut self) {
        let indent = self.measure_indent();
        if self.s.eof() {
            return;
        }
        let mut c = self.s.peek();
        if c == b'\r' && self.s.peek_at(1) == b'\n' {
            self.s.pos += 1;
            c = b'\n';
        }
        if c == b'\n' {
            self.s.next();
            return;
        }
        if c == b'#' {
            self.s.skip_line_comment();
            return;
        }
        self.at_line_start = false;
        self.pop_above(indent);
        if c == b'@' {
            while !self.s.eof() && self.s.peek() != b'\n' {
                self.s.pos += 1;
            }
            return;
        }
        if !IS[c as usize] {
            return;
        }
        let start_line = self.s.line;
        let word = self.s.scan_ident_table(&IS, &IC);
        match word {
            b"def" => self.parse_def(indent),
            b"async" => {
                self.s.skip_spaces();
                let next = self.s.scan_ident_table(&IS, &IC);
                if next == b"def" {
                    self.parse_def(indent);
                }
            }
            b"class" => self.parse_class(indent),
            b"import" => self.parse_import(),
            b"from" => self.parse_from_import(),
            b"type" => {
                if !self.parse_type_alias(start_line) {
                    self.maybe_parse_module_assignment(b"type", start_line);
                }
            }
            _ => self.maybe_parse_module_assignment(word, start_line),
        }
    }

    fn top_sym(&self) -> i64 {
        match self.stack.last() {
            Some(sc) => sc.sym_idx,
            None => -1,
        }
    }

    fn parse_type_alias(&mut self, start_line: i64) -> bool {
        let (pos, line) = (self.s.pos, self.s.line);
        self.s.skip_spaces();
        if self.s.eof() || !IS[self.s.peek() as usize] {
            self.s.pos = pos;
            self.s.line = line;
            return false;
        }
        let name = self.s.scan_ident_table(&IS, &IC);
        self.s.skip_spaces();
        if !self.s.eof() && self.s.peek() == b'[' {
            let mut depth = 0;
            while !self.s.eof() {
                let c = self.s.peek();
                if c == b'\n' {
                    break;
                }
                self.s.pos += 1;
                if c == b'[' {
                    depth += 1;
                } else if c == b']' {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
            }
            self.s.skip_spaces();
        }
        if self.s.eof() || self.s.peek() != b'=' || self.s.peek_at(1) == b'=' {
            self.s.pos = pos;
            self.s.line = line;
            return false;
        }
        let parent = self.top_sym();
        let idx = self.result.symbols.len();
        self.result.symbols.push(psym("type", name, start_line, 0, parent));
        self.skip_to_stmt_end();
        let mut end = self.s.line;
        if self.at_line_start && end > start_line {
            end -= 1;
        }
        self.result.symbols[idx].end_line = end;
        true
    }

    /// Hits for the statement-end lookahead: quoted and triple-quoted strings
    /// and `#` comments, so brackets inside them don't count.
    fn stmt_strings(s: &mut Scanner) -> bool {
        let c = s.peek();
        match c {
            b'#' => {
                s.skip_line_comment();
                true
            }
            b'"' | b'\'' => {
                if s.peek_at(1) == c && s.peek_at(2) == c {
                    s.advance(3);
                    while !s.eof() {
                        if s.peek() == b'\\' {
                            s.advance(2);
                        } else if s.peek() == c && s.peek_at(1) == c && s.peek_at(2) == c {
                            s.advance(3);
                            break;
                        } else {
                            s.next();
                        }
                    }
                } else {
                    s.scan_simple_string(c);
                }
                true
            }
            _ => false,
        }
    }

    fn maybe_parse_module_assignment(&mut self, name: &[u8], start_line: i64) {
        if name.is_empty() || !self.stack.is_empty() {
            return;
        }
        self.s.skip_spaces();
        if self.s.eof() {
            return;
        }
        let c = self.s.peek();
        let ok = (c == b'=' && self.s.peek_at(1) != b'=') || (c == b':' && self.s.peek_at(1) != b'=');
        if !ok {
            return;
        }
        let end_line = self.s.statement_end_line(Some(Self::stmt_strings));
        self.result.symbols.push(psym("variable", name, start_line, end_line, -1));
    }

    fn measure_indent(&mut self) -> i64 {
        let mut indent = 0;
        while !self.s.eof() {
            let c = self.s.peek();
            if c == b' ' {
                indent += 1;
                self.s.pos += 1;
            } else if c == b'\t' {
                indent += 8;
                self.s.pos += 1;
            } else {
                break;
            }
        }
        indent
    }

    fn pop_above(&mut self, indent: i64) {
        while let Some(top) = self.stack.last() {
            if top.indent < indent {
                break;
            }
            let sc = self.stack.pop().unwrap();
            if sc.sym_idx >= 0 && self.result.symbols[sc.sym_idx as usize].end_line == 0 {
                let end_line = self.last_code_line(self.s.pos, self.s.line);
                let sym = &mut self.result.symbols[sc.sym_idx as usize];
                sym.end_line = if end_line < sym.start_line { sym.start_line } else { end_line };
            }
        }
    }

    fn parse_def(&mut self, indent: i64) {
        let start_line = self.s.line;
        self.s.skip_spaces();
        if self.s.eof() || !IS[self.s.peek() as usize] {
            return;
        }
        let name = self.s.scan_ident_table(&IS, &IC);
        let mut kind = "function";
        let mut parent = -1;
        if let Some(top) = self.stack.last() {
            parent = top.sym_idx;
            kind = "method";
        }
        let idx = self.result.symbols.len() as i64;
        self.result.symbols.push(psym(kind, name, start_line, 0, parent));
        self.stack.push(PyScope { indent, sym_idx: idx });
        self.skip_to_stmt_end();
    }

    fn parse_class(&mut self, indent: i64) {
        let start_line = self.s.line;
        self.s.skip_spaces();
        if self.s.eof() || !IS[self.s.peek() as usize] {
            return;
        }
        let name = self.s.scan_ident_table(&IS, &IC);
        let parent = self.top_sym();
        let idx = self.result.symbols.len() as i64;
        self.result.symbols.push(psym("class", name, start_line, 0, parent));
        self.stack.push(PyScope { indent, sym_idx: idx });
        self.skip_to_stmt_end();
    }

    fn skip_to_stmt_end(&mut self) {
        let mut depth: i64 = 0;
        while !self.s.eof() {
            let c = self.s.peek();
            if c == b'\n' && depth == 0 {
                self.s.next();
                self.at_line_start = true;
                return;
            }
            match c {
                b'(' | b'[' | b'{' => {
                    depth += 1;
                    self.s.pos += 1;
                }
                b')' | b']' | b'}' => {
                    depth -= 1;
                    self.s.pos += 1;
                }
                b'\n' => self.s.next(),
                b'#' => self.s.skip_line_comment(),
                b'\'' | b'"' => self.scan_py_string(),
                _ => self.s.pos += 1,
            }
        }
    }

    fn parse_import(&mut self) {
        let start_line = self.s.line;
        self.s.skip_spaces();
        while !self.s.eof() {
            if !IS[self.s.peek() as usize] {
                break;
            }
            let start = self.s.pos;
            while !self.s.eof() {
                if !IS[self.s.peek() as usize] {
                    break;
                }
                self.s.scan_ident_table(&IS, &IC);
                if !self.s.eof() && self.s.peek() == b'.' {
                    self.s.pos += 1;
                    continue;
                }
                break;
            }
            let path = &self.s.src[start..self.s.pos];
            if !path.is_empty() {
                self.result.imports.push(PyImport { path: path.to_vec(), line: start_line });
            }
            self.s.skip_spaces();
            if !self.s.eof() && self.s.peek() == b'a' {
                let save = self.s.pos;
                let as_word = self.s.scan_ident_table(&IS, &IC);
                if as_word == b"as" {
                    self.s.skip_spaces();
                    self.s.scan_ident_table(&IS, &IC);
                } else {
                    self.s.pos = save;
                }
            }
            self.s.skip_spaces();
            if !self.s.eof() && self.s.peek() == b',' {
                self.s.pos += 1;
                self.s.skip_spaces();
                continue;
            }
            break;
        }
        while !self.s.eof() && self.s.peek() != b'\n' {
            self.s.pos += 1;
        }
    }

    fn parse_from_import(&mut self) {
        let start_line = self.s.line;
        self.s.skip_spaces();
        let start = self.s.pos;
        while !self.s.eof() && self.s.peek() == b'.' {
            self.s.pos += 1;
        }
        while !self.s.eof() && IS[self.s.peek() as usize] {
            self.s.scan_ident_table(&IS, &IC);
            if !self.s.eof() && self.s.peek() == b'.' {
                self.s.pos += 1;
                continue;
            }
            break;
        }
        let path = &self.s.src[start..self.s.pos];
        if !path.is_empty() {
            self.result.imports.push(PyImport { path: path.to_vec(), line: start_line });
        }
        let mut depth: i64 = 0;
        while !self.s.eof() {
            let c = self.s.peek();
            if c == b'\n' && depth == 0 {
                return;
            }
            match c {
                b'(' => {
                    depth += 1;
                    self.s.pos += 1;
                }
                b')' => {
                    depth -= 1;
                    self.s.pos += 1;
                }
                b'\n' => self.s.next(),
                b'#' => self.s.skip_line_comment(),
                _ => self.s.pos += 1,
            }
        }
    }
}
